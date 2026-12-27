//! Opt-in test of the real Windows shaders on an isolated desktop.
//! All the pixels, including the background, come from this fixture.
use super::*;

struct Fixture {
    chart: Picture,
    grid: Picture,
    manager: Picture,
    dark: bool,
    opacity: u8,
    plain: bool,
    host: bool,
}

const W: u32 = 864;
const H: u32 = 468;

// A low-frequency wallpaper makes an opaque centre or a double edge much
// easier to spot than the high-frequency refraction chart. No screen capture.
pub(crate) fn blue_sky() -> Picture {
    let stops = [
        [0., 98., 219.],
        [0., 137., 255.],
        [60., 154., 255.],
        [113., 177., 254.],
        [184., 210., 245.],
        [211., 226., 240.],
    ];
    art::from_rgba(image::RgbaImage::from_fn(W, H, |_, y| {
        let t = (y as f32 / H as f32 * 5.8).min(4.999);
        let i = t as usize;
        let [r, g, b] = [0, 1, 2]
            .map(|c| (stops[i][c] + (stops[i + 1][c] - stops[i][c]) * t.fract()).round() as u8);
        image::Rgba([r, g, b, 255])
    }))
}

fn chart() -> Picture {
    let picture = image::RgbaImage::from_fn(W, H, |x, y| {
        let (x, y) = (x as f32, y as f32);
        let a = x - 0.67 * y;
        let blue = [31., 95., 188.];
        let rose = [214., 87., 61.];
        let t = (0.5 + 0.5 * (a * 0.012).cos()).powf(2.);
        let wave = ((x * 0.007).sin() * 135. + 236. - y).abs();
        let light = (1. - wave / 98.).clamp(0., 1.).powf(2.);
        let band = ((a - 148.).abs() < 5. || (a - 457.).abs() < 6. || (a - 643.).abs() < 10.) as u8;
        let color = [0, 1, 2].map(|i| {
            let value = blue[i] * (1. - t) + rose[i] * t;
            let target = [246., 198., 127.][i];
            (value + (target - value) * light + 145. * band as f32)
                .round()
                .clamp(0., 255.) as u8
        });
        image::Rgba([color[0], color[1], color[2], 255])
    });
    art::from_rgba(picture)
}

impl Render for Fixture {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        theme::set_dark(self.dark);
        set_tint(Some(self.opacity));
        APPEARANCE.set(Appearance {
            tint: self.opacity,
            solid: self.plain,
        });
        begin(w, (!self.host).then_some(&self.chart), cx);
        let position = |node: Div, x, y, width, height| {
            node.absolute()
                .left(px(x))
                .top(px(y))
                .w(px(width))
                .h(px(height))
        };
        let circle = |icon| {
            control(36.)
                .flex()
                .items_center()
                .justify_center()
                .child(glyph(icon, 25., theme::text()))
        };
        let label = |icon, title: &'static str| {
            control(36.)
                .flex()
                .items_center()
                .gap(px(12.))
                .pl(px(12.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_center()
                        .size(px(46.))
                        .rounded_full()
                        .bg(rgb(0xffffff))
                        .child(glyph(icon, 23., rgb(0x0878ea))),
                )
                .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
        };
        div()
            .relative()
            .size_full()
            .text_color(theme::text())
            .text_size(px(15.))
            .child(
                img(self.chart.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .object_fit(ObjectFit::Cover),
            )
            .child(position(control(52.), 36., 43., 374., 104.))
            .child(position(
                panel(25.)
                    .flex()
                    .flex_col()
                    .justify_center()
                    .gap(px(13.))
                    .px(px(21.))
                    .child(
                        div()
                            .text_size(px(19.))
                            .font_weight(FontWeight::BOLD)
                            .child("通知"),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(glyph(Icon::Clock, 21., theme::text()))
                            .child("屏幕使用时间"),
                    ),
                36.,
                178.,
                374.,
                108.,
            ))
            .child(position(dock_plate(22., None), 36., 330., 374., 75.))
            .child(control_backdrop(324., 355., w))
            .child(position(label(Icon::Sun, "显示器"), 526., 43., 156., 72.))
            .child(position(label(Icon::Volume, "声音"), 694., 43., 156., 72.))
            .child(position(circle(Icon::Settings), 526., 127., 72., 72.))
            .child(position(circle(Icon::Search), 610., 127., 72., 72.))
            .child(position(
                label(Icon::KfMusic, "音乐"),
                694.,
                127.,
                156.,
                72.,
            ))
            .child(position(control(36.), 526., 211., 324., 72.))
            .child(position(
                example(
                    self.chart.clone(),
                    None,
                    self.grid.clone(),
                    self.manager.clone(),
                ),
                526.,
                295.,
                324.,
                146.,
            ))
            .child(finish())
    }
}

