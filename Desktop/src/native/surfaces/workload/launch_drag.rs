//! Exercise Win32's captured-mouse route. Even after crossing to a second
//! display, every GPUI event goes to the Launchpad that received the press.
use super::{
    AsyncApp, Desktop, Duration, Layout, Panel, Role, Surface, WindowHandle, config, stress,
};
use crate::{Entry, display::Screen};
use gpui::{
    AnyWindowHandle, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    PlatformInput, Point, point, px,
};
use windows::Win32::{
    Foundation::{HWND, POINT},
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::WindowsAndMessaging::{
        HWND_TOP, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_SHOWWINDOW, SetWindowPos,
    },
};

type Overlay = WindowHandle<Desktop>;
type Position = Point<Pixels>;

fn icon(handle: Overlay, slot: usize, cx: &mut AsyncApp) -> Position {
    handle
        .update(cx, |d, _, _| {
            let [x, y] = d.launch_test_center(slot);
            // Aim above the label, in the center of the artwork.
            point(px(x), px(y - 14.))
        })
        .unwrap()
}

fn dock_point(
    handle: Overlay,
    (raw, screen): (isize, Screen),
    miss: bool,
    cx: &mut AsyncApp,
) -> Position {
    handle
        .update(cx, |d, w, _| {
            d.use_dock(raw);
            assert_eq!(d.motion.slide.offset, 0.);
            let [l, t, r, b] = d.motion.hit_areas[0];
            // The first target is empty plate. The second is an existing icon.
            let (x, y) = if miss {
                ((l + r) / 2., t - 40.)
            } else if screen.primary {
                ((l + r) / 2., t + 3.)
            } else {
                let [left, _, right, _] = d.motion.hit_areas[1];
                ((left + right) / 2., (t + b) / 2.)
            };
            assert_eq!(d.motion.contains(x, y), !miss);
            let mut p = POINT {
                x: (x * screen.scale()).round() as i32,
                y: (y * screen.scale()).round() as i32,
            };
            unsafe {
                assert!(ClientToScreen(HWND(raw as _), &mut p).as_bool());
                assert!(screen.contains(p.x, p.y));
                assert!(ScreenToClient(HWND(d.main_handle as _), &mut p).as_bool());
            }
            let x = p.x as f32 / w.scale_factor();
            let y = p.y as f32 / w.scale_factor();
            let size = w.viewport_size();
            let inside = (0.0..f32::from(size.width)).contains(&x)
                && (0.0..f32::from(size.height)).contains(&y);
            assert_eq!(inside, screen.primary, "unexpected release position");
            point(px(x), px(y))
        })
        .unwrap()
}

async fn drag(handle: Overlay, slot: usize, end: Position, cx: &mut AsyncApp) {
    release(handle, slot, end, false, cx).await;
}

async fn release(handle: Overlay, slot: usize, end: Position, lost: bool, cx: &mut AsyncApp) {
    let folder = handle
        .update(cx, |d, _, _| d.launch.folder.clone())
        .unwrap();
    let start = icon(handle, slot, cx);
    let overlay = AnyWindowHandle::from(handle);
    let dispatch = |event, cx: &mut AsyncApp| {
        overlay
            .update(cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap()
    };
    let timer = cx.background_executor().clone();
    dispatch(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: start,
            ..Default::default()
        }),
        cx,
    );
    dispatch(
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    for position in [start + point(px(18.), px(8.)), end] {
        dispatch(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        timer.timer(Duration::from_millis(48)).await;
    }
    assert!(
        cx.update(|cx| cx.has_active_drag()),
        "slot {slot} did not lift"
    );
    dispatch(
        PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: if lost { 0 } else { 1 },
            ..Default::default()
        }),
        cx,
    );
    assert!(!cx.update(|cx| cx.has_active_drag()));
    timer.timer(Duration::from_millis(340)).await;
    handle
        .update(cx, |d, _, _| {
            assert_eq!(d.panel, Panel::Launch);
            assert_eq!(d.launch.edge, 0);
            assert_eq!(d.launch_page, 0);
            assert_eq!(d.launch.folder, folder);
        })
        .unwrap();
}

