//! An editor on a private desktop changes its own window style. Observe
//! real GPUI surfaces, without moving the physical cursor or sending input.
use super::*;
use crate::{display, native::surfaces::MENU_HEIGHT};
use windows::Win32::{
    Foundation::{POINT, RECT},
    Graphics::Gdi::{GetWindowRgnBox, NULLREGION, RGN_ERROR},
};

pub(super) const PLACE: u32 = WM_APP + 268;

pub(super) fn place_editor(hwnd: HWND, id: usize, maximize: bool) -> LRESULT {
    let full = id != 0 && !maximize;
    let Some(s) = display::screens()
        .into_iter()
        .find(|s| id == 0 || s.handle as usize == id)
    else {
        return LRESULT(0);
    };
    let (style, x, y, width, height) = if full {
        (WS_POPUP, s.left, s.top, s.width, s.height)
    } else {
        (WS_OVERLAPPEDWINDOW, s.left + 60, s.top + 50, 800, 460)
    };
    unsafe {
        if IsZoomed(hwnd).as_bool() {
            let _ = ShowWindow(hwnd, SW_RESTORE);
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, (WS_VISIBLE | style).0 as _);
        let placed = SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER | SWP_FRAMECHANGED,
        )
        .is_ok();
        if placed && maximize {
            let _ = ShowWindow(hwnd, SW_MAXIMIZE);
            return LRESULT(IsZoomed(hwnd).as_bool() as isize);
        }
        LRESULT(placed as isize)
    }
}

fn visible_cues() -> usize {
    let mut last = None;
    let mut n = 0;
    unsafe {
        while let Ok(h) = FindWindowExW(None, last, w!("STATIC"), None) {
            let mut pid = 0;
            GetWindowThreadProcessId(h, Some(&mut pid));
            let flags = WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_NOACTIVATE | WS_EX_TOPMOST;
            if pid == std::process::id()
                && IsWindowVisible(h).as_bool()
                && GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & flags.0 == flags.0
            {
                n += 1;
            }
            last = Some(h);
        }
    }
    n
}

fn capsule(cx: &mut AsyncApp, id: isize, label: &str) -> i32 {
    let menu = cx
        .update(|cx| {
            cx.windows().into_iter().find_map(|h| {
                let view = h.downcast::<Surface>()?;
                let s = view.read(cx).ok()?;
                (s.screen.handle == id && s.role == Role::Island).then_some(view)
            })
        })
        .unwrap();
    menu.update(cx, |s, w, _| {
        let mut bounds = RECT::default();
        unsafe { GetWindowRgnBox(HWND(s.raw as _), &mut bounds) };
        let width = bounds.right - bounds.left;
        let mut outer = RECT::default();
        unsafe { GetWindowRect(HWND(s.raw as _), &mut outer).unwrap() };
        assert!(
            (2 * (outer.left - s.screen.left) + bounds.left + bounds.right - s.screen.width).abs()
                <= 3,
            "off-centre {bounds:?}"
        );
        #[cfg(not(feature = "visual-tests"))]
        let _ = (w, label);
        #[cfg(feature = "visual-tests")]
        if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
            let image = w.render_to_image().unwrap();
            let mut image = image::DynamicImage::ImageRgba8(image);
            image = image.crop_imm(
                image.width().saturating_sub(680) / 2,
                0,
                680,
                image.height(),
            );
            image
                .save(config().parent().unwrap().join(format!("cap-{label}.png")))
                .unwrap();
        }
        width
    })
    .unwrap()
}

fn bars(cx: &mut AsyncApp, full: isize) {
    check_bars(cx, full, full, full);
}

