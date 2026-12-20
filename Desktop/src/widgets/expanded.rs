use super::*;

#[derive(Clone, Copy)]
pub(super) struct Transition {
    start: Instant,
    pub(super) presented: bool,
    from: f32,
    closing: bool,
    duration: Duration,
}
impl Transition {
    fn open(panel: Panel) -> Self {
        Self {
            start: Instant::now(),
            presented: false,
            from: 0.,
            closing: false,
            duration: Duration::from_millis(if panel == Panel::City { 420 } else { 300 }),
        }
    }
    fn progress(&self) -> f32 {
        if !self.presented && !self.closing {
            return 0.;
        }
        let t = (self.start.elapsed().as_secs_f32() / self.duration.as_secs_f32()).min(1.);
        if self.closing {
            self.from * (1. - t)
        } else {
            t
        }
    }
}
impl State {
    pub(crate) fn begin_card(&mut self, panel: Panel) {
        self.transition =
            matches!(panel, Panel::City | Panel::Calendar).then(|| Transition::open(panel));
    }
    pub(crate) fn card_closing(&self) -> bool {
        self.transition.is_some_and(|m| m.closing)
    }
}

fn calendar_bounds([sw, sh]: [f32; 2], [x, y, w, h]: [f32; 4], t: f32) -> [f32; 4] {
    let target_w = (w * 2.).min(sw - 2. * placement::EDGE).max(w);
    let target_h = (h * 2.).min(sh - placement::TOP - 8.).max(h);
    let left = placement::EDGE + x;
    let top = placement::TOP + y;
    let blend = |a: f32, b: f32| a + (b - a) * t;
    [
        blend(
            left,
            left.min(sw - placement::EDGE - target_w)
                .max(placement::EDGE),
        ),
        blend(top, top.min(sh - 8. - target_h).max(placement::TOP)),
        blend(w, target_w),
        blend(h, target_h),
    ]
}

fn flip(t: f32) -> (bool, f32) {
    let phase = 0.5 - 0.5 * (t * std::f32::consts::PI).cos();
    let projection = (std::f32::consts::PI * phase).cos();
    (phase >= 0.5, projection.abs())
}

fn face_pose(back: bool, projected: f32, width: f32) -> (f32, f32) {
    let depth = (1. - projected * projected).max(0.).sqrt();
    let width = width.max(1.);
    (
        projected.max(2. / width),
        if back { -depth } else { depth } / (width * 4.),
    )
}