fn saved() -> Layout {
    serde_json::from_slice(&std::fs::read(config()).unwrap()).unwrap()
}

pub(super) async fn run(handle: Overlay, cx: &mut AsyncApp) {
    stress::assert_worker_desktop();
    let docks = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                let s = h.downcast::<Surface>()?.read(cx).ok()?;
                (s.role == Role::Dock).then_some((s.raw, s.screen))
            })
            .collect::<Vec<_>>()
    });
    let primary = *docks.iter().find(|(_, s)| s.primary).expect("primary Dock");
    let other = *docks.iter().find(|(_, s)| !s.primary).expect("second Dock");
    let timer = cx.background_executor().clone();
    for _ in 0..100 {
        if !handle.update(cx, |d, _, _| d.scanning_apps).unwrap() {
            break;
        }
        timer.timer(Duration::from_millis(100)).await;
    }
    // These names only exist in the disposable profile's mock catalogue.
    let apps = ["A", "B", "C", "D", "E"].map(|name| Entry {
        name: name.to_owned(),
        path: config()
            .with_file_name(format!("launch-{name}.exe"))
            .to_string_lossy()
            .into_owned(),
    });
    let [a, b, c, d, e] = apps.each_ref().map(|app| app.path.clone());
    handle
        .update(cx, |d, _, cx| {
            assert!(!d.scanning_apps);
            d.apps = Vec::from(apps);
            d.app_names = crate::launch::app_names(&d.apps, Default::default(), &[], |_| None);
            d.layout.launch_order = d.apps.iter().map(|app| app.path.clone()).collect();
            d.layout.launch_folders.clear();
            d.layout.pinned.clear();
            d.layout.magnify = false;
            d.layout.auto_hide = false;
            d.layout.hide_when_maximized = Some(false);
            d.favorites = false;
            d.panel = Panel::Launch;
            d.launch = Default::default();
            d.launch_page = 0;
            d.clear(cx);
            // Never activate the overlay or send input through the OS.
            let s = primary.1;
            crate::native::popover::target(s);
            unsafe {
                SetWindowPos(
                    HWND(d.main_handle as _),
                    Some(HWND_TOP),
                    s.left,
                    s.top,
                    s.width,
                    s.height,
                    SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW,
                )
                .unwrap();
            }
            cx.notify();
        })
        .unwrap();
    timer.timer(Duration::from_millis(800)).await;

    drag(handle, 0, icon(handle, 1, cx), cx).await;
    let first = saved();
    assert_eq!(first.launch_folders.len(), 1, "A onto B");
    let key = first.launch_order[0].clone();
    assert_eq!(first.launch_folders[&key].items, [b.clone(), a.clone()]);
    drag(handle, 1, icon(handle, 0, cx), cx).await;
    let grouped = saved();
    assert_eq!(grouped.launch_folders.len(), 1, "C onto existing folder");
    assert_eq!(
        grouped.launch_folders[&key].items,
        [b.clone(), a.clone(), c]
    );
    assert_eq!(grouped.launch_order, [key.clone(), d.clone(), e.clone()]);
    assert!(grouped.pinned.is_empty());

    // Slot 1 is deliberately not the final item. A clamped out-of-window
    // release that accidentally appended it would change the order.
    drag(handle, 1, dock_point(handle, other, true, cx), cx).await;
    let missed = saved();
    assert!(missed.pinned.is_empty(), "missed second Dock");
    assert_eq!(missed.launch_order, grouped.launch_order);
    release(handle, 1, dock_point(handle, primary, false, cx), true, cx).await;
    drag(handle, 0, dock_point(handle, primary, false, cx), cx).await;
    assert!(
        saved().pinned.is_empty(),
        "lost capture or folder should not pin"
    );
    drag(handle, 1, dock_point(handle, primary, false, cx), cx).await;
    assert_eq!(
        saved().pinned,
        std::slice::from_ref(&d),
        "same-monitor Dock"
    );
    let remote = dock_point(handle, other, false, cx);
    // The last drawn Dock need not belong to the monitor under the cursor.
    handle.update(cx, |d, _, _| d.use_dock(primary.0)).unwrap();
    drag(handle, 2, remote, cx).await;
    let pinned = saved();
    assert_eq!(pinned.pinned, [d.clone(), e.clone()], "cross-monitor Dock");
    assert_eq!(pinned.launch_order, grouped.launch_order);
    drag(handle, 1, dock_point(handle, other, false, cx), cx).await;
    assert_eq!(saved().pinned, pinned.pinned, "duplicate changed pin order");

    handle
        .update(cx, |desktop, w, cx| desktop.launch_item(key.clone(), w, cx))
        .unwrap();
    timer.timer(Duration::from_millis(400)).await;
    drag(handle, 0, dock_point(handle, primary, false, cx), cx).await;
    assert_eq!(saved().pinned.last(), Some(&b));
    handle
        .update(cx, |desktop, _, cx| {
            desktop.leave_launch_folder();
            desktop
                .input
                .update(cx, |input, cx| input.set_text("A", cx));
            cx.notify();
        })
        .unwrap();
    timer.timer(Duration::from_millis(400)).await;
    drag(handle, 0, dock_point(handle, primary, false, cx), cx).await;
    let final_layout = saved();
    assert_eq!(final_layout.pinned, [d, e, b, a]);
    let pinned_path = &final_layout.pinned[0];
    check_badges(handle, primary.0, other.0, pinned_path, cx).await;
    assert_eq!(final_layout.launch_order, grouped.launch_order);
    assert_eq!(
        final_layout.launch_folders[&key].items,
        grouped.launch_folders[&key].items
    );
    println!(
        "launch_drag group=true append=true pin_local=true pin_remote=true miss=true lost=true duplicate=true folder=true search=true dpi={}/{}",
        primary.1.dpi, other.1.dpi
    );
}