fn check_bars(cx: &mut AsyncApp, full: isize, hidden_menu: isize, hidden_dock: isize) {
    cx.update(|cx| {
        for w in cx.windows() {
            let Some(view) = w.downcast::<Surface>() else {
                continue;
            };
            let s = view.read(cx).unwrap();
            let fullscreen = s.screen.handle == full;
            assert_eq!(
                native::fullscreen::edge_allowed(s.screen.handle),
                !fullscreen
            );
            match s.role {
                Role::Board => continue,
                Role::Menu => {
                    let h = HWND(s.raw as _);
                    let mut bounds = RECT::default();
                    let kind = unsafe { GetWindowRgnBox(h, &mut bounds) };
                    assert_ne!(kind, RGN_ERROR);
                    assert!(unsafe { IsWindowVisible(h) }.as_bool());
                    if fullscreen || s.screen.handle == hidden_menu {
                        assert_eq!(kind, NULLREGION, "hidden menu still intercepts input");
                    } else {
                        let margin = (20. * s.screen.scale()).ceil() as i32;
                        assert!((0..=margin).contains(&bounds.left));
                        assert!((0..=margin).contains(&(s.screen.width - bounds.right)));
                        assert!(bounds.right > bounds.left);
                    }
                }
                Role::Island => {
                    let h = HWND(s.raw as _);
                    let mut bounds = RECT::default();
                    let kind = unsafe { GetWindowRgnBox(h, &mut bounds) };
                    assert_ne!(kind, RGN_ERROR);
                    if fullscreen || !native::fullscreen::island_allowed(s.screen.handle) {
                        assert_eq!(kind, NULLREGION, "hidden island still intercepts input");
                        let center = POINT {
                            x: s.screen.left + s.screen.width / 2,
                            y: s.screen.top + (16. * s.screen.scale()) as i32,
                        };
                        let hit = unsafe { GetAncestor(WindowFromPoint(center), GA_ROOT) };
                        assert_ne!(hit, h, "hidden island owns the clock position");
                    } else {
                        let mut outer = RECT::default();
                        unsafe { GetWindowRect(h, &mut outer).unwrap() };
                        let center = s.screen.left + s.screen.width / 2 - outer.left;
                        assert!(bounds.left < center && bounds.right > center, "{bounds:?}");
                        assert!((center * 2 - bounds.left - bounds.right).abs() <= 3);
                        assert!(
                            bounds.top > 0
                                && bounds.bottom < (MENU_HEIGHT * s.screen.scale()).round() as i32
                        );
                    }
                }
                Role::Dock => {
                    if fullscreen {
                        assert!(!s.edge, "fullscreen left a pending edge reveal");
                    }
                    let visible = s.screen.handle != hidden_dock;
                    let region = unsafe { GetWindowRgnBox(HWND(s.raw as _), &mut RECT::default()) };
                    assert_ne!(region, RGN_ERROR);
                    assert_eq!(
                        region != NULLREGION,
                        visible,
                        "Win32 Dock {:?}",
                        s.screen.handle
                    );
                    assert_eq!(s.region.as_ref().unwrap().visible(), visible);
                }
            }
        }
    });
}

// Verify cross-process input, not just the apparent opacity of the GPUI window.
fn check_clock_and_margins(cx: &mut AsyncApp, id: isize, editor: HWND) {
    cx.update(|cx| {
        let island = cx
            .windows()
            .into_iter()
            .find_map(|w| {
                let s = w.downcast::<Surface>()?.read(cx).ok()?;
                (s.role == Role::Island && s.screen.handle == id).then_some(HWND(s.raw as _))
            })
            .unwrap();
        let mut outer = RECT::default();
        let mut region = RECT::default();
        unsafe {
            GetWindowRect(island, &mut outer).unwrap();
            assert_ne!(GetWindowRgnBox(island, &mut region), NULLREGION);
        }
        let x = outer.left + (region.left + region.right) / 2;
        let y = outer.top + (region.top + region.bottom) / 2;
        let hit = |x, y| unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
        assert_eq!(hit(x, y), island, "visible clock not clickable");
        for (sx, sy) in [
            (outer.left + region.left - 2, y),
            (outer.left + region.right + 2, y),
            (x, outer.top + region.top - 1),
            (x, outer.top + region.bottom),
            (outer.left + region.left, outer.top + region.top),
        ] {
            assert_eq!(
                hit(sx, sy),
                editor,
                "transparent island margin covered editor at {sx},{sy}"
            );
        }
    });
}