impl Desktop {
    pub(crate) fn close_card(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        let Some(mut anim) = self.widgets.transition else {
            return false;
        };
        if anim.closing {
            return true;
        }
        let Some(window) = w.window_handle().downcast::<Self>() else {
            return false;
        };
        anim.from = anim.progress();
        anim.closing = true;
        anim.start = Instant::now();
        anim.duration = anim.duration.mul_f32((anim.from * 0.86).max(0.05));
        self.widgets.transition = Some(anim);
        self.widgets.ticket = self.widgets.ticket.wrapping_add(1);
        let panel = self.panel;
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(anim.duration).await;
            let _ = window.update(cx, |d, w, cx| {
                if d.panel == panel
                    && d.widgets
                        .transition
                        .is_some_and(|a| a.start == anim.start && a.closing)
                {
                    d.widgets.transition = None;
                    d.show(Panel::Home, w, cx);
                }
            });
        })
        .detach();
        cx.notify();
        true
    }
    pub(super) fn expanded_card(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if let Some(m) = self.widgets.transition.as_mut()
            && !m.presented
            && !m.closing
            && (self.preview || native::popup_ready())
        {
            m.start = Instant::now();
            m.presented = true;
            cx.notify();
        }
        let t = self.widgets.transition.map_or(1., |m| m.progress());
        // Let the board paint the stationary face before hiding the popup HWND.
        if !self.preview
            && t <= 0.09
            && let Some(m) = self.widgets.transition.as_mut()
            && m.closing
            && m.presented
        {
            m.presented = false;
            cx.notify();
        }
        if t > 0. && t < 1. || t == 0. && !self.widgets.card_closing() {
            w.on_next_frame(|w, _| w.refresh());
        }
        if self.panel == Panel::Calendar {
            let k = motion::curve(t, 0.24, 0.84, 0.24, 1.);
            let anchor = self.editor_anchor("calendar");
            let [left, top, width, height] = calendar_bounds(self.widget_screen(), anchor, k);
            let wide = anchor[2] > SIDE;
            let mut panel = glass::panel(RADIUS)
                .absolute()
                .occlude()
                .left(px(left))
                .top(px(top))
                .w(px(width))
                .h(px(height))
                .shadow_lg()
                .overflow_hidden()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                );
            if k < 0.60 {
                panel = panel.child(
                    div()
                        .absolute()
                        .left(px((width - anchor[2]) * 0.5))
                        .top(px((height - SIDE) * 0.5))
                        .w(px(anchor[2]))
                        .h(px(SIDE))
                        .opacity((1. - k / 0.60).max(0.))
                        .child(self.widget_content("calendar", wide, false, cx)),
                );
            }
            if k > 0.18 {
                panel = panel.child(
                    div()
                        .absolute()
                        .inset_0()
                        .p(px(15.))
                        .opacity(((k - 0.18) / 0.65).min(1.))
                        .child(self.large_month(width, height, cx)),
                );
            }
            return panel.into_any_element();
        }
        let [x, y, width, height] = self.editor_anchor("weather");
        let (back, projected) = flip(t);
        let moving = t > 0. && t < 1.;
        let face = if back {
            self.city_face(width > SIDE, t, w, cx)
        } else {
            self.widget_content("weather", width > SIDE, true, cx)
        };
        let mut frame = div()
            .absolute()
            .occlude()
            .left(px(placement::EDGE + x))
            .top(px(placement::TOP + y))
            .w(px(width))
            .h(px(height))
            .rounded(px(RADIUS))
            .overflow_hidden()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(face);
        if moving {
            let shine = (1. - projected) * 0.38;
            let raw = self.main_handle;
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .rounded(px(RADIUS))
                    .bg(linear_gradient(
                        if back { 90. } else { 270. },
                        linear_color_stop(rgba(0x13294aef).opacity(shine), 0.),
                        linear_color_stop(rgba(0xe8f6ffbb).opacity(shine), 1.),
                    ))
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, _| {
                                let scale = w.scale_factor();
                                let rect = [b.left(), b.top(), b.size.width, b.size.height]
                                    .map(|v| f32::from(v) * scale);
                                let (stretch, perspective) = face_pose(back, projected, rect[2]);
                                gpui_windows::project_clipped_layer(
                                    raw,
                                    rect,
                                    stretch,
                                    perspective,
                                );
                            },
                        )
                        .absolute()
                        .inset_0(),
                    ),
            );
        }
        frame.into_any_element()
    }
    fn city_face(&self, wide: bool, progress: f32, w: &Window, cx: &Context<Self>) -> Div {
        let backing = if theme::is_dark() {
            rgba(0x282d38f5)
        } else {
            rgba(0xe4ecf6f5)
        };
        let finish = ((progress - 0.87) / 0.13).clamp(0., 1.);
        let background = if finish <= 0. {
            div().rounded(px(RADIUS)).bg(backing)
        } else {
            glass::panel(RADIUS).when(finish < 1., |d| {
                d.child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded(px(RADIUS))
                        .bg(backing.opacity(1. - finish)),
                )
            })
        };
        let mut face = background
            .size_full()
            .relative()
            .flex()
            .flex_col()
            .gap(px(6.))
            .p(px(if wide { 13. } else { 10. }));
        let cancel = div()
            .id("city-close")
            .size(px(23.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .cursor_pointer()
            .bg(theme::wash_strong())
            .hover(|d| d.bg(theme::signal_wash()))
            .child(glyph(Icon::Close, 13., theme::text_muted()))
            .on_click(cx.listener(|d, _, w, cx| d.show(Panel::Home, w, cx)));
        face = face.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .h(px(23.))
                .flex_none()
                .child(
                    div()
                        .text_size(px(15.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("天气地点"),
                )
                .child(cancel),
        );
        let search = self
            .search_field(w, cx)
            .h(px(32.))
            .rounded(px(11.))
            .min_w_0()
            .flex_1();
        face = face.child(
            div()
                .flex()
                .h(px(32.))
                .flex_none()
                .gap(px(6.))
                .items_center()
                .child(search)
                .when(wide, |d| d.child(cmd("搜索", A::Confirm, cx))),
        );
        if !self.widgets.places.is_empty() {
            let mut list = div()
                .id("city-options")
                .flex_1()
                .min_h_0()
                .overflow_y_scroll()
                .rounded(px(10.));
            for (i, p) in self.widgets.places.iter().enumerate() {
                list = list.child(
                    div()
                        .id(("city-item", i))
                        .flex()
                        .items_center()
                        .h(px(32.))
                        .gap(px(4.))
                        .px(px(7.))
                        .cursor_pointer()
                        .rounded(px(8.))
                        .hover(|s| s.bg(theme::signal_wash()))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(12.))
                                .child(p.name.clone()),
                        )
                        .child(glyph(Icon::ChevronRight, 12., theme::text_muted()))
                        .on_click(cx.listener(move |d, _, w, cx| d.dispatch(A::Place(i), w, cx))),
                );
            }
            return face.child(list);
        }
        let current = self.layout.organizer.widgets["city"]
            .as_str()
            .and_then(|s| s.split(" · ").next())
            .unwrap_or_default();
        let msg = self.input_error.clone().unwrap_or_else(|| {
            if current.is_empty() {
                "输入地名，按回车确认".into()
            } else {
                format!("当前地点  {current}")
            }
        });
        face.child(
            div()
                .flex_1()
                .min_h_0()
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(12.))
                .text_color(theme::text_muted())
                .child(msg),
        )
        .when(!wide, |d| d.child(cmd("搜索", A::Confirm, cx)))
    }

    fn large_month(&self, width: f32, height: f32, cx: &Context<Self>) -> Div {
        use chrono::{Datelike, Local};
        let now = Local::now();
        let index = now.year() * 12 + now.month0() as i32 + self.widgets.month;
        let (year, month) = (index.div_euclid(12), index.rem_euclid(12) as u32 + 1);
        let mut page = div().flex().flex_col().size_full().gap(px(2.));
        page = page.child(
            div()
                .h(px(32.))
                .flex_none()
                .flex()
                .items_center()
                .justify_between()
                .child(
                    div()
                        .text_color(rgb(0xf5544a))
                        .text_size(px(16.))
                        .font_weight(FontWeight::BOLD)
                        .child(format!("{year}年{month}月")),
                )
                .child(
                    div()
                        .flex()
                        .gap(px(3.))
                        .child(cmd("‹", A::Month(-1), cx))
                        .child(cmd("今天", A::Month(0), cx))
                        .child(cmd("›", A::Month(1), cx)),
                ),
        );
        let weeks = widget_data::calendar(year, month);
        let height = ((height - 69.) / (weeks.len() + 1) as f32 - 2.).max(12.);
        let side = height.min((width - 30.) / 7.).min(38.);
        let slot = || {
            div()
                .flex()
                .flex_1()
                .items_center()
                .justify_center()
                .h(px(height))
        };
        let row = || div().flex().w_full().items_center();
        page = page.child(
            row().children(["一", "二", "三", "四", "五", "六", "日"].map(|s| {
                slot()
                    .text_size(px(12.))
                    .text_color(theme::text_muted())
                    .child(s)
            })),
        );
        for week in weeks {
            page = page.child(row().children(week.into_iter().enumerate().map(|(i, n)| {
                if n == 0 {
                    return slot();
                }
                let date = format!("{year:04}-{month:02}-{n:02}");
                let selected = self.layout.countdown.as_deref() == Some(&date);
                slot().child(
                    div()
                        .id(("calendar-day", n as usize))
                        .size(px(side))
                        .rounded_full()
                        .cursor_pointer()
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(15.))
                        .font_family("Segoe UI")
                        .when(i >= 5, |s| s.text_color(theme::text_muted()))
                        .hover(|s| s.bg(theme::signal_wash()))
                        .when(self.widgets.month == 0 && n == now.day() as u8, |d| {
                            d.bg(rgb(0xfa4b43)).text_color(rgb(0xffffff))
                        })
                        .when(selected, |d| d.border_2().border_color(theme::signal()))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.layout.countdown = Some(date.clone());
                            d.save();
                            cx.notify()
                        }))
                        .child(n.to_string()),
                )
            })));
        }
        page
    }
}

