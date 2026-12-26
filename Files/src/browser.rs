use super::*;

struct SharedSettings {
    prefs: Settings,
    origin: EntityId,
}
impl Global for SharedSettings {}
static REVISIONS: desktop_kit::profile::Revisions = desktop_kit::profile::Revisions::new();
impl Browser {
    pub(super) fn new(start: Start, w: &mut Window, cx: &mut Cx) -> Self {
        let (prefs, safe_write) = if let Some(active) = cx.try_global::<SharedSettings>() {
            (active.prefs.clone(), true)
        } else {
            let read = Settings::load();
            let good = read.is_ok();
            (read.unwrap_or_default(), good)
        };
        cx.observe_global::<SharedSettings>(|s: &mut Self, cx| {
            let shared = cx.global::<SharedSettings>();
            if shared.origin == cx.entity_id() {
                return;
            }
            let reload = shared.prefs.hidden != s.prefs.hidden;
            let theme = shared.prefs.look != s.prefs.look;
            let dynamic = matches!(
                s.pane().place(),
                Place::Shelf | Place::Tag(_) | Place::Home | Place::Recent
            );
            s.prefs = shared.prefs.clone();
            if theme {
                s.refresh_theme(cx)
            }
            if reload || dynamic {
                s.refresh(cx)
            }
            cx.notify();
        })
        .detach();
        let palette = prefs.look.resolve();
        palette.apply();
        let focus = cx.focus_handle();
        w.focus(&focus, cx);
        let mut tabs = vec![];
        if start.place.is_none() && prefs.reopen {
            tabs.extend(
                prefs
                    .last
                    .iter()
                    .cloned()
                    .map(|s| Tab::from_session(s, &prefs)),
            )
        }
        if tabs.is_empty() {
            tabs.push(Tab::from_session(
                Session {
                    first: start.place.unwrap_or_else(|| prefs.start()),
                    ..Default::default()
                },
                &prefs,
            ))
        }
        tabs[0].panes[0].reveal = start.select;
        let text = cx.new(|cx| TextInput::new("搜索", cx));
        let find = cx.new(|cx| TextInput::new("查找", cx));
        let replace = cx.new(|cx| TextInput::new("替换为", cx));
        cx.on_focus(&text.focus_handle(cx), w, |s: &mut Self, _, cx| {
            if s.field == Field::None && s.prompt.is_none() {
                s.field = Field::Search
            }
            cx.notify()
        })
        .detach();
        for field in [&text, &find, &replace] {
            let weak = cx.weak_entity();
            w.subscribe(field, cx, move |_, event: &InputEvent, w, cx| {
                let _ = weak.update(cx, |s, cx| match event {
                    InputEvent::Changed => {
                        s.err.clear();
                        s.input_change(w, cx);
                        cx.notify()
                    }
                    InputEvent::Confirm => s.confirm(w, cx),
                    InputEvent::Cancel => s.escape(w, cx),
                });
            })
            .detach();
        }
        let weak = cx.weak_entity();
        w.on_window_should_close(cx, move |_, cx| {
            weak.update(cx, |s, cx| s.prepare_close(cx)).unwrap_or(true)
        });
        cx.observe_window_activation(w, |s: &mut Browser, w, cx| {
            if w.is_window_active() {
                s.refresh_theme(cx);
                if s.device_change() {
                    s.refresh_devices(cx)
                }
            } else {
                s.popup = None;
                s.drag = None;
            }
            cx.notify()
        })
        .detach();
        let mut s = Self {
            shell: Default::default(),
            prefs,
            palette,
            focus,
            text,
            find,
            replace,
            field: Field::None,
            search_gen: 0,
            tabs,
            current: 0,
            closed: vec![],
            devices: vec![],
            popup: None,
            prompt: None,
            command_index: 0,
            server: None,
            err: String::new(),
            config: None,
            custom_area: 0,
            transfer: Default::default(),
            integration: Default::default(),
            index: Default::default(),
            progress: false,
            inspector: Default::default(),
            shelf_height: false,
            drag: None,
            exports: Default::default(),
            ops: Default::default(),
            feedback: feedback::Feedback::for_window(w),
            pictures: Default::default(),
            status: String::new(),
            toast: 0,
            safe_write,
            window_size: (1148., 742.),
            side_scroll: Default::default(),
            side_thumb: Default::default(),
            tabs_scroll: Default::default(),
            location_cut: Default::default(),
            naming: Default::default(),
            typeahead: String::new(),
            last_typed: Instant::now(),
            panel_scroll: Default::default(),
            panel_thumb: Default::default(),
            preferences_notice: if safe_write {
                String::new()
            } else {
                "配置无法读取，原文件已保留。本次更改仅在当前窗口有效".into()
            },
        };
        s.inspector.info = start.properties;
        s.refresh_devices(cx);
        s.activate_tab(0, w, cx);
        if let Some(tab) = start.settings {
            s.show_config(tab, w, cx)
        }
        s
    }
    fn device_change(&self) -> bool {
        true
    }
    pub(super) fn refresh_devices(&mut self, cx: &mut Cx) {
        cx.spawn(async move |this, cx| {
            let drives = cx.background_spawn(async { scan::drives() }).await;
            let _ = this.update(cx, |s, cx| {
                if s.devices != drives {
                    s.devices = drives;
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn refresh_theme(&mut self, cx: &mut Cx) {
        let look = self.prefs.look;
        cx.spawn(async move |this, cx| {
            let next = cx.background_spawn(async move { look.resolve() }).await;
            let _ = this.update(cx, |s, cx| {
                if s.prefs.look == look && s.palette != next {
                    s.palette = next;
                    next.apply();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn prepare_close(&mut self, cx: &mut Cx) -> bool {
        if self.ops.active > 0 || !self.ops.queue.is_empty() {
            self.progress = true;
            self.message("文件操作尚未完成，请先等待或取消任务", cx);
            return false;
        }
        if self.safe_write {
            self.prefs.last = self.snapshots();
            let revision = REVISIONS.issue();
            if let Err(e) = REVISIONS.apply(revision, || self.prefs.write()) {
                self.preferences_notice = format!("无法保存偏好设置 · {e}")
            }
        }
        self.inspector.control.cancel();
        true
    }
    pub(super) fn close(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.prepare_close(cx) {
            w.remove_window()
        }
    }
    pub(super) fn message(&mut self, text: impl Into<String>, cx: &mut Cx) {
        self.status = text.into();
        self.toast += 1;
        let id = self.toast;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(3400))
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.toast == id {
                    s.status.clear();
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn report<T>(&mut self, result: anyhow::Result<T>, cx: &mut Cx) -> Option<T> {
        match result {
            Ok(x) => Some(x),
            Err(e) => {
                self.message(format!("{e:#}"), cx);
                None
            }
        }
    }
    pub(super) fn snapshots(&self) -> Vec<Session> {
        self.tabs.iter().map(Tab::snapshot).collect()
    }
    pub(super) fn save(&mut self, cx: &mut Cx) {
        cx.notify();
        if !self.safe_write {
            return;
        }
        let token = REVISIONS.issue();
        let origin = cx.entity_id();
        cx.set_global(SharedSettings {
            prefs: self.prefs.clone(),
            origin,
        });
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(520))
                .await;
            let Ok(Some(prefs)) = weak.update(cx, |s, _| {
                if !REVISIONS.current(token) {
                    return None;
                }
                s.prefs.last = s.snapshots();
                Some(s.prefs.clone())
            }) else {
                return;
            };
            let result = cx
                .background_spawn(async move { REVISIONS.apply(token, || prefs.write()) })
                .await;
            if let Err(e) = result {
                let _ = weak.update(cx, |s, cx| s.message(format!("保存偏好设置失败 · {e}"), cx));
            }
        })
        .detach()
    }
    pub(super) fn tab(&self) -> &Tab {
        &self.tabs[self.current]
    }
    pub(super) fn tab_mut(&mut self) -> &mut Tab {
        &mut self.tabs[self.current]
    }
    pub(super) fn pane(&self) -> &Pane {
        let tab = self.tab();
        &tab.panes[tab.side]
    }
    pub(super) fn pane_mut(&mut self) -> &mut Pane {
        let tab = self.tab_mut();
        &mut tab.panes[tab.side]
    }
    pub(super) fn by_id(&self, id: PaneId) -> Option<&Pane> {
        self.tabs
            .iter()
            .flat_map(|tab| &tab.panes)
            .find(|p| p.id == id)
    }
    pub(super) fn by_id_mut(&mut self, id: PaneId) -> Option<&mut Pane> {
        self.tabs
            .iter_mut()
            .flat_map(|tab| &mut tab.panes)
            .find(|p| p.id == id)
    }
    pub(super) fn opposite(&self) -> Option<&Pane> {
        let tab = self.tab();
        tab.panes.get(1 - tab.side)
    }
    pub(super) fn reset_field(&mut self, w: &mut Window, cx: &mut Cx) {
        self.search_gen += 1;
        if let Place::Search { query, .. } = self.pane().place() {
            let query = query.clone();
            self.set_text(Field::Search, &query, cx);
        } else if !self.pane().table.filter.is_empty() {
            let filter = self.pane().table.filter.clone();
            self.set_text(Field::Filter, &filter, cx);
        } else {
            self.set_text(Field::None, "", cx);
        }
        w.focus(&self.focus, cx)
    }
    pub(super) fn activate_tab(&mut self, i: usize, w: &mut Window, cx: &mut Cx) {
        if i >= self.tabs.len() {
            return;
        }
        if self.current != i {
            if let Some(old) = self.tabs.get_mut(self.current) {
                for p in &mut old.panes {
                    p.worker = None;
                    p.epoch += 1;
                    p.loading = false;
                }
            }
            self.stop_preview(cx);
        }
        self.current = i;
        self.popup = None;
        self.prompt = None;
        self.config = None;
        self.progress = false;
        self.drag = None;
        self.reset_field(w, cx);
        let ids = self.tab().panes.iter().map(|p| p.id).collect::<Vec<_>>();
        for id in ids {
            self.load(id, false, cx)
        }
        self.ensure_preview(cx)
    }
    pub(super) fn focus_pane(&mut self, id: PaneId, w: &mut Window, cx: &mut Cx) {
        self.inspector.selection = Default::default();
        if self.pane().id != id
            && let Some(side) = self.tab().panes.iter().position(|p| p.id == id)
        {
            self.tab_mut().side = side;
            self.reset_field(w, cx);
            self.ensure_preview(cx);
        }
        w.focus(&self.focus, cx);
        cx.notify()
    }
    pub(super) fn new_tab(&mut self, place: Place, activate: bool, w: &mut Window, cx: &mut Cx) {
        let i = self.tabs.len();
        self.tabs.push(Tab::from_session(
            Session {
                first: place,
                ..Default::default()
            },
            &self.prefs,
        ));
        if activate {
            self.activate_tab(i, w, cx)
        }
        self.tabs_scroll.scroll_to_item(i);
        self.save(cx)
    }
    pub(super) fn close_tab(&mut self, i: usize, w: &mut Window, cx: &mut Cx) {
        if i >= self.tabs.len() || self.tabs[i].pinned {
            return;
        }
        if self.tabs.len() == 1 {
            self.close(w, cx);
            return;
        }
        self.closed.push(self.tabs.remove(i).snapshot());
        if self.closed.len() > 25 {
            self.closed.remove(0);
        }
        if i < self.current {
            self.current -= 1
        } else if self.current == i {
            self.current = i.min(self.tabs.len() - 1);
            self.activate_tab(self.current, w, cx)
        }
        self.save(cx)
    }
    pub(super) fn restore_tab(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(s) = self.closed.pop() {
            self.tabs.push(Tab::from_session(s, &self.prefs));
            self.activate_tab(self.tabs.len() - 1, w, cx)
        }
    }
    pub(super) fn split(&mut self, at: Option<Place>, w: &mut Window, cx: &mut Cx) {
        if self.tab().panes.len() == 2 && at.is_none() {
            let tab = self.tab_mut();
            let side = tab.side;
            tab.panes.remove(1 - side);
            tab.paired = false;
            tab.compare = false;
            tab.side = 0;
            tab.panes[0].diff.clear()
        } else {
            let new = Pane::new(
                at.unwrap_or_else(|| self.pane().place().clone()),
                &self.prefs,
            );
            let id = new.id;
            let tab = self.tab_mut();
            if tab.panes.len() == 2 {
                tab.panes[1 - tab.side] = new;
                tab.side = 1 - tab.side
            } else {
                tab.panes.push(new);
                tab.side = 1
            }
            self.load(id, true, cx);
        }
        self.ensure_preview(cx);
        self.reset_field(w, cx);
        self.save(cx)
    }
    pub(super) fn navigate(&mut self, place: Place, w: &mut Window, cx: &mut Cx) {
        self.go(place, None, true, w, cx)
    }
    pub(super) fn go(
        &mut self,
        place: Place,
        select: Option<PathBuf>,
        couple: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let linked = if couple && self.tab().paired {
            self.opposite().and_then(|right| {
                Some((
                    right.id,
                    projected(
                        &place,
                        self.pane().place().writable()?,
                        right.place().writable()?,
                    )?,
                ))
            })
        } else {
            None
        };
        self.popup = None;
        self.prompt = None;
        self.err.clear();
        self.drag = None;
        if let Place::Folder(p) = &place {
            self.prefs.visited(p.clone(), true)
        }
        let id = self.pane().id;
        let search = matches!(&place, Place::Search { .. });
        if let Some((other, target)) = linked {
            self.by_id_mut(other).unwrap().history.go(target);
            self.load(other, true, cx)
        }
        self.pane_mut().history.go(place);
        self.pane_mut().reveal = select;
        self.pane_mut().reveal_also.clear();
        self.stop_preview(cx);
        if !search || self.field != Field::Search {
            self.reset_field(w, cx)
        }
        self.load(id, true, cx);
        self.save(cx)
    }
    pub(super) fn travel(&mut self, back: bool, w: &mut Window, cx: &mut Cx) {
        let paired = self.tab().paired;
        let focused = self.pane().id;
        let mut changed = vec![];
        for p in &mut self.tab_mut().panes {
            if (p.id == focused || paired)
                && (if back {
                    p.history.back()
                } else {
                    p.history.forward()
                })
            {
                changed.push(p.id)
            }
        }
        if !changed.is_empty() {
            self.stop_preview(cx);
            self.reset_field(w, cx)
        }
        for id in changed {
            self.load(id, true, cx)
        }
        cx.notify();
    }
    pub(super) fn refresh(&mut self, cx: &mut Cx) {
        let ids = self.tab().panes.iter().map(|p| p.id).collect::<Vec<_>>();
        for id in ids {
            self.load(id, false, cx)
        }
    }
    pub(super) fn change_layout(
        &mut self,
        id: PaneId,
        apply: impl FnOnce(&mut Arrangement),
        cx: &mut Cx,
    ) {
        let Some(p) = self.by_id_mut(id) else { return };
        apply(&mut p.layout);
        p.layout.normalize();
        p.explicit = true;
        p.table.collapsed.clear();
        let key = p.place().key();
        let layout = p.layout.clone();
        let views_only = p.expanded.is_empty()
            && p.table.entries.len() < 2500
            && !p.loading
            && (!p.layout.sorts_by_details()
                || p.place().virtual_files()
                || !p
                    .table
                    .entries
                    .iter()
                    .any(|e| p.layout.needs_details(&e.item)));
        if views_only {
            p.table.recalc(&p.layout, p.columns());
            p.table.prune();
            p.focus_selection();
        }
        self.prefs.folders.insert(key, layout);
        if !views_only {
            self.load(id, false, cx)
        } else {
            self.load_ancestors(id, cx)
        }
        self.ensure_preview(cx);
        self.save(cx)
    }
    pub(super) fn compare(&mut self, cx: &mut Cx) {
        let tab = self.tab_mut();
        if tab.panes.len() != 2 {
            return;
        }
        let (l, r) = tab.panes.split_at_mut(1);
        let a = &mut l[0];
        let b = &mut r[0];
        if !tab.compare {
            a.diff.clear();
            b.diff.clear();
            cx.notify();
            return;
        }
        if a.loading || b.loading {
            return;
        }
        a.diff = differences(&a.table.entries, &b.table.entries);
        b.diff = differences(&b.table.entries, &a.table.entries);
        cx.notify()
    }

    pub(super) fn stop_reading(&mut self, id: PaneId, cx: &mut Cx) {
        let Some(p) = self.by_id_mut(id) else { return };
        if !p.loading {
            return;
        }
        p.worker = None;
        p.epoch += 1;
        p.loading = false;
        p.reveal = None;
        p.reveal_also.clear();
        p.notice = format!(
            "已停止读取 · 保留 {} 项，按 F5 重新载入",
            p.table.visible.len()
        );
        p.fail = p.table.visible.is_empty();
        cx.notify()
    }
    pub(super) fn load(&mut self, id: PaneId, reset: bool, cx: &mut Cx) {
        let prefs = self.prefs.clone();
        let Some(p) = self.by_id_mut(id) else { return };
        p.worker = None;
        p.epoch += 1;
        let ticket = p.epoch;
        p.loading = true;
        p.fail = false;
        p.summary = Summary::default();
        p.notice.clear();
        p.diff.clear();
        if reset {
            p.table = Table::default();
            p.expanded.clear();
            p.scroll = UniformListScrollHandle::new();
            p.flow = Default::default();
            p.ancestor.clear();
            (p.layout, p.explicit) = prefs.layout(p.place());
        }
        let request = Request {
            place: p.place().clone(),
            settings: prefs,
            layout: p.layout.clone(),
            explicit_layout: p.explicit,
            filter: p.table.filter.clone(),
            columns: p.columns(),
            expanded: p.expanded.clone(),
            collapsed: p.table.collapsed.clone(),
        };
        let job = match request.start() {
            Ok(j) => j,
            Err(e) => {
                p.loading = false;
                p.fail = true;
                p.notice = e.to_string();
                cx.notify();
                return;
            }
        };
        let events = job.listen();
        let network = p.place().location().is_some_and(scan::network_location);
        p.worker = Some(job);
        if network {
            cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(1200))
                    .await;
                let _ = weak.update(cx, |s, cx| {
                    if let Some(p) = s.by_id_mut(id)
                        && p.epoch == ticket
                        && p.loading
                        && p.table.visible.is_empty()
                    {
                        p.notice = "网络位置尚未响应，请检查共享连接或继续等待".into();
                        cx.notify()
                    }
                });
            })
            .detach();
        }
        cx.notify();
        self.load_ancestors(id, cx);
        cx.spawn(async move |weak, cx| {
            while let Ok(msg) = events.recv().await {
                let keep = weak
                    .update(cx, |s, cx| {
                        let active = s.pane().id == id;
                        let Some(p) = s.by_id_mut(id) else {
                            return false;
                        };
                        if p.epoch != ticket {
                            return false;
                        }
                        let mut finished = false;
                        match msg {
                            Message::Sample(entries, stats) => {
                                if p.table.entries.is_empty() {
                                    p.table.entries = entries;
                                    p.table.recalc(&p.layout, p.columns())
                                }
                                p.summary = stats;
                            }
                            Message::Progress(stats) => p.summary = stats,
                            Message::Ready(data) => {
                                let mut data = *data;
                                p.loading = false;
                                p.summary = data.summary;
                                p.layout = data.layout;
                                p.notice = data.warnings.join(" · ");
                                data.table.anchor = p.table.anchor.take();
                                data.table.chosen = std::mem::take(&mut p.table.chosen);
                                data.table.cursor = p.table.cursor.take();
                                p.table = data.table;
                                let cols = p.columns();
                                if p.table.columns != cols {
                                    p.table.resize(cols)
                                }
                                p.table.prune();
                                finished = true;
                                if let Some(item) = p.reveal.take() {
                                    let key = names::key(&item);
                                    if let Some(pos) = p.table.visible.iter().position(|&i| {
                                        names::key(&p.table.entries[i].item.path) == key
                                    }) {
                                        p.table.pick(pos, false, false);
                                        p.focus_selection();
                                        if !p.reveal_also.is_empty() {
                                            let extra = std::mem::take(&mut p.reveal_also);
                                            for &i in &p.table.visible {
                                                let path = &p.table.entries[i].item.path;
                                                if extra.contains(&names::key(path)) {
                                                    p.table.chosen.insert(path.clone());
                                                }
                                            }
                                        }
                                    } else {
                                        p.notice = format!("未在此处找到 {}", name(&item))
                                    }
                                }
                            }
                            Message::Error(error) => {
                                p.loading = false;
                                p.fail = true;
                                p.notice = error;
                                p.worker = None;
                                finished = true
                            }
                            Message::Refresh => {
                                if s.drag.is_some() {
                                    cx.spawn(async move |weak, cx| {
                                        loop {
                                            cx.background_executor()
                                                .timer(Duration::from_millis(210))
                                                .await;
                                            let retry = weak
                                                .update(cx, |s, cx| {
                                                    if s.by_id(id).is_none_or(|p| p.epoch != ticket)
                                                    {
                                                        return false;
                                                    }
                                                    if s.drag.is_some() {
                                                        return true;
                                                    }
                                                    s.load(id, false, cx);
                                                    false
                                                })
                                                .unwrap_or_default();
                                            if !retry {
                                                break;
                                            }
                                        }
                                    })
                                    .detach()
                                } else {
                                    s.load(id, false, cx)
                                }
                                return false;
                            }
                        }
                        if finished {
                            if active {
                                s.ensure_preview(cx)
                            }
                            s.compare(cx);
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        })
        .detach()
    }
    fn load_ancestors(&mut self, id: PaneId, cx: &mut Cx) {
        let Some(p) = self.by_id(id) else { return };
        if p.layout.view != View::Columns {
            return;
        }
        let Some(path) = p.place().writable().map(PathBuf::from) else {
            return;
        };
        if scan::network_location(&path) {
            return;
        }
        let ticket = p.epoch;
        let hidden = self.prefs.hidden;
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    let mut columns = Vec::new();
                    for ancestor in path.ancestors().skip(1).take(18) {
                        let Ok(entries) = std::fs::read_dir(ancestor) else {
                            continue;
                        };
                        let mut dirs = entries
                            .flatten()
                            .take(10000)
                            .filter_map(|c| Item::from_entry(c).ok())
                            .filter(|d| d.is_folder() && (hidden || !d.hidden()))
                            .map(|i| i.path)
                            .collect::<Vec<_>>();
                        dirs.sort_by_cached_key(|p| name(p).to_lowercase());
                        columns.push((ancestor.to_path_buf(), dirs));
                    }
                    columns.reverse();
                    columns
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if let Some(p) = s.by_id_mut(id)
                    && p.epoch == ticket
                    && p.layout.view == View::Columns
                {
                    p.ancestor = result;
                    p.column_scroll.set_offset(point(px(-100000.), px(0.)));
                    cx.notify()
                }
            });
        })
        .detach()
    }
    pub(super) fn run_query(&mut self, w: &mut Window, cx: &mut Cx) {
        let raw = self.text.read(cx).committed_text();
        let query = raw.trim();
        if query.is_empty() {
            if matches!(self.pane().place(), Place::Search { .. }) {
                let home = self.pane().place().parent().unwrap_or_default();
                if !self.pane_mut().history.back() {
                    self.pane_mut().history.now = home;
                }
                self.load(self.pane().id, true, cx);
            }
            return;
        }
        let root = self
            .pane()
            .place()
            .location()
            .map(PathBuf::from)
            .unwrap_or_else(scan::home);
        let scope = match self.pane().place() {
            Place::Search { scope, .. } => *scope,
            _ => self.prefs.search_scope,
        };
        let next = Place::Search {
            query: query.into(),
            root,
            scope,
        };
        if &next != self.pane().place() {
            self.go(next, None, false, w, cx)
        }
    }
    pub(super) fn input_change(&mut self, w: &mut Window, cx: &mut Cx) {
        match self.field {
            Field::Prompt if matches!(self.prompt, Some(Prompt::Palette)) => {
                self.command_index = 0;
                self.panel_scroll.scroll_to_item(0)
            }
            Field::Search | Field::Filter => {
                self.search_gen += 1;
                let token = self.search_gen;
                let key = self.pane().id;
                if matches!(self.pane().place(), Place::Search { .. }) {
                    self.pane_mut().worker = None;
                    self.pane_mut().epoch += 1;
                    self.pane_mut().loading = false
                }
                w.spawn(cx, {
                    let weak = cx.weak_entity();
                    async move |cx| {
                        cx.background_executor()
                            .timer(Duration::from_millis(168))
                            .await;
                        let _ = cx.update(|w, cx| {
                            let _ = weak.update(cx, |s, cx| {
                                if s.search_gen != token || s.pane().id != key {
                                    return;
                                }
                                if s.field == Field::Search {
                                    s.run_query(w, cx)
                                } else if s.field == Field::Filter {
                                    s.filter_now(cx)
                                }
                                cx.notify()
                            });
                        });
                    }
                })
                .detach();
            }
            _ => (),
        }
    }
    pub(super) fn filter_now(&mut self, cx: &mut Cx) {
        let value = self.text.read(cx).committed_text();
        let p = self.pane_mut();
        p.table.filter = value;
        let id = p.id;
        if p.table.entries.len() > 2500 || p.loading {
            self.load(id, false, cx)
        } else {
            p.table.recalc(&p.layout, p.columns());
            p.table.prune();
            p.focus_selection();
            self.ensure_preview(cx);
            cx.notify()
        }
    }
    pub(super) fn set_text(&mut self, field: Field, value: &str, cx: &mut Cx) {
        self.field = field;
        self.text.update(cx, |v, cx| {
            v.set_placeholder(
                match field {
                    Field::Filter => "筛选当前列表",
                    Field::Path => "前往文件夹",
                    Field::Prompt => "输入名称",
                    _ => "搜索",
                },
                cx,
            );
            v.set_text(value, cx);
            v.set_masked(false, cx)
        })
    }
}
