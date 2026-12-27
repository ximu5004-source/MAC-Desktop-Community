use super::*;
mod placement;
use crate::display::Mode;

fn orient(modes: &mut [Mode], orientation: u32) {
    for mode in modes.iter_mut() {
        *mode = mode.rotated(orientation);
    }
    modes.sort_unstable();
}

fn select_modes(mut modes: Vec<Mode>, selected: Mode) -> Vec<Mode> {
    modes.retain(|mode| mode.device == selected.device);
    if modes.is_empty() {
        modes.push(selected);
    }
    if modes[0].orientation != selected.orientation {
        orient(&mut modes, selected.orientation);
    }
    modes
}

fn resolutions(modes: &[Mode], current: Mode) -> Vec<Mode> {
    let mut choices: Vec<Mode> = Vec::new();
    for &m in modes {
        if let Some(previous) = choices.last_mut()
            && (m.width, m.height) == (previous.width, previous.height)
        {
            if m.hz.abs_diff(current.hz) < previous.hz.abs_diff(current.hz) {
                *previous = m;
            }
        } else {
            choices.push(m);
        }
    }
    choices
}

impl Desktop {
    pub(crate) fn monitor_mode_changed(&self) -> bool {
        let active = self.hardware.active_mode;
        display::selected_device(&self.monitors, active.or(self.chosen).map(|m| m.device))
            .and_then(Mode::active)
            .is_some_and(|mode| Some(mode) != active)
    }

    pub(crate) fn sync_monitor(&mut self, cx: &mut Context<Self>) {
        let current = display::selected_device(&self.monitors, self.chosen.map(|m| m.device))
            .and_then(Mode::active)
            .or_else(Mode::current);
        self.set_active_mode(current, cx);
    }

    fn set_active_mode(&mut self, current: Option<Mode>, cx: &mut Context<Self>) {
        self.chosen = current;
        self.hardware.active_mode = current;
        if let Some(selected) = current {
            self.modes = select_modes(std::mem::take(&mut self.modes), selected);
            self.load_modes(cx);
        } else {
            self.modes.clear();
        }
    }

