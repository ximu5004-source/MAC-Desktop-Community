use super::*;
pub(super) fn strong(text: impl Into<SharedString>) -> Div {
    label(text).font_weight(FontWeight::SEMIBOLD)
}
pub(super) fn group() -> Div {
    column()
        .w_full()
        .flex_none()
        .overflow_hidden()
        .rounded(px(13.))
        .border_1()
        .border_color(t::line())
        .bg(layer())
}
pub(super) fn entry(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    row()
        .w_full()
        .min_h(px(38.))
        .flex_none()
        .px(px(13.))
        .gap(px(12.))
        .child(label(name).flex_none())
        .child(space())
        .child(quiet(value))
}
pub(super) fn caps() -> Div {
    row()
        .flex_none()
        .gap(px(2.))
        .h(px(30.))
        .rounded(px(9.))
        .bg(t::wash_strong())
        .p(px(3.))
}
pub(super) fn chip(
    id: impl Into<ElementId>,
    name: impl Into<SharedString>,
    chosen: bool,
) -> Stateful<Div> {
    let name = name.into();
    row()
        .id(id)
        .h(px(24.))
        .min_w(px(30.))
        .px(px(9.))
        .rounded(px(7.))
        .flex_none()
        .justify_center()
        .text_size(px(12.))
        .role(Role::Button)
        .aria_label(name.clone())
        .cursor_pointer()
        .when(chosen, |d| {
            d.bg(t::pick(0xffffffff, 0x6e7078ff))
                .font_weight(FontWeight::SEMIBOLD)
                .shadow_sm()
        })
        .when(!chosen, |d| {
            d.text_color(t::text_muted())
                .hover(|d| d.bg(t::wash()).text_color(t::text()))
        })
        .child(name)
}
pub(super) fn badge_icon(icon: Icon, tone: Rgba, side: f32) -> Div {
    row()
        .flex_none()
        .size(px(side))
        .justify_center()
        .rounded(px(side * 0.26))
        .bg(tone)
        .child(mark(icon, side * 0.68, rgb(0xffffff)))
}
pub(super) fn indicator(color: Rgba) -> Div {
    div().size(px(7.)).flex_none().rounded_full().bg(color)
}
pub(super) fn accent() -> Rgba {
    t::pick(0x148952ff, 0x3bd98aff)
}
pub(super) fn bar(v: f32, color: Rgba) -> Div {
    div()
        .h(px(5.))
        .w_full()
        .bg(t::wash_strong())
        .rounded_full()
        .overflow_hidden()
        .child(
            div()
                .rounded_full()
                .h_full()
                .w(relative((v / 100.).clamp(0., 1.)))
                .bg(color),
        )
}
pub(super) fn toolbar() -> Div {
    row()
        .w_full()
        .flex_none()
        .min_h(px(46.))
        .px(px(15.))
        .gap(px(8.))
}
pub(super) fn space_row() -> Div {
    row()
        .w_full()
        .min_w_0()
        .min_h(px(40.))
        .flex_none()
        .px(px(13.))
        .gap(px(12.))
}
pub(super) fn page_scroll(id: impl Into<ElementId>) -> Stateful<Div> {
    column()
        .id(id)
        .flex_1()
        .w_full()
        .overflow_y_scroll()
        .px(px(20.))
        .pt(px(10.))
        .pb(px(22.))
        .gap(px(12.))
}
pub(super) fn detail(name: impl Into<SharedString>, value: impl Into<SharedString>) -> Div {
    column()
        .flex_1()
        .gap(px(3.))
        .child(quiet(name))
        .child(strong(value))
}
pub(super) fn list_base() -> Div {
    column().flex_1().relative().w_full().overflow_hidden()
}
pub(super) fn tile(
    id: impl Into<ElementId>,
    chosen: bool,
    stripe: bool,
    height: f32,
) -> Stateful<Div> {
    row()
        .id(id)
        .w_full()
        .h(px(height))
        .min_w_0()
        .px(px(11.))
        .gap(px(8.))
        .rounded(px(7.))
        .flex_none()
        .when(!chosen, |d| {
            d.when(stripe, |d| d.bg(t::pick(0x17182e06, 0xffffff07)))
                .hover(|d| d.bg(t::wash()))
        })
        .when(chosen, |d| d.bg(t::signal_wash()).text_color(t::signal()))
}
pub(super) fn left_title(name: impl Into<SharedString>) -> Div {
    strong(name).text_size(px(14.)).flex_none()
}
impl Monitor {
    pub(super) fn compact_nav(&self) -> bool {
        self.width < 960.
    }
    pub(super) fn main_width(&self) -> f32 {
        self.width
            - if self.prefs.top_nav {
                0.
            } else if self.compact_nav() {
                62.
            } else {
                183.
            }
    }
    fn page_link(&self, page: Page, short: bool, cx: &mut Cx) -> Stateful<Div> {
        let i = page.index();
        let selected = self.page == page;
        let name = page.label();
        let tip = format!("{}   Ctrl + {}", name, i + 1);
        let link = if short {
            action(("page", i), tip, page.icon(), selected).size(px(32.))
        } else {
            nav(("page", i), page.icon(), name, selected)
                .h(px(33.))
                .tooltip(show_tip(tip))
        };
        link.on_click(cx.listener(move |s, _, w, cx| s.go(page, w, cx)))
    }
    fn lights(&self, w: &Window, cx: &mut Cx) -> Div {
        lights(w, cx.listener(|s, _, w, cx| s.close(false, w, cx)))
    }
    fn sidebar(&self, w: &Window, cx: &mut Cx) -> Div {
        let small = self.compact_nav();
        let mut panel = column()
            .w(px(if small { 62. } else { 183. }))
            .h_full()
            .flex_none()
            .px(px(if small { 7. } else { 11. }))
            .pb(px(12.))
            .child(
                row()
                    .h(px(53.))
                    .w_full()
                    .flex_none()
                    .pl(px(if small { 0. } else { 4. }))
                    .gap(px(5.))
                    .when(!small, |d| d.child(self.lights(w, cx)))
                    .child(drag())
                    .child(
                        action("switch-layout", "切换为顶部导航", Icon::Sidebar, false).on_click(
                            cx.listener(|s, _, _, cx| {
                                s.prefs.top_nav = true;
                                s.changed(cx)
                            }),
                        ),
                    ),
            );
        let mut links = column()
            .id("page-links")
            .w_full()
            .gap(px(3.))
            .flex_1()
            .overflow_y_scroll()
            .when(small, |d| d.items_center());
        for page in Page::ALL {
            if page == Page::Widgets {
                links = links.child(
                    div()
                        .h(px(12.))
                        .w_full()
                        .flex_none()
                        .py(px(5.))
                        .child(rule()),
                )
            }
            links = links.child(self.page_link(page, small, cx));
        }
        panel = panel.child(links);
        if !small && self.height > 590. {
            let mut foot = column().flex_none().gap(px(9.)).px(px(8.)).pb(px(8.));
            for m in [Metric::Cpu, Metric::Memory] {
                let val = m.read(&self.frame.metrics).unwrap_or_default();
                foot = foot.child(
                    column()
                        .gap(px(5.))
                        .child(
                            row()
                                .child(quiet(m.label()))
                                .child(space())
                                .child(strong(ratio(Some(val))).text_size(px(11.))),
                        )
                        .child(bar(val, chart::tone(m))),
                );
            }
            panel = panel.child(foot)
        }
        panel
    }
    fn header(&self, w: &Window, cx: &mut Cx) -> Div {
        let mut h = row()
            .w_full()
            .flex_none()
            .h(px(54.))
            .px(px(15.))
            .gap(px(6.));
        if self.prefs.top_nav || self.compact_nav() {
            h = h.child(self.lights(w, cx)).child(separator())
        }
        if self.prefs.top_nav {
            h = h.child(
                action("to-side", "切换为侧边栏", Icon::Sidebar, false).on_click(cx.listener(
                    |s, _, _, cx| {
                        s.prefs.top_nav = false;
                        s.changed(cx)
                    },
                )),
            );
        }
        h = h
            .child(
                heading(self.page.label())
                    .flex_none()
                    .text_size(px(16.))
                    .pl(px(2.)),
            )
            .child(drag());
        if matches!(self.page, Page::Tasks | Page::Performance | Page::History) {
            let paused = self.paused || self.ctrl_hold;
            h = h.child(
                action(
                    "pause",
                    if paused {
                        "继续刷新"
                    } else {
                        "暂停刷新"
                    },
                    if paused { Icon::Play } else { Icon::Pause },
                    paused,
                )
                .on_click(cx.listener(|s, _, _, cx| s.pause(cx))),
            )
        }
        if self.page.searchable() {
            h = h.child(
                div()
                    .w(px(if self.main_width() < 780. { 164. } else { 219. }))
                    .child(field("search", &self.find, Some(Icon::Search), w, cx).when(
                        !self.search.is_empty(),
                        |d| {
                            d.child(
                                action("clear-search", "清除", Icon::Close, false)
                                    .size(px(19.))
                                    .on_click(cx.listener(|s, _, w, cx| s.clear_find(w, cx))),
                            )
                        },
                    )),
            )
        }
        h = h
            .child(
                action(
                    "refresh",
                    "重新载入   F5",
                    Icon::Refresh,
                    self.sys.fetching.contains(&self.page.index()),
                )
                .on_click(cx.listener(|s, _, _, cx| s.refresh(cx))),
            )
            .child(
                action(
                    "pick-window",
                    "拖到窗口以定位进程",
                    Icon::Target,
                    self.picking,
                )
                .cursor(CursorStyle::Crosshair)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|s, _, w, cx| {
                        if s.panel.is_some() || s.working {
                            return;
                        }
                        s.focus.focus(w, cx);
                        s.menu = None;
                        s.grid.pressed = true;
                        s.picking = true;
                        s.alert = None;
                        cx.stop_propagation();
                        cx.notify()
                    }),
                ),
            )
            .child(
                action("extras", "更多操作", Icon::More, self.menu.is_some()).on_click(
                    cx.listener(|s, e: &ClickEvent, w, cx| {
                        s.popup(Menu::More, e.position(), w, cx)
                    }),
                ),
            );
        h
    }
    fn top_nav(&self, cx: &mut Cx) -> Div {
        let short = self.main_width() < 968.;
        let mut links = row()
            .h(px(41.))
            .w_full()
            .flex_none()
            .px(px(12.))
            .gap(px(if short { 10. } else { 3. }))
            .justify_center();
        for page in Page::ALL {
            links = links.child(
                div()
                    .when(!short, |d| d.flex_1())
                    .child(self.page_link(page, short, cx)),
            )
        }
        links
    }
    fn foot(&self) -> Div {
        let mut foot = row()
            .flex_none()
            .w_full()
            .h(px(30.))
            .px(px(15.))
            .gap(px(7.));
        let paused = self.paused || self.ctrl_hold;
        let msg = if self.working {
            "正在处理…"
        } else if self.worker.is_none() {
            "采样不可用"
        } else if paused {
            "已暂停显示"
        } else if self.frame.time == 0 {
            "正在读取…"
        } else {
            "实时"
        };
        foot = foot
            .child(indicator(if self.worker.is_none() {
                t::danger()
            } else if paused || self.working {
                chart::tone(Metric::Disk)
            } else {
                accent()
            }))
            .child(quiet(msg));
        match self.page {
            Page::Tasks => {
                foot = foot
                    .child(separator())
                    .child(quiet(format!("{} 个进程", self.frame.tasks.len())));
                if !self.grid.selected.is_empty() {
                    foot = foot.child(quiet(format!("已选 {}", self.grid.selected.len())))
                }
                if self.main_width() > 750. {
                    foot = foot.child(quiet(format!(
                        "{} 个线程   {} 个句柄",
                        self.frame.total_threads, self.frame.total_handles
                    )))
                }
            }
            Page::Services => {
                foot = foot.child(quiet(format!("{} 项服务", self.sys.service_rows.len())))
            }
            Page::Startup => {
                foot = foot.child(quiet(format!(
                    "已启用 {} 项，共 {} 项",
                    self.sys
                        .startup
                        .items
                        .iter()
                        .filter(|r| r.enabled == Some(true))
                        .count(),
                    self.sys.startup.items.len()
                )))
            }
            Page::Connections => {
                foot = foot.child(quiet(format!("{} 个端点", self.sys.connections.rows.len())))
            }
            Page::History => {
                foot = foot.child(quiet(if self.prefs.persist {
                    "按分钟保存到本机"
                } else {
                    "仅保留在内存中"
                }))
            }
            _ => foot = foot.child(quiet(format!("已运行 {}", elapsed(self.frame.uptime)))),
        }
        foot.child(space()).child(quiet(format!(
            "{}   ·   {} ms",
            if self.frame.time == 0 {
                "—".into()
            } else {
                timestamp(self.frame.time, "%H:%M:%S")
            },
            self.frame.cycle_ms
        )))
    }
}

