use super::*;
use crate::display::Screen;
use surfaces::Mask;
use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn};

thread_local! {
    static TARGET: Cell<Option<Screen>> = const { Cell::new(None) };
    static GENERATION: Cell<usize> = const { Cell::new(0) };
    static WAITING: Cell<Option<usize>> = const { Cell::new(None) };
    static STATUS_REGION: Cell<Option<[i32; 3]>> = const { Cell::new(None) };
    static DRAWING: std::cell::RefCell<Mask> = std::cell::RefCell::default();
    static PRESENTED: Cell<Option<Mask>> = const { Cell::new(None) };
}

pub(super) const REVEAL: u32 = WM_APP + 0x435;
pub(super) const TIMEOUT: usize = SHELL_TIMER + 2;

pub fn popup_ready() -> bool {
    WAITING.get().is_none()
}

pub(super) fn target(screen: Screen) {
    TARGET.set(Some(screen));
}

pub(super) fn current() -> Option<Screen> {
    TARGET.get()
}

// Keep the native host for status menus in the upper corner of the selected monitor.
fn bounds(screen: Screen, compact: bool) -> Screen {
    if !compact {
        return screen;
    }
    let px = |n: f32| (n * screen.scale()).round() as i32;
    let width = screen.width.min(px(448.));
    Screen {
        left: screen.left + screen.width - width,
        width,
        height: screen.height.min(px(840.)),
        ..screen
    }
}

fn status_region(area: Screen) -> [i32; 3] {
    let top = (surfaces::MENU_HEIGHT * area.scale()).round() as i32;
    [top, area.width, area.height]
}

fn clear_masks() {
    DRAWING.take();
    PRESENTED.take();
}

pub(crate) fn status_tile(raw: isize, region: crate::frost::Region) {
    if raw != 0
        && raw == OVERLAY.get()
        && let Some([top, ..]) = STATUS_REGION.get()
    {
        DRAWING.with_borrow_mut(|mask| mask.panel(region, top));
    }
}

pub(crate) fn status_backdrop(raw: isize, region: crate::frost::Region) {
    if raw != 0
        && raw == OVERLAY.get()
        && let Some([top, ..]) = STATUS_REGION.get()
    {
        DRAWING.with_borrow_mut(|mask| mask.backdrop(region, top));
    }
}

pub(super) fn decoration_only(h: HWND, pos: LPARAM) -> bool {
    if h.0 as isize != OVERLAY.get() || STATUS_REGION.get().is_none() {
        return false;
    }
    let mut p = POINT {
        x: pos.0 as i16 as i32,
        y: (pos.0 >> 16) as i16 as i32,
    };
    if !unsafe { windows::Win32::Graphics::Gdi::ScreenToClient(h, &mut p) }.as_bool() {
        return false;
    }
    let mask = PRESENTED.take();
    let hit = mask.as_ref().is_some_and(|m| m.decoration_only(p.x, p.y));
    PRESENTED.set(mask);
    hit
}

pub(crate) fn finish_status(raw: isize) {
    if raw == 0 || raw != OVERLAY.get() || STATUS_REGION.get().is_none() {
        return;
    }
    let mask = DRAWING.take();
    if !mask.visible() {
        return;
    }
    let current = PRESENTED.take();
    if current.as_ref() == Some(&mask) || WAITING.get().is_some() || mask.apply(HWND(raw as _)) {
        PRESENTED.set(Some(mask));
    } else {
        diagnostics::error("status.clip", "set_region_failed");
        PRESENTED.set(current);
    }
}

fn apply_region(h: HWND) {
    // The separate menu strip owns the top row even when the popup takes focus.
    if let Some([top, width, height]) = STATUS_REGION.get() {
        if let Some(mask) = PRESENTED.take()
            && mask.apply(h)
        {
            PRESENTED.set(Some(mask));
            return;
        }
        unsafe {
            let region = CreateRectRgn(0, top, width, height);
            if !region.is_invalid() {
                if SetWindowRgn(h, Some(region), true) != 0 {
                    return;
                }
                let _ = DeleteObject(region.into());
            }
        }
    }
    release_hover_clip(h.0 as isize);
}

