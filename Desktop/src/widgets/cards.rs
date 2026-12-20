use super::*;
use chrono::{Datelike, Local, Timelike};

fn surface(tint: Tint) -> Div {
    let base = if theme::is_dark() { 0x15161a } else { 0xffffff };
    tint.backdrop(glass::panel(RADIUS), div().bg(rgb(base)))
        .size_full()
        .flex()
        .relative()
}
fn text_at(value: String, font: f32, x: f32, y: f32, ink: u32) -> Div {
    div()
        .absolute()
        .left(px(x - 14.))
        .top(px(y - 10.))
        .w(px(28.))
        .h(px(20.))
        .text_center()
        .font_family("Segoe UI")
        .text_size(px(font))
        .line_height(px(20.))
        .text_color(rgb(ink))
        .child(value)
}
fn day_name(index: usize) -> &'static str {
    ["一", "二", "三", "四", "五", "六", "日"][index]
}
pub(super) fn month_card(wide: bool, tint: Tint) -> Div {
    let now = Local::now();
    let weeks = widget_data::calendar(now.year(), now.month());
    let color = tint.accent(if theme::is_dark() { 0xff625a } else { 0xf43a36 });
    let row_h = if weeks.len() == 6 { 17. } else { 19. };
    let mut page = div()
        .size(px(SIDE))
        .flex_none()
        .p(px(12.))
        .flex()
        .flex_col()
        .justify_center()
        .child(
            div()
                .pl(px(3.))
                .h(px(22.))
                .text_size(px(14.))
                .line_height(px(20.))
                .font_weight(FontWeight::BOLD)
                .text_color(color)
                .child(format!("{}月", now.month())),
        );
    let cell = |index: usize| {
        div()
            .size(px(row_h))
            .flex()
            .items_center()
            .justify_center()
            .rounded_full()
            .font_family("Segoe UI")
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(11.5))
            .line_height(px(row_h))
            .when(index >= 5, |d| d.text_color(theme::text_muted()))
    };
    page = page.child(
        div()
            .flex()
            .justify_between()
            .children((0..7).map(|i| cell(i).text_size(px(10.5)).child(day_name(i)))),
    );
    for week in weeks {
        page = page.child(div().flex().justify_between().children(
            week.into_iter().enumerate().map(|(i, n)| {
                cell(i)
                    .when(n == now.day() as u8, |d| {
                        d.bg(color).text_color(tint.contrast())
                    })
                    .when(n != 0, |d| d.child(n.to_string()))
            }),
        ));
    }
    surface(tint)
        .items_center()
        .when(wide, |d| {
            d.child(
                div()
                    .flex_1()
                    .pl(px(22.))
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_color(color)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!(
                                "星期{}",
                                day_name(now.weekday().num_days_from_monday() as usize)
                            )),
                    )
                    .child(
                        div()
                            .font_family("Segoe UI")
                            .text_size(px(60.))
                            .line_height(px(69.))
                            .font_weight(FontWeight::LIGHT)
                            .child(now.day().to_string()),
                    )
                    .child(sub(format!("{}年{}月", now.year(), now.month()))),
            )
        })
        .child(page)
}

fn hands(w: &mut Window, b: Bounds<Pixels>, hour: f32, minute: f32, second: f32) {
    let center = b.center();
    let radial = |n: f32, r: f32| {
        let a = n * std::f32::consts::TAU;
        point(center.x + px(a.sin() * r), center.y - px(a.cos() * r))
    };
    for major in [false, true] {
        let mut path = PathBuilder::stroke(px(if major { 2.1 } else { 1. }));
        for i in 0..60 {
            if (i % 5 == 0) == major {
                let n = i as f32 / 60.;
                path.move_to(radial(n, 70.));
                path.line_to(radial(n, if major { 63. } else { 66. }));
            }
        }
        if let Ok(p) = path.build() {
            w.paint_path(p, rgb(if major { 0x25262c } else { 0x96979c }));
        }
    }
    for (n, start, end, width, color) in [
        (hour, -5., 37., 5.2, 0x111216),
        (minute, -6., 56., 3.7, 0x111216),
        (second, -14., 65., 1.5, 0xff8d15),
    ] {
        let mut path = PathBuilder::stroke(px(width));
        path.move_to(radial(n, start));
        path.line_to(radial(n, end));
        if let Ok(p) = path.build() {
            w.paint_path(p, rgb(color));
        }
    }
}
pub(super) fn clock_card(wide: bool, tint: Tint) -> Div {
    let now = Local::now();
    let second = now.second() as f32 / 60.;
    let minute = (now.minute() as f32 + second) / 60.;
    let hour = ((now.hour() % 12) as f32 + minute) / 12.;
    let mut face = div()
        .relative()
        .flex_none()
        .size(px(148.))
        .rounded_full()
        .bg(tint.blend(rgb(0xfdfdfd), rgba(0xffffffaa)));
    for i in 1..=12 {
        let angle = i as f32 * std::f32::consts::TAU / 12.;
        face = face.child(
            text_at(
                i.to_string(),
                16.5,
                74. + angle.sin() * 52.,
                74. - angle.cos() * 52.,
                0x111216,
            )
            .font_weight(FontWeight::MEDIUM),
        );
    }
    face = face
        .child(
            canvas(
                |_, _, _| (),
                move |b, _, w, _| hands(w, b, hour, minute, second),
            )
            .absolute()
            .inset_0(),
        )
        .child(
            div()
                .absolute()
                .top(px(70.))
                .left(px(70.))
                .rounded_full()
                .size(px(8.))
                .bg(rgb(0xff9418))
                .border_2()
                .border_color(rgb(0x18191e)),
        );
    let card = tint
        .backdrop(
            glass::panel(RADIUS),
            div().bg(linear_gradient(
                155.,
                linear_color_stop(rgb(0x303136), 0.),
                linear_color_stop(rgb(0x0c0d10), 1.),
            )),
        )
        .size_full()
        .flex();
    card.items_center().px(px(10.)).child(face).when(wide, |d| {
        d.child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .pl(px(19.))
                .gap(px(2.))
                .text_color(tint.blend(rgb(0xffffff), theme::text()))
                .child(
                    div()
                        .text_size(px(13.))
                        .text_color(tint.blend(rgb(0xffac49), theme::text_muted()))
                        .child("当地时间"),
                )
                .child(
                    div()
                        .font_family("Segoe UI")
                        .font_weight(FontWeight::LIGHT)
                        .text_size(px(41.))
                        .line_height(px(52.))
                        .child(now.format("%H:%M").to_string()),
                )
                .child(div().text_size(px(13.)).child(format!(
                    "{}月{}日  星期{}",
                    now.month(),
                    now.day(),
                    day_name(now.weekday().num_days_from_monday() as usize)
                ))),
        )
    })
}