impl Render for Monitor {
    fn render(&mut self, w: &mut Window, cx: &mut Cx) -> impl IntoElement {
        self.width = w.viewport_size().width.into();
        self.height = w.viewport_size().height.into();
        let mut root = self
            .shell
            .frame(w, NAME, self.palette)
            .id("activity")
            .track_focus(&self.focus)
            .key_context("Activity")
            .on_key_down(cx.listener(|s, e, w, cx| s.key(e, w, cx)))
            .on_modifiers_changed(
                cx.listener(|s, e: &ModifiersChangedEvent, _, cx| s.ctrl(e.modifiers.control, cx)),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, e, w, cx| s.release(e, w, cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|s, e, w, cx| s.release(e, w, cx)),
            )
            .drag_over::<ExternalPaths>(|d, _, _, _| d.border_2().border_color(t::signal()))
            .on_drag_move::<ExternalPaths>(desktop_kit::shell::path_feedback)
            .on_drop(cx.listener(|s, items: &ExternalPaths, w, cx| {
                cx.stop_propagation();
                if !desktop_kit::shell::accepts_paths(items.paths()) {
                    return;
                }
                s.lock_files(items.paths().to_vec(), w, cx)
            }));
        if !self.prefs.top_nav {
            root = root.child(self.sidebar(w, cx))
        }
        let mut surface = column()
            .flex_1()
            .h_full()
            .bg(paper())
            .when(!self.prefs.top_nav, |d| {
                d.border_l_1().border_color(t::line())
            })
            .child(self.header(w, cx));
        if self.prefs.top_nav {
            surface = surface.child(self.top_nav(cx))
        }
        let page = match self.page {
            Page::Tasks => self.process_page(cx),
            Page::Performance => self.performance(cx),
            Page::History => self.history(cx),
            Page::Services | Page::Startup | Page::Connections => self.system_page(cx),
            Page::Widgets | Page::Settings | Page::About => self.options_page(cx),
        };
        let body = if self.palette.motion && self.entered.elapsed() < Duration::from_millis(180) {
            let n = self.page.index();
            page.with_animation(
                ("enter", n),
                Animation::new(Duration::from_millis(135)),
                |d, v| d.opacity(0.52 + 0.48 * (1. - (1. - v).powi(3))),
            )
            .into_any_element()
        } else {
            page.into_any_element()
        };
        root = root.child(
            surface
                .child(rule())
                .child(body)
                .child(rule())
                .child(self.foot()),
        );
        if let Some(pop) = &self.panel {
            root = root.child(self.sheet(pop, w, cx))
        }
        if let Some(pop) = &self.menu {
            root = root.child(self.dropdown(pop, cx))
        }
        if self.picking {
            root = root.child(
                column()
                    .id("pick-layer")
                    .absolute()
                    .inset_0()
                    .items_center()
                    .justify_center()
                    .bg(t::pick(0xffffff55, 0x12141a66))
                    .occlude()
                    .cursor(CursorStyle::Crosshair)
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, _, w, cx| {
                            s.escape(w, cx);
                            cx.stop_propagation()
                        }),
                    )
                    .on_mouse_down_out(cx.listener(|s, e: &MouseDownEvent, w, cx| {
                        if e.button == MouseButton::Right {
                            s.escape(w, cx);
                            cx.stop_propagation()
                        }
                    }))
                    .child(
                        row()
                            .rounded(px(22.))
                            .gap(px(9.))
                            .px(px(18.))
                            .py(px(12.))
                            .bg(paper())
                            .shadow_lg()
                            .child(mark(Icon::Target, 19., t::signal()))
                            .child(strong("拖到要定位的窗口后松开"))
                            .child(quiet("Esc 取消")),
                    ),
            )
        }
        if let Some(a) = &self.alert {
            root = root.child(
                row()
                    .id("notice")
                    .absolute()
                    .bottom(px(36.))
                    .right(px(16.))
                    .max_w(px((self.width - 40.).min(540.)))
                    .rounded(px(13.))
                    .px(px(14.))
                    .py(px(10.))
                    .gap(px(9.))
                    .bg(t::pick(0x20242efa, 0xf6f7fbfa))
                    .text_color(t::pick(0xffffffff, 0x16171aff))
                    .shadow_md()
                    .occlude()
                    .child(mark(
                        if a.error { Icon::Info } else { Icon::Check },
                        16.,
                        if a.error {
                            rgb(0xff8568)
                        } else {
                            rgb(0x30bf76)
                        },
                    ))
                    .child(div().min_w_0().text_size(px(12.)).child(a.text.clone()))
                    .child(mark(Icon::Close, 12., t::pick(0xffffffbb, 0x000000a0)))
                    .cursor_pointer()
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.alert = None;
                        cx.notify()
                    })),
            )
        }
        root
    }
}

pub(super) fn toggled<F: Fn(&mut Monitor, bool, &mut Window, &mut Cx) + 'static>(
    cx: &Cx,
    change: F,
) -> impl Fn(bool, &mut Window, &mut App) + 'static {
    let weak = cx.weak_entity();
    move |v, w, cx| {
        let _ = weak.update(cx, |s, cx| change(s, v, w, cx));
    }
}