pub(super) fn prepare(h: HWND, compact: bool) -> f32 {
    if h.0 as isize != OVERLAY.get() {
        return 0.;
    }
    let target = current().map(|s| (s, bounds(s, compact)));
    let region = target
        .filter(|_| compact)
        .map(|(_, area)| status_region(area));
    let changed = STATUS_REGION.replace(region) != region;
    if changed {
        clear_masks();
    }
    // A hidden swap chain retains its last frame. Show only the new presentation.
    unsafe {
        let mut r = windows::Win32::Foundation::RECT::default();
        let resizing = target.is_some_and(|(_, a)| {
            GetWindowRect(h, &mut r).is_ok()
                && (r.right - r.left, r.bottom - r.top) != (a.width, a.height)
        });
        if (resizing || !IsWindowVisible(h).as_bool()) && WAITING.get().is_none() {
            let region = CreateRectRgn(0, 0, 1, 1);
            if !region.is_invalid() {
                if SetWindowRgn(h, Some(region), false) == 0 {
                    let _ = DeleteObject(region.into());
                } else {
                    let id = GENERATION.get().wrapping_add(1);
                    GENERATION.set(id);
                    WAITING.set(Some(id));
                    SetTimer(Some(h), TIMEOUT, 600, None);
                }
            }
        }
    }
    let Some((screen, area)) = target else {
        return 0.;
    };
    surfaces::position(h.0 as isize, area);
    if changed && WAITING.get().is_none() {
        apply_region(h);
    }
    (area.left - screen.left) as f32 / screen.scale()
}

pub(super) fn cancel(h: HWND) {
    clear_masks();
    let clipped = STATUS_REGION.take().is_some();
    if WAITING.take().is_some() {
        unsafe {
            let _ = KillTimer(Some(h), TIMEOUT);
        }
        release_hover_clip(h.0 as isize);
    } else if clipped {
        release_hover_clip(h.0 as isize);
    }
}

pub(super) fn reveal(h: HWND, generation: Option<usize>) {
    if let Some(id) = WAITING.get()
        && generation.is_none_or(|g| g == id)
    {
        WAITING.set(None);
        unsafe {
            let _ = KillTimer(Some(h), TIMEOUT);
        }
        apply_region(h);
    }
}