async fn check_badges(
    handle: Overlay,
    primary: isize,
    secondary: isize,
    path: &str,
    cx: &mut AsyncApp,
) {
    let timer = cx.background_executor().clone();
    let dock = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .find(|h| {
                h.downcast::<Surface>()
                    .is_some_and(|view| view.read(cx).unwrap().raw == secondary)
            })
            .unwrap()
    });
    let add = |id, cx: &mut AsyncApp| {
        handle
            .update(cx, |d, _, cx| {
                if id == 1 {
                    d.notices.clear();
                    d.notice_issue = Some("fixture".into());
                    d.notice_epoch += 1;
                }
                d.notices.push(crate::system::Notice {
                    id,
                    name: crate::shell::label(path),
                    target: None,
                    title: String::new(),
                    text: String::new(),
                    created: 0,
                });
                d.notice_counts.refresh(&d.notices);
                cx.emit(crate::Redraw::Dock(None));
            })
            .unwrap();
    };
    let check = |expected, cx: &mut AsyncApp| {
        handle
            .update(cx, |d, _, _| {
                let mut point = [0., 0.];
                for raw in [primary, secondary] {
                    d.use_dock(raw);
                    let (pos, badge) = d.dock_test_badge(path);
                    assert_eq!(badge, expected);
                    point = pos;
                }
                point
            })
            .unwrap()
    };
    add(1, cx);
    add(2, cx);
    timer.timer(Duration::from_millis(420)).await;
    let separator = check(2, cx);
    for _ in 0..2 {
        super::dock_press(dock, separator, MouseButton::Left, cx);
        timer.timer(Duration::from_millis(80)).await;
        check(2, cx);
    }
    super::dock_press(dock, separator, MouseButton::Left, cx);
    timer.timer(Duration::from_millis(160)).await;
    check(0, cx);
    handle
        .update(cx, |d, _, _| assert_eq!(d.notices.len(), 2))
        .unwrap();
    add(3, cx);
    timer.timer(Duration::from_millis(160)).await;
    check(1, cx);
    println!("dock_divider secondary=true clicks=3 red_both=2,0,1 notifications_preserved=true");
}