#[::core::prelude::v1::test]
#[ignore = "private Windows desktop, read back the test window only"]
fn glass_pixels() {
    native::stress::isolated(|| {
        let (tx, rx) = std::sync::mpsc::channel();
        gpui_platform::application()
            .with_assets(Assets)
            .run(move |cx| {
                let view = cx
                    .open_window(
                        WindowOptions {
                            window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                                point(px(0.), px(0.)),
                                size(px(W as f32), px(H as f32)),
                            ))),
                            show: true,
                            focus: false,
                            titlebar: None,
                            inactive_frame_interval: None,
                            window_background: WindowBackgroundAppearance::Opaque,
                            ..Default::default()
                        },
                        |_, cx| {
                            cx.new(|_| Fixture {
                                chart: chart(),
                                grid: art::launchpad_icon(),
                                manager: art::vector(include_bytes!(
                                    "../../../Arke-Tahoe-Glass/Arke/crates/app/assets/folder.svg"
                                )),
                                dark: false,
                                opacity: 0,
                                plain: false,
                                host: false,
                            })
                        },
                    )
                    .unwrap();
                cx.spawn(async move |cx| {
                    let timer = cx.background_executor().clone();
                    let mut frames = Vec::new();
                    for (name, dark, tint, plain) in [
                        ("clear", false, 0, false),
                        ("regular", false, 36, false),
                        ("dark", true, 0, false),
                        ("opaque", false, 100, false),
                        ("contrast", false, 0, true),
                        ("blue", false, 0, false),
                        ("host", false, 0, false),
                    ] {
                        view.update(cx, |v, _, cx| {
                            if name == "blue" {
                                v.chart = art::from_rgba(image::RgbaImage::from_pixel(
                                    W,
                                    H,
                                    image::Rgba([18, 123, 227, 255]),
                                ));
                            }
                            v.host = name == "host";
                            v.dark = dark;
                            v.opacity = tint;
                            v.plain = plain;
                            cx.notify();
                        })
                        .unwrap();
                        timer.timer(Duration::from_millis(550)).await;
                        let (frame, scale) = view
                            .update(cx, |_, w, _| {
                                (w.render_to_image().unwrap(), w.scale_factor())
                            })
                            .unwrap();
                        if let Some(dir) = std::env::var_os("MAC_DESKTOP_GLASS_FIXTURE") {
                            let dir = PathBuf::from(dir);
                            assert!(dir.is_absolute());
                            fs::create_dir_all(&dir).unwrap();
                            frame.save(dir.join(format!("{name}.png"))).unwrap();
                        }
                        if name == "clear" {
                            let position = point(px(650.), px(340.));
                            let moved = || {
                                PlatformInput::MouseMove(MouseMoveEvent {
                                    position,
                                    ..Default::default()
                                })
                            };
                            let left = PlatformInput::MouseExited(MouseExitEvent {
                                position,
                                ..Default::default()
                            });
                            for (event, lit) in [(moved(), true), (left, false), (moved(), false)] {
                                view.update(cx, |_, w, cx| {
                                    w.dispatch_event(event, cx);
                                })
                                .unwrap();
                                timer.timer(Duration::from_millis(180)).await;
                                let after = view
                                    .update(cx, |_, w, _| w.render_to_image().unwrap())
                                    .unwrap();
                                let mut change = 0;
                                for y in 310..330 {
                                    for x in 610..690 {
                                        let xy =
                                            ((x as f32 * scale) as u32, (y as f32 * scale) as u32);
                                        let a = frame.get_pixel(xy.0, xy.1);
                                        let b = after.get_pixel(xy.0, xy.1);
                                        for i in 0..3 {
                                            change = change.max(a[i].abs_diff(b[i]));
                                        }
                                    }
                                }
                                println!("pointer light={lit} peak change={change}");
                                if lit {
                                    assert!(change > 8);
                                } else {
                                    assert_eq!(change, 0);
                                    theme::set_reduce_motion(true);
                                    view.update(cx, |_, _, cx| cx.notify()).unwrap();
                                    timer.timer(Duration::from_millis(120)).await;
                                }
                            }
                            theme::set_reduce_motion(false);
                        }
                        frames.push((frame, scale));
                    }
                    tx.send(frames).unwrap();
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        let frames = rx.try_recv().unwrap();
        assert_eq!(frames.len(), 7);
        let scale = frames[0].1;
        let sample = |index: usize, x: f32, y: f32| {
            frames[index]
                .0
                .get_pixel((x * scale) as u32, (y * scale) as u32)
                .0
        };
        let flat = sample(4, 110., 80.);
        // Frame 5 includes the paper blur. Frame 6 renders the foreground
        // of a real native glass layer over the app's own blue test card.
        // No desktop or external application pixels are captured.
        for index in [5, 6] {
            let reference = sample(index, 24., 14.);
            let center = sample(index, 222., 95.);
            let panel = sample(index, 270., 231.);
            let dock = sample(index, 222., 366.);
            println!(
                "glass {index} sky={reference:?} tile={center:?} panel={panel:?} dock={dock:?}"
            );
            for px in [center, panel, dock] {
                for channel in 0..3 {
                    assert!(px[channel].abs_diff(reference[channel]) <= 13);
                }
            }
            // No internal line, hard step, hover wash or drop shadow through
            // the face. Check axes and the join with the rounded shoulder.
            for x in 88..360 {
                for y in 66..124 {
                    let p = sample(index, x as _, y as _);
                    for c in 0..3 {
                        assert!(p[c].abs_diff(center[c]) <= 1);
                    }
                }
            }
            if index == 6 {
                assert_eq!(reference, center);
                assert_eq!(reference, panel);
            }
        }
        assert_eq!(flat, sample(4, 235., 80.));
        assert_eq!(sample(3, 110., 80.), sample(3, 235., 80.));
        assert_ne!(sample(0, 110., 80.), sample(0, 235., 80.));
        assert_ne!(sample(0, 110., 80.), sample(1, 110., 80.));
        assert_ne!(sample(0, 110., 80.), sample(2, 110., 80.));
        // Follow the bright stripe, rather than measuring the rim's own
        // brightness. A uniform magnification or a white outline fails this.
        let shift = |logical_y: f32| {
            let frame = &frames[0].0;
            let y = (logical_y * scale).round() as u32;
            let expected = 148. * scale + 0.67 * y as f32;
            let left = (expected - 36. * scale).round() as u32;
            let floor = frame.get_pixel(left, y)[1];
            let (weight, total) =
                (left..=(expected + 36. * scale).round() as u32).fold((0., 0.), |(w, t), x| {
                    let v = f32::from(frame.get_pixel(x, y)[1].saturating_sub(floor));
                    (w + v, t + v * x as f32)
                });
            assert!(weight > 0.);
            (total / weight - expected) / scale
        };
        let bends = [shift(44.), shift(95.), shift(145.)];
        println!("stripe displacement across lens, logical pixels: {bends:.1?}");
        assert!(bends[0] > 6. && bends[1].abs() < 4.5 && bends[2] < -6.);
        for y in 342..386 {
            for x in 74..388 {
                assert_eq!(sample(0, x as _, y as _), sample(1, x as _, y as _));
                assert_eq!(sample(0, x as _, y as _), sample(3, x as _, y as _));
            }
        }
        println!(
            "{}x{} scale={} clear, regular, dark, opaque, accessibility",
            frames[0].0.width(),
            frames[0].0.height(),
            scale
        );
    });
}

/// Use real controls, layout and icons, but never the user's desktop or media.
#[::core::prelude::v1::test]
#[ignore = "needs a fresh MAC_DESKTOP_PROFILE, render on a private desktop"]
fn control_center() {
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
    assert!(profile.is_absolute() && !profile.exists() && !config().exists());
    native::stress::isolated(move || {
        let files = profile.join("empty-desktop");
        fs::create_dir_all(&files).unwrap();
        crate::shell::DESKTOP_FIXTURE.set(files).unwrap();
        let chart_path = profile.join("ribbons.png");
        let source = if std::env::var_os("MAC_DESKTOP_BLUE").is_some() {
            blue_sky()
        } else {
            chart()
        };
        let mut image =
            image::RgbaImage::from_raw(W, H, source.as_bytes(0).unwrap().to_vec()).unwrap();
        for pixel in image.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        image.save(&chart_path).unwrap();
        let mut layout = Layout {
            keep_taskbar: true,
            disable_global_shortcuts: true,
            wallpaper: Some(chart_path.to_string_lossy().into_owned()),
            mac_mode: true,
            ..Default::default()
        };
        layout.experience.hide_widgets = true;
        fs::write(config(), serde_json::to_vec(&layout).unwrap()).unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let (app, boot) = crate::startup::Startup::initialize();
        app.with_assets(Assets).run(move |cx| {
            text_input::bind_keys(cx);
            let view = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(1190.), px(820.)),
                        ))),
                        show: true,
                        focus: false,
                        titlebar: None,
                        inactive_frame_interval: None,
                        window_background: WindowBackgroundAppearance::Opaque,
                        ..Default::default()
                    },
                    |w, cx| cx.new(|cx| Desktop::new(w, cx, true, Panel::Home, boot)),
                )
                .unwrap();
            cx.spawn(async move |cx| {
                let timer = cx.background_executor().clone();
                timer.timer(Duration::from_millis(1650)).await;
                view.update(cx, |d, w, cx| {
                    assert!(d.preview && d.preview_wallpaper && d.wallpaper_load.custom);
                    // The shell also adds virtual icons and shared shortcuts to
                    // an empty directory. Keep them out of the reference image.
                    d.files.items.clear();
                    d.show(Panel::Quick, w, cx);
                })
                .unwrap();
                timer.timer(Duration::from_millis(660)).await;
                for (name, dark, tint, panel) in [
                    ("control-light", false, 0, Panel::Quick),
                    ("control-night", true, 0, Panel::Quick),
                    ("control-default", false, 36, Panel::Quick),
                    ("notices-light", false, 0, Panel::Notices),
                    ("notices-night", true, 0, Panel::Notices),
                    ("notices-default", false, 36, Panel::Notices),
                ] {
                    view.update(cx, |d, w, cx| {
                        d.files.items.clear();
                        if d.panel != panel {
                            d.show(panel, w, cx);
                        }
                        if panel == Panel::Notices {
                            let now = chrono::Utc::now().timestamp();
                            d.notices = [
                                ("日程提醒", "设计评审", "下午 3:00 · 线上会议"),
                                ("文件传输", "传输完成", "已将 8 个项目保存到下载文件夹。"),
                                ("专注计时", "休息一下", "你已完成 25 分钟的专注时间。"),
                            ]
                            .into_iter()
                            .enumerate()
                            .map(|(i, (name, title, text))| system::Notice {
                                id: i as u32 + 1,
                                name: name.into(),
                                target: None,
                                title: title.into(),
                                text: text.into(),
                                created: now - 60 * (i as i64 * 7 + 1),
                            })
                            .collect();
                        }
                        d.layout.dark = Some(dark);
                        theme::set_dark(dark);
                        set_tint(Some(tint));
                        d.island = Default::default();
                        cx.notify();
                    })
                    .unwrap();
                    timer.timer(Duration::from_millis(490)).await;
                    view.update(cx, |d, w, _| {
                        assert!(d.panel == panel && d.wallpaper_load.custom);
                        if panel == Panel::Notices {
                            assert_eq!(d.notices.len(), 3);
                            assert_eq!(d.notices[0].name, "日程提醒");
                        }
                        let img = w.render_to_image().unwrap();
                        let scale = w.scale_factor();
                        let width = (430. * scale) as u32;
                        let height = (590. * scale) as u32;
                        let sample = image::imageops::crop_imm(
                            &img,
                            img.width() - width,
                            (34. * scale) as u32,
                            width,
                            height,
                        )
                        .to_image();
                        sample.save(profile.join(format!("{name}.png"))).unwrap();
                        println!("{name} width={width} height={height} dpi_scale={scale}");
                    })
                    .unwrap();
                }
                // Render the actual Dock with a deterministic set of pins.
                // Do not enumerate the user's pinned shortcuts or windows.
                view.update(cx, |d, w, cx| {
                    let system = PathBuf::from(std::env::var_os("WINDIR").unwrap());
                    d.layout.pinned = [
                        r"System32\notepad.exe",
                        r"System32\mspaint.exe",
                        r"ImmersiveControlPanel\SystemSettings.exe",
                    ]
                    .map(|file| system.join(file).to_string_lossy().into_owned())
                    .to_vec();
                    d.layout.dock_size = 56;
                    d.layout.auto_hide = false;
                    d.layout.magnify = false;
                    d.layout.dark = Some(false);
                    theme::set_dark(false);
                    d.loading_background = true;
                    d.background.clear();
                    d.tasks.clear();
                    d.dock_order.clear();
                    d.files.items.clear();
                    d.show(Panel::Home, w, cx);
                })
                .unwrap();
                timer.timer(Duration::from_millis(1050)).await;
                for opacity in [0, 50, 100] {
                    view.update(cx, |d, _, cx| {
                        d.layout.dock_tint = Some(opacity);
                        d.background.clear();
                        d.dock_order.clear();
                        d.files.items.clear();
                        cx.notify();
                    })
                    .unwrap();
                    timer.timer(Duration::from_millis(300)).await;
                    view.update(cx, |d, w, _| {
                        assert!(d.panel == Panel::Home);
                        let img = w.render_to_image().unwrap();
                        let width = (512. * w.scale_factor()) as u32;
                        let height = (108. * w.scale_factor()) as u32;
                        image::imageops::crop_imm(
                            &img,
                            (img.width() - width) / 2,
                            img.height() - height,
                            width,
                            height,
                        )
                        .to_image()
                        .save(profile.join(format!("dock-{opacity}.png")))
                        .unwrap();
                    })
                    .unwrap();
                }
                tx.send(true).unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        assert!(rx.try_recv().unwrap());
    });
}
