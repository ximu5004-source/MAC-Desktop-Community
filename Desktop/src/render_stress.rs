//! Opt-in GPUI integration test. Its window lives on a disposable, non-input
//! Win32 desktop. Never install the shell or grab shortcuts from this test.
use super::{
    Assets, Bounds, Desktop, Duration, Instant, Layout, Panel, PathBuf, WindowBackgroundAppearance,
    WindowBounds, WindowOptions, config, diagnostics, fs, native, point, px, size, text_input,
};
use gpui::{AppContext, AsyncApp, WindowHandle};

#[test]
#[ignore = "set MAC_DESKTOP_PROFILE to a fresh test directory and enable frame diagnostics"]
fn live_rendered_launchpad_cycles() {
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").expect("test profile"));
    assert!(profile.is_absolute() && !profile.exists() && !config().exists());
    assert!(diagnostics::Timing::enabled());
    native::stress::isolated(move || {
        std::fs::create_dir_all(&profile).unwrap();
        let layout = Layout {
            disable_global_shortcuts: true,
            mac_mode: true,
            keep_taskbar: true,
            dock_size: 45,
            ..Layout::default()
        };
        fs::write(config(), serde_json::to_vec(&layout).unwrap()).unwrap();
        let _session = diagnostics::start("preview");
        let (tx, rx) = std::sync::mpsc::channel();
        let (app, boot) = crate::startup::Startup::initialize();
        app.with_assets(Assets).run(move |cx| {
            text_input::bind_keys(cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(1220.), px(790.)),
                        ))),
                        show: true,
                        focus: false,
                        inactive_frame_interval: None,
                        is_resizable: true,
                        window_background: WindowBackgroundAppearance::Opaque,
                        ..Default::default()
                    },
                    |w, cx| cx.new(|cx| Desktop::new(w, cx, true, Panel::Launch, boot)),
                )
                .expect("GPUI preview");
            cx.spawn(async move |cx| {
                let result = exercise(handle, cx).await;
                let _ = tx.send(result);
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let (times, idle) = rx.try_recv().expect("preview did not finish");
        native::stress::stats("launch_next_frame", times);
        println!("idle_launch_renders_per_2s={idle:?}");
        assert!(
            idle.iter().all(|n| *n < 30),
            "animation kept the idle window rendering"
        );
    });
}
async fn exercise(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) -> (Vec<u128>, [usize; 3]) {
    let rounds = std::env::var("MAC_DESKTOP_RENDER_ROUNDS")
        .ok()
        .and_then(|n| n.parse::<usize>().ok())
        .unwrap_or(6)
        .clamp(2, 32);
    let timer = cx.background_executor().clone();
    let pause = |ms| timer.timer(Duration::from_millis(ms));
    pause(2000).await;
    let mut frames = Vec::new();
    for i in 0..rounds {
        let large = i % 4 < 2;
        handle
            .update(cx, |d, w, cx| {
                assert!(d.preview && !d.apps.is_empty());
                assert_eq!(d.launch.direct_preview, i == 0);
                assert!(d.launch_covers_desktop());
                assert_eq!(native::shortcut_state(), (0, false));
                d.show(Panel::Home, w, cx);
            })
            .unwrap();
        pause(280).await;
        handle
            .update(cx, |d, w, _| {
                assert!(d.panel == Panel::Home, "Launchpad did not close");
                w.resize(if large {
                    size(px(3840.), px(2112.))
                } else {
                    size(px(1220.), px(790.))
                });
            })
            .unwrap();
        pause(320).await;
        let start = Instant::now();
        let (seen, observed) = std::sync::mpsc::channel();
        handle
            .update(cx, |d, w, cx| {
                d.show(Panel::Launch, w, cx);
                w.on_next_frame(move |_, _| {
                    let _ = seen.send(start.elapsed().as_micros());
                });
            })
            .unwrap();
        pause(350).await;
        frames.push(observed.try_recv().expect("expected launch frame"));
        let page = handle
            .update(cx, |d, _, cx| {
                assert!(d.panel == Panel::Launch);
                let (cols, capacity) = d.geometry();
                println!(
                    "launch_view round={i} width={} height={} cols={cols} capacity={capacity}",
                    d.screen[0], d.screen[1]
                );
                assert!(if large { capacity >= 60 } else { capacity < 60 });
                if d.filtered(cx).len() > capacity {
                    d.turn_page(1);
                    cx.notify();
                    1
                } else {
                    0
                }
            })
            .unwrap();
        pause(330).await;
        handle
            .update(cx, |d, _, _| {
                assert_eq!(d.launch_page, page, "page gesture did not settle");
                assert!(d.launch.renders.len() >= 2);
            })
            .unwrap();
    }

    pause(750).await;
    handle
        .update(cx, |d, _, _| d.launch.renders.clear())
        .unwrap();
    let start = Instant::now();
    pause(6000).await;
    let idle = handle
        .update(cx, |d, _, _| {
            let mut bins = [0; 60];
            for at in &d.launch.renders {
                if let Some(n) =
                    bins.get_mut((at.saturating_duration_since(start).as_millis() / 100) as usize)
                {
                    *n += 1usize;
                }
            }
            println!(
                "idle_renders_per_100ms={bins:?} attention={} playing={} page={}",
                d.attention.animating(),
                d.island.playing(),
                d.launch_page
            );
            std::array::from_fn(|i| bins[i * 20..(i + 1) * 20].iter().sum())
        })
        .unwrap();
    verify_interactions(handle, cx).await;
    (frames, idle)
}