pub(super) fn tasks(
    d: &Desktop,
    wide: bool,
    preview: bool,
    tint: Tint,
    cx: &Context<Desktop>,
) -> Div {
    let color = tint.accent(if theme::is_dark() { 0x49a2ff } else { 0x087df7 });
    let raw = d.layout.organizer.widgets["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut entries = raw.iter().enumerate().collect::<Vec<_>>();
    entries.sort_by_key(|(_, v)| v["done"] == true);
    let active = entries
        .iter()
        .take_while(|(_, v)| v["done"] != true)
        .count();
    let mut card = surface(tint).flex_col().px(px(16.)).py(px(13.)).gap(px(5.));
    let head = div()
        .flex()
        .items_center()
        .flex_none()
        .h(px(29.))
        .gap(px(6.))
        .text_color(color)
        .child(
            div()
                .text_size(px(16.))
                .font_weight(FontWeight::BOLD)
                .child("待办事项"),
        )
        .child(
            div()
                .flex_1()
                .font_family("Segoe UI")
                .text_size(px(18.))
                .font_weight(FontWeight::SEMIBOLD)
                .child(active.to_string()),
        )
        .child(
            div()
                .id(("new-reminder", preview as usize))
                .size(px(23.))
                .rounded_full()
                .bg(color)
                .text_color(tint.contrast())
                .flex()
                .items_center()
                .justify_center()
                .cursor_pointer()
                .hover(|s| s.opacity(0.78))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_click(cx.listener(|d, _, w, cx| {
                    cx.stop_propagation();
                    d.dispatch(A::Panel(Panel::Task), w, cx)
                }))
                .child(
                    div()
                        .font_family("Segoe UI")
                        .text_size(px(19.))
                        .line_height(px(21.))
                        .child("+"),
                ),
        );
    card = card.child(head);
    if entries.is_empty() {
        return card.child(
            div()
                .flex_1()
                .flex()
                .flex_col()
                .justify_center()
                .items_center()
                .gap(px(7.))
                .child(div().flex().flex_col().gap(px(4.)).children(
                    [0xff9c24, 0x0888ff, 0xff5048].map(|t| {
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .child(div().size(px(6.)).rounded_full().bg(tint.accent(t)))
                            .child(
                                div()
                                    .w(px(25.))
                                    .h(px(2.))
                                    .rounded_full()
                                    .bg(theme::line_strong()),
                            )
                    }),
                ))
                .child(sub("添加待办事项").text_size(px(13.))),
        );
    }
    let mut list = div()
        .id(("reminders", preview as usize))
        .flex_1()
        .min_h_0()
        .overflow_y_scroll();
    for (i, t) in entries {
        let done = t["done"] == true;
        let group: SharedString = format!("reminder-{i}").into();
        let mark = div()
            .size(px(17.))
            .rounded_full()
            .flex_none()
            .border_1()
            .border_color(if done { color } else { theme::line_strong() })
            .flex()
            .items_center()
            .justify_center()
            .when(done, |v| {
                v.child(div().size(px(11.)).rounded_full().bg(color))
            });
        let label = div()
            .flex_1()
            .min_w_0()
            .truncate()
            .text_size(px(if wide { 14. } else { 13. }))
            .when(done, |v| v.opacity(0.55).line_through())
            .child(t["text"].as_str().unwrap_or_default().to_owned());
        let row = div()
            .id(("task", i))
            .group(group.clone())
            .h(px(34.))
            .flex()
            .gap(px(7.))
            .items_center()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .on_click(cx.listener(move |d, _, _, cx| {
                cx.stop_propagation();
                if let Some(t) = d.layout.organizer.widgets["items"]
                    .get_mut(i)
                    .filter(|t| t.is_object())
                {
                    t["done"] = json!(!done);
                    d.save();
                    cx.notify()
                }
            }))
            .child(mark)
            .child(label)
            .child(
                div()
                    .id(("remove-task", i))
                    .size(px(17.))
                    .invisible()
                    .group_hover(group, Styled::visible)
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .bg(theme::wash_strong())
                    .on_click(cx.listener(move |d, _, _, cx| {
                        cx.stop_propagation();
                        if let Some(items) = d.layout.organizer.widgets["items"].as_array_mut()
                            && i < items.len()
                        {
                            items.remove(i);
                            d.save();
                            cx.notify()
                        }
                    }))
                    .child(glyph(Icon::Close, 10., theme::text_muted())),
            );
        list = list.child(row);
    }
    card.child(list)
}