pub fn frame_ready(raw: isize) {
    if raw == OVERLAY.get()
        && let Some(id) = WAITING.get()
    {
        unsafe {
            let _ = PostMessageW(Some(HWND(raw as _)), REVEAL, WPARAM(id), LPARAM(0));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Screen, bounds};

    #[test]
    #[ignore = "hit tests two owned windows on a private desktop"]
    fn isolated_mouse_targets_status_menu_replacement() {
        use super::{OVERLAY, STATUS_REGION, WAITING, cancel, finish_status, reveal, status_tile};
        use crate::{frost::Region, native::stress};
        use std::time::Instant;
        use windows::Win32::{
            Foundation::POINT, Graphics::Gdi::ClientToScreen, UI::WindowsAndMessaging::*,
        };
        use windows::core::w;
        stress::isolated(|| unsafe {
            let make = || {
                let h = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("BUTTON"),
                    w!("Menu test"),
                    WS_POPUP,
                    10,
                    10,
                    448,
                    536,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                stress::disable_animation(h);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                h
            };
            let app = make();
            let menu = make();
            SetWindowPos(
                menu,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            )
            .unwrap();
            let raw = menu.0 as isize;
            OVERLAY.set(raw);
            assert!(
                windows::Win32::UI::Shell::SetWindowSubclass(
                    menu,
                    Some(crate::native::desktop_proc),
                    1,
                    0
                )
                .as_bool()
            );
            STATUS_REGION.set(Some([33, 448, 536]));
            let mut origin = POINT::default();
            assert!(ClientToScreen(menu, &mut origin).as_bool());
            let point = |x, y| {
                WindowFromPoint(POINT {
                    x: x + origin.x,
                    y: y + origin.y,
                })
            };
            assert_eq!(
                point(388, 82),
                menu,
                "topmost fixture was not hittable before clipping"
            );
            let tile = |left, top, width, height| Region {
                left,
                top,
                width,
                height,
                radius: 24.,
                clip: None,
            };
            let mut timings = Vec::new();
            for i in 0..512 {
                let quick = i % 2 == 0;
                if i == 0 {
                    WAITING.set(Some(1));
                }
                if quick {
                    super::status_backdrop(
                        raw,
                        Region {
                            radius: 0.,
                            ..tile(18., 33., 430., 252.)
                        },
                    );
                    status_tile(raw, tile(110., 41., 156., 72.));
                    status_tile(raw, tile(278., 41., 156., 156.));
                    status_tile(raw, tile(110., 125., 156., 72.));
                } else {
                    status_tile(raw, tile(86., 41., 350., 88.));
                }
                // A different window on this same UI thread cannot enlarge the host.
                status_tile(app.0 as isize, tile(0., 0., 448., 536.));
                let start = Instant::now();
                finish_status(raw);
                if i == 0 {
                    reveal(menu, Some(1));
                }
                stress::pump();
                timings.push(start.elapsed().as_micros());
                for (x, y) in [
                    (0, 0),
                    (200, 31),
                    (12, 88),
                    (54, 96),
                    (175, 245),
                    (400, 415),
                    (210, 220),
                    (398, 510),
                ] {
                    assert_eq!(point(x, y), app, "frame {i}, transparent area at {x},{y}");
                }
                assert_eq!(point(222, 82), menu);
                // Outside the first pill's curve, inside the wider replacement panel.
                assert_eq!(point(111, 42), if quick { app } else { menu });
                assert_eq!(point(388, 82), menu);
                assert_eq!(point(272, 70), if quick { app } else { menu });
                assert_eq!(point(198, 119), if quick { app } else { menu });
                assert_eq!(point(171, 151), if quick { menu } else { app });
            }
            stress::stats("status_click_mask", timings);
            cancel(menu);
            assert!(
                windows::Win32::UI::Shell::RemoveWindowSubclass(
                    menu,
                    Some(crate::native::desktop_proc),
                    1
                )
                .as_bool()
            );
            OVERLAY.set(0);
            assert_eq!(
                point(398, 510),
                menu,
                "screen-sized panels need the full client"
            );
            DestroyWindow(menu).unwrap();
            DestroyWindow(app).unwrap();
        });
    }

    #[test]
    fn status_windows_are_right_anchored_on_their_own_monitor() {
        for (left, top, width, height, dpi) in [
            (0, 0, 3840, 2160, 96),
            (-2560, -120, 2560, 1440, 144),
            (0, -768, 1366, 768, 120),
        ] {
            let s = Screen {
                handle: 1,
                device: [0; 32],
                primary: true,
                left,
                top,
                width,
                height,
                dpi,
            };
            let panel = bounds(s, true);
            assert_eq!(panel.top, top);
            let [strip, right, bottom] = super::status_region(panel);
            assert_eq!((right, bottom), (panel.width, panel.height));
            assert_eq!(strip, (33. * dpi as f32 / 96.).round() as i32);
            assert!(strip > 0 && strip < bottom);
            assert_eq!(panel.left + panel.width, left + width);
            assert_eq!(panel.size()[0], 448.);
            assert!(panel.width < width && panel.height <= height);
            assert_eq!(bounds(s, false), s);
            let anchor = s.size()[0] - 180. - (panel.left - left) as f32 / s.scale();
            assert!((anchor - 268.).abs() < 0.01);
        }
    }
}
