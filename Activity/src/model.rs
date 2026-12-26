use super::*;

static WRITES: profile::Revisions = profile::Revisions::new();
impl Monitor {
    pub(super) fn new(w: &mut Window, cx: &mut Cx) -> Self {
        let (prefs, issue) = match Preferences::read() {
            Ok(p) => (p, None),
            Err(e) => (
                Preferences::default(),
                Some(format!("设置读取失败，保留原文件 · {e}")),
            ),
        };
        let palette = prefs.palette();
        palette.apply();
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let find = cx.new(|cx| TextInput::new("搜索名称或 PID", cx));
        let weak = cx.weak_entity();
        w.subscribe(&find, cx, move |_, event: &InputEvent, w, cx| {
            let _ = weak.update(cx, |s: &mut Self, cx| match event {
                InputEvent::Changed => {
                    let q = s.find.read(cx).committed_text();
                    if s.search != q {
                        s.search = q;
                        s.grid.direct = None;
                        s.grid.follow = None;
                        s.list.reset();
                        s.grid.cursor = None;
                        s.grid.anchor = None;
                        s.grid.selected.clear();
                        s.rebuild(cx);
                        cx.notify()
                    }
                }
                InputEvent::Confirm => s.enter(w, cx),
                InputEvent::Cancel => s.escape(w, cx),
            });
        })
        .detach();
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |w, cx| {
            weak.update(cx, |s, cx| s.prepare_close(false, w, cx))
                .unwrap_or(true)
        });
        cx.observe_window_activation(w, |s: &mut Self, w, cx| {
            s.active = w.is_window_active();
            if !s.active {
                if matches!(s.panel, Some(Panel::Bind { .. })) {
                    s.panel = None
                }
                s.menu = None;
                s.data.hover = None;
                s.grid.pressed = false;
                s.picking = false;
                s.ctrl_hold = false;
                s.unfreeze(cx)
            } else {
                if s.hidden {
                    s.hidden = false;
                    s.signal(Command::Background(false))
                }
                s.theme(cx);
                s.refresh_page(false, cx)
            }
            cx.notify()
        })
        .detach();
        cx.on_app_quit(|s: &mut Self, _| {
            s.flush();
            async {}
        })
        .detach();
        let mut app = Self {
            shell: Default::default(),
            prefs,
            palette,
            focus,
            find,
            draft: run_task::Draft::new(w, cx),
            worker: None,
            page: Page::Tasks,
            paused: false,
            ctrl_hold: false,
            picking: false,
            hidden: false,
            frame: Default::default(),
            data: Default::default(),
            grid: Default::default(),
            sys: Default::default(),
            details: Default::default(),
            list: Default::default(),
            panel: None,
            menu: None,
            search: String::new(),
            alert: None,
            working: false,
            no_save: issue.is_some(),
            dirty: false,
            entered: Instant::now(),
            admin: native::elevated(),
            width: 1140.,
            height: 748.,
            platform: Default::default(),
            access: Default::default(),
            meter: None,
            hud: None,
            chart_bounds: Default::default(),
            active: true,
        };
        match Worker::start(app.prefs.clone()) {
            Ok((worker, feed)) => {
                app.worker = Some(worker);
                cx.spawn_in(w, async move |weak, cx| {
                    while let Ok(event) = feed.recv().await {
                        if weak
                            .update_in(cx, |s, w, cx| s.receive(event, w, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                })
                .detach()
            }
            Err(e) => app.error(e, cx),
        }
        if let Some(e) = issue {
            app.toast(e, true, cx)
        }
        w.on_next_frame({
            let weak = cx.weak_entity();
            move |w, cx| {
                let _ = weak.update(cx, |s, cx| s.overlays(w, cx));
            }
        });
        app
    }
    fn receive(&mut self, event: Event, w: &mut Window, cx: &mut Cx) {
        match event {
            Event::Archive(rows) => {
                if self.prefs.persist {
                    self.data.timeline.merge(rows);
                    self.data.timeline.trim(self.prefs.history_days);
                    if self.page == Page::History && !self.hidden {
                        cx.notify();
                    }
                }
            }
            Event::Cleared => {
                self.data.timeline.clear();
                self.data.held = None;
                self.data.at = None;
                self.toast("已清除历史记录", false, cx)
            }
            Event::Notice(message) => self.toast(message, true, cx),
            Event::Alert(message) => {
                self.platform.alert(&message);
                self.toast(message, true, cx)
            }
            Event::Sample(frame, point) => {
                self.data.timeline.update(point);
                self.data.timeline.trim(self.prefs.history_days);
                self.data.latest = frame;
                self.platform.display(&self.data.latest);
                self.update_meters(cx);
                if self.hidden {
                    return;
                }
                // A held button or menu keeps this exact view model until
                // release. The sampler still delivers bounded history.
                if !self.frozen() {
                    self.adopt(cx);
                    self.refresh_page(false, cx);
                    if self.page == Page::Tasks {
                        self.icons(cx)
                    }
                    if !matches!(self.page, Page::Settings | Page::About) {
                        cx.notify()
                    }
                }
                if self.ctrl_hold && !w.modifiers().control {
                    self.ctrl_hold = false;
                    self.unfreeze(cx)
                }
            }
        }
    }
    pub(super) fn frozen(&self) -> bool {
        self.panel.is_some()
            || self.menu.is_some()
            || self.grid.pressed
            || self.paused
            || self.ctrl_hold
    }
    pub(super) fn unfreeze(&mut self, cx: &mut Cx) {
        if !self.frozen() {
            if self.page != Page::History || self.data.at.is_none() {
                self.data.held = None
            }
            self.adopt(cx)
        }
        cx.notify()
    }
    pub(super) fn pause_history(&mut self) {
        if self.data.held.is_none() {
            self.data.held = Some(self.data.timeline.clone())
        }
    }
    pub(super) fn series(&self) -> &Timeline {
        self.data.held.as_ref().unwrap_or(&self.data.timeline)
    }
    fn adopt(&mut self, cx: &mut Cx) {
        if Arc::ptr_eq(&self.frame, &self.data.latest) {
            return;
        }
        self.frame = self.data.latest.clone();
        self.grid.pid = self
            .frame
            .tasks
            .iter()
            .enumerate()
            .map(|(i, p)| (p.id.pid, i))
            .collect();
        let tasks = &self.frame.tasks;
        let lookup = &self.grid.pid;
        self.grid
            .selected
            .retain(|id| lookup.get(&id.pid).is_some_and(|&i| tasks[i].id == *id));
        self.prefs
            .outline
            .folded
            .retain(|id| lookup.get(&id.pid).is_some_and(|&i| tasks[i].id == *id));
        self.rebuild(cx);
        if let Some(target) = self.grid.follow.take() {
            if let Some(task) = self
                .frame
                .pid(target.pid)
                .filter(|t| target.created == 0 || t.id == target)
            {
                self.jump(task.id, cx);
            } else {
                self.toast("找不到原进程，可能已经退出或重新启动", true, cx);
            }
        }
    }
    pub(super) fn get(&self, id: Identity) -> Option<&Process> {
        let index = *self.grid.pid.get(&id.pid)?;
        self.frame.tasks.get(index).filter(|p| p.id == id)
    }
    pub(super) fn signal(&self, c: Command) {
        if let Some(w) = &self.worker {
            w.send(c)
        }
    }
    pub(super) fn rebuild(&mut self, _cx: &mut Cx) {
        let q = self.search.trim().to_lowercase();
        let sys = &mut self.sys;
        match self.page {
            Page::Tasks => {
                let g = &mut self.grid;
                let old = g
                    .cursor
                    .and_then(|i| g.rows.get(i))
                    .map(|row| (row.id, row.depth));
                g.rows = if let Some(id) = g.direct {
                    self.prefs
                        .outline
                        .target(&self.frame, id)
                        .into_iter()
                        .collect()
                } else {
                    self.prefs.outline.rows(&self.frame, &q)
                };
                // A collapsed group can change membership between snapshots.
                // Never leave an invisible or newly arrived process targeted.
                if !g.selected.is_empty() {
                    let keep = g
                        .rows
                        .iter()
                        .filter(|r| r.members.iter().all(|id| g.selected.contains(id)))
                        .flat_map(|r| r.members.iter().copied())
                        .collect();
                    g.selected = keep;
                }
                if let Some(key) = g.anchor
                    && !g.rows.iter().any(|r| (r.id, r.depth) == key)
                {
                    g.anchor = None
                }
                g.cursor = old
                    .and_then(|(id, d)| g.rows.iter().position(|r| r.id == id && r.depth == d))
                    .or_else(|| {
                        g.rows
                            .iter()
                            .position(|r| r.members.iter().any(|id| g.selected.contains(id)))
                    });
            }
            Page::Services => {
                sys.service_rows = sys
                    .services
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        (!self.prefs.service_active_only || s.running()) && s.contains(&q)
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
            Page::Startup => {
                sys.start_rows = sys
                    .startup
                    .items
                    .iter()
                    .enumerate()
                    .filter(|(_, s)| {
                        s.visible(
                            self.prefs.startup_location,
                            self.prefs.startup_active_only,
                            &q,
                        )
                    })
                    .map(|(i, _)| i)
                    .collect()
            }
            Page::Connections => {
                sys.endpoints = sys.connections.project(
                    &self.frame,
                    sys.filter,
                    &q,
                    self.prefs.grouped_network,
                    self.prefs.owned_network,
                );
                if self.prefs.grouped_network && !sys.collapsed.is_empty() {
                    let mut first = HashSet::new();
                    sys.endpoints
                        .retain(|e| !sys.collapsed.contains(&e.app) || first.insert(e.app.clone()))
                }
            }
            _ => (),
        }
    }
    fn icons(&mut self, cx: &mut Cx) {
        // At most one short shell batch in flight, including when scrolling
        // fast across thousands of processes. Never load from a network path.
        if !self.grid.pending.is_empty() {
            return;
        }
        if self.grid.icons.len() > 640 {
            let current: HashSet<_> = self
                .frame
                .tasks
                .iter()
                .filter_map(|p| p.path.as_ref())
                .collect();
            self.grid.icons.retain(|p, _| current.contains(p))
        }
        let top = (-f32::from(self.list.base().offset().y) / self.line_height()).max(0.) as usize;
        let mut batch = Vec::new();
        for r in self.grid.rows.iter().skip(top).take(42) {
            let Some(path) = self.get(r.id).and_then(|t| t.path.clone()) else {
                continue;
            };
            if path.to_string_lossy().starts_with(r"\\")
                || self.grid.icons.contains_key(&path)
                || !self.grid.pending.insert(path.clone())
            {
                continue;
            }
            batch.push(path);
            if batch.len() >= 16 {
                break;
            }
        }
        if batch.is_empty() {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let icons = cx
                .background_spawn(async move {
                    use windows::Win32::System::Com::*;
                    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                    let results = batch
                        .into_iter()
                        .map(|p| {
                            let image = picture::load(&p, 40, picture::Kind::Icon);
                            (p, image)
                        })
                        .collect::<Vec<_>>();
                    if init {
                        unsafe { CoUninitialize() }
                    }
                    results
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                s.grid.pending.clear();
                s.grid.icons.extend(icons);
                if s.page == Page::Tasks && !s.hidden {
                    s.icons(cx);
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn line_height(&self) -> f32 {
        if self.prefs.compact { 28. } else { 36. }
    }
    pub(super) fn refresh(&mut self, cx: &mut Cx) {
        self.signal(Command::Refresh);
        self.refresh_page(true, cx);
        if self.paused || self.ctrl_hold {
            self.adopt(cx)
        }
        cx.notify()
    }
    pub(super) fn theme(&mut self, cx: &mut Cx) {
        let prefs = self.prefs.clone();
        cx.spawn(async move |weak, cx| {
            let look = prefs.look;
            let reduce = prefs.reduce_motion;
            let p = cx.background_spawn(async move { prefs.palette() }).await;
            let _ = weak.update(cx, |s, cx| {
                if s.prefs.look == look && s.prefs.reduce_motion == reduce && s.palette != p {
                    s.palette = p;
                    p.apply();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn changed(&mut self, cx: &mut Cx) {
        self.data.timeline.trim(self.prefs.history_days);
        if !self.prefs.stdio || !self.prefs.processes_in_history {
            self.access.epoch = self.access.epoch.wrapping_add(1);
        }
        if !self.prefs.stdio {
            self.access.last = None
        }
        self.rebuild(cx);
        self.signal(Command::Preferences(Box::new(self.prefs.clone())));
        cx.notify();
        if self.no_save {
            self.toast("设置文件读取失败，修改仅在本次运行生效", true, cx);
            return;
        }
        self.dirty = true;
        let version = WRITES.issue();
        let prefs = self.prefs.clone();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(240))
                .await;
            if !WRITES.current(version) {
                return;
            }
            let result = cx
                .background_spawn(async move {
                    WRITES.apply(version, || profile::save(&prefs::location(), &prefs))
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if WRITES.current(version) {
                    if let Err(e) = result {
                        s.error(e, cx)
                    } else {
                        s.dirty = false
                    }
                }
            });
        })
        .detach()
    }
    pub(super) fn flush(&mut self) {
        if self.dirty && !self.no_save {
            let v = WRITES.issue();
            if WRITES
                .apply(v, || profile::save(&prefs::location(), &self.prefs))
                .is_ok()
            {
                self.dirty = false
            }
        }
    }
    pub(super) fn toast(&mut self, msg: impl Into<String>, error: bool, cx: &mut Cx) {
        let delay = Duration::from_millis(if error { 4600 } else { 2400 });
        let until = Instant::now() + delay;
        self.alert = Some(Alert {
            until,
            text: msg.into(),
            error,
        });
        cx.notify();
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(delay).await;
            let _ = weak.update(cx, |s, cx| {
                if s.alert.as_ref().is_some_and(|a| a.until == until) {
                    s.alert = None;
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn error(&mut self, error: anyhow::Error, cx: &mut Cx) {
        self.toast(format!("{error:#}"), true, cx)
    }
}
