use super::*;
use commands::Act;
use desktop_kit::components::Button;
impl Browser {
    fn tool(
        &self,
        id: &'static str,
        title: &'static str,
        icon: Icon,
        on: bool,
        command: Act,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        action(id, title, icon, on)
            .on_click(cx.listener(move |s, _, w, cx| s.perform(command, w, cx)))
    }
    fn launcher(
        &self,
        id: &'static str,
        title: &'static str,
        icon: Icon,
        menu: MenuKind,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let on = self.popup.as_ref().is_some_and(|p| p.kind == menu);
        action(id, title, icon, on).on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
            if on {
                s.popup = None;
                cx.notify()
            } else {
                let pos = e.position();
                s.menu(menu, point(pos.x - px(10.), pos.y + px(13.)), w, cx)
            }
        }))
    }
    fn lights(&self, w: &Window, cx: &mut Cx) -> Div {
        ui::lights(w, cx.listener(|s, _, w, cx| s.close(w, cx)))
    }
    fn nav_to(
        &self,
        id: impl Into<ElementId>,
        sym: Icon,
        label: impl Into<SharedString>,
        place: Place,
        cx: &mut Cx,
    ) -> Stateful<Div> {
        let active = self.pane().place() == &place;
        let tab = place.clone();
        let mut btn = nav(id, sym, label, active);
        if let Place::Folder(path) = &place {
            let dest = path.clone();
            btn = btn
                .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
                .on_drag_move::<ExternalPaths>(drops::feedback)
                .on_drop(cx.listener(move |s, files: &ExternalPaths, w, cx| {
                    s.dropped(files, dest.clone(), w, cx)
                }))
        }
        btn.on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
            if e.modifiers().control {
                s.new_tab(place.clone(), false, w, cx)
            } else {
                s.navigate(place.clone(), w, cx)
            }
        }))
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                s.new_tab(tab.clone(), e.modifiers.control, w, cx);
                cx.stop_propagation()
            }),
        )
    }
    fn tab_label(&self, index: usize, vertical: bool, cx: &mut Cx) -> Stateful<Div> {
        let tab = &self.tabs[index];
        let active = self.current == index;
        let place = tab.panes[tab.side].place();
        let mut button = row()
            .id(("window-tab", index))
            .role(Role::Tab)
            .aria_selected(active)
            .aria_label(tab.label())
            .h(px(28.))
            .flex_none()
            .min_w_0()
            .rounded(px(8.))
            .px(px(8.))
            .gap(px(6.))
            .cursor_pointer()
            .when(vertical, |d| d.w_full())
            .when(!vertical, |d| {
                d.w(px(
                    (self.window_size.0 / self.tabs.len().max(1) as f32).clamp(130., 217.)
                ))
            })
            .when(active, |d| d.bg(layer()).shadow_sm())
            .when(!active, |d| d.hover(|h| h.bg(t::wash_strong())))
            .child(mark(
                if tab.pinned { Icon::Pin } else { place.icon() },
                15.,
                if active { t::signal() } else { t::text_muted() },
            ))
            .child(label(tab.label()).flex_1().text_size(px(12.)))
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                if e.click_count() == 2 && s.prefs.double_close {
                    s.close_tab(index, w, cx)
                } else {
                    s.activate_tab(index, w, cx)
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    s.menu(MenuKind::Tab(index), e.position, w, cx)
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(move |s, _, w, cx| s.close_tab(index, w, cx)),
            );
        if let Some(folder) = place.writable() {
            let path = folder.to_owned();
            button =
                button
                    .on_drag_move::<ExternalPaths>(drops::feedback)
                    .on_drop(cx.listener(move |s, v: &ExternalPaths, w, cx| {
                        s.dropped(v, path.clone(), w, cx)
                    }))
                    .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
        }
        if !tab.pinned {
            button = button.child(
                row()
                    .id(("close-tab", index))
                    .size(px(16.))
                    .justify_center()
                    .rounded_full()
                    .hover(|d| d.bg(t::line_strong()))
                    .role(Role::Button)
                    .aria_label("关闭标签页")
                    .child(mark(Icon::Close, 11., t::text_muted()))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        cx.stop_propagation();
                        s.close_tab(index, w, cx)
                    })),
            );
        }
        button
    }
    fn sidebar(&self, width: f32, w: &Window, cx: &mut Cx) -> Div {
        let mut list = column()
            .w_full()
            .px(px(10.))
            .gap(px(1.5))
            .pb(px(10.))
            .flex_none();
        for part in customize::chosen(&self.prefs, 1) {
            match part.id {
                "places" => {
                    list = list
                        .when(self.prefs.home, |d| {
                            d.child(self.nav_to("home", Icon::Home, "个人主页", Place::Home, cx))
                        })
                        .child(self.nav_to("recent", Icon::Clock, "最近使用", Place::Recent, cx))
                        .child(self.nav_to(
                            "computer",
                            Icon::KfDesktop,
                            "这台电脑",
                            Place::Computer,
                            cx,
                        ));
                }
                "tabs" if self.prefs.tabs_side => {
                    list = list.child(section("标签页"));
                    for i in 0..self.tabs.len() {
                        list = list.child(self.tab_label(i, true, cx))
                    }
                }
                "favorites" => {
                    let mut favorites = column()
                        .id("sidenav-favorites")
                        .flex_none()
                        .rounded(px(10.))
                        .gap(px(1.))
                        .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
                        .on_drag_move::<ExternalPaths>(desktop_kit::shell::path_feedback)
                        .on_drop(cx.listener(|s, files: &ExternalPaths, _, cx| {
                            if !desktop_kit::shell::accepts_paths(files.paths()) {
                                cx.stop_propagation();
                                return;
                            }
                            for p in files.paths() {
                                s.add_bookmark(p.clone(), cx)
                            }
                            cx.stop_propagation()
                        }))
                        .child(section("个人收藏"));
                    for (i, v) in self.prefs.favorites.iter().enumerate() {
                        favorites = favorites.child(
                            self.nav_to(
                                ("favorite", i),
                                v.icon(),
                                v.title.clone(),
                                Place::Folder(v.path.clone()),
                                cx,
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                    s.menu(MenuKind::Favorite(i), e.position, w, cx)
                                }),
                            ),
                        )
                    }
                    list = list.child(favorites);
                }
                "devices" => {
                    list = list.child(section("位置"));
                    for (i, (kind, root)) in self.devices.iter().enumerate() {
                        let (icon, desc) = match kind {
                            scan::Drive::Local => (Icon::Drive, "本地磁盘"),
                            scan::Drive::Remote => (Icon::Globe, "网络"),
                            scan::Drive::Optical => (Icon::Drive, "光驱"),
                            _ => (Icon::Drive, "可移动磁盘"),
                        };
                        let title =
                            format!("{desc} ({})", root.to_string_lossy().trim_end_matches('\\'));
                        list = list.child(self.nav_to(
                            ("drive", i),
                            icon,
                            title,
                            Place::Folder(root.clone()),
                            cx,
                        ))
                    }
                    list = list.child(self.nav_to(
                        "recycle",
                        Icon::Trash,
                        "回收站",
                        Place::Recycle,
                        cx,
                    ));
                }
                "servers" => {
                    list = list.child(
                        nav("network", Icon::Network, "连接服务器…", false)
                            .on_click(cx.listener(|s, _, w, cx| s.perform(Act::Connect, w, cx))),
                    );
                    for (i, key) in desktop_files::remote::active().into_iter().enumerate() {
                        let p = Place::Remote {
                            key,
                            sub: String::new(),
                        };
                        list =
                            list.child(self.nav_to(("server", i), Icon::Globe, p.label(), p, cx));
                    }
                }
                "workspaces" if !self.prefs.workspaces.is_empty() => {
                    list = list.child(section("工作区"));
                    for (i, (s, _)) in self.prefs.workspaces.iter().enumerate() {
                        list = list.child(nav(("work", i), Icon::Stack, s.clone(), false).on_click(
                            cx.listener(move |s, _, w, cx| s.perform(Act::Workspace(i), w, cx)),
                        ))
                    }
                }
                "tags" if !self.prefs.tags.is_empty() => {
                    list = list.child(section("标签"));
                    for (i, tag) in self.prefs.tags.keys().enumerate() {
                        list = list.child(self.nav_to(
                            ("tag", i),
                            Icon::Tag,
                            tag.clone(),
                            Place::Tag(tag.clone()),
                            cx,
                        ))
                    }
                }
                _ => (),
            }
        }
        let active = *self.pane().place() == Place::Shelf;
        let stage = nav("shelf", Icon::Tray, "暂存架", active)
            .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
            .on_drag_move::<ExternalPaths>(desktop_kit::shell::path_feedback)
            .on_drop(cx.listener(|s, v: &ExternalPaths, _, cx| {
                if !desktop_kit::shell::accepts_paths(v.paths()) {
                    cx.stop_propagation();
                    return;
                }
                s.collect_shelf(v.paths().to_vec(), cx);
                cx.stop_propagation()
            }))
            .on_click(cx.listener(|s, _, w, cx| s.navigate(Place::Shelf, w, cx)))
            .when(!self.prefs.shelf.is_empty(), |d| {
                d.child(badge(self.prefs.shelf.len().to_string()))
            });
        column()
            .h_full()
            .w(px(width))
            .flex_none()
            .child(
                row()
                    .h(px(55.))
                    .flex_none()
                    .px(px(14.))
                    .child(self.lights(w, cx))
                    .child(drag())
                    .child(self.tool(
                        "sidebar-toggle",
                        "隐藏侧边栏",
                        Icon::Sidebar,
                        false,
                        Act::Sidebar,
                        cx,
                    )),
            )
            .child(
                column()
                    .relative()
                    .flex_1()
                    .overflow_hidden()
                    .child(
                        div()
                            .id("side-list")
                            .size_full()
                            .overflow_y_scroll()
                            .track_scroll(&self.side_scroll)
                            .child(list),
                    )
                    .child(scrollbar(self.side_scroll.clone(), self.side_thumb.clone())),
            )
            .child(
                column()
                    .flex_none()
                    .px(px(10.))
                    .pb(px(10.))
                    .gap(px(4.))
                    .child(rule())
                    .child(stage)
                    .child(
                        nav("preferences", Icon::Settings, "设置", false)
                            .on_click(cx.listener(|s, _, w, cx| s.perform(Act::Settings, w, cx))),
                    ),
            )
    }
    fn toolbar(&self, side: bool, w: &Window, cx: &mut Cx) -> Div {
        let p = self.pane();
        let wide = self.window_size.0
            - if side {
                self.prefs.sidebar_width as f32
            } else {
                0.
            };
        let search = self.field == Field::Search;
        let path = self.field == Field::Path;
        let inline = matches!(self.field, Field::Filter | Field::Path | Field::Prompt);
        let mut head = row().h(px(55.)).flex_none().px(px(14.)).gap(px(4.));
        if !side {
            head = head.child(self.lights(w, cx)).child(self.tool(
                "toggle-sidebar",
                "显示侧边栏",
                Icon::Sidebar,
                false,
                Act::Sidebar,
                cx,
            ));
        }
        head = head
            .child(
                row()
                    .rounded_full()
                    .bg(t::wash())
                    .p(px(1.))
                    .flex_none()
                    .child(
                        self.tool("back", "返回", Icon::ChevronLeft, false, Act::Back, cx)
                            .opacity(if p.history.past.is_empty() { 0.38 } else { 1. }),
                    )
                    .child(
                        self.tool("next", "前进", Icon::ChevronRight, false, Act::Forward, cx)
                            .opacity(if p.history.future.is_empty() {
                                0.38
                            } else {
                                1.
                            }),
                    ),
            )
            .child(self.tool("up", "上一级", Icon::ArrowUp, false, Act::MoveUp, cx))
            .child(
                heading(p.place().label())
                    .ml(px(4.))
                    .max_w(px(if wide > 880. { 260. } else { 140. }))
                    .window_control_area(WindowControlArea::Drag),
            )
            .child(drag().min_w(px(24.)));
        let mut parts = customize::chosen(&self.prefs, 0);
        if self.prefs.parts[0].is_none() && wide <= 750. {
            parts.drain(0..2);
        }
        let limit = if self.prefs.parts[0].is_none() {
            if wide <= 640. { 0 } else { 4 }
        } else {
            ((wide - if wide >= 850. { 615. } else { 538. }) / 34.)
                .floor()
                .clamp(0., 12.) as usize
        };
        for part in parts.into_iter().take(limit) {
            let Some(act) = part.act else { continue };
            let active = match act {
                Act::Progress => self.ops.active > 0,
                Act::Split => self.tab().panes.len() > 1,
                Act::Inspector => self.prefs.preview,
                Act::ShowHidden => self.prefs.hidden,
                _ => false,
            };
            head = head.child(self.tool(part.id, part.title, part.icon, active, act, cx))
        }
        head = head.child(self.launcher("more", "更多操作", Icon::More, MenuKind::More, cx));
        if !inline {
            head = head.child(
                field("search-field", &self.text, Some(Icon::Search), w, cx)
                    .ml(px(5.))
                    .w(px(if wide >= 850. { 205. } else { 143. }))
                    .when(search, |d| {
                        d.child(
                            row()
                                .id("clear-search")
                                .size(px(15.))
                                .cursor_pointer()
                                .child(mark(Icon::Close, 14., t::text_muted()))
                                .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                        )
                    }),
            );
        } else {
            head = head.child(self.tool("search", "搜索", Icon::Search, path, Act::Search, cx))
        }
        head
    }
    fn tab_strip(&self, cx: &mut Cx) -> Div {
        let mut track = row()
            .id("tabs")
            .flex_1()
            .min_w_0()
            .overflow_x_scroll()
            .gap(px(5.))
            .track_scroll(&self.tabs_scroll)
            .py(px(3.));
        for i in 0..self.tabs.len() {
            track = track.child(self.tab_label(i, false, cx))
        }
        row()
            .h(px(37.))
            .flex_none()
            .bg(t::wash())
            .border_y_1()
            .border_color(t::line())
            .px(px(11.))
            .gap(px(8.))
            .child(track)
            .child(self.tool("new-tab", "新建标签页", Icon::Plus, false, Act::NewTab, cx))
    }
    fn pathbar(&self, p: &Pane, w: &Window, cx: &mut Cx) -> Div {
        let id = p.id;
        let active = self.pane().id == id;
        let layout = &p.layout;
        let mut bar = row().flex_none().h(px(44.)).gap(px(5.)).px(px(11.));
        if active && matches!(self.field, Field::Path | Field::Filter) {
            return bar
                .child(
                    field(
                        "address",
                        &self.text,
                        Some(if self.field == Field::Filter {
                            Icon::Filter
                        } else {
                            Icon::Folder
                        }),
                        w,
                        cx,
                    )
                    .flex_1(),
                )
                .child(
                    action("enter-path", "前往", Icon::Forward, false)
                        .on_click(cx.listener(|s, _, w, cx| s.confirm(w, cx))),
                );
        }
        let path = p.place().location();
        let mut crumbs = row()
            .id(("address", id))
            .min_w_0()
            .flex_1()
            .h(px(30.))
            .gap(px(3.))
            .rounded(px(9.))
            .px(px(5.))
            .hover(|s| s.bg(t::wash()))
            .on_click(cx.listener(move |s, _, w, cx| {
                s.focus_pane(id, w, cx);
                s.perform(Act::Path, w, cx)
            }));
        crumbs = crumbs.child(
            row()
                .id(("places", id))
                .size(px(23.))
                .flex_none()
                .rounded(px(5.))
                .cursor_pointer()
                .justify_center()
                .hover(|d| d.bg(t::wash_strong()))
                .child(mark(Icon::Home, 15., t::text_muted()))
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    cx.stop_propagation();
                    s.focus_pane(id, w, cx);
                    s.menu(MenuKind::History, e.position(), w, cx)
                })),
        );
        if let Some(path) = path {
            let limit = if p.width >= 740. {
                4
            } else if p.width >= 535. {
                2
            } else {
                1
            };
            for (i, piece) in path
                .ancestors()
                .take(limit)
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .enumerate()
            {
                let target = piece.to_owned();
                let to = target.clone();
                let label = name(piece);
                crumbs = crumbs
                    .child(mark(Icon::ChevronRight, 10., t::text_disabled()))
                    .child(
                        quiet(label)
                            .max_w(px(144.))
                            .px(px(3.))
                            .id(("crumb", i))
                            .cursor_pointer()
                            .rounded(px(5.))
                            .hover(|d| d.bg(t::wash_strong()))
                            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                                cx.stop_propagation();
                                s.focus_pane(id, w, cx);
                                if e.modifiers().control {
                                    s.new_tab(Place::Folder(target.clone()), false, w, cx)
                                } else {
                                    s.navigate(Place::Folder(target.clone()), w, cx)
                                }
                            }))
                            .on_drag_move::<ExternalPaths>(drops::feedback)
                            .on_drop(cx.listener(move |s, files: &ExternalPaths, w, cx| {
                                s.dropped(files, to.clone(), w, cx)
                            })),
                    );
            }
        } else {
            crumbs = crumbs
                .child(mark(Icon::ChevronRight, 10., t::text_disabled()))
                .child(quiet(p.place().label()))
        }
        bar = bar.child(crumbs);
        if p.width >= 675. {
            let mut switch = row()
                .h(px(32.))
                .flex_none()
                .rounded(px(10.))
                .bg(t::wash())
                .gap(px(1.))
                .px(px(2.));
            for view in View::ALL {
                let chosen = layout.view == view;
                switch = switch.child(
                    action(("view", view as usize), view.label(), view.icon(), chosen)
                        .size(px(28.))
                        .rounded(px(8.))
                        .when(chosen, |s| s.bg(layer()).shadow_sm())
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.focus_pane(id, w, cx);
                            s.perform(Act::View(view), w, cx)
                        })),
                )
            }
            bar = bar.child(switch)
        } else {
            bar = bar.child(
                action(("view-menu", id), "显示方式", layout.view.icon(), false).on_click(
                    cx.listener(move |s, e: &ClickEvent, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.menu(MenuKind::View, e.position(), w, cx)
                    }),
                ),
            );
        }
        bar = bar.child(
            action(
                ("sort-menu", id),
                "排序与分组",
                Icon::Sort,
                layout.group.is_some(),
            )
            .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                s.focus_pane(id, w, cx);
                s.menu(MenuKind::Sort, e.position(), w, cx)
            })),
        );
        if p.width >= 490. {
            bar = bar.child(
                action(("refresh-pane", id), "刷新", Icon::Refresh, false).on_click(cx.listener(
                    move |s, _, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.load(id, false, cx)
                    },
                )),
            );
        }
        bar
    }

    fn scopes(&self, p: &Pane, cx: &mut Cx) -> Div {
        let id = p.id;
        let mut bar = row()
            .flex_none()
            .h(px(37.))
            .px(px(12.))
            .gap(px(6.))
            .bg(t::wash());
        if let Place::Search { scope, .. } = p.place() {
            for choice in [Scope::Here, Scope::Subfolders, Scope::Computer] {
                let label = if choice == Scope::Subfolders && p.width < 430. {
                    "含子目录"
                } else {
                    choice.title()
                };
                bar = bar.child(
                    row()
                        .id(("scope", choice as usize))
                        .h(px(25.))
                        .rounded_full()
                        .px(px(8.))
                        .cursor_pointer()
                        .text_size(px(12.))
                        .when(choice == *scope, |d| {
                            d.bg(t::signal()).text_color(t::on_signal())
                        })
                        .when(choice != *scope, |d| d.hover(|d| d.bg(t::wash_strong())))
                        .child(label)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.focus_pane(id, w, cx);
                            s.prefs.search_scope = choice;
                            if let Place::Search { scope, .. } = &mut s.pane_mut().history.now {
                                *scope = choice
                            }
                            s.load(id, true, cx);
                            s.save(cx)
                        })),
                );
            }
            bar = bar.child(space());
            if p.width > 475. {
                bar = bar.child(
                    self.tool(
                        "search-guide",
                        "搜索帮助",
                        Icon::Info,
                        false,
                        Act::Settings,
                        cx,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.config = Some(Section::Search);
                        s.index_action(None, cx);
                        cx.notify()
                    })),
                )
            }
            if p.loading {
                bar = bar.child(
                    action(("end-search", id), "停止搜索", Icon::Stop, false).on_click(
                        cx.listener(move |s, _, _, cx| {
                            if let Some(p) = s.by_id_mut(id) {
                                p.worker = None;
                                p.loading = false;
                                p.notice = "已停止搜索".into();
                                p.epoch += 1
                            }
                            cx.notify()
                        }),
                    ),
                );
            }
        }
        bar
    }
    fn ancestors(&self, p: &Pane, cx: &mut Cx) -> Stateful<Div> {
        let id = p.id;
        let width = (p.width * 0.50).clamp(100., 420.);
        let column_width = if width < 330. { width } else { width / 2. };
        let mut wrap = row()
            .id(("ancestors", id))
            .flex_none()
            .h_full()
            .w(px(width))
            .overflow_x_scroll()
            .track_scroll(&p.column_scroll);
        let current = p.place().writable();
        for (i, (parent, items)) in p.ancestor.iter().enumerate() {
            let to = parent.clone();
            let mut col = column()
                .flex_none()
                .w(px(column_width))
                .h_full()
                .border_r_1()
                .border_color(t::line())
                .px(px(5.))
                .child(
                    quiet(name(parent))
                        .flex_none()
                        .px(px(6.))
                        .h(px(29.))
                        .py(px(4.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .id(("ancestor-title", i))
                        .cursor_pointer()
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.focus_pane(id, w, cx);
                            s.navigate(Place::Folder(to.clone()), w, cx)
                        })),
                );
            let shelf = uniform_list(
                ("ancestor-list", i),
                items.len(),
                cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                    let Some(p) = s.by_id(id) else { return vec![] };
                    let Some((_, items)) = p.ancestor.get(i) else {
                        return vec![];
                    };
                    range
                        .filter_map(|idx| {
                            let item = items.get(idx)?;
                            let path = item.clone();
                            let target = path.clone();
                            let active = p
                                .place()
                                .writable()
                                .is_some_and(|here| here.starts_with(item));
                            Some(
                                nav(("sibling", idx), Icon::Folder, name(&path), false)
                                    .h(px(29.))
                                    .when(active, |d| d.bg(t::wash_strong()))
                                    .on_click(cx.listener(move |s, _, w, cx| {
                                        s.focus_pane(id, w, cx);
                                        s.navigate(Place::Folder(path.clone()), w, cx)
                                    }))
                                    .on_drag_move::<ExternalPaths>(drops::feedback)
                                    .on_drop(cx.listener(
                                        move |s, files: &ExternalPaths, w, cx| {
                                            s.dropped(files, target.clone(), w, cx)
                                        },
                                    )),
                            )
                        })
                        .collect::<Vec<_>>()
                }),
            )
            .size_full();
            col = col.child(space().overflow_hidden().child(shelf));
            wrap = wrap.child(col);
        }
        let _ = current;
        wrap
    }
    fn pane_view(&self, p: &Pane, w: &Window, cx: &mut Cx) -> Stateful<Div> {
        let id = p.id;
        let active = self.pane().id == id;
        let mut pane = column()
            .id(("pane", id))
            .w(px(p.width))
            .min_w_0()
            .h_full()
            .when(self.tab().panes.len() == 1, |d| d.flex_1())
            .when(self.tab().panes.len() == 2, |d| d.flex_none())
            .child(self.pathbar(p, w, cx))
            .when(active && self.tab().panes.len() == 2, |d| {
                d.child(div().w_full().h(px(1.)).bg(t::signal_line()))
            })
            .when(!active || self.tab().panes.len() == 1, |d| d.child(rule()));
        if matches!(p.place(), Place::Search { .. }) {
            pane = pane.child(self.scopes(p, cx))
        } else if matches!(p.place(), Place::Remote { .. }) {
            pane = pane.child(self.server_actions(p, cx))
        } else if let Place::Archive { file, .. } = p.place() {
            pane = pane.child(self.archive_actions(p, file, cx))
        }
        if p.layout.view == View::Details {
            pane = pane.child(self.headers(id, cx))
        }
        let mut list = row()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .w_full()
            .overflow_hidden();
        if p.layout.view == View::Columns && !p.ancestor.is_empty() && p.width >= 360. {
            list = list.child(self.ancestors(p, cx))
        }
        pane = pane.child(list.child(self.items(p, cx)));
        if self.prefs.show_status {
            let n = p.table.chosen.len();
            let count = p.table.visible.len();
            let title = if p.loading {
                if matches!(p.place(), Place::Search { .. }) {
                    format!(
                        "找到 {} 项  ·  已检查 {} 项",
                        p.summary.found, p.summary.examined
                    )
                } else {
                    "正在读取…".into()
                }
            } else if !p.notice.is_empty() {
                p.notice.clone()
            } else if n > 0 {
                let total = p.table.selected_size();
                format!("已选 {n} / {count} 项    ·    {}", bytes(total))
            } else if matches!(p.place(), Place::Search { .. }) {
                format!(
                    "{count} 项    ·    {:.2} 秒",
                    p.summary.elapsed.as_secs_f32()
                )
            } else {
                format!("{count} 项")
            };
            let mut status = row()
                .h(px(33.))
                .flex_none()
                .px(px(14.))
                .gap(px(6.))
                .border_t_1()
                .border_color(t::line())
                .child(quiet(title).flex_1());
            if p.loading {
                status = status.child(
                    Button::new(("stop-reading", id), "停止")
                        .on_click(cx.listener(move |s, _, _, cx| s.stop_reading(id, cx))),
                );
            }
            if p.layout.view.tile() {
                status = status
                    .child(
                        Button::new(("smaller", id), "−")
                            .on_click(cx.listener(move |s, _, _, cx| s.zoom_items(id, -1, cx))),
                    )
                    .child(quiet(format!("{} px", p.layout.size)))
                    .child(
                        Button::new(("bigger", id), "＋")
                            .on_click(cx.listener(move |s, _, _, cx| s.zoom_items(id, 1, cx))),
                    );
            } else if *p.place() == Place::Recycle && n > 0 {
                status = status.child(Button::new(("restore", id), "还原").on_click(cx.listener(
                    move |s, _, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.perform(Act::Restore, w, cx)
                    },
                )))
            } else if p.summary.unreadable > 0 {
                status = status.child(quiet(format!("{} 项无法读取", p.summary.unreadable)))
            }
            pane = pane.child(status);
        }
        pane
    }
    fn resizer(&self, id: &'static str, which: Width, width: f32, cx: &mut Cx) -> Stateful<Div> {
        row()
            .id(id)
            .h_full()
            .w(px(5.))
            .flex_none()
            .justify_center()
            .cursor_col_resize()
            .hover(|d| d.bg(t::signal_wash()))
            .child(div().w(px(1.)).h_full().bg(t::line()))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                    s.drag = Some(Drag::Resize {
                        start: e.position.x.into(),
                        width,
                        which,
                    });
                    cx.stop_propagation()
                }),
            )
    }
    fn shelf(&self, cx: &mut Cx) -> Div {
        let mut track = row()
            .id("shelf-items")
            .flex_1()
            .h(px(39.))
            .gap(px(6.))
            .overflow_x_scroll();
        for (i, path) in self.prefs.shelf.iter().enumerate() {
            let origin = path.clone();
            track = track.child(
                row()
                    .id(("shelf-entry", i))
                    .flex_none()
                    .rounded(px(9.))
                    .bg(layer())
                    .h(px(29.))
                    .gap(px(5.))
                    .px(px(8.))
                    .cursor_pointer()
                    .child(mark(Icon::FtDoc, 14., t::signal()))
                    .child(quiet(name(path)).max_w(px(142.)))
                    .on_click(cx.listener(move |s, _, w, cx| s.reveal(&origin, w, cx))),
            );
        }
        row()
            .h(px(47.))
            .flex_none()
            .px(px(10.))
            .gap(px(8.))
            .bg(t::wash())
            .child(mark(Icon::Tray, 16., t::signal()))
            .child(track)
            .child(
                Button::new("copy-shelf", "复制到此处")
                    .disabled(self.pane().place().writable().is_none())
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(dest) = s.pane().place().writable() {
                            s.submit(
                                Job::Send(s.prefs.shelf.clone(), dest.to_owned(), Transfer::Copy),
                                cx,
                            )
                        }
                    })),
            )
            .child(
                action("shelf-hide", "收起", Icon::Close, false).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.shelf_height = false;
                        cx.notify()
                    },
                )),
            )
    }
}
impl Render for Browser {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (ww, wh) = (
            f32::from(w.viewport_size().width),
            f32::from(w.viewport_size().height),
        );
        self.window_size = (ww, wh);
        bridge::observe(self, w);
        self.position_video(w);
        let side = self.prefs.sidebar;
        let sw = if side {
            (self.prefs.sidebar_width as f32).min(ww * 0.30)
        } else {
            0.
        };
        let split = self.tab().panes.len() == 2;
        let remain = ww - sw - if side { 7. } else { 2. };
        let peek = (self.prefs.preview || self.pane().layout.view == View::Columns)
            && remain > if split { 805. } else { 490. };
        let iw = if peek {
            (self.prefs.preview_width as f32).min(remain * 0.40)
        } else {
            0.
        };
        let full = remain - iw - if peek { 5. } else { 0. } - if split { 5. } else { 0. };
        let ratio = self.tab().ratio;
        for (n, p) in self.tabs[self.current].panes.iter_mut().enumerate() {
            p.width = if split {
                full * if n == 0 { ratio } else { 1. - ratio }
            } else {
                full
            };
            p.height = (wh - 180.).max(60.);
            let cols = p.columns();
            if p.table.columns != cols {
                p.table.resize(cols)
            }
            p.compute_flow(&self.pictures, self.prefs.extensions);
        }
        let title = format!("{} · 文件", self.tab().label());
        let mut frame = self
            .shell
            .frame(w, &title, self.palette)
            .id("file-window")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|s, e, w, cx| s.key(e, w, cx)))
            .on_mouse_move(cx.listener(|s, e, w, cx| s.move_pointer(e, w, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e, w, cx| s.release_pointer(e, w, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    s.inspector.selection.held = false;
                    s.drag = None;
                    cx.notify()
                }),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|s, _, w, cx| s.travel(true, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Forward),
                cx.listener(|s, _, w, cx| s.travel(false, w, cx)),
            );
        if side {
            frame = frame.child(self.sidebar(sw, w, cx)).child(self.resizer(
                "sidebar-grip",
                Width::Sidebar,
                sw,
                cx,
            ))
        }
        let mut canvas = column()
            .flex_1()
            .h_full()
            .bg(paper())
            .overflow_hidden()
            .child(self.toolbar(side, w, cx));
        if !self.prefs.tabs_side || !side {
            canvas = canvas.child(self.tab_strip(cx))
        }
        if split {
            canvas = canvas.child(
                row()
                    .h(px(34.))
                    .flex_none()
                    .px(px(12.))
                    .gap(px(9.))
                    .border_b_1()
                    .border_color(t::line())
                    .child(self.tool(
                        "sync",
                        "同步浏览",
                        Icon::Link,
                        self.tab().paired,
                        Act::Sync,
                        cx,
                    ))
                    .child(quiet("同步浏览"))
                    .child(self.tool(
                        "compare",
                        "比较文件夹",
                        Icon::Compare,
                        self.tab().compare,
                        Act::Compare,
                        cx,
                    ))
                    .child(quiet(if self.tab().compare {
                        format!(
                            "{} 项差异",
                            self.tab().panes.iter().map(|p| p.diff.len()).sum::<usize>()
                        )
                    } else {
                        "比较文件夹".into()
                    }))
                    .child(space())
                    .child(self.tool("unsplit", "关闭分屏", Icon::Close, false, Act::Split, cx)),
            )
        }
        let mut panes = row()
            .relative()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_hidden()
            .child(self.pane_view(&self.tab().panes[0], w, cx));
        if split {
            panes = panes
                .child(self.resizer("split-grip", Width::Split, self.tab().panes[0].width, cx))
                .child(self.pane_view(&self.tab().panes[1], w, cx))
        }
        if peek {
            panes = panes
                .child(self.resizer("preview-grip", Width::Inspector, iw, cx))
                .child(self.inspector_pane(iw, cx))
        }
        canvas = canvas.child(panes);
        if self.shelf_height && !self.prefs.shelf.is_empty() {
            canvas = canvas.child(self.shelf(cx))
        }
        frame = frame.child(canvas).children(self.selection_outline());
        let panel = if self.server.is_some() {
            Some(self.server_sheet(w, cx))
        } else if let Some(prompt) = &self.prompt {
            Some(self.edit_panel(prompt, w, cx))
        } else if let Some(section) = self.config {
            Some(self.preferences(section, cx))
        } else if self.progress {
            Some(self.operations_panel(cx))
        } else if self.inspector.info || self.inspector.quick {
            Some(self.info_panel(cx))
        } else {
            None
        };
        if let Some(panel) = panel {
            let screen = row()
                .absolute()
                .inset_0()
                .bg(rgba(0x080c172c))
                .occlude()
                .justify_center()
                .child(panel);
            let overlay = if self.palette.motion {
                screen
                    .with_animation(
                        "modal-in",
                        Animation::new(Duration::from_millis(140)),
                        |d, v| d.opacity((1. - (1. - v).powi(3)).max(0.01)),
                    )
                    .into_any_element()
            } else {
                screen.into_any_element()
            };
            frame = frame.child(overlay)
        }
        if let Some(menu) = &self.popup {
            frame = frame.child(self.context(menu, cx))
        }
        if !self.status.is_empty() {
            frame = frame.child(
                row()
                    .absolute()
                    .bottom(px(42.))
                    .left_0()
                    .right_0()
                    .justify_center()
                    .child(
                        label(self.status.clone())
                            .text_size(px(12.))
                            .text_color(rgb(0xffffff))
                            .line_height(px(18.))
                            .px(px(15.))
                            .py(px(8.))
                            .rounded_full()
                            .bg(rgba(0x181c2aea))
                            .shadow_md()
                            .max_w(px(ww - 74.)),
                    ),
            )
        }
        frame
    }
}
