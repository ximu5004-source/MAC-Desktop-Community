use super::*;
use commands::{Act, keys};
pub(super) fn chord(e: &KeyDownEvent) -> String {
    let m = e.keystroke.modifiers;
    let mut result = String::new();
    if m.control {
        result.push_str("ctrl+")
    }
    if m.alt {
        result.push_str("alt+")
    }
    if m.shift {
        result.push_str("shift+")
    }
    result.push_str(&e.keystroke.key.to_ascii_lowercase());
    result
}
fn box_for(a: Point<Pixels>, b: Point<Pixels>) -> Bounds<Pixels> {
    Bounds::new(
        point(a.x.min(b.x), a.y.min(b.y)),
        size((a.x - b.x).abs(), (a.y - b.y).abs()),
    )
}
impl Browser {
    pub(super) fn begin_select(
        &mut self,
        id: PaneId,
        at: usize,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.focus_pane(id, w, cx);
        self.popup = None;
        cx.stop_propagation();
        let p = self.pane_mut();
        if p.id != id || at >= p.table.visible.len() {
            return;
        }
        let mark = e.modifiers.control || e.modifiers.shift;
        let selected = p.table.chosen.contains(&p.table.entry(at).item.path);
        if !selected || mark {
            p.table.pick(at, e.modifiers.control, e.modifiers.shift)
        }
        self.ensure_preview(cx);
        if e.click_count == 2 {
            self.drag = None;
            self.open_entry(at, e.modifiers.control, w, cx)
        } else {
            self.drag = Some(Drag::Files {
                pos: e.position,
                pane: id,
                row: at,
            });
        }
        cx.notify()
    }
    pub(super) fn context_at(
        &mut self,
        id: PaneId,
        at: Option<usize>,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.focus_pane(id, w, cx);
        cx.stop_propagation();
        let p = self.pane_mut();
        let menu = if let Some(index) = at
            && index < p.table.visible.len()
        {
            if !p.table.chosen.contains(&p.table.entry(index).item.path) {
                p.table.pick(index, false, false)
            } else {
                p.table.cursor = Some(p.table.entry(index).item.path.clone())
            }
            MenuKind::Files
        } else {
            p.table.clear();
            MenuKind::Background
        };
        self.ensure_preview(cx);
        self.menu(menu, e.position, w, cx)
    }
    pub(super) fn background(
        &mut self,
        id: PaneId,
        e: &MouseDownEvent,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.focus_pane(id, w, cx);
        self.popup = None;
        let p = self.pane_mut();
        if !e.modifiers.control && !e.modifiers.shift {
            p.table.clear()
        }
        let base = p.table.chosen.clone();
        self.drag = Some(Drag::Selection {
            start: e.position,
            current: e.position,
            pane: id,
            base,
        });
        self.ensure_preview(cx);
        cx.notify();
        cx.stop_propagation()
    }
    pub(super) fn selection_outline(&self) -> Option<Div> {
        let Drag::Selection { start, current, .. } = self.drag.as_ref()? else {
            return None;
        };
        let b = box_for(*start, *current);
        if b.size.width < px(2.) && b.size.height < px(2.) {
            return None;
        }
        Some(
            div()
                .absolute()
                .left(b.origin.x)
                .top(b.origin.y)
                .w(b.size.width)
                .h(b.size.height)
                .rounded(px(4.))
                .bg(t::signal_wash())
                .border_1()
                .border_color(t::signal_line()),
        )
    }
    pub(super) fn move_pointer(&mut self, e: &MouseMoveEvent, w: &mut Window, cx: &mut Cx) {
        if self.drag.is_none() {
            return;
        }
        if !e.dragging() {
            self.drag = None;
            cx.notify();
            return;
        }
        match self.drag.as_mut().unwrap() {
            Drag::Resize {
                start,
                width,
                which,
            } => {
                let value = f32::from(e.position.x) - *start;
                match *which {
                    Width::Sidebar => {
                        self.prefs.sidebar_width = (*width + value).clamp(150., 320.) as u16
                    }
                    Width::Inspector => {
                        self.prefs.preview_width = (*width - value).clamp(205., 520.) as u16
                    }
                    Width::Split => {
                        let new = (*width + value)
                            / (self
                                .tab()
                                .panes
                                .iter()
                                .map(|p| p.width)
                                .sum::<f32>()
                                .max(1.));
                        self.tab_mut().ratio = new.clamp(0.3, 0.7);
                    }
                    Width::Column(id, i) => {
                        let size = (*width + value).clamp(64., 520.) as u16;
                        if let Some(p) = self.by_id_mut(id)
                            && let Some(w) = p.layout.widths.get_mut(i)
                        {
                            *w = size
                        }
                    }
                }
            }
            Drag::Files { pos, pane, .. } => {
                let delta = e.position - *pos;
                if delta.x.abs().max(delta.y.abs()) < px(6.) {
                    return;
                }
                let id = *pane;
                self.drag = None;
                if self.pane().id != id || self.pane().place().virtual_files() {
                    return;
                }
                let files = self.pane().table.paths();
                if files.is_empty() {
                    return;
                }
                // Release the GPUI borrow before entering the shell drag loop.
                // A drop on another pane of this same window can re-enter us.
                let weak = cx.weak_entity();
                w.defer(cx, move |w, cx| {
                    let r = native::drag(ui::hwnd(w), &files);
                    let _ = weak.update(cx, |s, cx| {
                        s.drag = None;
                        if let Err(e) = r {
                            s.message(format!("无法拖出 · {e}"), cx)
                        }
                        cx.notify()
                    });
                })
            }
            Drag::Selection {
                start,
                current,
                pane,
                base,
            } => {
                *current = e.position;
                let selection = box_for(*start, *current);
                let id = *pane;
                let mut selected = base.clone();
                let Some(p) = self.by_id_mut(id) else { return };
                if p.use_flow() {
                    for i in p.flow.in_box(selection) {
                        selected.insert(p.table.entry(i).item.path.clone());
                    }
                    p.table.replace_selected(selected);
                    cx.notify();
                    return;
                }
                let handle = p.handle();
                let bounds = handle.bounds();
                let offset = handle.offset();
                let top = bounds.origin.y + offset.y;
                let h = p.row_height();
                let cols = p.table.columns.max(1);
                let cw = bounds.size.width / (cols as f32);
                let first = ((selection.top() - top) / px(h)).floor().max(0.) as usize;
                let end =
                    (((selection.bottom() - top) / px(h)).ceil() as usize).min(p.table.rows.len());
                for i in first..end {
                    let Line::Items(range) = &p.table.rows[i] else {
                        continue;
                    };
                    for (c, pos) in range.clone().enumerate() {
                        let rect = Bounds::new(
                            point(bounds.origin.x + cw * c as f32, top + px(h * i as f32)),
                            size(cw, px(h)),
                        );
                        if selection.intersects(&rect) {
                            selected.insert(p.table.entry(pos).item.path.clone());
                        }
                    }
                }
                p.table.replace_selected(selected)
            }
        }
        cx.notify()
    }
    pub(super) fn release_pointer(&mut self, e: &MouseUpEvent, w: &mut Window, cx: &mut Cx) {
        self.inspector.selection.held = false;
        match self.drag.take() {
            Some(Drag::Files { pane, row, .. }) => {
                if pane != self.pane().id || e.modifiers.control || e.modifiers.shift {
                    return;
                }
                if row >= self.pane().table.visible.len() {
                    return;
                }
                self.pane_mut().table.pick(row, false, false);
                if self.prefs.single_click {
                    self.open_entry(row, false, w, cx)
                }
            }
            Some(Drag::Resize { which, .. }) => {
                if let Width::Column(id, _) = which
                    && let Some(p) = self.by_id(id)
                {
                    self.prefs.folders.insert(p.place().key(), p.layout.clone());
                }
                self.save(cx)
            }
            Some(Drag::Selection { .. }) => (),
            None => return,
        }
        self.ensure_preview(cx);
        cx.notify()
    }
    pub(super) fn dropped(
        &mut self,
        files: &ExternalPaths,
        dir: PathBuf,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        cx.stop_propagation();
        self.drag = None;
        let paths = files.paths().to_vec();
        if paths.is_empty() {
            return;
        }
        if w.modifiers().alt {
            for file in paths {
                let Some(filename) = file.file_name() else {
                    continue;
                };
                if let Some(out) = self.report(
                    names::vacant(
                        &dir,
                        format!("{}.lnk", filename.to_string_lossy()).as_ref(),
                        false,
                        &mut HashSet::new(),
                    ),
                    cx,
                ) {
                    self.report(native::make_shortcut(&file, &out), cx);
                }
            }
        } else {
            // An opaque external drop never authorizes deleting a source file.
            // Require an explicit Shift gesture to request a move.
            let effect = if w.modifiers().shift && !w.modifiers().control {
                Transfer::Move
            } else {
                Transfer::Copy
            };
            self.submit(Job::Send(paths, dir, effect), cx)
        }
    }
    pub(super) fn zoom_items(&mut self, id: PaneId, steps: i16, cx: &mut Cx) {
        self.change_layout(
            id,
            |a| {
                if !a.view.tile() {
                    a.view = View::Icons
                }
                a.size = (a.size as i16 + steps * 8).clamp(32, 256) as u16;
            },
            cx,
        )
    }
    pub(super) fn move_cursor(&mut self, delta: isize, shift: bool, cx: &mut Cx) {
        let p = self.pane_mut();
        if let Some(row) = p.table.next(delta, shift) {
            if p.use_flow() {
                p.flow.reveal = p.table.cursor_position()
            } else {
                p.scroll.scroll_to_item(row, ScrollStrategy::Nearest)
            }
        }
        self.ensure_preview(cx);
        cx.notify()
    }
    pub(super) fn input_active(&self, w: &Window, cx: &App) -> bool {
        [&self.text, &self.find, &self.replace]
            .iter()
            .any(|p| p.focus_handle(cx).is_focused(w))
    }
    pub(super) fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        let stroke = chord(e);
        let m = e.keystroke.modifiers;
        let key = e.keystroke.key.as_str();
        if self.server.is_some() {
            self.server_key(e, w, cx);
            return;
        }
        if self.popup.is_some() {
            self.menu_keys(key, w, cx);
            cx.stop_propagation();
            return;
        }
        if self.command_key(e, w, cx) {
            cx.stop_propagation();
            return;
        }
        if self.input_active(w, cx) {
            // Defer all ordinary input including IME, Space and selection to
            // the field. Only explicit app shortcuts are handled here.
            if self.prompt.is_none() && m.control && matches!(key, "l" | "f") {
                self.show_field(
                    if key == "l" {
                        Field::Path
                    } else if m.shift {
                        Field::Filter
                    } else {
                        Field::Search
                    },
                    w,
                    cx,
                );
                cx.stop_propagation()
            } else if matches!(self.field, Field::Search | Field::Filter)
                && key == "down"
                && !self.text.read(cx).is_composing()
            {
                w.focus(&self.focus, cx);
                self.move_cursor(1, false, cx);
                cx.stop_propagation()
            }
            return;
        }
        if key == "escape" {
            self.escape(w, cx);
            cx.stop_propagation();
            return;
        }
        if self.prompt.is_some() {
            if key == "enter" {
                self.confirm(w, cx)
            }
            cx.stop_propagation();
            return;
        }
        if (self.inspector.quick || self.inspector.selection.focused)
            && !self.inspector.preview.text.is_empty()
            && m.control
            && !m.alt
        {
            match key {
                "a" => {
                    self.inspector.selection.all(&self.inspector.preview.text);
                    cx.notify();
                    cx.stop_propagation();
                    return;
                }
                "c" => {
                    self.copy_preview(cx);
                    cx.stop_propagation();
                    return;
                }
                _ => {}
            }
        }
        if self.inspector.quick || self.inspector.info {
            match key {
                "space" | "enter" => self.dismiss(w, cx),
                "left" | "up" => self.move_cursor(-1, false, cx),
                "right" | "down" => self.move_cursor(1, false, cx),
                "pageup" => self.pdf_move(-1, cx),
                "pagedown" => self.pdf_move(1, cx),
                "=" | "+" if m.control => self.zoom_preview(1, cx),
                "-" if m.control => self.zoom_preview(-1, cx),
                "0" if m.control => self.zoom_preview(-self.inspector.zoom, cx),
                "c" if m.control => self.copy_preview(cx),
                _ => (),
            }
            cx.stop_propagation();
            return;
        }
        if self.modal() {
            return;
        }
        if let Some((_, _, act)) = keys().into_iter().find(|(title, orig, _)| {
            !stroke.is_empty()
                && self
                    .prefs
                    .shortcuts
                    .get(*title)
                    .map(String::as_str)
                    .unwrap_or(orig)
                    == stroke
        }) {
            if !e.is_held {
                self.perform(act, w, cx)
            }
            cx.stop_propagation();
            return;
        }
        let cols = self.pane().table.columns.max(1) as isize;
        let rows = (self.pane().height / self.pane().row_height()).max(1.) as isize;
        let horizontal = self.pane().layout.view == View::List;
        if horizontal && matches!(key, "left" | "right") {
            let p = self.pane_mut();
            let pos = p
                .table
                .cursor_position()
                .and_then(|i| p.flow.neighbor(i, if key == "left" { -1 } else { 1 }));
            if let Some(i) = pos {
                p.table.pick(i, false, m.shift);
                p.flow.reveal = Some(i);
                self.ensure_preview(cx);
                cx.notify()
            }
            cx.stop_propagation();
            return;
        }
        match key {
            "enter" => self.perform(if m.control { Act::OpenTab } else { Act::Open }, w, cx),
            "backspace" => self.travel(true, w, cx),
            "up" => self.move_cursor(if horizontal { -1 } else { -cols }, m.shift, cx),
            "down" => self.move_cursor(if horizontal { 1 } else { cols }, m.shift, cx),
            "left" if self.pane().layout.view == View::Columns => self.perform(Act::MoveUp, w, cx),
            "right" if self.pane().layout.view == View::Columns => self.perform(Act::Open, w, cx),
            "right" => self.move_cursor(1, m.shift, cx),
            "left" => self.move_cursor(-1, m.shift, cx),
            "home" => self.move_cursor(isize::MIN, m.shift, cx),
            "end" => {
                if self.pane().table.cursor.is_none() && !self.pane().table.visible.is_empty() {
                    self.pane_mut().table.pick(0, false, false)
                }
                self.move_cursor(isize::MAX, m.shift, cx)
            }
            "pageup" => self.move_cursor(-cols * rows, m.shift, cx),
            "pagedown" => self.move_cursor(cols * rows, m.shift, cx),
            "tab" if m.control => {
                let n = self.tabs.len();
                let i = (self.current + if m.shift { n - 1 } else { 1 }) % n;
                self.activate_tab(i, w, cx)
            }
            "f4" => self.show_field(Field::Path, w, cx),
            "f10" if m.shift => self.menu(
                if self.pane().table.chosen.is_empty() {
                    MenuKind::Background
                } else {
                    MenuKind::Files
                },
                w.mouse_position(),
                w,
                cx,
            ),
            "f1" => self.perform(Act::ShortcutHelp, w, cx),
            "z" if m.control && m.shift => self.perform(Act::Redo, w, cx),
            "=" | "+" if m.control => self.zoom_items(self.pane().id, 1, cx),
            "-" if m.control => self.zoom_items(self.pane().id, -1, cx),
            _ if m.control && key.parse::<usize>().is_ok() && key != "0" => {
                let i = key.parse::<usize>().unwrap() - 1;
                self.activate_tab(i.min(self.tabs.len() - 1), w, cx)
            }
            _ if !m.control && !m.alt && !m.platform => {
                let Some(character) = e
                    .keystroke
                    .key_char
                    .as_deref()
                    .filter(|k| !k.trim().is_empty())
                else {
                    return;
                };
                if self.last_typed.elapsed() > Duration::from_millis(950) {
                    self.typeahead.clear()
                }
                self.typeahead.push_str(&character.to_lowercase());
                self.last_typed = Instant::now();
                let p = self.pane();
                if let Some(index) = p
                    .table
                    .visible
                    .iter()
                    .position(|&i| p.table.entries[i].item.folded.starts_with(&self.typeahead))
                {
                    self.pane_mut().table.pick(index, false, false);
                    self.pane_mut().focus_selection();
                    self.ensure_preview(cx)
                }
            }
            _ => return,
        }
        cx.notify();
        cx.stop_propagation()
    }
}
