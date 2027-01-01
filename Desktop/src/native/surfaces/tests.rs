use super::{Role, Screen};
use crate::display;
use display::Monitor;
use gpui::{Bounds, Pixels};

#[test]
fn each_display_observes_only_its_own_dock_and_shared_rows() {
    use crate::Redraw;
    let roles = [Role::Board, Role::Menu, Role::Dock, Role::Island];
    for monitor in [1, 2] {
        let accepts = |redraw| roles.map(|role| role.accepts(monitor, redraw));
        assert_eq!(
            accepts(Redraw::Board(2)),
            [monitor == 2, false, false, false]
        );
        assert_eq!(accepts(Redraw::Menu), [false, true, false, false]);
        assert_eq!(accepts(Redraw::Island), [false, false, false, true]);
        assert_eq!(
            accepts(Redraw::IslandVisibility),
            [false, false, false, true]
        );
        assert_eq!(
            accepts(Redraw::Strip(1)),
            [false, monitor == 1, false, false]
        );
        assert_eq!(
            accepts(Redraw::Chrome(1)),
            [false, monitor == 1, false, monitor == 1]
        );
        assert_eq!(
            accepts(Redraw::Dock(Some(2))),
            [false, false, monitor == 2, false]
        );
        assert_eq!(accepts(Redraw::Dock(None)), [false, false, true, false]);
        assert_eq!(accepts(Redraw::Overlay), [false; 4]);
        assert_eq!(accepts(Redraw::Settings), [false; 4]);
    }
}

fn screen(handle: isize, left: i32, top: i32, width: i32, height: i32, dpi: u32) -> Screen {
    let mut device = [0; 32];
    device[0] = handle as u16;
    Screen {
        handle,
        device,
        primary: handle == 1,
        dpi,
        left,
        top,
        width,
        height,
    }
}
fn monitor(screen: Screen) -> Monitor {
    Monitor {
        screen,
        label: format!("Display {}", screen.handle),
        key: screen.name(),
        copies: 1,
    }
}
fn physical(area: Bounds<Pixels>, s: Screen) -> [i32; 4] {
    [area.left(), area.top(), area.size.width, area.size.height]
        .map(|n| (f32::from(n) * s.scale()).round() as i32)
}

#[test]
fn each_monitor_has_local_board_menu_and_centered_dock() {
    for s in [
        screen(1, 0, 0, 3840, 2160, 192),
        screen(2, -1920, -160, 1920, 1080, 120),
        screen(3, 270, -2560, 1440, 2560, 144),
        screen(4, 3840, 510, 2560, 1440, 96),
        screen(5, 150, 2160, 1080, 1920, 168),
    ] {
        assert_eq!(
            physical(Role::Board.area(s), s),
            [s.left, s.top, s.width, s.height]
        );
        assert_eq!(
            physical(Role::Menu.area(s), s),
            [s.left, s.top, s.width, (33. * s.scale()).round() as i32]
        );
        let [x, y, w, h] = physical(Role::Dock.area(s), s);
        assert_eq!((x, w), (s.left, s.width));
        assert!(y >= s.top);
        assert!((y + h - s.top - s.height).abs() <= 1);
        assert!((2 * (x - s.left) + w - s.width).abs() <= 1);
    }
}

#[test]
fn bottom_three_physical_pixels_wake_only_their_own_dock() {
    let s = screen(2, -1920, -160, 1920, 1080, 144);
    let edge = |x, y| super::at_bottom(s, 920, super::POINT { x, y });
    assert!(edge(-1920, 917) && edge(-1, 919));
    assert!(!edge(0, 919) && !edge(-70, 916) && !edge(-70, 920));
    assert!(super::at_bottom(s, 872, super::POINT { x: -10, y: 871 }));
}

#[test]
fn hover_targets_follow_physical_edges_at_mixed_scale() {
    let left = screen(2, -1920, -160, 1920, 1080, 120);
    let right = screen(1, 0, 0, 3840, 2160, 192);
    assert!(left.contains(-1920, -160));
    assert!(left.contains(-1, 0));
    assert!(!left.contains(0, 0));
    assert!(right.contains(0, 0));
    assert!(!right.contains(3840, 2160));
    assert_eq!(left.size(), [1536., 864.]);
    assert_eq!(right.size(), [1920., 1080.]);
}

#[test]
fn settings_map_preserves_relative_positions_and_proportions() {
    let main = screen(1, 0, 0, 3840, 2160, 192);
    let left = screen(2, -1920, 0, 1920, 1080, 96);
    let top = screen(3, 0, -1920, 1080, 1920, 120);
    let map = display::diagram(&[main, left, top], 328., 112.);
    let [a, b, c] = map.as_slice() else { panic!() };
    assert!((b[0] + b[2] - a[0]).abs() < 0.001);
    assert!((c[1] + c[3] - a[1]).abs() < 0.001);
    assert!((a[2] - 2. * b[2]).abs() < 0.001);
    assert!(c[3] > c[2]);
    for [x, y, w, h] in map {
        assert!(x >= -0.001 && y >= -0.001 && x + w <= 328.001 && y + h <= 112.001)
    }
    assert!(display::diagram(&[], 328., 112.).is_empty());
}

#[test]
fn unplugging_and_reconnecting_keeps_the_saved_desktop_host() {
    let a = screen(1, 0, 0, 2560, 1440, 96);
    let b = screen(2, 2560, 0, 1920, 1080, 120);
    let key = b.name();
    let saved = Some(key.as_str());
    assert_eq!(
        display::desktop_monitor(&[monitor(b), monitor(a)], None),
        Some(a)
    );
    assert_eq!(
        display::desktop_monitor(&[monitor(a), monitor(b)], saved),
        Some(b)
    );
    assert_eq!(display::desktop_monitor(&[monitor(a)], saved), Some(a));
    let reconnected = Screen {
        handle: 7,
        left: -1920,
        ..b
    };
    assert_eq!(
        display::desktop_monitor(&[monitor(a), monitor(reconnected)], saved),
        Some(reconnected)
    );
    assert_eq!(display::desktop_monitor(&[], saved), None);
    assert_eq!(
        display::selected_device(&[monitor(a)], Some(b.device)),
        Some(a.device)
    );
    assert_eq!(
        display::selected_device(&[monitor(a), monitor(b)], Some(b.device)),
        Some(b.device)
    );
    assert_eq!(display::selected_device(&[], Some(b.device)), None);
}

#[test]
fn attached_monitors_have_matching_display_modes() {
    let screens = display::screens();
    if screens.is_empty() {
        return;
    }
    assert_eq!(screens.iter().filter(|s| s.primary).count(), 1);
    let monitors = display::monitors(&screens);
    assert_eq!(monitors.len(), screens.len());
    for s in screens {
        if let Some(mode) = display::Mode::active(s.device) {
            assert_eq!(mode.device, s.device);
            if mode.hz > 1 {
                assert!(mode.options().iter().all(|m| m.device == s.device));
            }
        }
    }
}
