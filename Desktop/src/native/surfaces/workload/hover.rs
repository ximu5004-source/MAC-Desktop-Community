//! Exercise the actual Win32 hover callbacks without moving the user's pointer.
use super::*;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;

pub(super) async fn run(frame: isize, displays: usize, cx: &mut AsyncApp) {
    const CYCLES: i32 = 20;
    let timer = cx.background_executor().clone();
    let delay = |ms| timer.timer(Duration::from_millis(ms));
    let boards = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                h.downcast::<Surface>()?;
                h.read::<Surface, _, _>(cx, |s, cx| {
                    let s = s.read(cx);
                    (s.role == Role::Board).then_some((s.raw, s.screen))
                })
                .unwrap()
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(boards.len(), displays);
    delay(2000).await;
    let [idle, _, _] = report("idle");
    let mut worst = 0;
    for (raw, screen) in boards {
        assert_ne!(raw, 0);
        let before = counters(frame);
        // The desktop fixture is empty. Stay clear of widgets at the left
        // edge, the menu bar and Dock. Vary x to defeat duplicate filtering.
        for i in 0..CYCLES {
            let x = screen.width / 2 + i;
            let y = screen.height / 2;
            for (msg, pos) in [(WM_MOUSEMOVE, (y << 16) | x), (WM_MOUSELEAVE, 0)] {
                unsafe { PostMessageW(Some(HWND(raw as _)), msg, WPARAM(0), LPARAM(pos as isize)) }
                    .unwrap();
                delay(45).await;
            }
        }
        delay(200).await;
        let after = counters(frame);
        let [draws, _, _] = report("blank_hover");
        println!(
            "blank_hover origin=({}, {}) cycles={CYCLES} boards={draws} idle={idle} editor_paints={} sizes={} positions={} chars={}",
            screen.left,
            screen.top,
            after[0] - before[0],
            after[1] - before[1],
            after[2] - before[2],
            after[3] - before[3]
        );
        assert_eq!(
            before[..4],
            after[..4],
            "desktop hover disturbed the editor"
        );
        worst = worst.max(draws);
    }
    // Allow periodic widget clock updates and asynchronous asset completions.
    assert!(
        worst <= idle + 4 && worst < CYCLES as usize / 2,
        "blank hover repainted the desktop: worst={worst}, idle={idle}"
    );
}

/// Drive the rendered hitbox directly. TrackMouseEvent can post an immediate
/// leave for synthetic moves while the physical cursor is on another desktop.
pub(super) async fn icon(
    board: gpui::AnyWindowHandle,
    handle: WindowHandle<Desktop>,
    cx: &mut AsyncApp,
) {
    let timer = cx.background_executor().clone();
    let [x, y] = handle
        .update(cx, |d, _, _| d.selection.positions["::marquee-0"])
        .unwrap();
    use gpui::{MouseExitEvent, MouseMoveEvent, PlatformInput, point, px};
    let position = point(px(x + 50.), px(y + 38.));
    for _ in 0..2 {
        for inside in [true, false] {
            let event = if inside {
                PlatformInput::MouseMove(MouseMoveEvent {
                    position,
                    ..Default::default()
                })
            } else {
                PlatformInput::MouseExited(MouseExitEvent {
                    position,
                    ..Default::default()
                })
            };
            board
                .update(cx, |_, w, cx| {
                    w.dispatch_event(event, cx);
                })
                .unwrap();
            timer.timer(Duration::from_millis(130)).await;
            let [draws, _, _] = report("icon_hover");
            assert!(draws > 0, "missing icon feedback inside={inside}");
        }
    }
}

pub(super) async fn transitions(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let delay = |ms| timer.timer(Duration::from_millis(ms));
    let boards = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                let view = h.downcast::<Surface>()?;
                let (role, primary, raw) = h
                    .read::<Surface, _, _>(cx, |s, cx| {
                        let s = s.read(cx);
                        (s.role, s.screen.primary, s.raw)
                    })
                    .unwrap();
                (role == Role::Board).then_some((view, primary, raw))
            })
            .collect::<Vec<_>>()
    });
    let (_, _, raw) = *boards.iter().find(|(_, primary, _)| *primary).unwrap();
    let saved = handle
        .update(cx, |d, _, cx| {
            let saved = std::mem::replace(
                &mut d.layout.organizer.widgets,
                serde_json::json!({"weather":true,"clock":true,"calendar":true,"tasks":true}),
            );
            d.update_widget_focus(Some(false), cx);
            d.refresh_board(cx);
            saved
        })
        .unwrap();
    delay(450).await;
    let solid = crate::glass::active_regions(raw);
    report("widget_setup");
    for active in [true, false, true, false] {
        handle
            .update(cx, |d, _, cx| d.update_widget_focus(Some(active), cx))
            .unwrap();
        delay(390).await;
        let [n, _, _, others, _, _] = DRAWS.get();
        report("widget_focus");
        assert!(
            n > 0 && others == 0,
            "focus must affect only the widget host"
        );
        assert_eq!(crate::glass::active_regions(raw), solid);
    }
    println!("widget_focus changes=4 regions={} stable=true", solid.len());
    for (view, _, _) in boards.iter().filter(|(_, primary, _)| !primary) {
        use gpui::{MouseButton, MouseDownEvent, MouseUpEvent, PlatformInput, point, px};
        for _ in 0..8 {
            view.update(cx, |_, w, cx| {
                let position = point(px(490.), px(300.));
                w.dispatch_event(
                    PlatformInput::MouseDown(MouseDownEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                w.dispatch_event(
                    PlatformInput::MouseUp(MouseUpEvent {
                        position,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
            })
            .unwrap();
            delay(65).await;
        }
        let [primary, _, _, secondary, _, _] = DRAWS.get();
        report("secondary_blank_clicks");
        assert!(
            primary <= 2 && secondary <= 2,
            "idle clicks invalidated the boards"
        );
    }
    handle
        .update(cx, |d, _, cx| {
            d.layout.organizer.widgets = saved;
            d.refresh_board(cx);
        })
        .unwrap();
    delay(300).await;
    report("widget_reset");
}

/// Exercise the real composition target on every display, including at 100%
/// where the adjustable surfaces normally stop emitting translucent regions.
pub(super) async fn dock_glass(displays: usize, cx: &mut AsyncApp) {
    use crate::glass;
    if glass::forced_solid() {
        return;
    }
    let docks = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                let s = h.downcast::<Surface>()?.read(cx).ok()?;
                (s.role == Role::Dock).then_some(s.raw)
            })
            .collect::<Vec<_>>()
    });
    assert_eq!(docks.len(), displays);
    let timer = cx.background_executor().clone();
    for value in [Some(0), Some(50), Some(100), None] {
        glass::set_tint(value);
        cx.update(|cx| cx.refresh_windows());
        timer.timer(Duration::from_millis(300)).await;
        for &raw in &docks {
            assert!(
                glass::has_default_dock_blur(raw),
                "Dock lost blur at {value:?}"
            );
        }
    }
    println!("dock_glass displays={displays} slider=0,50,100,reset stable=true");
}
