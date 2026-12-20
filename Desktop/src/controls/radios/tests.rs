use super::{Operation, Place, WifiAction, detail, wireless};
use crate::{Assets, Desktop, Layout, Page, Panel, config, native, settings_window, text_input};
use gpui::{
    AnyWindowHandle, AppContext, AsyncApp, Bounds, Focusable, KeyDownEvent, Keystroke, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point, WindowBounds,
    WindowHandle, WindowOptions, point, px, size,
};
use std::{cell::Cell, fs, path::PathBuf, time::Duration};

thread_local! {
    pub(super) static WIFI_BUTTON: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
}

#[test]
fn late_scan_cannot_replace_a_connection_or_cancel_discovery() {
    let mut state = Operation::default();
    let first = state.scan(false).unwrap();
    assert_eq!(state.scan(false), None);
    let second = state.scan(true).unwrap();
    assert!(!state.scanned(first));
    assert!(state.discovering);
    assert_eq!(state.scan(true), None);
    state.begin("连接中".into());
    assert!(!state.scanned(second));
    assert_eq!(state.scan(true), None);
    state.finish(Err("设备超时".into()), "已连接".into());
    assert!(matches!(state.message, Some(Err(_))));
    let last = state.scan(false).unwrap();
    assert!(state.scanned(last));
    assert!(!state.scanned(last));
    state.begin("连接中".into());
    state.finish(Ok(()), "已连接".into());
    assert!(!state.busy);
    assert!(matches!(state.message, Some(Ok(_))));
}

#[test]
fn personal_network_with_short_password_fails_before_adapter_access() {
    let target = wireless::test_personal_network();
    assert_eq!(target.action(), WifiAction::Password);
    assert!(target.change(Some("abc")).unwrap_err().contains("密码"));
}

#[test]
#[ignore = "GPUI on a private Windows desktop with a fresh MAC_DESKTOP_PROFILE"]
fn wireless_windows() {
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
    assert!(profile.is_absolute() && !profile.exists() && !config().exists());
    native::stress::isolated(move || {
        fs::create_dir_all(&profile).unwrap();
        let layout = Layout {
            disable_global_shortcuts: true,
            keep_taskbar: true,
            mac_mode: true,
            dark: Some(false),
            ..Layout::default()
        };
        fs::write(config(), serde_json::to_vec(&layout).unwrap()).unwrap();
        let (app, boot) = crate::startup::Startup::initialize();
        let (tx, rx) = std::sync::mpsc::channel();
        app.with_assets(Assets).run(move |cx| {
            text_input::bind_keys(cx);
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                            point(px(0.), px(0.)),
                            size(px(1200.), px(820.)),
                        ))),
                        focus: true,
                        show: true,
                        inactive_frame_interval: None,
                        ..Default::default()
                    },
                    |w, cx| cx.new(|cx| Desktop::new(w, cx, true, Panel::Home, boot)),
                )
                .unwrap();
            cx.spawn(async move |cx| {
                exercise(handle, cx).await;
                tx.send(()).unwrap();
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        rx.try_recv().expect("wireless UI test did not finish");
    })
}

fn click(target: AnyWindowHandle, position: Point<Pixels>, cx: &mut AsyncApp) {
    target
        .update(cx, |_, w, cx| {
            for e in [
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                }),
                PlatformInput::MouseDown(MouseDownEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                PlatformInput::MouseUp(MouseUpEvent {
                    position,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
            ] {
                w.dispatch_event(e, cx);
            }
        })
        .unwrap()
}

async fn exercise(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let settle = |ms| timer.timer(Duration::from_millis(ms));
    settle(800).await;
    for place in [Place::Popup, Place::Settings] {
        let target: AnyWindowHandle = if place == Place::Popup {
            handle
                .update(cx, |d, w, cx| d.show(Panel::Network, w, cx))
                .unwrap();
            handle.into()
        } else {
            handle
                .update(cx, |d, w, cx| {
                    d.show(Panel::Home, w, cx);
                    d.select_page(Page::Network, cx);
                    d.present_settings(cx);
                })
                .unwrap();
            settle(650).await;
            handle
                .update(cx, |d, _, cx| d.open_detail(detail::Pane::Wireless, cx))
                .unwrap();
            cx.update(|cx| settings_window::handle(cx)).unwrap().into()
        };
        settle(550).await;
        WIFI_BUTTON.set(None);
        // Invalidate any early hardware scan. All clicks target a synthetic
        // SSID with a null interface ID. Never submit a valid password.
        handle
            .update(cx, |d, _, cx| {
                let hw = &mut d.hardware;
                hw.wifi = Some(true);
                hw.network = "以太网".into();
                hw.ip = String::new();
                hw.radios.wifi.begin(String::new());
                hw.radios.wifi.busy = false;
                hw.radios.wifi.message = None;
                hw.radios.networks = Some(Ok(vec![wireless::test_personal_network()]));
                d.refresh_device_views(cx);
            })
            .unwrap();
        settle(400).await;
        for cancel in [true, false] {
            handle
                .update(cx, |d, _, _| {
                    let rows = d
                        .hardware
                        .radios
                        .networks
                        .as_ref()
                        .unwrap()
                        .as_ref()
                        .unwrap();
                    assert_eq!(rows.len(), 1);
                    assert!(rows[0].same_target(&wireless::test_personal_network()));
                })
                .unwrap();
            click(target, WIFI_BUTTON.get().expect("connection button"), cx);
            settle(230).await;
            let field = handle
                .update(cx, |d, _, cx| {
                    let prompt = d
                        .hardware
                        .radios
                        .password
                        .as_ref()
                        .expect("password editor");
                    assert!(prompt.place == place);
                    assert!(prompt.input.read(cx).text().is_empty());
                    prompt
                        .input
                        .update(cx, |input, cx| input.set_text("abc", cx));
                    prompt.input.clone()
                })
                .unwrap();
            settle(180).await;
            target
                .update(cx, |_, w, cx| {
                    assert!(field.focus_handle(cx).is_focused(w), "password lost focus");
                    let key = if cancel { "escape" } else { "enter" };
                    w.dispatch_event(
                        PlatformInput::KeyDown(KeyDownEvent {
                            keystroke: Keystroke::parse(key).unwrap(),
                            is_held: false,
                            prefer_character_input: false,
                        }),
                        cx,
                    );
                })
                .unwrap();
            settle(350).await;
            handle.update(cx, |d, _, cx| {
                assert!(d.hardware.radios.password.is_none());
                if place == Place::Settings {
                    assert_eq!(d.details.pane, Some(detail::Pane::Wireless));
                } else {
                    assert_eq!(d.panel, Panel::Network);
                }
                if !cancel {
                    assert!(field.read(cx).text().is_empty());
                    assert!(matches!(&d.hardware.radios.wifi.message, Some(Err(e)) if e.contains("密码")));
                }
            }).unwrap();
        }
    }
    eprintln!("network editor: popup + settings, click, focus, Esc, invalid Enter, cleared field");
    if !crate::glass::forced_solid() {
        handle
            .update(cx, |d, w, cx| {
                d.select_page(Page::Appearance, cx);
                d.show(Panel::Quick, w, cx);
            })
            .unwrap();
        settle(650).await;
        let settings: AnyWindowHandle = cx.update(|cx| settings_window::handle(cx)).unwrap().into();
        let rail = crate::controls::GLASS_RAIL.get().expect("glass slider");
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
                    assert_eq!(d.panel, Panel::Quick);
                })
                .unwrap();
        }
        eprintln!("appearance slider: 0 / 50 / 100");
    }
}