// Sample the actual HWND and its native hit region while the two sides of
// the menu fade in both directions. A final screenshot misses a one-frame jump.
async fn capture_during_maximize(cx: &mut AsyncApp, id: isize, set: impl Fn(isize, bool)) {
    let timer = cx.background_executor().clone();
    let (screen, raw) = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .find_map(|w| {
                let view = w.downcast::<Surface>()?;
                let s = view.read(cx).ok()?;
                (s.role == Role::Island && s.screen.handle == id).then_some((s.screen, s.raw))
            })
            .unwrap()
    });
    let rect = || {
        let h = HWND(raw as _);
        let mut frame = RECT::default();
        let mut visible = RECT::default();
        unsafe {
            GetWindowRect(h, &mut frame).unwrap();
            let region = GetWindowRgnBox(h, &mut visible);
            assert_ne!(region, RGN_ERROR);
            assert_ne!(region, NULLREGION, "island disappeared for a frame");
        }
        // The clock can change width at a minute boundary. Its centre and height stay fixed.
        (
            frame,
            frame.top + visible.top,
            frame.top + visible.bottom,
            2 * frame.left + visible.left + visible.right,
        )
    };
    let expected = rect();
    let proposed = native::fullscreen::work_area_changes();
    let overlay = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            w!("BUTTON"),
            w!("Private picker"),
            WS_VISIBLE | WS_POPUP,
            screen.left,
            screen.top,
            screen.width,
            (50. * screen.scale()).ceil() as i32,
            None,
            None,
            None,
            None,
        )
        .unwrap()
    };
    // Opening a status popup on another screen must not lift these
    // strips through the picker's magnification surface.
    let other = cx.update(|cx| {
        cx.windows().into_iter().find_map(|w| {
            let s = w.downcast::<Surface>()?.read(cx).ok()?;
            (s.role == Role::Dock && s.screen.handle != id).then_some(s.raw)
        })
    });
    let mut samples = 0;
    for maximize in [false, true, false, true] {
        set(if maximize { id } else { 0 }, maximize);
        if let Some(h) = other {
            native::raise_companions(HWND(h as _));
        }
        for _ in 0..25 {
            timer.timer(Duration::from_millis(20)).await;
            let now = rect();
            assert_eq!(now.0, expected.0);
            assert_eq!((now.1, now.2), (expected.1, expected.2));
            assert!((now.3 - expected.3).abs() <= 2, "island moved horizontally");
            let center = POINT {
                x: screen.left + screen.width / 2,
                y: screen.top + 12,
            };
            assert!(
                !native::owns_hover_at(HWND(raw as _), center),
                "a stale hover broke through a picker"
            );
            for x in [20, screen.width / 2, screen.width - 20] {
                native::fullscreen::check_capture_tool(
                    overlay,
                    POINT {
                        x: screen.left + x,
                        y: screen.top + 12,
                    },
                );
            }
            samples += 1;
        }
        timer.timer(Duration::from_millis(230)).await;
        check_bars(cx, 0, if maximize { id } else { 0 }, 0);
    }
    unsafe {
        DestroyWindow(overlay).unwrap();
    }
    assert_eq!(
        native::fullscreen::work_area_changes(),
        proposed,
        "maximizing changed an AppBar"
    );
    println!("picker top and island stable samples={samples} appbar_changes=0");
}

fn capture_tool(cx: &mut AsyncApp, id: isize) {
    let (screen, raw) = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Surface>())
            .find_map(|w| {
                let s = w.read(cx).unwrap();
                (s.role == Role::Dock && s.screen.handle == id).then_some((s.screen, s.raw))
            })
            .expect("monitor Dock")
    });
    let dock = HWND(raw as _);
    unsafe {
        let overlay = CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_TOPMOST | WS_EX_NOACTIVATE,
            w!("BUTTON"),
            w!("Capture fixture"),
            WS_VISIBLE | WS_POPUP,
            screen.left,
            screen.top,
            screen.width,
            screen.height,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        let edge = POINT {
            x: screen.left + screen.width / 2,
            y: screen.top + screen.height - 2,
        };
        native::fullscreen::check_capture_tool(overlay, edge);
        let before = GetWindow(dock, GW_HWNDPREV).unwrap();
        for _ in 0..128 {
            super::super::retain_dock_layer(dock);
        }
        assert_eq!(GetWindow(dock, GW_HWNDPREV).unwrap(), before);
        native::fullscreen::check_capture_tool(overlay, edge);
        DestroyWindow(overlay).unwrap();
    }
    println!("overlay stays above Dock after 128 edge transitions");
}

