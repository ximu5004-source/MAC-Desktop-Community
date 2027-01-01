use super::*;

fn button() -> Div {
    button_base().hover(|s| s.bg(rgba(0xffffff25)))
}
fn button_base() -> Div {
    div()
        .cursor_pointer()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(13.))
        .text_size(px(13.))
        .bg(rgba(0xffffff13))
}
fn muted() -> Div {
    div().text_size(px(12.)).text_color(rgb(0xbcbcbc))
}
fn month(offset: i32) -> (NaiveDate, NaiveDate, usize) {
    let today = Local::now().date_naive();
    let index = today.year() * 12 + today.month0() as i32 + offset.clamp(-1200, 1200);
    let first =
        NaiveDate::from_ymd_opt(index.div_euclid(12), index.rem_euclid(12) as u32 + 1, 1).unwrap();
    let start = first - chrono::Duration::days(first.weekday().num_days_from_monday() as i64);
    let next = first + chrono::Months::new(1);
    (
        first,
        start,
        ((next - start).num_days() as usize).div_ceil(7),
    )
}
fn dial(w: &mut Window, b: Bounds<Pixels>, color: u32, fraction: f32) {
    let center = b.center();
    let radial = |n: f32, r: f32| {
        let a = n * std::f32::consts::TAU;
        point(center.x + px(a.sin() * r), center.y - px(a.cos() * r))
    };
    for major in [false, true] {
        let mut path = PathBuilder::stroke(px(if major { 2. } else { 1. }));
        for i in 0..60 {
            if (i % 5 == 0) == major {
                let t = i as f32 / 60.;
                path.move_to(radial(t, 91.));
                path.line_to(radial(t, if major { 83. } else { 87. }));
            }
        }
        if let Ok(p) = path.build() {
            w.paint_path(p, rgb(if major { 0xababaf } else { 0x424248 }))
        }
    }
    for (frac, ink) in [(1., 0x2e2e31), (fraction, color)] {
        if frac <= 0. {
            continue;
        }
        let mut path = PathBuilder::stroke(px(5.));
        path.move_to(radial(0., 76.));
        for i in 1..=160 {
            path.line_to(radial(i as f32 * frac / 160., 76.));
        }
        if let Ok(p) = path.build() {
            w.paint_path(p, rgb(ink))
        }
    }
}
// Draw the transport at the current display scale. A font fallback on
// Windows can otherwise leave the middle glyph hollow or misaligned.
fn transport(b: Bounds<Pixels>, action: usize, playing: bool, w: &mut Window) {
    let ink = theme::text();
    let c = b.center();
    if action == 1 && playing {
        for x in [-6.6, 1.7] {
            let r = Bounds::new(
                point(c.x + px(x), c.y - px(8.75)),
                gpui::size(px(4.9), px(17.5)),
            );
            w.paint_quad(fill(r, ink).corner_radii(px(1.45)));
        }
        return;
    }
    let mut triangle = |offset: f32, sx: f32, sy: f32| {
        let p = |x: f32, y: f32| point(c.x + px(offset + sx * x), c.y + px(sy * y));
        let mut path = PathBuilder::fill();
        path.move_to(p(-7., -7.));
        path.curve_to(p(-3.8, -8.7), p(-7., -10.6));
        path.line_to(p(7.5, -1.95));
        path.curve_to(p(7.5, 1.95), p(10.7, 0.));
        path.line_to(p(-3.8, 8.7));
        path.curve_to(p(-7., 7.), p(-7., 10.6));
        path.close();
        if let Ok(path) = path.build() {
            w.paint_path(path, ink);
        }
    };
    if action == 1 {
        triangle(0., 1., 1.);
    } else {
        let direction = if action == 0 { -1. } else { 1. };
        for center in [-5., 5.] {
            triangle(center - direction * 0.65, direction * 0.70, 0.73);
        }
    }
}
impl Desktop {
    pub(crate) fn quick_media(&self, side: f32, cx: &Context<Self>) -> Div {
        let s = &self.island;
        let song = s.song.as_ref();
        let picture_size = ((side - 28.) * 0.36).clamp(31., 46.);
        let cover = if let Some(art) = &s.cover {
            img(art.clone())
                .size(px(picture_size))
                .object_fit(ObjectFit::Cover)
                .rounded(px(10.))
                .into_any_element()
        } else {
            div()
                .size(px(picture_size))
                .rounded(px(10.))
                .bg(theme::wash_strong())
                .flex()
                .items_center()
                .justify_center()
                .font_family("Segoe Fluent Icons")
                .text_size(px(19.))
                .child("\u{e8d6}")
                .into_any_element()
        };
        let title = if s.media_error {
            "无法控制播放"
        } else {
            song.map(|t| t.name.as_str())
                .filter(|t| !t.is_empty())
                .unwrap_or("未在播放")
        };
        let mut line = div()
            .flex()
            .items_center()
            .justify_between()
            .mx(px(-3.))
            .h(px(30.))
            .flex_none();
        let playing = song.is_some_and(|t| t.playing);
        for i in 0..3 {
            line = line.child(
                div()
                    .id(("quick-media", i))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(31.))
                    .opacity(if song.is_some() { 1. } else { 0.46 })
                    .when(song.is_some(), |b| {
                        b.cursor_pointer()
                            .hover(|h| h.bg(theme::wash()))
                            .active(|a| a.bg(theme::wash_strong()))
                            .on_click(cx.listener(move |d, _, _, cx| d.update_song(Some(i), cx)))
                    })
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |bounds, _, w, _| transport(bounds, i, playing, w),
                        )
                        .size(px(25.)),
                    ),
            );
        }
        glass::control(side * 0.225)
            .size(px(side))
            .flex_none()
            .p(px(side * 0.097))
            .flex()
            .flex_col()
            .justify_between()
            .child(cover)
            .child(
                div()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .truncate()
                            .text_size(px(13.))
                            .line_height(px(17.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(title.to_owned()),
                    )
                    .when_some(
                        song.filter(|s| side >= 139. && !s.artist.is_empty()),
                        |v, t| {
                            v.child(
                                div()
                                    .truncate()
                                    .opacity(0.73)
                                    .text_size(px(12.))
                                    .line_height(px(16.))
                                    .child(t.artist.clone()),
                            )
                        },
                    ),
            )
            .child(line)
    }
    pub(super) fn activity(&self, cx: &Context<Self>) -> Div {
        let s = &self.island;
        let mut media = div()
            .flex()
            .items_center()
            .h(px(60.))
            .flex_none()
            .px(px(7.))
            .gap(px(11.));
        let art = if let Some(pic) = &s.cover {
            img(pic.clone())
                .size(px(46.))
                .rounded(px(11.))
                .object_fit(ObjectFit::Cover)
                .into_any_element()
        } else {
            div()
                .size(px(46.))
                .rounded(px(11.))
                .bg(linear_gradient(
                    160.,
                    linear_color_stop(rgb(0x6c263e), 0.),
                    linear_color_stop(rgb(0x311624), 1.),
                ))
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(Icon::KfMusic, 25., rgb(0xff94b3)))
                .into_any_element()
        };
        let title = if s.media_error {
            "无法控制播放"
        } else {
            s.song
                .as_ref()
                .map(|song| song.name.as_str())
                .filter(|name| !name.is_empty())
                .unwrap_or("当前没有媒体")
        };
        let mut track = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(3.))
            .child(muted().child(if s.playing() {
                "正在播放"
            } else {
                "媒体播放"
            }))
            .child(
                div()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            );
        if let Some(song) = &s.song
            && !song.artist.is_empty()
        {
            track = div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .truncate()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(title.to_owned()),
                )
                .child(
                    muted()
                        .truncate()
                        .child(s.lyrics.line().unwrap_or(&song.artist).to_owned()),
                );
        }
        media = media.child(art).child(track);
        if let Some(song) = &s.song {
            for (i, code) in [
                "\u{e892}",
                if song.playing { "\u{e769}" } else { "\u{e768}" },
                "\u{e893}",
            ]
            .into_iter()
            .enumerate()
            {
                media = media.child(
                    button()
                        .id(("playback", i))
                        .w(px(34.))
                        .px_0()
                        .font_family("Segoe Fluent Icons")
                        .opacity(if s.queued_action.is_some() { 0.6 } else { 1. })
                        .child(code)
                        .on_click(cx.listener(move |d, _, _, cx| d.update_song(Some(i), cx))),
                );
            }
        }
        media
    }
    pub(super) fn calendar_height(&self) -> f32 {
        266. + 44. * month(self.widgets.month).2 as f32
    }
    pub(super) fn island_calendar(&self, cx: &Context<Self>) -> Div {
        let now = Local::now();
        let today = now.date_naive();
        let (first, start, rows) = month(self.widgets.month);
        let titles = self.today_titles(today);
        let mut header = div()
            .flex()
            .items_center()
            .h(px(35.))
            .px(px(7.))
            .gap(px(4.))
            .child(
                div()
                    .flex_1()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("{}年{}月", first.year(), first.month())),
            );
        for (i, (text, delta)) in [("‹", -1), ("今天", 0), ("›", 1)].into_iter().enumerate() {
            header = header.child(
                button()
                    .id(("month", i))
                    .h(px(28.))
                    .w(px(if delta == 0 { 52. } else { 28. }))
                    .px_0()
                    .text_size(px(if delta == 0 { 12. } else { 19. }))
                    .child(text)
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.widgets.month = if delta == 0 {
                            0
                        } else {
                            (d.widgets.month + delta).clamp(-1200, 1200)
                        };
                        cx.notify()
                    })),
            );
        }
        let col = || {
            div()
                .w(relative(1. / 7.))
                .flex()
                .items_center()
                .justify_center()
        };
        let mut grid =
            div().flex().flex_col().flex_none().child(header).child(
                div().flex().h(px(30.)).text_color(rgb(0x9d9da3)).children(
                    ["一", "二", "三", "四", "五", "六", "日"].map(|day| col().child(day)),
                ),
            );
        for row in 0..rows {
            let mut line = div().flex().h(px(44.)).flex_none();
            for n in 0..7 {
                let i = row * 7 + n;
                let date = start + chrono::Duration::days(i as i64);
                let marked = self.layout.countdown.as_deref() == Some(date.to_string().as_str());
                line = line.child(
                    col().child(
                        div()
                            .flex()
                            .items_center()
                            .justify_center()
                            .size(px(36.))
                            .id(("island-date", i))
                            .relative()
                            .rounded_full()
                            .font_family("Segoe UI")
                            .text_size(px(14.))
                            .font_weight(FontWeight::MEDIUM)
                            .cursor_pointer()
                            .text_color(rgb(if date.month() != first.month() {
                                0x777780
                            } else if n >= 5 {
                                0xc1c1c6
                            } else {
                                0xffffff
                            }))
                            .when(date == today, |d| {
                                d.bg(rgb(0xff514e))
                                    .text_color(rgb(0xffffff))
                                    .font_weight(FontWeight::SEMIBOLD)
                            })
                            .when(self.island.chosen == Some(date), |d| {
                                d.border_1().border_color(rgb(0xff9b98))
                            })
                            .when(date != today, |d| d.hover(|d| d.bg(rgb(0x303034))))
                            .child(date.day().to_string())
                            .when(marked || (date == today && !titles.is_empty()), |d| {
                                let todo = date == today && !titles.is_empty();
                                let dot = |color| div().size(px(4.)).rounded_full().bg(rgb(color));
                                d.child(
                                    div()
                                        .absolute()
                                        .bottom(px(2.))
                                        .flex()
                                        .gap(px(2.))
                                        .when(marked, |v| {
                                            v.child(dot(if date == today {
                                                0xffdd93
                                            } else {
                                                0xff897f
                                            }))
                                        })
                                        .when(todo, |v| v.child(dot(0xffffff))),
                                )
                            })
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.island.chosen = Some(date);
                                cx.notify()
                            })),
                    ),
                );
            }
            grid = grid.child(line);
        }
        let p = now.num_seconds_from_midnight() as f32 / 86400.;
        let chosen = self.island.chosen;
        let saved = self
            .layout
            .countdown
            .as_deref()
            .and_then(|d| NaiveDate::parse_from_str(d, "%Y-%m-%d").ok());
        let target = chosen.or(saved);
        let info = target.map_or_else(
            || "选择日期".into(),
            |date| {
                let left = date.signed_duration_since(today).num_days();
                let suffix = if left > 0 {
                    format!("还有 {left} 天")
                } else if left == 0 {
                    "今天".into()
                } else {
                    format!("已过 {} 天", -left)
                };
                format!("{}月{}日   {suffix}", date.month(), date.day())
            },
        );
        grid.child(
            div()
                .mt(px(12.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(
                    muted()
                        .flex()
                        .justify_between()
                        .child("今日进度")
                        .when(!titles.is_empty(), |v| {
                            v.child(
                                div()
                                    .id("calendar-today-tasks")
                                    .mx(px(12.))
                                    .min_w_0()
                                    .truncate()
                                    .text_color(rgb(tasks::BLUE))
                                    .cursor_pointer()
                                    .child(format!(
                                        "今日待办 {} · {}",
                                        titles.len(),
                                        text_clip(titles[0], 16)
                                    ))
                                    .on_click(cx.listener(|d, _, w, cx| {
                                        cx.stop_propagation();
                                        d.pin_island();
                                        d.switch_tab(tasks::TAB, cx);
                                        w.focus(&d.input.focus_handle(cx), cx);
                                    })),
                            )
                        })
                        .child(format!("{:.0}%", p * 100.)),
                )
                .child(
                    div().h(px(4.)).rounded_full().bg(rgb(0x2c2c2e)).child(
                        div()
                            .h_full()
                            .w(relative(p))
                            .rounded_full()
                            .bg(rgb(0xff7773)),
                    ),
                ),
        )
        .child(
            div()
                .mt(px(15.))
                .pt(px(10.))
                .border_t_1()
                .border_color(rgb(0x343434))
                .flex()
                .items_center()
                .gap(px(10.))
                .child("倒数日")
                .child(muted().flex_1().child(info))
                .when(target.is_some(), |d| {
                    d.child(
                        button()
                            .id("save-countdown")
                            .child(if target == saved {
                                "清除"
                            } else {
                                "设为倒数日"
                            })
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.layout.countdown = if target == saved {
                                    None
                                } else {
                                    target.map(|dt| dt.to_string())
                                };
                                d.island.chosen = None;
                                d.save();
                                cx.notify()
                            })),
                    )
                }),
        )
    }

    pub(super) fn pomodoro(&self, cx: &Context<Self>) -> Div {
        let s = &self.island;
        let color = COLORS[s.preset];
        let active = s.has_timer();
        let mut phases = div()
            .flex()
            .p(px(3.))
            .h(px(34.))
            .flex_none()
            .rounded_full()
            .bg(rgb(0x171717));
        for (i, (name, _)) in PRESETS.into_iter().enumerate() {
            phases = phases.child(
                button()
                    .id(("phase", i))
                    .h(px(28.))
                    .px(px(17.))
                    .bg(rgb(if i == s.preset { 0x373739 } else { 0x171717 }))
                    .text_color(rgb(if i == s.preset { color } else { 0xbcbcbc }))
                    .child(name)
                    .when(!active, |b| {
                        b.on_click(cx.listener(move |d, _, _, cx| {
                            d.island.preset = i;
                            d.island.choosing = false;
                            cx.notify()
                        }))
                    }),
            );
        }
        let status = if s.completed {
            if s.preset == 0 {
                "专注结束"
            } else {
                "休息结束"
            }
        } else if s.paused.is_some() {
            "已暂停"
        } else if s.deadline.is_some() {
            if s.preset == 0 {
                "专注中"
            } else {
                "休息中"
            }
        } else {
            "准备就绪"
        };
        let fraction = s.remaining().as_secs_f32() / (s.duration() * 60) as f32;
        let face = div()
            .relative()
            .size(px(200.))
            .flex_none()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(4.))
            .child(
                canvas(|_, _, _| (), move |b, _, w, _| dial(w, b, color, fraction))
                    .absolute()
                    .inset_0(),
            )
            .child(div().flex().gap(px(3.)).items_center().children(
                [5., 10., 5.].map(|v| div().rounded_full().h(px(v)).w(px(3.)).bg(rgb(color))),
            ))
            .child(
                div()
                    .text_size(px(37.))
                    .line_height(px(46.))
                    .font_family("Segoe UI")
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(s.time()),
            )
            .child(muted().child(status));
        let mut controls = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .h(px(36.))
            .flex_none();
        if !active {
            controls = controls.child(
                button()
                    .id("duration")
                    .child(format!("{} 分钟  ﹀", s.duration()))
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.island.choosing = !d.island.choosing;
                        cx.notify()
                    })),
            );
        }
        let caption = if s.completed {
            if s.preset == 0 {
                "▶  开始休息"
            } else {
                "▶  开始专注"
            }
        } else if s.deadline.is_some() {
            "Ⅱ  暂停"
        } else if active {
            "▶  继续"
        } else {
            "▶  开始"
        };
        controls = controls.child(
            button_base()
                .id("toggle-timer")
                .w(px(if s.completed { 118. } else { 90. }))
                .bg(rgb(color))
                .text_color(rgb(0x151516))
                .font_weight(FontWeight::SEMIBOLD)
                .hover(move |d| d.bg(rgb(color)).opacity(0.85))
                .child(caption)
                .on_click(cx.listener(|d, _, _, cx| {
                    let s = &mut d.island;
                    s.choosing = false;
                    if s.completed {
                        s.reset();
                        s.preset = usize::from(s.preset == 0);
                    }
                    s.toggle();
                    d.store_timer();
                    cx.notify();
                })),
        );
        if active {
            controls = controls.child(
                button()
                    .id("end-timer")
                    .child(if s.completed { "完成" } else { "结束" })
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.island.reset();
                        d.store_timer();
                        cx.notify()
                    })),
            )
        }
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(14.))
            .flex_none()
            .child(phases)
            .child(face)
            .child(controls);
        if s.choosing {
            let choices: &[u64] = match s.preset {
                0 => &[5, 15, 25, 45],
                1 => &[3, 5, 10],
                _ => &[10, 15, 20],
            };
            let mut dropdown = div()
                .absolute()
                .left(px(144.))
                .bottom(px(38.))
                .flex()
                .flex_col()
                .occlude()
                .rounded(px(14.))
                .p(px(4.))
                .bg(rgb(0x242426))
                .border_1()
                .border_color(rgb(0x414143));
            for (i, &n) in choices.iter().enumerate() {
                dropdown = dropdown.child(
                    button()
                        .id(("timer-min", i))
                        .w(px(92.))
                        .bg(rgb(0x242426))
                        .text_color(rgb(if n == s.duration() { color } else { 0xffffff }))
                        .child(format!("{n} 分钟"))
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.island.minutes[d.island.preset] = Some(n);
                            d.island.choosing = false;
                            cx.notify()
                        })),
                );
            }
            root = root.child(dropdown);
        }
        root
    }

    pub(super) fn clipboard_view(&mut self, w: &Window, cx: &Context<Self>) -> Div {
        let icons: Vec<_> = self
            .island
            .history
            .items
            .iter()
            .map(|(val, _)| match val {
                transfer::Value::Files(paths) if self.island.history.visible => {
                    paths.first().cloned()
                }
                _ => None,
            })
            .collect();
        let mut icons: Vec<_> = icons
            .into_iter()
            .map(|p| p.map(|path| self.art(&path.to_string_lossy(), 20.)))
            .collect();
        let clips = &self.island.history;
        let mut bar = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(
                self.search_field(w, cx)
                    .flex_1()
                    .min_w_0()
                    .text_color(theme::text()),
            )
            .child(
                button()
                    .id("clip-refresh")
                    .child(if clips.busy { "读取中" } else { "刷新" })
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.read_clip(true, cx);
                        cx.notify()
                    })),
            );
        if clips.visible && clips.items.iter().any(|(_, p)| !*p) {
            if clips.confirm {
                bar = bar.child(
                    button()
                        .id("clip-cancel")
                        .child("取消")
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.island.history.confirm = false;
                            cx.notify()
                        })),
                );
            }
            bar = bar.child(
                button()
                    .id("clear-clips")
                    .child(if clips.confirm {
                        "清除未固定项"
                    } else {
                        "清空"
                    })
                    .on_click(cx.listener(|d, _, _, cx| {
                        if d.island.history.confirm {
                            d.clear_island_history();
                        } else {
                            d.island.history.confirm = true;
                        }
                        cx.notify();
                    })),
            );
        }
        let mut root = div().flex().flex_col().gap(px(8.)).flex_none().child(bar);
        let q = self.query(cx).to_lowercase();
        let mut found = false;
        if clips.visible {
            for (i, (value, pinned)) in clips
                .items
                .iter()
                .enumerate()
                .filter(|(_, v)| v.0.contains(&q))
            {
                found = true;
                let mut line = div()
                    .flex()
                    .items_center()
                    .rounded(px(12.))
                    .bg(rgb(0x18181a))
                    .p(px(6.))
                    .gap(px(5.))
                    .child(
                        button()
                            .id(("copy-clip", i))
                            .flex_1()
                            .min_w_0()
                            .justify_start()
                            .gap(px(7.))
                            .when_some(icons[i].take(), |d, icon| {
                                d.child(div().flex_none().child(icon))
                            })
                            .child(div().min_w_0().truncate().child(value.label()))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if let Some((item, _)) = d.island.history.items.get(i) {
                                    let ok = match item {
                                        transfer::Value::Text(text) => {
                                            cx.write_to_clipboard(ClipboardItem::new_string(
                                                text.clone(),
                                            ));
                                            true
                                        }
                                        transfer::Value::Files(paths) => {
                                            transfer::copy(paths).is_ok()
                                        }
                                    };
                                    d.report(if ok {
                                        "已复制"
                                    } else {
                                        "无法复制该条目"
                                    });
                                    cx.notify()
                                }
                            })),
                    );
                if matches!(value, transfer::Value::Files(_)) {
                    line = line.child(button().id(("clip-shelf", i)).child("暂存").on_click(
                        cx.listener(move |d, _, _, cx| {
                            if let Some((transfer::Value::Files(paths), _)) =
                                d.island.history.items.get(i).cloned()
                            {
                                d.island.add(paths);
                                d.switch_tab(5, cx);
                            }
                        }),
                    ));
                }
                root = root.child(
                    line.child(
                        button()
                            .id(("pin-clip", i))
                            .child(if *pinned { "取消固定" } else { "固定" })
                            .on_click(cx.listener(move |d, _, _, cx| {
                                let items = &mut d.island.history.items;
                                if let Some((_, pin)) = items.get_mut(i) {
                                    *pin = !*pin;
                                    items.sort_by_key(|(_, p)| !*p);
                                    cx.notify()
                                }
                            })),
                    )
                    .child(
                        button()
                            .id(("delete-clip", i))
                            .child("移除")
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if i < d.island.history.items.len() {
                                    d.island.history.items.remove(i);
                                    cx.notify()
                                }
                            })),
                    ),
                );
            }
        }
        if !found {
            root = root.child(
                muted()
                    .h(px(100.))
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(if clips.busy {
                        "正在读取剪贴板"
                    } else if !clips.visible {
                        "点按刷新查看当前剪贴板"
                    } else if q.is_empty() {
                        "剪贴板中没有可显示的文字或文件"
                    } else {
                        "没有匹配的条目"
                    }),
            );
        }
        root.child(muted().child(if clips.failed {
            "读取失败，请点按刷新"
        } else {
            "仅打开此页时读取，退出 MAC Desktop 后清空记录"
        }))
    }
    fn pick_files(&mut self, cx: &mut Context<Self>) {
        if self.island.picking {
            return;
        }
        self.island.picking = true;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加文件".into()),
        });
        cx.spawn(async move |weak, cx| {
            let result = dialog.await;
            let _ = weak.update(cx, |d, cx| {
                d.island.picking = false;
                if let Ok(Ok(Some(paths))) = result {
                    d.island.add(paths)
                }
                if d.panel == Panel::Island {
                    d.sync_layer()
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn copy_shelf(&mut self, range: std::ops::Range<usize>, cx: &mut Context<Self>) {
        if let Some(files) = self.island.files.get(range) {
            let ok = transfer::copy(files).is_ok();
            self.report(if ok {
                "已复制文件"
            } else {
                "无法复制，请检查文件是否仍在原处"
            });
            cx.notify();
        }
    }
    pub(super) fn shelf(&mut self, cx: &Context<Self>) -> Div {
        let mut root = div().flex().flex_col().gap(px(12.)).flex_none().child(
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .flex_1()
                        .font_weight(FontWeight::SEMIBOLD)
                        .child("文件中转站"),
                )
                .child(
                    button()
                        .id("paste-files")
                        .child("粘贴文件")
                        .on_click(cx.listener(|_, _, _, cx| {
                            cx.spawn(async move |weak, cx| {
                                let files = cx
                                    .background_spawn(async {
                                        match transfer::read() {
                                            Ok((_, Some(transfer::Value::Files(files)))) => files,
                                            Ok((_, Some(transfer::Value::Text(text)))) => text
                                                .lines()
                                                .take(256)
                                                .map(|p| PathBuf::from(p.trim().trim_matches('"')))
                                                .filter(|p| {
                                                    p.is_absolute()
                                                        && !p.to_string_lossy().starts_with(r"\\")
                                                        && p.exists()
                                                })
                                                .collect(),
                                            _ => vec![],
                                        }
                                    })
                                    .await;
                                let _ = weak.update(cx, |d, cx| {
                                    if files.is_empty() {
                                        d.report("没有可暂存的文件");
                                    } else {
                                        d.island.add(files);
                                    }
                                    cx.notify();
                                });
                            })
                            .detach();
                            cx.notify();
                        })),
                )
                .child(
                    button_base()
                        .id("add-files")
                        .bg(rgb(0xb5d9c4))
                        .text_color(rgb(0x142218))
                        .hover(|d| d.bg(rgb(0xcde9d9)))
                        .child("＋ 添加文件")
                        .on_click(cx.listener(|d, _, _, cx| d.pick_files(cx))),
                ),
        );
        if !self.island.files.is_empty() {
            let mut tools = div()
                .flex()
                .gap(px(7.))
                .items_center()
                .child(
                    muted()
                        .flex_1()
                        .child(format!("{} 项", self.island.files.len())),
                )
                .child(button().id("copy-shelf").child("全部复制").on_click(
                    cx.listener(|d, _, _, cx| d.copy_shelf(0..d.island.files.len(), cx)),
                ));
            if self.island.confirm_clear {
                tools = tools.child(button().id("cancel-shelf").child("取消").on_click(
                    cx.listener(|d, _, _, cx| {
                        d.island.confirm_clear = false;
                        cx.notify()
                    }),
                ));
            }
            root = root.child(
                tools.child(
                    button()
                        .id("clear-shelf")
                        .child(if self.island.confirm_clear {
                            "确认清空"
                        } else {
                            "清空"
                        })
                        .on_click(cx.listener(|d, _, _, cx| {
                            if d.island.confirm_clear {
                                d.island.files.clear();
                            }
                            d.island.confirm_clear = !d.island.confirm_clear;
                            cx.notify();
                        })),
                ),
            );
        }
        if self.island.files.is_empty() {
            root = root.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(9.))
                    .rounded(px(16.))
                    .h(px(161.))
                    .id("pick-on-empty")
                    .cursor_pointer()
                    .hover(|d| d.bg(rgb(0x1c2220)))
                    .on_click(cx.listener(|d, _, _, cx| d.pick_files(cx)))
                    .bg(rgb(0x101112))
                    .border_1()
                    .border_color(rgb(0x303334))
                    .child(
                        div()
                            .text_color(rgb(0xb5d9c4))
                            .font_family("Segoe Fluent Icons")
                            .text_size(px(30.))
                            .child("\u{e896}"),
                    )
                    .child("将文件拖到这里")
                    .child(muted().child("临时存放文件，原文件保留在原处")),
            );
        }
        for i in 0..self.island.files.len() {
            let path = self.island.files[i].clone();
            let icon = self.art(&path.to_string_lossy(), 20.);
            let p = path.to_string_lossy().into_owned();
            let reveal = p.clone();
            let height = self.island_height();
            let preview = self.preview;
            let raw = self.main_handle;
            let weak = cx.weak_entity();
            let name = path
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned();
            root =
                root.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .p(px(6.))
                        .bg(rgb(0x171719))
                        .rounded(px(12.))
                        .child(
                            button()
                                .id(("shelf-file", i))
                                .on_drag(path.clone(), move |path, _, w, cx| {
                                    let path = path.clone();
                                    let weak = weak.clone();
                                    w.defer(cx, move |w, cx| {
                                        if !preview {
                                            native::passive_popup(raw, height);
                                        }
                                        let result = transfer::drag(raw, path);
                                        if !preview {
                                            native::release_hover_clip(raw);
                                        }
                                        cx.stop_active_drag(w);
                                        if result.is_err() {
                                            let _ = weak.update(cx, |d, cx| {
                                                d.report("无法拖出文件，请检查文件是否仍在原处");
                                                cx.notify()
                                            });
                                        }
                                    });
                                    cx.new(|_| transfer::ShelfDrag)
                                })
                                .flex_1()
                                .min_w_0()
                                .justify_start()
                                .gap(px(7.))
                                .child(div().flex_none().child(icon))
                                .child(div().min_w_0().truncate().child(name))
                                .on_click(cx.listener(move |d, _, w, cx| {
                                    d.dispatch(Action::Open(p.clone()), w, cx)
                                })),
                        )
                        .child(
                            button().id(("copy-file", i)).child("复制").on_click(
                                cx.listener(move |d, _, _, cx| d.copy_shelf(i..i + 1, cx)),
                            ),
                        )
                        .child(
                            button()
                                .id(("reveal-file", i))
                                .child("定位")
                                .on_click(cx.listener(move |d, _, w, cx| {
                                    d.dispatch(Action::Reveal(reveal.clone()), w, cx)
                                })),
                        )
                        .child(button().id(("remove-file", i)).child("移除").on_click(
                            cx.listener(move |d, _, _, cx| {
                                if i < d.island.files.len() {
                                    d.island.files.remove(i);
                                }
                                cx.notify()
                            }),
                        )),
                );
        }
        root
    }
}
impl State {
    pub(crate) fn cancel_action(&mut self) -> bool {
        if self.confirm_clear || self.history.confirm || self.choosing {
            self.confirm_clear = false;
            self.history.confirm = false;
            self.choosing = false;
            true
        } else {
            false
        }
    }
}
