use super::*;
impl Monitor {
    pub(super) fn selected_ids(&self) -> Ids {
        let mut ids: Ids = self.grid.selected.iter().copied().collect();
        ids.sort_unstable();
        ids
    }
    pub(super) fn select(
        &mut self,
        index: usize,
        ctrl: bool,
        shift: bool,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if index >= self.grid.rows.len() {
            return;
        }
        self.focus.focus(w, cx);
        let grid = &mut self.grid;
        let item = &grid.rows[index];
        if shift
            && let Some(lo) = grid
                .anchor
                .and_then(|key| grid.rows.iter().position(|r| (r.id, r.depth) == key))
        {
            if !ctrl {
                grid.selected.clear()
            }
            for r in &grid.rows[index.min(lo)..=index.max(lo)] {
                grid.selected.extend(&r.members);
            }
        } else {
            let remove = ctrl && item.members.iter().all(|id| grid.selected.contains(id));
            if !ctrl {
                grid.selected.clear()
            }
            for &id in &item.members {
                if remove {
                    grid.selected.remove(&id);
                } else {
                    grid.selected.insert(id);
                }
            }
            grid.anchor = Some((item.id, item.depth))
        }
        grid.cursor = Some(index);
        cx.notify()
    }
    pub(super) fn jump(&mut self, id: Identity, cx: &mut Cx) {
        if self.get(id).is_none() {
            self.toast("此进程已经退出", true, cx);
            return;
        }
        self.page = Page::Tasks;
        self.menu = None;
        self.panel = None;
        self.prefs.outline.watched_only = false;
        if self.get(id).is_some_and(Process::system) {
            self.prefs.outline.hide_system = false
        }
        self.search = format!("pid:{}", id.pid);
        self.find.update(cx, |f, cx| f.set_text(&self.search, cx));
        self.rebuild(cx);
        self.grid.selected = HashSet::from([id]);
        self.grid.cursor = self
            .grid
            .rows
            .iter()
            .position(|r| r.id == id && r.members.len() == 1)
            .or_else(|| self.grid.rows.iter().position(|r| r.id == id));
        self.grid.anchor = self.grid.cursor.map(|i| (id, self.grid.rows[i].depth));
        if let Some(i) = self.grid.cursor {
            self.list.scroll.scroll_to_item(i, ScrollStrategy::Center)
        }
        cx.notify()
    }
    pub(super) fn fold(&mut self, i: usize, cx: &mut Cx) {
        let Some(r) = self.grid.rows.get(i) else {
            return;
        };
        let Some(t) = self.frame.task(r.id) else {
            return;
        };
        self.prefs.outline.toggle_fold(t);
        self.rebuild(cx);
        cx.notify()
    }
    pub(super) fn watch(&mut self, id: Identity, cx: &mut Cx) {
        if let Some(key) = self.get(id).map(Process::key) {
            if !self.prefs.outline.watched.remove(&key) {
                self.prefs.outline.watched.insert(key);
            }
            if self.prefs.outline.watched.is_empty() {
                self.prefs.outline.watched_only = false
            }
            self.menu = None;
            self.changed(cx)
        }
    }
    pub(super) fn request_end(&mut self, tree: bool, w: &mut Window, cx: &mut Cx) {
        let mut ids = self.selected_ids();
        if tree {
            ids = desktop_activity::outline::descendants(&self.frame, &ids)
        }
        if ids.is_empty() {
            self.toast("请先选择可操作的进程", true, cx);
            return;
        }
        self.ask(Confirm::Tasks(ids, Operation::End), w, cx)
    }
    pub(super) fn program_image(&self, t: &Process, side: f32) -> Div {
        let image = t
            .path
            .as_ref()
            .and_then(|p| self.grid.icons.get(p))
            .and_then(|opt| opt.as_ref());
        let item = row().size(px(side)).flex_none().justify_center();
        match image {
            Some(pic) => item.child(img(pic.clone()).size_full().object_fit(ObjectFit::Contain)),
            None => item
                .rounded(px(side * 0.25))
                .bg(t::wash_strong())
                .child(mark(
                    if t.system() {
                        Icon::Settings
                    } else {
                        Icon::FtApp
                    },
                    side * 0.74,
                    t::text_muted(),
                )),
        }
    }
    fn data_columns(&self) -> Vec<(Sort, f32)> {
        let mut available = self.main_width() - 231.;
        let width = |sort| match sort {
            Sort::Memory | Sort::Private => 87.,
            Sort::Disk => 89.,
            Sort::Start => 83.,
            Sort::Threads | Sort::Pid | Sort::Handles => 54.,
            _ => 63.,
        };
        let mut visible = Vec::new();
        for &s in &self.prefs.columns {
            let size = width(s);
            if size + 8. <= available {
                visible.push((s, size));
                available -= size + 8.
            }
        }
        visible
    }
    fn order_label(&self, sort: Sort, w: Option<f32>, cx: &mut Cx) -> Stateful<Div> {
        let chosen = self.prefs.outline.sort == sort;
        let down = self.prefs.outline.descending;
        row()
            .id(("col", sort as usize))
            .h_full()
            .gap(px(3.))
            .min_w_0()
            .map(|d| {
                if let Some(w) = w {
                    d.w(px(w)).flex_none().justify_end()
                } else {
                    d.flex_1()
                }
            })
            .text_size(px(11.))
            .font_weight(FontWeight::MEDIUM)
            .text_color(if chosen { t::text() } else { t::text_muted() })
            .hover(|d| d.text_color(t::signal()))
            .cursor_pointer()
            .when(chosen, |d| {
                d.child(mark(
                    if down {
                        Icon::ChevronDown
                    } else {
                        Icon::ArrowUp
                    },
                    11.,
                    t::text(),
                ))
            })
            .child(sort.title())
            .on_click(cx.listener(move |s, _, _, cx| {
                s.prefs.outline.click(sort);
                s.list.reset();
                s.changed(cx)
            }))
    }
    fn process_header(&self, cx: &mut Cx) -> Div {
        let mut h = row()
            .h(px(30.))
            .w_full()
            .px(px(11.))
            .gap(px(8.))
            .flex_none()
            .child(self.order_label(Sort::Name, None, cx));
        for (s, size) in self.data_columns() {
            h = h.child(self.order_label(s, Some(size), cx))
        }
        h
    }
    fn line(&self, i: usize, cx: &mut Cx) -> Div {
        let Some(r) = self.grid.rows.get(i) else {
            return div();
        };
        let id = r.id;
        let Some(task) = self.get(id) else {
            return div();
        };
        let u = r.usage;
        let n = r.members.len();
        let height = self.line_height();
        let selected = r.members.iter().all(|t| self.grid.selected.contains(t));
        let mut title = row()
            .flex_1()
            .h_full()
            .gap(px(6.))
            .min_w_0()
            .overflow_hidden()
            .pl(px((r.depth.min(6) * 13) as f32));
        if self.prefs.outline.layout != ProcessLayout::Flat {
            title = if let Some(expanded) = r.expanded {
                title.child(
                    row()
                        .id(("chevron", i))
                        .cursor_pointer()
                        .rounded(px(4.))
                        .flex_none()
                        .w(px(15.))
                        .h(px(21.))
                        .justify_center()
                        .hover(|d| d.bg(t::wash_strong()))
                        .child(mark(
                            if expanded {
                                Icon::ChevronDown
                            } else {
                                Icon::ChevronRight
                            },
                            13.,
                            t::text_muted(),
                        ))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                cx.stop_propagation();
                                s.fold(i, cx)
                            }),
                        ),
                )
            } else {
                title.child(div().w(px(15.)).flex_none())
            }
        }
        title = title
            .child(self.program_image(task, if self.prefs.compact { 18. } else { 22. }))
            .child(
                label(task.app_name().to_owned())
                    .when(n > 1, |d| d.font_weight(FontWeight::MEDIUM)),
            );
        if n > 1 {
            title = title.child(badge(n.to_string()))
        }
        if r.watched {
            title = title.child(mark(Icon::Star, 13., chart::tone(Metric::Disk)))
        }
        if task.eco == Some(true) {
            title = title.child(mark(Icon::Bolt, 13., accent()))
        }
        if task.trend.is_some() {
            title = title.child(badge("持续增长").text_color(chart::tone(Metric::Disk)))
        }
        let mut content = tile(("proc", i), selected, i % 2 == 1, height).child(title);
        for (sort, width) in self.data_columns() {
            let draw = match sort {
                Sort::Name => continue,
                Sort::Pid if n > 1 => "—".into(),
                Sort::Pid => id.pid.to_string(),
                Sort::Cpu => ratio(id.can_address().then_some(u.cpu)),
                Sort::Gpu => ratio(u.gpu),
                Sort::Disk => {
                    if id.can_address() {
                        rate(u.io.total())
                    } else {
                        "—".into()
                    }
                }
                Sort::Memory | Sort::Private => {
                    if !id.can_address() {
                        "—".into()
                    } else {
                        bytes(if sort == Sort::Memory {
                            u.resident
                        } else {
                            u.private
                        })
                    }
                }
                Sort::Threads => u.threads.to_string(),
                Sort::Handles => {
                    if id.can_address() {
                        u.handles.to_string()
                    } else {
                        "—".into()
                    }
                }
                Sort::Start => id
                    .time()
                    .map(|s| timestamp(s, "%H:%M:%S"))
                    .unwrap_or_else(|| "—".into()),
            };
            let load = match sort {
                Sort::Cpu => u.cpu,
                Sort::Memory => percent(u.resident, self.frame.memory.physical),
                Sort::Gpu => u.gpu.unwrap_or_default(),
                _ => 0.,
            };
            content = content.child(
                row()
                    .w(px(width))
                    .h(px(height - 7.))
                    .flex_none()
                    .justify_end()
                    .rounded(px(5.))
                    .relative()
                    .when(load >= 1., |d| {
                        d.child(
                            div()
                                .absolute()
                                .right_0()
                                .h_full()
                                .w(relative((load / 100.).min(1.)))
                                .rounded(px(4.))
                                .bg(t::signal_wash()),
                        )
                    })
                    .child(label(draw).text_size(px(12.))),
            )
        }
        div().w_full().h(px(height)).child(
            content
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        s.select(i, e.modifiers.control, e.modifiers.shift, w, cx);
                        s.grid.pressed = true;
                        if e.click_count == 2 {
                            s.grid.pressed = false;
                            s.inspect(id, w, cx)
                        }
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        if !selected {
                            s.select(i, false, false, w, cx)
                        }
                        let mut ids = s.selected_ids();
                        if !ids.contains(&id) {
                            ids = vec![id]
                        }
                        s.popup(Menu::Process(id, ids), e.position, w, cx)
                    }),
                ),
        )
    }
    fn task_bar(&self, cx: &mut Cx) -> Div {
        let mut choices = caps();
        for (i, (mode, title)) in [
            (ProcessLayout::Applications, "应用"),
            (ProcessLayout::Tree, "进程树"),
            (ProcessLayout::Flat, "列表"),
        ]
        .into_iter()
        .enumerate()
        {
            choices = choices.child(
                chip(("mode", i), title, mode == self.prefs.outline.layout).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.prefs.outline.layout = mode;
                        s.grid.selected.clear();
                        s.grid.anchor = None;
                        s.grid.cursor = None;
                        s.list.reset();
                        s.changed(cx)
                    },
                )),
            )
        }
        let any = !self.grid.selected.is_empty();
        let can_inspect = self.grid.cursor.is_some();
        toolbar()
            .child(choices)
            .child(
                action(
                    "watch",
                    "只看关注的应用",
                    Icon::Star,
                    self.prefs.outline.watched_only,
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.prefs.outline.watched_only = !s.prefs.outline.watched_only;
                    s.list.reset();
                    s.rebuild(cx);
                    cx.notify()
                })),
            )
            .child(
                action(
                    "exclude",
                    "隐藏系统进程",
                    Icon::Filter,
                    self.prefs.outline.hide_system,
                )
                .on_click(cx.listener(|s, _, _, cx| {
                    s.prefs.outline.hide_system = !s.prefs.outline.hide_system;
                    s.list.reset();
                    s.changed(cx)
                })),
            )
            .child(space())
            .child(
                action("file-lock", "检查文件占用   Ctrl + O", Icon::Lock, false)
                    .on_click(cx.listener(|s, _, w, cx| s.pick_locks(w, cx))),
            )
            .child(
                action("columns", "显示列与顺序", Icon::Columns, false)
                    .on_click(cx.listener(|s, _, w, cx| s.present(Panel::Columns, w, cx))),
            )
            .child(action("sort", "排序方式", Icon::Sort, false).on_click(
                cx.listener(|s, e: &ClickEvent, w, cx| s.popup(Menu::Sort, e.position(), w, cx)),
            ))
            .child(separator())
            .child(
                action("inspect", "检查进程   Enter", Icon::Info, false)
                    .when(!can_inspect, |d| d.opacity(0.4))
                    .when(can_inspect, |d| {
                        d.on_click(cx.listener(|s, _, w, cx| s.enter(w, cx)))
                    }),
            )
            .child(
                action("terminate", "结束选中进程   Delete", Icon::Stop, false)
                    .when(!any, |d| d.opacity(0.4))
                    .when(any, |d| {
                        d.on_click(cx.listener(|s, _, w, cx| s.request_end(false, w, cx)))
                    }),
            )
    }
    pub(super) fn process_page(&self, cx: &mut Cx) -> Div {
        let mut head = column().flex_1().child(self.task_bar(cx));
        if self.height >= 590. {
            head = head.child(self.summaries(cx))
        }
        if let Some(e) = self.frame.errors.first() {
            head = head.child(quiet(e.clone()).text_color(t::danger()).px(px(16.)))
        }
        let mut list = list_base()
            .mx(px(10.))
            .w_auto()
            .child(self.process_header(cx))
            .child(rule());
        if self.grid.rows.is_empty() {
            let title = if self.frame.time == 0 {
                "正在读取系统进程…"
            } else if self.prefs.outline.watched_only {
                "未找到关注的进程"
            } else {
                "没有匹配的进程"
            };
            list = list.child(empty(
                Icon::Pulse,
                title,
                if self.frame.time == 0 {
                    "正在建立第一轮性能计数"
                } else {
                    "调整筛选条件或清除搜索"
                },
            ))
        } else {
            let rows = uniform_list(
                "process-rows",
                self.grid.rows.len(),
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| s.line(i, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list.scroll)
            .size_full();
            list = list.child(
                list_base()
                    .child(rows)
                    .child(scrollbar(self.list.base(), self.list.thumb.clone())),
            )
        }
        head.child(list)
    }
}