// Deliver an edge that was already queued when the window switched modes.
// The private desktop must never move the user's real cursor.
fn queue_edge(cx: &mut AsyncApp, id: isize) {
    let dock = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|w| w.downcast::<Surface>())
            .find(|w| {
                let s = w.read(cx).unwrap();
                s.role == Role::Dock && s.screen.handle == id
            })
            .expect("monitor Dock")
    });
    dock.update(cx, |s, _, cx| {
        s.edge = true;
        cx.notify();
    })
    .unwrap();
}

pub(super) async fn run(handle: WindowHandle<Desktop>, frame: isize, cx: &mut AsyncApp) {
    #[cfg(feature = "visual-tests")]
    if std::env::var_os("MAC_DESKTOP_ISLAND_GALLERY").is_some() {
        crate::island::behavior_tests::gallery(handle, cx).await;
        return;
    }

    stress::assert_worker_desktop();
    let timer = cx.background_executor().clone();
    let wait = |ms| timer.timer(Duration::from_millis(ms));
    let screens = handle
        .update(cx, |d, _, cx| {
            d.layout.auto_hide = false;
            d.layout.pinned = vec!["Weixin.exe".into(), "WXWork.exe".into()];
            d.layout.hide_when_maximized = Some(false);
            d.original.delay_to_show = 100;
            d.notice_epoch += 1;
            d.notice_issue = Some("fixture".into());
            d.attention.notices(&[]);
            cx.notify();
            d.monitors
                .iter()
                .map(|m| m.screen.handle)
                .collect::<Vec<_>>()
        })
        .unwrap();
    let set = |id, maximized: bool| {
        assert_eq!(
            editor_message(
                HWND(frame as _),
                PLACE,
                WPARAM(id as usize),
                LPARAM(maximized as isize)
            ),
            1
        )
    };
    // Move a real window owned by the fixture process through the strip.
    // Ask Windows which HWND and non-client control would receive each click.
    let editor = HWND(frame as _);
    for screen in display::screens() {
        let id = screen.handle;
        let right = screen.left + screen.width;
        // Cover the center and both transparent shoulders of the island HWND.
        let width = (screen.width - 24).max(1);
        set(0, false);
        unsafe {
            SetWindowPos(
                editor,
                None,
                right - width,
                screen.top,
                width,
                460,
                SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS,
            )
            .unwrap();
        }
        wait(850).await;
        assert!(!unsafe { IsZoomed(editor) }.as_bool());
        check_bars(cx, 0, id, 0);
        check_clock_and_margins(cx, id, editor);
        let mut targets = std::collections::BTreeSet::new();
        let mut outer = RECT::default();
        unsafe { GetWindowRect(editor, &mut outer).unwrap() };
        let mut hits = std::collections::BTreeSet::new();
        let y = outer.top + (20. * screen.scale()) as i32;
        for gap in (10..170).step_by(4) {
            let x = outer.right - (gap as f32 * screen.scale()) as i32;
            let coord = (x as u16 as u32) | ((y as u16 as u32) << 16);
            let code =
                editor_message(editor, WM_NCHITTEST, WPARAM(0), LPARAM(coord as isize)) as u32;
            hits.insert(code);
            if [HTCLOSE, HTMAXBUTTON, HTMINBUTTON].contains(&code) {
                let hit = unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
                assert_eq!(hit, editor, "caption hit {code} covered at {x},{y}");
                targets.insert(code);
            }
        }
        assert_eq!(
            targets.len(),
            3,
            "expected all three window buttons: {targets:?} frame={outer:?}, codes={hits:?}"
        );
        set(0, false);
        wait(850).await;
        bars(cx, 0);
        println!("caption overlap: minimize / maximize / close unobstructed and restored");
    }
    handle
        .update(cx, |d, _, cx| {
            d.select_page(crate::Page::Desktop, cx);
            d.present_settings(cx);
        })
        .unwrap();
    wait(950).await;
    let settings = cx.update(|cx| crate::settings_window::handle(cx)).unwrap();
    for (i, &id) in screens.iter().enumerate() {
        set(id, true);
        wait(900).await;
        check_bars(cx, 0, id, 0);
        check_clock_and_margins(cx, id, editor);
        println!("island display={i} maximized=true center_click=true margins_passthrough=true");
        for keep in [true, false] {
            let button = crate::controls::MAXIMIZED_MENU_BUTTON
                .get()
                .expect("maximize menu switch");
            super::dock_press(
                settings.into(),
                [button.x.into(), button.y.into()],
                gpui::MouseButton::Left,
                cx,
            );
            wait(480).await;
            let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
            assert_eq!(saved.keep_menu_when_maximized, keep);
            assert!(!saved.keep_bars_in_fullscreen && !saved.hide_dock_on_maximize());
            check_bars(cx, 0, if keep { 0 } else { id }, 0);
        }
        capture_during_maximize(cx, id, set).await;
        let base = capsule(cx, id, "idle");
        let send = |cx: &mut AsyncApp, number: u32, names: &[&str]| {
            let batch = names
                .iter()
                .enumerate()
                .map(|(j, name)| crate::system::Notice {
                    id: 1000 + 10 * number + j as u32,
                    name: (*name).into(),
                    title: "private sender".into(),
                    text: "private body".into(),
                    target: None,
                    created: number as i64,
                })
                .collect::<Vec<_>>();
            handle
                .update(cx, |d, _, _| d.attention.notices(&batch))
                .unwrap();
        };
        let menu = cx.update(|cx| {
            cx.windows()
                .into_iter()
                .filter_map(|w| w.downcast::<Surface>())
                .find(|v| {
                    let surface = v.read(cx).unwrap();
                    surface.role == Role::Island && surface.screen.handle == id
                })
                .unwrap()
        });
        for pause in [true, false] {
            menu.update(cx, |_, w, cx| {
                let at = gpui::point(w.viewport_size().width * 0.5, gpui::px(13.));
                crate::test_input::press_using(
                    w,
                    cx,
                    at,
                    gpui::MouseButton::Left,
                    false,
                    gpui::Modifiers {
                        alt: true,
                        ..Default::default()
                    },
                );
            })
            .unwrap();
            wait(360).await;
            let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
            assert_eq!(saved.quiet_badges, pause);
            if pause {
                send(cx, 10, &["企微"]);
                wait(540).await;
                assert!(capsule(cx, id, "quiet") > base);
            } else {
                assert_eq!(capsule(cx, id, "resumed"), base);
            }
            handle
                .update(cx, |d, _, _| {
                    assert!(d.island_messages.is_empty());
                    assert_ne!(d.panel, Panel::Island);
                })
                .unwrap();
        }
        println!("alt-click clock toggled Focus twice without opening the island");
        send(cx, 1, &["微信"]);
        wait(600).await;
        assert_eq!(visible_cues(), 0, "chat still spawned a native strip");
        let wechat = capsule(cx, id, "wechat");
        assert!(wechat > base + 55, "{wechat} vs {base}");
        handle
            .update(cx, |d, _, _| {
                assert_eq!(d.island_messages.len(), 1);
                assert!(d.island_messages.contains_key(&id));
            })
            .unwrap();
        wait(4350).await;
        assert_eq!(capsule(cx, id, "hold"), wechat);
        wait(1060).await;
        assert_eq!(capsule(cx, id, "restored"), base);
        send(cx, 2, &["飞书", "企业微信"]);
        wait(610).await;
        let both = capsule(cx, id, "pair");
        assert!(both > wechat);
        assert_eq!(visible_cues(), 0);
        println!(
            "maximized display={i} switch_clicks=2 persisted=true base={base} wechat={wechat} feishu_wecom={both} duration_checked=true"
        );
        // Stagger an independent third client. The older pair must expire
        // while the new arrival is still at full width on this display.
        wait(1510).await;
        send(cx, 3, &["微信"]);
        wait(620).await;
        assert!(capsule(cx, id, "triple") > both);
        wait(3410).await;
        assert_eq!(capsule(cx, id, "staggered"), wechat);
        assert_eq!(visible_cues(), 0);
        println!("independent 5s read times; late WeChat arrival did not prolong Feishu or WeCom");
        // Go directly from a maximized editor with a live cue to an edge-to-edge
        // WS_POPUP. The old cue has not yet reached its natural expiration.
        set(id, false);
        wait(900).await;
        bars(cx, id);
        assert_eq!(visible_cues(), 0, "an existing cue survived fullscreen");
        assert!(
            handle
                .update(cx, |d, _, _| d.island_messages.is_empty())
                .unwrap()
        );
        for keep in [true, false] {
            let button = crate::controls::FULLSCREEN_BUTTON
                .get()
                .expect("fullscreen switch");
            super::dock_press(
                settings.into(),
                [button.x.into(), button.y.into()],
                gpui::MouseButton::Left,
                cx,
            );
            wait(480).await;
            let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
            assert_eq!(saved.keep_bars_in_fullscreen, keep);
            assert!(!saved.auto_hide && !saved.hide_dock_on_maximize());
            assert!(
                !native::fullscreen::island_allowed(id),
                "bar preference revived the fullscreen island"
            );
            bars(cx, if keep { 0 } else { id });
        }
        println!("fullscreen display={i} switch_clicks=2 persisted=true real_window_regions=true");
        let notify = |quiet, cx: &mut AsyncApp| {
            handle
                .update(cx, |d, _, _| {
                    d.layout.quiet_badges = quiet;
                    d.attention.notices(&[crate::system::Notice {
                        id: 2 * i as u32 + u32::from(quiet),
                        name: if i % 2 == 0 { "微信" } else { "企业微信" }.into(),
                        title: String::new(),
                        text: String::new(),
                        target: None,
                        created: 123,
                    }]);
                })
                .unwrap();
        };
        notify(true, cx);
        wait(460).await;
        assert_eq!(visible_cues(), 0);
        // Even a distinct burst with notifications enabled must stay hidden.
        wait(1200).await;
        notify(false, cx);
        queue_edge(cx, id);
        wait(550).await;
        bars(cx, id);
        assert_eq!(visible_cues(), 0);
        wait(1450).await;
        // Restore the maximized frame without a windowed stop. The island
        // returns, and this time the Dock should respond to the bottom edge.
        handle
            .update(cx, |d, _, cx| {
                d.layout.hide_when_maximized = Some(true);
                cx.notify();
            })
            .unwrap();
        set(id, true);
        wait(900).await;
        check_bars(cx, 0, id, id);
        capture_tool(cx, id);
        assert_eq!(visible_cues(), 0, "fullscreen cue replayed on exit");
        assert_eq!(capsule(cx, id, "after-fullscreen"), base);
        queue_edge(cx, id);
        wait(550).await;
        check_bars(cx, 0, id, 0);
        handle
            .update(cx, |d, _, cx| {
                d.layout.hide_when_maximized = Some(false);
                cx.notify();
            })
            .unwrap();
        // Exercise real pointer routing and actual restore on private test
        // windows. The mock messenger names never trigger a program launch.
        for (which, (name, exe)) in [
            ("微信", "Weixin.exe"),
            ("企业微信", "WXWork.exe"),
            ("飞书", "Feishu.exe"),
        ]
        .into_iter()
        .enumerate()
        {
            set(id, true);
            wait(650).await;
            let target = unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("Island test"),
                    WS_OVERLAPPEDWINDOW,
                    40,
                    45,
                    530,
                    270,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            };
            unsafe {
                let _ = ShowWindow(target, SW_SHOWMINNOACTIVE);
            }
            assert!(unsafe { IsIconic(target) }.as_bool());
            crate::island::CHAT_LABELS.set([None; 3]);
            send(cx, 50 + which as u32, &[name]);
            wait(550).await;
            let at = crate::island::CHAT_LABELS.get()[which].expect("interactive name available");
            let stub = crate::shell::Task {
                handle: target.0 as isize,
                pid: std::process::id(),
                title: name.into(),
                path: exe.into(),
                app_id: None,
            };
            menu.update(cx, |surface, w, cx| {
                let old = surface
                    .state
                    .update(cx, |d, _| std::mem::replace(&mut d.tasks, vec![stub]));
                crate::test_input::press(w, cx, at, gpui::MouseButton::Left, false);
                surface.state.update(cx, |d, _| {
                    d.tasks = old;
                    assert_ne!(d.panel, Panel::Island);
                    assert_ne!(d.panel, Panel::Notices);
                });
            })
            .unwrap();
            wait(230).await;
            assert!(
                !unsafe { IsIconic(target) }.as_bool(),
                "client {which} did not restore"
            );
            unsafe {
                DestroyWindow(target).unwrap();
            }
            wait(560).await;
        }
        println!("Restored three private HWNDs through separate messenger labels");
        // The next monitor starts with no pending pointer or message state.
        set(id, false);
        wait(850).await;
        bars(cx, id);
        set(0, false);
        wait(1050).await;
        bars(cx, 0);
        assert_eq!(visible_cues(), 0);
        println!(
            "fullscreen display={i} island=false edge=false cue=false maximize_edge=true restored=true"
        );
    }
    let hidden_docks = |cx: &mut AsyncApp| {
        cx.update(|cx| {
            cx.windows()
                .into_iter()
                .filter_map(|w| w.downcast::<Surface>())
                .filter(|w| {
                    let s = w.read(cx).unwrap();
                    s.role == Role::Dock && !s.region.as_ref().unwrap().visible()
                })
                .count()
        })
    };
    handle
        .update(cx, |d, _, cx| {
            d.attention = Default::default();
            d.attention.notices(&[]);
            d.layout.auto_hide = true;
            d.original.delay_to_hide = 100;
            cx.notify();
        })
        .unwrap();
    wait(780).await;
    assert_eq!(hidden_docks(cx), screens.len());
    handle
        .update(cx, |d, _, _| {
            d.attention.notices(&[crate::system::Notice {
                id: 1234,
                name: "企业微信".into(),
                title: String::new(),
                text: String::new(),
                target: None,
                created: 555,
            }])
        })
        .unwrap();
    wait(650).await;
    assert_eq!(hidden_docks(cx), 0);
    assert_eq!(visible_cues(), 0);
    wait(1950).await;
    assert_eq!(hidden_docks(cx), screens.len());
    println!("windowed auto_hide=true message_reveal=true auto_return=true");
    island_tasks(handle, cx).await;
}

