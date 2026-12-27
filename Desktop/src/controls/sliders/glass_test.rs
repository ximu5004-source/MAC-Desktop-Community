//! Exercise both opacity controls on the isolated Settings window. Events
//! go through GPUI, with no OS input synthesis or changes to user settings.
use crate::controls::{DOCK_RAIL, DOCK_TINT_RESET, GLASS_RAIL, GLASS_TINT_RESET};
use crate::{Desktop, Layout, Page, Panel, config, settings_window};
use gpui::{
    AnyWindowHandle, AsyncApp, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, WindowHandle, point, px,
};
#[cfg(feature = "visual-tests")]
use std::path::PathBuf;
use std::{fs, time::Duration};

#[test]
fn finds_the_two_glass_settings_without_hijacking_dock_search() {
    for query in [
        "Dock 透明度",
        "dock不透明度",
        "面板不透明度",
        "液态玻璃",
        "程序坞透明度",
    ] {
        assert!(Page::search_page(query) == Some(Page::Appearance));
    }
    assert!(Page::search_page("Dock") == Some(Page::Desktop));
}

fn click(target: AnyWindowHandle, position: Point<Pixels>, cx: &mut AsyncApp) {
    target
        .update(cx, |_, w, cx| {
            crate::test_input::press(w, cx, position, MouseButton::Left, true)
        })
        .unwrap();
}

pub(crate) async fn exercise_glass_settings(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let settle = |ms| timer.timer(Duration::from_millis(ms));
    if !crate::glass::forced_solid() {
        handle
            .update(cx, |d, w, cx| {
                #[cfg(feature = "visual-tests")]
                {
                    d.wallpaper = crate::glass::visual::blue_sky();
                }
                d.select_page(Page::Appearance, cx);
                d.show(Panel::Quick, w, cx);
            })
            .unwrap();
        settle(650).await;
        let settings: AnyWindowHandle = cx.update(|cx| settings_window::handle(cx)).unwrap().into();
        let rail = GLASS_RAIL.get().expect("glass slider");
        let dock = DOCK_RAIL.get().expect("Dock slider");
        assert!(dock.top() >= rail.bottom());
        assert!(rail.size.width > px(80.) && rail.size.height >= px(20.));
        for (x, expected) in [
            (rail.left() + px(1.), 0),
            (rail.center().x, 50),
            (rail.right() - px(1.), 100),
        ] {
            click(settings, point(x, rail.center().y), cx);
            settle(240).await;
            handle
                .update(cx, |d, _, _| {
                    assert_eq!(d.layout.glass_tint, Some(expected));
                    assert_eq!(d.layout.dock_tint, None);
                    assert_eq!(d.panel, Panel::Quick);
                })
                .unwrap();
        }
        click(settings, point(rail.left() + px(1.), rail.center().y), cx);
        settle(230).await;
        for (x, expected) in [
            (dock.right() - px(1.), 100),
            (dock.center().x, 50),
            (dock.left() + px(1.), 0),
        ] {
            click(settings, point(x, dock.center().y), cx);
            settle(240).await;
            let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
            assert_eq!(saved.glass_tint, Some(0));
            assert_eq!(saved.dock_tint, Some(expected));
            #[cfg(feature = "visual-tests")]
            if let Some(dir) = std::env::var_os("MAC_DESKTOP_GLASS_FIXTURE") {
                let dir = PathBuf::from(dir);
                assert!(dir.is_absolute());
                fs::create_dir_all(&dir).unwrap();
                settings
                    .update(cx, |_, w, _| {
                        let image = w.render_to_image().unwrap();
                        let scale = w.scale_factor();
                        let left = (256. * scale) as u32;
                        let top =
                            (f32::from((rail.center().y - px(228.)).max(px(0.))) * scale) as u32;
                        let width = image.width() - left - (12. * scale) as u32;
                        let height = ((316. * scale) as u32).min(image.height() - top);
                        image::imageops::crop_imm(&image, left, top, width, height)
                            .to_image()
                            .save(dir.join(format!("settings-dock-{expected}.png")))
                            .unwrap();
                    })
                    .unwrap();
            }
        }
        let reset = DOCK_TINT_RESET.get().unwrap();
        click(settings, reset, cx);
        settle(240).await;
        let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(saved.dock_tint, None);
        assert_eq!(saved.glass_tint, Some(0));
        // Many move events must not write a half-dragged preference to disk.
        let start = point(dock.left() + px(9.), dock.center().y);
        let end = point(dock.right() - px(9.), dock.center().y);
        let motion = |at, pressed_button| {
            PlatformInput::MouseMove(MouseMoveEvent {
                position: at,
                pressed_button,
                ..Default::default()
            })
        };
        settings
            .update(cx, |_, w, cx| {
                w.dispatch_event(motion(start, None), cx);
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: start,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                for n in 1..=240 {
                    let at = point(start.x + (end.x - start.x) * (n as f32 / 240.), start.y);
                    w.dispatch_event(motion(at, Some(MouseButton::Left)), cx);
                }
            })
            .unwrap();
        handle
            .update(cx, |d, _, _| {
                assert_eq!(d.layout.dock_tint, Some(100));
                assert!(d.dragging_slider.active());
            })
            .unwrap();
        let mid: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(mid.dock_tint, None);
        settings
            .update(cx, |_, w, cx| {
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: end,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
        settle(230).await;
        let panel_reset = GLASS_TINT_RESET.get().unwrap();
        click(settings, panel_reset, cx);
        settle(240).await;
        let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(saved.dock_tint, Some(100));
        assert_eq!(saved.glass_tint, None);
        DOCK_RAIL.set(None);
        handle
            .update(cx, |d, _, cx| {
                assert!(!d.dragging_slider.active());
                d.select_page(Page::Desktop, cx);
            })
            .unwrap();
        settle(550).await;
        let other = DOCK_RAIL.get().expect("Dock slider on Desktop page");
        click(settings, other.center(), cx);
        settle(250).await;
        let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(saved.dock_tint, Some(50));
        assert_eq!(saved.glass_tint, None);
        eprintln!(
            "glass: 0/50/100, independent resets, persisted on release, 240 moves, both settings pages"
        );
    }
}
