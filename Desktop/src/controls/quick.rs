use super::*;
mod editor;
mod grid;
pub(crate) use editor::Editor;
use grid::{Control, Grid, Size as TileSize, Slot};

/// Four aligned columns. Short displays tighten both the gap and the tiles.
#[derive(Clone, Copy)]
struct Metrics {
    unit: f32,
    gap: f32,
}
impl Metrics {
    fn fit([width, height]: [f32; 2], rows: usize) -> Self {
        let gap = if height < 608. { 8. } else { 12. };
        let by_width = ((width - 32. - 3. * gap) / 4.).floor();
        let rows = rows.max(1) as f32;
        let by_height = ((height - 41. - 18. - 40. - rows * gap) / rows).floor();
        Self {
            unit: by_width.min(by_height).clamp(56., 72.),
            gap,
        }
    }
    fn half(self) -> f32 {
        self.unit * 2. + self.gap
    }
    fn width(self) -> f32 {
        self.half() * 2. + self.gap
    }
    fn at(self, index: usize) -> f32 {
        (self.unit + self.gap) * index as f32
    }
    fn span(self, n: usize) -> f32 {
        (self.at(n) - self.gap).max(0.)
    }
    fn tile(self) -> Div {
        glass::control(self.unit * 0.5)
            .flex_none()
            .h(px(self.unit))
            .w(px(self.half()))
    }
}
fn symbol(code: &'static str, size: f32) -> Div {
    if code == "HDR" {
        return div()
            .font_family("Segoe UI")
            .font_weight(FontWeight::BOLD)
            .text_size(px((size * 0.55).max(9.)))
            .line_height(px(size))
            .child("HDR");
    }
    div()
        .font_family("Segoe Fluent Icons")
        .text_size(px(size))
        .line_height(px(size + 2.))
        .child(code)
}

impl Control {
    fn caption(self) -> &'static str {
        match self {
            Self::Wifi => "Wi-Fi",
            Self::Bluetooth => "蓝牙",
            Self::Hotspot => "移动热点",
            Self::Hdr => "HDR",
            Self::Mic => "麦克风静音",
            Self::Dark => "深色模式",
            Self::Night => "夜间模式",
            Self::Mute => "静音",
            Self::Media => "播放中",
            Self::Displays => "显示器设置",
            Self::Brightness => "显示亮度",
            Self::Volume => "声音",
            Self::Notifications => "通知中心",
            Self::Tray => "系统托盘",
            Self::Launchpad => "启动台",
            Self::Island => "灵动岛",
            Self::Search => "搜索",
            Self::Quiet => "勿扰模式",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Wifi => "\u{e701}",
            Self::Bluetooth => "\u{e702}",
            Self::Hotspot => "\u{e88a}",
            Self::Hdr => "HDR",
            Self::Mic => "\u{e720}",
            Self::Dark => "\u{e793}",
            Self::Night => "\u{e708}",
            Self::Mute => "\u{e74f}",
            Self::Media => "\u{e8d6}",
            Self::Displays => "\u{e7f4}",
            Self::Brightness => "\u{e706}",
            Self::Volume => "\u{e767}",
            Self::Notifications => "\u{ea8f}",
            Self::Tray => "\u{e70e}",
            Self::Launchpad => "\u{e71d}",
            Self::Island => "\u{e916}",
            Self::Search => "\u{e721}",
            Self::Quiet => "\u{e7ed}",
        }
    }
    fn toggle(self) -> Option<Toggle> {
        Some(match self {
            Self::Wifi => Wifi,
            Self::Bluetooth => Bluetooth,
            Self::Hotspot => Hotspot,
            Self::Hdr => Hdr,
            Self::Mic => Mic,
            Self::Dark => Dark,
            Self::Night => Night,
            Self::Mute => Mute,
            Self::Quiet => Quiet,
            _ => return None,
        })
    }
}

fn active_color(t: Toggle) -> Rgba {
    match t {
        Mic | Mute => rgb(0xe04436),
        Night => rgb(0xe77a05),
        Quiet => rgb(0x6955d5),
        Dark => rgb(0x232331),
        _ => rgb(0x087af8),
    }
}