async fn island_tasks(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let wait = |ms| timer.timer(Duration::from_millis(ms));
    handle
        .update(cx, |d, w, cx| {
            d.layout.organizer.widgets = serde_json::json!({"items":[]});
            d.show(Panel::Island, w, cx);
        })
        .unwrap();
    wait(680).await;
    let tab = crate::island::TASK_TAB.get().expect("island to-do tab");
    super::dock_press(
        handle.into(),
        [tab.x.into(), tab.y.into()],
        gpui::MouseButton::Left,
        cx,
    );
    wait(350).await;
    handle
        .update(cx, |d, w, cx| {
            assert!(d.island.showing_tasks());
            assert_eq!(d.panel, Panel::Island);
            d.input.update(cx, |t, cx| t.set_text("整理设计稿", cx));
            d.confirm(w, cx);
            assert_eq!(d.layout.organizer.widgets["items"][0]["text"], "整理设计稿");
            assert!(d.query(cx).is_empty());
        })
        .unwrap();
    wait(350).await;
    for done in [true, false] {
        let row = crate::island::FIRST_TASK.get().expect("island task");
        super::dock_press(
            handle.into(),
            [row.x.into(), row.y.into()],
            gpui::MouseButton::Left,
            cx,
        );
        wait(300).await;
        let saved: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(saved.organizer.widgets["items"][0]["done"], done);
    }
    println!("island tasks tab=true confirmed=true persisted=true complete=true undo=true");
}