    // EnumDisplaySettings walks an indexed, driver-backed list. Keep a single
    // read active, and never let its result change the user's pending selection.
    fn load_modes(&mut self, cx: &mut Context<Self>) {
        let Some(mode) = self.hardware.active_mode else {
            return;
        };
        if !self.hardware.mode_poll.begin(true) {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let (modes, elapsed) = cx
                .background_spawn(async move {
                    let started = std::time::Instant::now();
                    (mode.options(), started.elapsed())
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                let again = d.hardware.mode_poll.end();
                if let Some(selected) = d.chosen
                    && d.hardware.active_mode == Some(mode)
                    && selected.device == mode.device
                {
                    diagnostics::state(
                        "display.modes",
                        format_args!("choices={} elapsed_ms={}", modes.len(), elapsed.as_millis()),
                        false,
                    );
                    d.modes = select_modes(modes, selected);
                    if d.visible_settings_page(cx) == Some(Page::Display)
                        || matches!(
                            d.details.pane,
                            Some(detail::Pane::Scale | detail::Pane::Refresh)
                        )
                    {
                        cx.emit(crate::Redraw::Settings);
                    }
                }
                if again {
                    d.load_modes(cx);
                }
            });
        })
        .detach();
    }

    pub(crate) fn choose_mode(&mut self, mode: Mode) {
        if self.trial.is_none()
            && let Some(previous) = self.chosen
            && previous.device == mode.device
        {
            if previous.orientation != mode.orientation {
                orient(&mut self.modes, mode.orientation);
            }
            self.chosen = Some(mode);
        }
    }

    pub(super) fn monitor(&self, width: f32, ratio: f32) -> Div {
        let (width, height) = if ratio < 1.0 {
            (width * ratio.max(0.32) * 0.8, width * 0.8)
        } else {
            (width, (width / ratio).clamp(width * 0.32, width))
        };
        div()
            .flex()
            .flex_col()
            .items_center()
            .child(
                div()
                    .w(px(width))
                    .h(px(height))
                    .rounded(px(width * 0.055))
                    .overflow_hidden()
                    .p(px(width * 0.028))
                    .bg(rgb(0x121316))
                    .child(
                        div()
                            .size_full()
                            .rounded(px(width * 0.028))
                            .overflow_hidden()
                            .child(
                                img(self.wallpaper.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    ),
            )
            .child(
                div()
                    .w(px(width * 0.16))
                    .h(px(width * 0.075))
                    .bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(0x858993), 0.),
                        linear_color_stop(rgb(0xc6cad3), 1.),
                    )),
            )
            .child(
                div()
                    .w(px(width * 0.33))
                    .h(px(2.))
                    .rounded_full()
                    .bg(rgb(0xc9cdd3)),
            )
    }

    pub(crate) fn select_monitor(&mut self, device: display::Device, cx: &mut Context<Self>) {
        if self.trial.is_some() || self.details.applying {
            return;
        }
        if let Some(mode) = Mode::active(device) {
            self.set_active_mode(Some(mode), cx);
            self.refresh_display_controls(cx);
        } else {
            self.sync_monitor(cx);
            self.refresh_display_controls(cx);
            self.report("显示器已断开，请重新选择");
            cx.emit(crate::Redraw::Overlay);
        }
        if self.details.pane.is_some() {
            self.load_detail(cx)
        }
        cx.emit(crate::Redraw::Settings);
    }

    fn monitor_picker(&self, current: Mode, cx: &Context<Self>) -> Div {
        let planned = self.hardware.screen_plan.as_ref();
        let screens: Vec<_> = planned
            .map(|p| p.screens.clone())
            .unwrap_or_else(|| self.monitors.iter().map(|m| m.screen).collect());
        let host = display::desktop_monitor(&self.monitors, self.layout.desktop_display.as_deref());
        let mut diagram = div().relative().w(px(328.)).h(px(112.)).flex_none();
        let mut list = settings_group();
        for (i, (monitor, [x, y, w, h])) in self
            .monitors
            .iter()
            .zip(display::diagram(&screens, 328., 112.))
            .enumerate()
        {
            let s = screens[i];
            let active = s.device == current.device;
            let device = s.device;
            let label = if monitor.copies > 1 {
                "镜像显示"
            } else if s.primary {
                "主显示器"
            } else {
                "扩展显示器"
            };
            let select = cx.listener(move |d, _, _, cx| d.select_monitor(device, cx));
            diagram = diagram.child(
                div()
                    .id(("screen-map", i))
                    .absolute()
                    .left(px(x + 1.))
                    .top(px(y + 1.))
                    .w(px((w - 2.).max(1.)))
                    .h(px((h - 2.).max(1.)))
                    .cursor_pointer()
                    .rounded(px(8.))
                    .p(px(2.))
                    .border_2()
                    .border_color(if active {
                        theme::signal()
                    } else {
                        theme::line()
                    })
                    .hover(|v| v.border_color(theme::signal()))
                    .on_click(select)
                    .child(
                        div()
                            .relative()
                            .size_full()
                            .rounded(px(5.))
                            .overflow_hidden()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(self.wallpaper.clone())
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            )
                            .child(div().absolute().inset_0().bg(if active {
                                rgba(0x06132332)
                            } else {
                                rgba(0x07152877)
                            }))
                            .when(s.primary, |d| {
                                d.child(
                                    div()
                                        .absolute()
                                        .top_0()
                                        .left_0()
                                        .right_0()
                                        .h(px(4.))
                                        .bg(rgba(0xffffffdf)),
                                )
                            })
                            .child(
                                div()
                                    .rounded_full()
                                    .size(px(26.))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .bg(rgba(0x10182685))
                                    .text_color(rgb(0xffffff))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child((i + 1).to_string()),
                            ),
                    ),
            );
            let info = format!(
                "{}  ·  {} × {}  ·  {}%",
                label,
                s.width,
                s.height,
                (100. * s.scale()).round() as u32
            );
            list = list.child(
                div()
                    .id(("screen-list", i))
                    .relative()
                    .flex()
                    .items_center()
                    .px(px(14.))
                    .py(px(9.))
                    .gap(px(11.))
                    .cursor_pointer()
                    .hover(|v| v.bg(theme::wash()))
                    .on_click(cx.listener(move |d, _, _, cx| d.select_monitor(device, cx)))
                    .child(row_separator())
                    .child(
                        div()
                            .flex_none()
                            .rounded_full()
                            .size(px(25.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if active {
                                theme::signal()
                            } else {
                                theme::wash_strong()
                            })
                            .when(active, |v| v.text_color(rgb(0xffffff)))
                            .child((i + 1).to_string()),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(monitor.label.clone()),
                            )
                            .child(sub(info)),
                    )
                    .when(active, |d| {
                        d.child(div().text_color(theme::signal()).child("✓"))
                    }),
            );
        }
        if let Some(projection) = self.projection_choice(current, cx) {
            list = list.child(projection);
        }
        if self.monitors.len() > 1 || self.layout.desktop_display.is_some() {
            let selected = self
                .monitors
                .iter()
                .find(|m| m.screen.device == current.device);
            let host_number = self
                .monitors
                .iter()
                .position(|m| Some(m.screen) == host)
                .unwrap_or(0)
                + 1;
            let mut choices = div()
                .flex()
                .gap(px(6.))
                .items_center()
                .child(sub(format!("显示器 {host_number}")));
            if let Some(m) = selected.filter(|m| Some(m.screen) != host) {
                let key = m.key.clone();
                choices = choices.child(Button::new("move-desktop", "移至所选屏幕").on_click(
                    cx.listener(move |d, _, _, cx| {
                        d.layout.desktop_display = Some(key.clone());
                        d.save();
                        cx.notify();
                    }),
                ));
            }
            if self.layout.desktop_display.is_some() {
                choices = choices.child(Button::new("follow-primary", "跟随主屏").on_click(
                    cx.listener(|d, _, _, cx| {
                        d.layout.desktop_display = None;
                        d.save();
                        cx.notify();
                    }),
                ));
            }
            list = list.child(row("桌面图标与小组件", choices));
        }
        div()
            .flex_none()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .child(section("多显示器"))
                    .child(self.arrangement_button(current, cx)),
            )
            .child(div().flex().justify_center().py(px(4.)).child(diagram))
            .when_some(planned, |v, plan| {
                v.child(self.arrange_rows(plan, current.device, cx))
                    .child(sub(
                        "点选屏幕调整位置。预览后如未确认，15 秒后恢复原有排列。",
                    ))
            })
            .when(planned.is_none(), |v| v.child(list))
            .when(self.monitors.len() > 1 && planned.is_none(), |v| {
                v.child(sub("点选屏幕以调整显示设置。每块扩展屏都显示顶栏和 Dock。"))
            })
    }
    pub fn monitor_preview(&self, cx: &Context<Self>) -> Div {
        let mut content = div().flex_none().flex().flex_col().gap(px(14.));
        let Some(current) = self.chosen else {
            return content.child(row("主显示器", sub("未检测到活动显示器")));
        };
        let actual = self.hardware.active_mode;
        let changed = actual != Some(current);
        let choices = resolutions(&self.modes, current);
        let index = choices
            .iter()
            .position(|m| (m.width, m.height) == (current.width, current.height))
            .unwrap_or(0);
        let range = choices.len().min(5);
        let first = index.saturating_sub(2).min(choices.len() - range);
        let mut strip = div()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(5.))
            .px(px(10.))
            .py(px(10.));
        let arrow =
            |next: bool| {
                let to = if next {
                    first + range
                } else {
                    first.saturating_sub(1)
                };
                let enabled = if next { to < choices.len() } else { first != 0 };
                let target = choices.get(to).copied().unwrap_or(current);
                div()
                    .id(("resolution-step", next as usize))
                    .size(px(24.))
                    .flex_none()
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(20.))
                    .when(enabled, |d| {
                        d.cursor_pointer()
                            .bg(theme::wash_strong())
                            .hover(|s| s.bg(theme::line()))
                            .on_click(cx.listener(move |d, _, w, cx| {
                                d.dispatch(Action::Choose(target), w, cx)
                            }))
                    })
                    .when(!enabled, |d| d.opacity(0.22))
                    .child(if next { "›" } else { "‹" })
            };
        strip = strip.child(arrow(false));
        for (i, &mode) in choices.iter().enumerate().skip(first).take(range) {
            let active = i == index;
            strip = strip.child(
                div()
                    .id(("monitor-mode", i))
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .py(px(7.))
                    .gap(px(6.))
                    .items_center()
                    .rounded(px(10.))
                    .cursor_pointer()
                    .when(active, |d| d.bg(theme::wash_strong()))
                    .when(!active, |d| d.hover(|s| s.bg(theme::wash())))
                    .on_click(
                        cx.listener(move |d, _, w, cx| d.dispatch(Action::Choose(mode), w, cx)),
                    )
                    .child(
                        div()
                            .rounded(px(6.))
                            .p(px(3.))
                            .border_2()
                            .border_color(if active {
                                theme::signal()
                            } else {
                                rgba(0x00000000)
                            })
                            .child(self.monitor(58., mode.width as f32 / mode.height as f32)),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .font_weight(if active {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::NORMAL
                            })
                            .child(format!("{} × {}", mode.width, mode.height)),
                    ),
            );
        }
        strip = strip.child(arrow(true));
        let rates = self
            .modes
            .iter()
            .filter(|m| (m.width, m.height) == (current.width, current.height));
        let mut hz = div()
            .flex()
            .flex_wrap()
            .justify_end()
            .gap(px(4.))
            .max_w(px(412.));
        for &mode in rates {
            let active = mode == current;
            hz = hz.child(
                div()
                    .id(("rate", mode.hz as usize))
                    .cursor_pointer()
                    .rounded(px(7.))
                    .px(px(8.))
                    .py(px(5.))
                    .text_size(px(12.))
                    .when(active, |d| d.bg(theme::signal()).text_color(rgb(0xffffff)))
                    .when(!active, |d| {
                        d.bg(theme::wash()).hover(|s| s.bg(theme::wash_strong()))
                    })
                    .on_click(
                        cx.listener(move |d, _, w, cx| d.dispatch(Action::Choose(mode), w, cx)),
                    )
                    .child(format!("{} Hz", mode.hz)),
            );
        }
        if self.details.pane.is_none() {
            content = content.child(self.monitor_picker(current, cx));
            if self.hardware.screen_plan.is_some() {
                return content;
            }
        }
        content = content
            .child(section("分辨率与刷新率"))
            .child(settings_group().child(strip).child(row("刷新率", hz)));
        if self.details.pane == Some(detail::Pane::Scale) {
            let mut direction = div().flex().flex_wrap().gap(px(4.));
            for (i, label) in ["横向", "纵向", "横向翻转", "纵向翻转"]
                .into_iter()
                .enumerate()
            {
                let mode = current.rotated(i as u32);
                let mut button = Button::new(("orientation", i), label);
                if mode == current {
                    button = button.variant(ButtonVariant::Primary);
                }
                direction = direction.child(button.on_click(
                    cx.listener(move |d, _, w, cx| d.dispatch(Action::Choose(mode), w, cx)),
                ));
            }
            content = content.child(settings_group().child(row("方向", direction)));
        }
        if changed {
            content = content.child(
                div()
                    .flex()
                    .flex_wrap()
                    .items_center()
                    .gap(px(9.))
                    .justify_end()
                    .child(sub("预览 15 秒，未确认时自动恢复"))
                    .when_some(actual, |s, m| s.child(cmd("还原", Action::Choose(m), cx)))
                    .child(
                        cmd("应用显示设置", Action::TestDisplay, cx)
                            .variant(ButtonVariant::Primary),
                    ),
            );
        }
        content
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, resolutions};
    #[test]
    fn mode_lists_follow_the_selected_device_and_pending_rotation() {
        let wide = Mode {
            device: [1; 32],
            width: 1920,
            height: 1080,
            orientation: 0,
            hz: 60,
        };
        let tall = wide.rotated(1);
        let other = Mode {
            device: [2; 32],
            ..wide
        };
        let pending = super::select_modes(vec![other, wide, Mode { hz: 120, ..wide }], tall);
        assert_eq!(pending, [tall, Mode { hz: 120, ..tall }]);
        assert_eq!(super::select_modes(pending, other), [other]);
        assert_eq!(super::select_modes(Vec::new(), wide), [wide]);
    }

    #[test]
    fn each_resolution_uses_the_nearest_available_refresh_rate() {
        let mode = |width, hz| Mode {
            width,
            height: 1080,
            hz,
            device: [0; 32],
            orientation: 0,
        };
        let modes = [
            mode(1280, 30),
            mode(1280, 60),
            mode(1920, 60),
            mode(1920, 75),
        ];
        assert_eq!(resolutions(&modes, modes[3]), [modes[1], modes[3]]);
        assert!(resolutions(&[], modes[0]).is_empty());
    }
}