#[cfg(test)]
mod tests {
    use super::{calendar_bounds, face_pose, flip};
    #[test]
    fn card_projection_has_depth_and_keeps_both_faces_readable() {
        for width in [168., 350., 525., 700.] {
            for step in 0..=100 {
                let t = step as f32 / 100.;
                let (back, projected) = flip(t);
                let (scale, p) = face_pose(back, projected, width);
                let left = -width * 0.5;
                let right = -left;
                let x = |dx: f32| scale * dx / (1. + p * dx);
                assert_eq!(x(0.), 0.);
                assert!(x(right) - x(left) >= 1.99);
                assert!(1. + p * left >= 0.875 && 1. + p * right >= 0.875);
                if step == 0 || step == 100 {
                    assert_eq!((scale, p), (1., 0.));
                }
                if step == 40 {
                    assert!(p > 0.);
                }
                if step == 60 {
                    assert!(p < 0.);
                }
            }
        }
    }
    #[test]
    fn weather_turns_about_its_center() {
        assert_eq!(flip(0.), (false, 1.));
        assert!(flip(0.5).1 < 0.0001);
        assert_eq!(flip(1.), (true, 1.));
        assert!(!flip(0.25).0 && flip(0.75).0);
    }
    #[test]
    fn calendar_keeps_its_origin_unless_it_would_extend_offscreen() {
        let card = [0., 182., 168., 168.];
        assert_eq!(
            calendar_bounds([1920., 980.], card, 0.),
            [20., 235., 168., 168.]
        );
        assert_eq!(
            calendar_bounds([1920., 980.], card, 1.),
            [20., 235., 336., 336.]
        );
        assert_eq!(
            calendar_bounds([700., 445.], card, 1.),
            [20., 101., 336., 336.]
        );
    }
}
