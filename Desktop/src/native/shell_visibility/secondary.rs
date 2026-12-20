//! AppBar changes can re-show the secondary taskbar and reset its region in
//! one Explorer operation. Keep it transparent during that gap. An existing
//! layered window belongs to Explorer or another customization tool.
use super::*;
use windows::Win32::Foundation::COLORREF;

const LAYER: i32 = WS_EX_LAYERED.0 as i32;

pub(super) fn protect(h: HWND) -> bool {
    unsafe {
        let style = GetWindowLongW(h, GWL_EXSTYLE);
        if style == 0 || style & LAYER != 0 {
            return false;
        }
        SetWindowLongW(h, GWL_EXSTYLE, style | LAYER);
        if GetWindowLongW(h, GWL_EXSTYLE) & LAYER == 0 {
            return false;
        }
        if SetLayeredWindowAttributes(h, COLORREF(0), 0, LWA_ALPHA).is_err() {
            remove_layer(h);
            return false;
        }
        true
    }
}

fn remove_layer(h: HWND) -> bool {
    unsafe {
        let style = GetWindowLongW(h, GWL_EXSTYLE);
        if style & LAYER != 0 {
            SetWindowLongW(h, GWL_EXSTYLE, style & !LAYER);
        }
        GetWindowLongW(h, GWL_EXSTYLE) & LAYER == 0
    }
}

pub(super) fn release(h: HWND) -> bool {
    unsafe {
        let mut alpha = 0;
        let mut flags = LAYERED_WINDOW_ATTRIBUTES_FLAGS::default();
        if GetLayeredWindowAttributes(h, None, Some(&mut alpha), Some(&mut flags)).is_ok()
            && (alpha != 0 || flags != LWA_ALPHA)
        {
            return true;
        }
        remove_layer(h) || SetLayeredWindowAttributes(h, COLORREF(0), 255, LWA_ALPHA).is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::{COLORREF, LAYER, clear_region, protect, release};
    use crate::native::stress;
    use windows::{
        Win32::{Graphics::Gdi::SetWindowRgn, UI::WindowsAndMessaging::*},
        core::w,
    };

    #[test]
    #[ignore = "tests Explorer-style region resets on a private Win32 desktop"]
    fn isolated_secondary_transparency_survives_region_resets_and_releases() {
        stress::isolated(|| unsafe {
            stress::assert_worker_desktop();
            let h = CreateWindowExW(
                WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
                w!("STATIC"),
                w!("Secondary bar fixture"),
                WS_POPUP,
                0,
                0,
                320,
                48,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let initial = GetWindowLongW(h, GWL_EXSTYLE);
            let read = || {
                let mut a = 255;
                GetLayeredWindowAttributes(h, None, Some(&mut a), None).unwrap();
                a
            };
            assert!(protect(h));
            for _ in 0..32 {
                assert!(clear_region(h));
                assert_ne!(SetWindowRgn(h, None, true), 0);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                assert_eq!(read(), 0);
                let _ = ShowWindow(h, SW_HIDE);
            }
            assert!(release(h));
            assert_eq!(GetWindowLongW(h, GWL_EXSTYLE), initial);
            SetWindowLongW(h, GWL_EXSTYLE, initial | LAYER);
            SetLayeredWindowAttributes(h, COLORREF(0), 180, LWA_ALPHA).unwrap();
            assert!(!protect(h));
            assert_eq!(read(), 180);
            DestroyWindow(h).unwrap();
        });
    }
}
