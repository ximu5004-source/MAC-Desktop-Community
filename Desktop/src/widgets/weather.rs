use super::*;
use std::sync::OnceLock;

fn condition(code: i64, night: bool, size: f32) -> AnyElement {
    static GLYPHS: [OnceLock<Picture>; 16] = [const { OnceLock::new() }; 16];
    let variant = match code {
        0 => 0,
        1 | 2 => 1,
        3 => 2,
        45 | 48 => 3,
        71..=77 | 85 | 86 => 4,
        95..=99 => 5,
        51..=82 => 6,
        _ => 7,
    };
    let icon=GLYPHS[variant+8*usize::from(night)].get_or_init(|| {
        let mut svg=String::from(r##"<svg xmlns="http://www.w3.org/2000/svg" width="96" height="96" viewBox="0 0 96 96">
        <defs>
        <linearGradient id="cloud" x2="0" y2="1"><stop stop-color="white"/><stop offset="1" stop-color="#d9ecff"/></linearGradient>
        <linearGradient id="light" x2="0" y2="1"><stop stop-color="#fff382"/><stop offset="1" stop-color="#ffb31c"/></linearGradient>
        </defs>"##);
        if matches!(variant,0|1|7) {
            if variant!=0 {svg.push_str(r#"<g transform="translate(31 -2) scale(.69)">"#)}
            if night {
                svg.push_str(r##"<path d="M49 10A38 38 0 1 0 86 59A34 34 0 0 1 49 10" fill="#ffe89a"/><path fill="white" d="M67 12l3 10 9 3-9 3-3 10-3-10-9-3 9-3z"/>"##);
            } else {
                svg.push_str(r##"<circle cx="48" cy="48" r="27" fill="url(#light)"/><path fill="none" stroke="#ffdd55" stroke-width="6" stroke-linecap="round" d="M48 6v7M48 83v7M6 48h7M83 48h7M18 18l5 5M73 73l5 5M18 78l5-5M73 23l5-5"/>"##);
            }
            if variant!=0 {svg.push_str("</g>")}
        }
        if variant!=0 {
            if matches!(variant,1|2|7) {svg.push_str(r#"<g transform="translate(0 13)">"#)}
            svg.push_str(r##"<path fill="url(#cloud)" d="M24 66C2 66 1 36 21 33C27 5 66 4 72 34C95 34 97 66 74 66Z"/>"##);
            if matches!(variant,1|2|7){svg.push_str("</g>")}
            svg.push_str(match variant {
                3=>r##"<path d="M12 75h72M23 85h49" stroke="#e8f4ff" stroke-width="5" stroke-linecap="round"/>"##,
                4=>r##"<g fill="white"><circle cx="26" cy="78" r="5"/><circle cx="48" cy="86" r="5"/><circle cx="70" cy="78" r="5"/></g>"##,
                5=>r##"<path fill="#ffd542" d="M47 51L32 76H46L41 95L66 64H52L58 51Z"/>"##,
                6=>r##"<path d="M26 75l-4 10M43 75l-5 14M60 75l-4 10M76 75l-5 14" stroke="#6cd9ff" stroke-width="6" stroke-linecap="round"/>"##,
                _=>"",
            });
        }
        svg.push_str("</svg>");
        art::vector(svg.as_bytes())
    });
    picture(icon.clone(), size)
}
fn white(size: f32) -> Div {
    div()
        .text_color(rgb(0xffffff))
        .text_size(px(size))
        .line_height(px(size + 5.))
}
pub(super) fn weather(d: &Desktop, wide: bool, tint: Tint) -> Div {
    let data = &d.layout.organizer.widgets;
    let forecast = &data["forecast"];
    let code = forecast["code"].as_i64().unwrap_or(-1);
    let night = forecast["night"] == true;
    let (top, base) = if night {
        (0x0a1e49, 0x526b99)
    } else if code > 2 {
        (0x46617d, 0x8aa6c1)
    } else {
        (0x0863c5, 0x65bafa)
    };
    let city = data["city"]
        .as_str()
        .unwrap_or("")
        .split(" · ")
        .next()
        .unwrap_or("");
    let hours = forecast["hours"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let mut card = tint
        .backdrop(
            glass::material(RADIUS, rgba(0x26394980)),
            div().bg(linear_gradient(
                170.,
                linear_color_stop(rgb(top), 0.),
                linear_color_stop(rgb(base), 1.),
            )),
        )
        .relative()
        .size_full()
        .rounded(px(RADIUS))
        .overflow_hidden()
        .text_color(rgb(0xffffff))
        .p(px(16.))
        .flex()
        .flex_col()
        .justify_between();
    if night {
        for (x, y, r) in [
            (0.38, 0.18, 2.),
            (0.61, 0.09, 1.5),
            (0.72, 0.3, 2.5),
            (0.54, 0.39, 1.),
            (0.46, 0.26, 1.5),
            (0.84, 0.52, 1.5),
        ] {
            card = card.child(
                div()
                    .absolute()
                    .left(relative(x))
                    .top(relative(y))
                    .size(px(r))
                    .rounded_full()
                    .bg(rgba(0xffffff91)),
            );
        }
    }
    let city_label = white(16.)
        .font_weight(FontWeight::SEMIBOLD)
        .truncate()
        .child(if city.is_empty() {
            "天气".to_owned()
        } else {
            city.to_owned()
        });
    let status = if d.widgets.failed {
        "暂时无法更新"
    } else if d.widgets.updating {
        "正在更新…"
    } else {
        "点击更新天气"
    };
    let Some(temp) = forecast["temperature"].as_f64() else {
        let detail = if city.is_empty() {
            "选择城市"
        } else {
            status
        };
        return card
            .child(
                div()
                    .absolute()
                    .right(px(if wide { 21. } else { 12. }))
                    .top(px(if wide { 18. } else { 24. }))
                    .child(condition(-1, false, if wide { 125. } else { 78. })),
            )
            .child(city_label)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .when(wide, |c| {
                        c.child(white(13.).opacity(0.88).child("查看当地实况和逐小时预报"))
                    })
                    .child(
                        div()
                            .flex()
                            .gap(px(5.))
                            .items_center()
                            .child(
                                white(if wide { 23. } else { 17. })
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(detail),
                            )
                            .child(glyph(Icon::ChevronRight, 14., rgb(0xffffff))),
                    ),
            );
    };
    let high = forecast["high"].as_f64().unwrap_or(temp);
    let low = forecast["low"].as_f64().unwrap_or(temp);
    let label = weather_name(code);
    let temperature = white(43.)
        .font_family("Segoe UI")
        .font_weight(FontWeight::LIGHT)
        .child(format!("{temp:.0}°"));
    let range = white(12.)
        .font_weight(FontWeight::MEDIUM)
        .child(format!("最高 {high:.0}°  最低 {low:.0}°"));
    let desc = white(14.).font_weight(FontWeight::MEDIUM).child(
        if d.widgets.failed || d.widgets.updating {
            status
        } else {
            label
        },
    );
    let head = div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .child(city_label)
        .child(temperature);
    if wide && hours.len() >= 4 {
        let mut strip = div().flex().justify_between().items_center();
        for h in hours.iter().take(6) {
            let (Some(hour), Some(temp)) = (h["hour"].as_u64(), h["temperature"].as_f64()) else {
                continue;
            };
            strip = strip.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(1.))
                    .w(px(36.))
                    .child(white(11.).opacity(0.85).child(format!("{hour:02}时")))
                    .child(condition(
                        h["code"].as_i64().unwrap_or(-1),
                        h["night"] == true,
                        21.,
                    ))
                    .child(
                        white(13.)
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(format!("{temp:.0}°")),
                    ),
            );
        }
        card.child(
            div().flex().justify_between().child(head).child(
                div()
                    .flex()
                    .flex_col()
                    .items_end()
                    .child(condition(code, night, 30.))
                    .child(desc)
                    .child(range),
            ),
        )
        .child(strip)
    } else {
        card.child(head)
            .child(
                div()
                    .absolute()
                    .right(px(if wide { 22. } else { 15. }))
                    .top(px(if wide { 24. } else { 53. }))
                    .child(condition(code, night, if wide { 112. } else { 42. })),
            )
            .child(div().flex().flex_col().gap(px(2.)).child(desc).child(range))
    }
}