async fn verify_interactions(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let pause = |ms| timer.timer(Duration::from_millis(ms));
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
    let bad = profile.join("损坏的图片.png");
    let pic = profile.join("桌面 背景.png");
    fs::write(&bad, [0x89, 0x50, 0x4e, 0x47]).unwrap();
    image::RgbaImage::from_pixel(127, 82, image::Rgba([40, 110, 171, 255]))
        .save(&pic)
        .unwrap();
    let select =
        |path: &std::path::Path| super::Action::Wallpaper(Some(path.display().to_string()));
    let (late, pending) = futures_channel::oneshot::channel();
    handle
        .update(cx, |d, w, cx| {
            Desktop::await_background(pending, cx);
            // Queue three changes before the decoder returns. Only the last
            // selection should be applied or persisted.
            d.dispatch(select(&bad), w, cx);
            d.dispatch(super::Action::Wallpaper(None), w, cx);
            d.dispatch(select(&pic), w, cx);
        })
        .unwrap();
    for _ in 0..80 {
        pause(25).await;
        if !handle.update(cx, |d, _, _| d.wallpaper_load.busy).unwrap() {
            break;
        }
    }
    let applied = handle
        .update(cx, |d, w, cx| {
            assert_eq!(d.layout.wallpaper.as_deref(), pic.to_str());
            assert_eq!(d.wallpaper.size(0).width.0, 127);
            assert!(d.wallpaper_load.custom);
            d.dispatch(select(&bad), w, cx);
            d.wallpaper.clone()
        })
        .unwrap();
    // Hold an earlier startup result until the new wallpaper is visible.
    // Wait for the consumer to release the stale image before checking.
    let image = super::art::wallpaper_placeholder();
    let released = std::sync::Arc::downgrade(&image);
    assert!(
        late.send(super::startup::Background {
            image,
            custom: false
        })
        .is_ok()
    );
    for _ in 0..80 {
        pause(25).await;
        if released.strong_count() == 0
            && !handle.update(cx, |d, _, _| d.wallpaper_load.busy).unwrap()
        {
            break;
        }
    }
    assert_eq!(released.strong_count(), 0);
    handle
        .update(cx, |d, _, _| {
            assert!(!d.wallpaper_load.busy);
            assert!(d.wallpaper == applied);
            assert!(d.wallpaper_load.custom);
            assert_eq!(d.layout.wallpaper.as_deref(), pic.to_str());
        })
        .unwrap();
    let disk: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
    assert_eq!(disk.wallpaper.as_deref(), pic.to_str());
    println!("wallpaper_last_selection_and_invalid_decode=ok");
    println!("wallpaper_delayed_startup_discarded=ok");

    let query = "未安装的 测试程序 9z034";
    for i in 0..12 {
        let personal = i % 2 == 0;
        handle
            .update(cx, |d, w, cx| {
                d.dispatch(super::Action::AllApps(personal), w, cx);
                assert_eq!(d.favorites, personal);
                assert!(d.query(cx).is_empty());
                assert_eq!(d.launch_page, 0);
                d.input.update(cx, |input, cx| input.set_text(query, cx));
            })
            .unwrap();
        pause(75).await;
        handle
            .update(cx, |d, _, cx| {
                assert_eq!(d.query(cx), query);
                assert!(d.filtered(cx).is_empty());
                d.clear(cx);
            })
            .unwrap();
        pause(165).await;
        handle
            .update(cx, |d, _, cx| {
                assert!(d.query(cx).is_empty());
                assert!(d.panel == Panel::Launch);
                if !personal {
                    assert!(!d.filtered(cx).is_empty());
                }
            })
            .unwrap();
    }
    println!("launch_switch_search_clear=12");
}