impl Desktop {
    fn quick_radio(
        &self,
        m: Metrics,
        t: Toggle,
        code: &'static str,
        large: bool,
        cx: &Context<Self>,
    ) -> Div {
        let binding = self.display_binding(readouts::Scope::Quick);
        let state = self.state_at(t, binding);
        let details = match t {
            Wifi => Some(Panel::Network),
            Bluetooth => Some(Panel::Bluetooth),
            _ => None,
        };
        let enabled = state == Some(true);
        let size = (m.unit * 0.58).round();
        let busy = self.hardware.busy == Some(t);
        let detail = if busy {
            "正在切换…"
        } else {
            match state {
                Some(true) if t == Wifi && self.hardware.wireless_profile => {
                    self.hardware.network.as_str()
                }
                Some(true) => "已开启",
                Some(false) => "已关闭",
                None => "不可用",
            }
        };
        let interactive = state.is_some() && self.hardware.busy.is_none() && !self.radio_locked(t);
        let control = div()
            .id(("signal", t as usize))
            .flex_none()
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .size(px(size))
            .bg(if enabled {
                rgb(0xffffff)
            } else {
                theme::wash_strong()
            })
            .text_color(if enabled {
                active_color(t)
            } else {
                theme::text()
            })
            .opacity(if state.is_none() || busy { 0.46 } else { 1. })
            .when(interactive, |b| {
                b.cursor_pointer()
                    .hover(|h| h.opacity(0.86))
                    .active(|a| a.opacity(0.66))
                    .on_click(cx.listener(move |d, _, _, cx| d.toggle_at(t, binding, cx)))
            })
            .child(symbol(code, size * 0.51));
        let label = div()
            .id(("radio-description", t as usize))
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .justify_center()
            .pr(px(7.))
            .when(large, |v| {
                v.h_auto().flex_none().w_full().items_center().pr_0()
            })
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .truncate()
                    .child(match t {
                        Dark => "深色模式",
                        Mic => "麦克风",
                        Mute => "静音",
                        _ => t.name(),
                    }),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.))
                    .opacity(0.74)
                    .truncate()
                    .child(detail.to_owned()),
            )
            .when(details.is_some() || interactive, |v| {
                v.cursor_pointer()
                    .hover(|h| h.opacity(0.77))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if t == Quiet {
                            d.dispatch(Action::Page(Page::Focus), w, cx)
                        } else if let Some(panel) = details {
                            d.show(panel, w, cx)
                        } else {
                            d.toggle_at(t, binding, cx)
                        }
                    }))
            });
        m.tile()
            .when(large, |v| {
                v.h(px(m.half()))
                    .rounded(px(m.unit * 0.46))
                    .flex_col()
                    .justify_center()
                    .pr(px((m.unit - size) * 0.5))
            })
            .flex()
            .items_center()
            .gap(px(9.))
            .pl(px((m.unit - size) * 0.5))
            .child(control)
            .child(label)
    }

    fn quick_disc(&self, m: Metrics, t: Toggle, code: &'static str, cx: &Context<Self>) -> Div {
        let binding = self.display_binding(readouts::Scope::Quick);
        let state = self.state_at(t, binding);
        let active = state == Some(true);
        let muted = state.is_none() || self.hardware.busy == Some(t);
        let status = match state {
            None => "不可用",
            Some(false) => "已关闭",
            Some(true) => "已开启",
        };
        glass::control(m.unit * 0.5)
            .size(px(m.unit))
            .flex_none()
            .child(
                div()
                    .id(("quickdisc", t as usize))
                    .rounded_full()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(active, |b| {
                        b.bg(rgba(0xffffffed)).text_color(active_color(t))
                    })
                    .tooltip(move |_, cx| {
                        cx.new(|_| glass::Tip(format!("{} · {status}", t.name())))
                            .into()
                    })
                    .when(state.is_some() && self.hardware.busy.is_none(), |d| {
                        d.cursor_pointer()
                            .hover(move |s| {
                                if active {
                                    s.bg(rgb(0xffffff))
                                } else {
                                    s.bg(theme::wash_strong())
                                }
                            })
                            .active(|s| s.opacity(0.66))
                            .on_click(cx.listener(move |d, _, _, cx| d.toggle_at(t, binding, cx)))
                    })
                    .child(symbol(code, 25.).opacity(if muted { 0.45 } else { 1. })),
            )
    }

    fn quick_screens(&self, cx: &Context<Self>) -> Div {
        let mut group = div()
            .flex()
            .items_center()
            .rounded_full()
            .bg(theme::wash_strong())
            .p(px(2.));
        let Some(binding) = self.display_binding(readouts::Scope::Quick) else {
            return group;
        };
        let Some(index) = self
            .monitors
            .iter()
            .position(|m| m.screen.device == binding.device)
        else {
            return group;
        };
        let total = self.monitors.len();
        let compact = total > 3;
        for (i, monitor) in self.monitors.iter().enumerate() {
            if compact && i != (index + 1) % total {
                continue;
            }
            let target = monitor.screen.device;
            let active = index == i;
            let title = format!("显示器 {} · {}", i + 1, monitor.label);
            let caption = if compact {
                format!("{} / {}  ›", index + 1, total)
            } else {
                (i + 1).to_string()
            };
            group = group.child(
                div()
                    .id(("quick-screen", i))
                    .h(px(19.))
                    .w(px(if compact { 66. } else { 26. }))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .text_size(px(11.5))
                    .font_weight(FontWeight::SEMIBOLD)
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(title.clone())).into())
                    .when(active, |b| b.bg(rgb(0xffffff)).text_color(rgb(0x20222a)))
                    .when(!active, |b| {
                        b.cursor_pointer()
                            .hover(|h| h.bg(theme::wash_strong()))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if binding.current(d) {
                                    d.select_quick_display(target, cx);
                                }
                            }))
                    })
                    .child(caption),
            );
        }
        group
    }

    fn quick_level(&self, m: Metrics, s: Setting, cx: &Context<Self>) -> Div {
        let volume = s == Setting::Volume;
        let name = if volume { "声音" } else { "显示器" };
        let value = self.slider_for(s, readouts::Scope::Quick);
        let muted = volume && self.state(Mute) == Some(true);
        let link = if volume {
            Action::Panel(Panel::Audio)
        } else {
            Action::Page(Display)
        };
        let label = div()
            .id(("quick-level-title", s as usize))
            .cursor_pointer()
            .flex_1()
            .flex()
            .items_center()
            .gap(px(6.))
            .text_size(px(13.))
            .line_height(px(17.))
            .hover(|h| h.opacity(0.78))
            .on_click(cx.listener(move |d, _, w, cx| d.dispatch(link.clone(), w, cx)))
            .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
            .when_some(value, |h, n| {
                h.child(
                    div()
                        .flex_1()
                        .text_size(px(11.5))
                        .opacity(0.73)
                        .child(if muted {
                            "已静音".to_owned()
                        } else {
                            format!("{n}%")
                        }),
                )
            })
            .when(value.is_none(), |h| h.child(div().flex_1()))
            .when(volume, |h| h.child(symbol("\u{e7f5}", 16.)))
            .when(!volume, |h| {
                h.child(glyph(Icon::ChevronRight, 13., theme::text()))
            });
        let mut tile = m
            .tile()
            .w(px(m.width()))
            .flex()
            .flex_col()
            .justify_center()
            .px(px(m.unit * 0.34))
            .gap(px((m.unit - 56.) * 0.18))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(label)
                    .when(!volume && self.monitors.len() > 1, |h| {
                        h.child(self.quick_screens(cx))
                    }),
            );
        if let Some(n) = value {
            let left = div()
                .id(("quick-low", s as usize))
                .size(px(22.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .when(volume, |b| {
                    b.cursor_pointer()
                        .hover(|h| h.bg(theme::wash_strong()))
                        .on_click(cx.listener(|d, _, _, cx| d.toggle(Mute, cx)))
                        .child(symbol(
                            if muted || n == 0 {
                                "\u{e74f}"
                            } else {
                                "\u{e993}"
                            },
                            15.,
                        ))
                })
                .when(!volume, |b| b.child(glyph(Icon::Sun, 15., theme::text())));
            tile = tile.child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .mx(px(-3.))
                    .child(left)
                    .child(self.quick_channel(s, n, cx))
                    .child(glyph(
                        if volume { Icon::Volume } else { Icon::Sun },
                        21.,
                        theme::text(),
                    )),
            );
        } else {
            tile = tile.child(
                div()
                    .truncate()
                    .opacity(0.72)
                    .text_size(px(12.))
                    .h(px(28.))
                    .line_height(px(28.))
                    .child(if volume {
                        "当前音频设备不可用"
                    } else if self.reading_brightness(readouts::Scope::Quick) {
                        "正在读取显示器…"
                    } else {
                        "未收到显示器响应"
                    }),
            );
        }
        tile
    }

    fn quick_tile(&self, m: Metrics, slot: Slot, cx: &Context<Self>) -> Div {
        let key = slot.control;
        let action = match key {
            Control::Media => return self.quick_media(m.half(), cx),
            Control::Brightness => return self.quick_level(m, Setting::Brightness, cx),
            Control::Volume => return self.quick_level(m, Setting::Volume, cx),
            Control::Displays => Action::Page(Display),
            Control::Notifications => Action::Panel(Panel::Notices),
            Control::Tray => Action::Panel(Panel::Tray),
            Control::Launchpad => Action::Panel(Panel::Launch),
            Control::Island => Action::Panel(Panel::Island),
            Control::Search => Action::Panel(Panel::Search),
            _ => {
                let t = key.toggle().expect("switch");
                let code = if t == Mic && self.state(t) == Some(true) {
                    "\u{ec54}"
                } else {
                    key.icon()
                };
                if slot.size == TileSize::Small {
                    return self.quick_disc(m, t, code, cx);
                }
                return self.quick_radio(m, t, code, slot.size == TileSize::Large, cx);
            }
        };
        glass::control(m.unit * 0.5)
            .size(px(m.unit))
            .flex_none()
            .child(
                div()
                    .id(("quick-page", key as usize))
                    .size_full()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|h| h.bg(theme::wash()))
                    .active(|a| a.bg(theme::wash_strong()))
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(key.caption().into())).into())
                    .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                    .child(if key == Control::Displays {
                        glyph(Icon::KfDesktop, 25., theme::text()).into_any_element()
                    } else {
                        symbol(key.icon(), 23.).into_any_element()
                    }),
            )
    }

    pub fn quick(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        if let Some(editor) = &self.quick_editor {
            return self.control_editor(editor, w, cx);
        }
        let grid = Grid::read(self.layout.quick_controls.as_deref());
        let m = Metrics::fit(self.screen, grid.rows);
        let mut tiles = div()
            .relative()
            .w(px(m.width()))
            .h(px(m.span(grid.rows)))
            .flex_none();
        for cell in &grid.cells {
            let [cols, rows] = cell.slot.size.span();
            tiles = tiles.child(
                div()
                    .absolute()
                    .left(px(m.at(cell.x)))
                    .top(px(m.at(cell.y)))
                    .w(px(m.span(cols)))
                    .h(px(m.span(rows)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|d, _, w, cx| {
                            cx.stop_propagation();
                            d.edit_controls(w);
                        }),
                    )
                    .child(self.quick_tile(m, cell.slot, cx)),
            );
        }
        let mut footer = div()
            .flex()
            .items_center()
            .h(px(40.))
            .gap(px(m.gap))
            .flex_none()
            .child(
                glass::control(20.)
                    .h_full()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .px(px(11.))
                    .gap(px(6.))
                    .child(symbol("\u{e83e}", 16.))
                    .child(div().text_size(px(12.)).truncate().child(system::power())),
            )
            .child(
                glass::control(20.).h_full().flex_none().child(
                    div()
                        .id("edit-controls")
                        .rounded_full()
                        .h_full()
                        .px(px(12.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .text_size(px(12.))
                        .font_weight(FontWeight::MEDIUM)
                        .hover(|s| s.bg(theme::wash_strong()))
                        .active(|s| s.opacity(0.65))
                        .on_click(cx.listener(|d, _, w, _| d.edit_controls(w)))
                        .child("编辑控制"),
                ),
            );
        for (n, (icon, name, action)) in [
            ("\u{e713}", "设置", Action::Page(General)),
            ("\u{e7e8}", "电源", Action::Panel(Panel::PowerMenu)),
        ]
        .into_iter()
        .enumerate()
        {
            footer = footer.child(
                glass::control(20.).size(px(40.)).flex_none().child(
                    div()
                        .id(("quick-footer", n))
                        .size_full()
                        .rounded_full()
                        .flex()
                        .items_center()
                        .justify_center()
                        .tooltip(move |_, cx| cx.new(|_| glass::Tip(name.into())).into())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .active(|a| a.opacity(0.7))
                        .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                        .child(symbol(icon, 18.)),
                ),
            );
        }
        let group = div()
            .relative()
            .flex()
            .flex_col()
            .gap(px(m.gap))
            .w(px(m.width()))
            .text_color(theme::text())
            .when(grid.rows > 0, |g| g.child(tiles))
            .child(footer);
        let controls = div()
            .id("control-center")
            .absolute()
            .top(px(33.))
            .right(px(2.))
            .px(px(12.))
            .pt(px(8.))
            .pb(px(14.))
            .max_h(px((self.screen[1] - 33.).max(230.)))
            .overflow_y_scroll()
            .child(group)
            .map(|d| {
                let t = motion::enter("quick-enter", 215, w, cx);
                let k = motion::curve(t, 0.17, 0.86, 0.25, 1.);
                d.opacity(k).top(px(20. + 13. * k))
            });
        div()
            .absolute()
            .inset_0()
            .child(glass::control_backdrop(m.width(), m.at(grid.rows) + 40., w))
            .child(controls)
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::Metrics;
    #[test]
    fn controls_align_without_cropping_at_display_scalings() {
        for height in [501., 540., 576., 600., 720., 768., 840., 2160.] {
            let m = Metrics::fit([448., height], 6);
            assert_eq!(m.half() * 2. + m.gap, m.width());
            assert!(41. + 6. * m.unit + 6. * m.gap + 40. + 14. <= height);
            assert!(m.width() + 26. <= 448.);
        }
    }
}
