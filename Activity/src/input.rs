use super::*;
impl Monitor {
    pub(super) fn go(&mut self, page: Page, w: &mut Window, cx: &mut Cx) {
        if self.panel.is_some() {
            return;
        }
        self.menu = None;
        self.grid.pressed = false;
        self.grid.follow = None;
        if self.page != page {
            self.grid.direct = None;
            self.page = page;
            self.entered = Instant::now();
            self.list = Default::default();
            self.paused = false;
            self.ctrl_hold = false;
            self.data.held = None;
            self.data.at = None;
            self.data.hover = None;
            self.search.clear();
            self.find.update(cx, |t, cx| {
                t.set_text("", cx);
                t.set_placeholder(
                    match page {
                        Page::Services => "搜索服务",
                        Page::Startup => "搜索启动项",
                        Page::Connections => "应用、地址或端口",
                        Page::History => "搜索历史进程",
                        _ => "搜索名称或 PID",
                    },
                    cx,
                )
            });
        }
        self.focus.focus(w, cx);
        self.unfreeze(cx);
        self.rebuild(cx);
        self.refresh_page(false, cx);
        cx.notify()
    }
    pub(super) fn clear_find(&mut self, w: &mut Window, cx: &mut Cx) {
        self.search.clear();
        self.grid.direct = None;
        self.grid.follow = None;
        self.find.update(cx, |t, cx| t.set_text("", cx));
        self.list.reset();
        self.focus.focus(w, cx);
        self.rebuild(cx);
        cx.notify()
    }
    fn find(&mut self, w: &mut Window, cx: &mut Cx) {
        if !self.page.searchable() {
            return;
        }
        let f = self.find.focus_handle(cx);
        f.focus(w, cx);
        self.find.update(cx, |t, cx| t.select_all_text(cx));
        cx.notify()
    }
    pub(super) fn pause(&mut self, cx: &mut Cx) {
        self.paused = !self.paused;
        if self.paused {
            self.pause_history();
            cx.notify()
        } else {
            self.unfreeze(cx)
        }
    }
    pub(super) fn ctrl(&mut self, down: bool, cx: &mut Cx) {
        let freeze = down
            && self.prefs.pause_ctrl
            && matches!(self.page, Page::Tasks | Page::Performance)
            && self.active;
        if self.ctrl_hold == freeze {
            return;
        }
        self.ctrl_hold = freeze;
        if freeze {
            self.pause_history();
            cx.notify()
        } else {
            self.unfreeze(cx)
        }
    }
    pub(super) fn release(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Cx) {
        if std::mem::take(&mut self.picking) {
            self.grid.pressed = false;
            self.unfreeze(cx);
            let scale = w.scale_factor();
            let selected = ui::hwnd(w).and_then(|origin| {
                window_list::pick(
                    origin,
                    (f32::from(e.position.x) * scale).round() as i32,
                    (f32::from(e.position.y) * scale).round() as i32,
                )
            });
            if let Some(id) = selected {
                self.go(Page::Tasks, w, cx);
                self.jump(id, cx)
            } else {
                self.toast("请拖到其他应用的窗口后松开", false, cx)
            }
            cx.stop_propagation();
            return;
        }
        if self.grid.pressed {
            self.grid.pressed = false;
            self.unfreeze(cx)
        }
    }
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Cx) {
        if std::mem::take(&mut self.picking) {
            self.grid.pressed = false;
            self.unfreeze(cx);
            cx.notify();
        } else if self.menu.take().is_some() || self.panel.take().is_some() {
            self.draft.reset(cx);
            self.details.read_id += 1;
            self.details.pending = false;
            self.focus.focus(w, cx);
            self.unfreeze(cx)
        } else if !self.search.is_empty() || self.find.focus_handle(cx).is_focused(w) {
            self.clear_find(w, cx)
        } else if self.page == Page::History && self.data.at.take().is_some() {
            self.data.hover = None;
            self.unfreeze(cx)
        } else {
            self.grid.selected.clear();
            self.grid.anchor = None;
            self.grid.cursor = None;
            self.alert = None;
            cx.notify()
        }
    }
    pub(super) fn enter(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.panel.is_some() || self.menu.is_some() {
            return;
        }
        match self.page {
            Page::Tasks => {
                let i = self.grid.cursor.unwrap_or_default();
                if let Some(r) = self.grid.rows.get(i) {
                    self.inspect(r.id, w, cx)
                }
            }
            Page::Services => {
                if let Some(entry) = self.selected_service() {
                    self.present(Panel::Service(entry), w, cx)
                }
            }
            Page::Connections => {
                if let Some(ep) = self.selected_endpoint() {
                    self.present(Panel::Endpoint(ep), w, cx)
                }
            }
            Page::Startup => {
                if let Some(entry) = self.selected_startup() {
                    self.configure_login(entry, w, cx)
                }
            }
            _ => {}
        }
    }
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        if matches!(self.panel, Some(Panel::Bind { .. })) {
            self.bind_key(e, w, cx);
            cx.stop_propagation();
            return;
        }
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        if matches!(self.panel, Some(Panel::Run)) && key == "tab" && !m.control && !m.alt {
            self.draft.focus_next(m.shift, w, cx);
            cx.stop_propagation();
            return;
        }
        if key == "escape" && !m.control && !m.alt {
            self.escape(w, cx);
            cx.stop_propagation();
            return;
        }
        if self.panel.is_some() || self.menu.is_some() {
            return;
        }
        let shortcut = m.control && !m.alt && !m.platform;
        if shortcut && key == "f" {
            self.find(w, cx);
            cx.stop_propagation();
            return;
        }
        if self.find.focus_handle(cx).is_focused(w)
            && (!shortcut || self.find.read(cx).is_composing())
        {
            return;
        }
        if shortcut {
            match key {
                "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" => {
                    self.go(Page::ALL[(key.as_bytes()[0] - b'1') as usize], w, cx)
                }
                "tab" => self.go(
                    Page::ALL[(self.page.index() + if m.shift { 8 } else { 1 }) % 9],
                    w,
                    cx,
                ),
                "a" | "c"
                    if self.page == Page::Tasks && !self.find.focus_handle(cx).is_focused(w) =>
                {
                    if key == "a" {
                        self.grid.selected = self
                            .grid
                            .rows
                            .iter()
                            .flat_map(|r| r.members.iter().copied())
                            .collect();
                        if let Some(first) = self.grid.rows.first() {
                            self.grid.cursor = Some(0);
                            self.grid.anchor = Some((first.id, first.depth))
                        }
                        cx.notify();
                    } else if !self.grid.selected.is_empty() {
                        let ids = self.selected_ids();
                        if m.shift {
                            self.present(Panel::Copy(ids), w, cx)
                        } else {
                            self.copy_processes(&ids, copying::Field::Table, w, cx)
                        }
                    }
                }
                "n" => self.present(Panel::Run, w, cx),
                "o" => self.pick_locks(w, cx),
                "r" => self.refresh(cx),
                "w" => self.close(false, w, cx),
                "," => self.go(Page::Settings, w, cx),
                _ => return,
            }
        } else if m.alt && !m.control && key == "e" && self.page == Page::Tasks {
            self.request_end(false, w, cx);
        } else if !m.alt && !m.platform && !m.control {
            match key {
                "enter" => self.enter(w, cx),
                "f5" => self.refresh(cx),
                "f1" => self.present(Panel::Shortcuts, w, cx),
                "space" if matches!(self.page, Page::Tasks | Page::History | Page::Performance) => {
                    self.pause(cx)
                }
                "delete" if self.page == Page::Tasks => self.request_end(false, w, cx),
                "left" | "right" | "home" | "end" if self.page == Page::History => {
                    self.history_key(key, cx)
                }
                "down" | "up" | "home" | "end" | "pageup" | "pagedown"
                    if self.page == Page::Tasks =>
                {
                    let count = self.grid.rows.len();
                    if count == 0 {
                        return;
                    }
                    let last = count - 1;
                    let at = self.grid.cursor.unwrap_or_default();
                    let next = match key {
                        "home" => 0,
                        "end" => last,
                        "pageup" => at.saturating_sub(10),
                        "pagedown" => (at + 10).min(last),
                        "up" => at.saturating_sub(1),
                        _ => {
                            if self.grid.cursor.is_none() {
                                0
                            } else {
                                (at + 1).min(last)
                            }
                        }
                    };
                    self.select(next, false, m.shift, w, cx);
                    self.list
                        .scroll
                        .scroll_to_item(next, ScrollStrategy::Nearest)
                }
                "left" | "right" if self.page == Page::Tasks => {
                    if let Some(i) = self.grid.cursor
                        && self
                            .grid
                            .rows
                            .get(i)
                            .is_some_and(|r| r.expanded == Some(key == "left"))
                    {
                        self.fold(i, cx)
                    }
                }
                _ => return,
            }
        } else {
            return;
        }
        cx.stop_propagation()
    }
}
