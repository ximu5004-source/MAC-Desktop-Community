//! The window outline follows the client area, including on monitors with a different DPI.

use gpui::{Pixels, Size, Window, WindowBackgroundAppearance};
use windows::Win32::Foundation::{HWND, POINT, RECT};
use windows::Win32::Graphics::Dwm::{
    DWMSBT_NONE, DWMWA_SYSTEMBACKDROP_TYPE, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    ClientToScreen, CombineRgn, CreateRectRgn, CreateRoundRectRgn, HRGN, RGN_ERROR, RGN_OR,
    SetWindowRgn,
};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, GetWindowRect, IsIconic};
use windows::core::Owned;

#[derive(Default)]
pub(crate) struct WindowCorners {
    applied: Option<(Size<Pixels>, f32, i32)>,
    backdrop: Option<(WindowBackgroundAppearance, bool, u8)>,
    frost: Option<gpui_windows::FrostedBackdrop>,
    fallback: bool,
    hard_region: bool,
}

impl WindowCorners {
    /// GPUI's scale is per monitor. The theme radius already includes Arke's UI scale.
    pub(crate) fn sync(&mut self, window: &Window, background: WindowBackgroundAppearance) {
        let scale = window.scale_factor();
        let radius = if window.is_maximized() || window.is_fullscreen() {
            0
        } else {
            (f32::from(crate::theme::r_sheet()) * scale).round() as i32
        };
        let key = (window.viewport_size(), scale, radius);
        let glass = background == WindowBackgroundAppearance::AcrylicBackdrop;
        let blur = if glass {
            crate::theme::window_blur()
        } else {
            0
        };
        let backdrop = (background, radius > 0, blur);
        if self.applied == Some(key) && self.backdrop == Some(backdrop) {
            return;
        }
        let Some(handle) = crate::shell::window_ref(window) else {
            return;
        };
        let hwnd = HWND(handle.raw() as *mut _);
        // SAFETY: GPUI owns the live window for the duration of this render.
        if unsafe { IsIconic(hwnd) }.as_bool() {
            return;
        }
        if self
            .backdrop
            .is_none_or(|(kind, rounded, _)| kind != background || rounded != (radius > 0))
        {
            if !glass {
                self.frost = None;
                self.fallback = false;
            }
            // GPUI clears the scene to transparent for all backdrop materials.
            window.set_background_appearance(background);
            // The system material extends under the invisible resize strips. Our own visual
            // is clipped to the client area and follows its per-monitor corner radius.
            if glass || radius > 0 || background == WindowBackgroundAppearance::Opaque {
                let none = DWMSBT_NONE;
                // SAFETY: the attribute reads a DWM_SYSTEMBACKDROP_TYPE during the call.
                // Versions of Windows without system backdrops ignore the unsupported attribute.
                let _ = unsafe {
                    DwmSetWindowAttribute(
                        hwnd,
                        DWMWA_SYSTEMBACKDROP_TYPE,
                        (&raw const none).cast(),
                        std::mem::size_of_val(&none) as u32,
                    )
                };
            }
        }
        if glass {
            if self.frost.is_none() && !self.fallback && blur > 0 {
                // SAFETY: the GPUI render callback runs on the thread that owns this HWND.
                match unsafe { gpui_windows::FrostedBackdrop::new(hwnd) } {
                    Ok(surface) => self.frost = Some(surface),
                    Err(error) => {
                        log::warn!("Windows Composition backdrop unavailable: {error}");
                        self.fallback = true;
                    }
                }
            }
            if let Some(surface) = &self.frost {
                let size = window.viewport_size();
                let amount = f32::from(blur) / 100.;
                let sigma = 48. * amount * amount * scale;
                if let Err(error) = surface.update(
                    f32::from(size.width) * scale,
                    f32::from(size.height) * scale,
                    radius as f32,
                    sigma,
                ) {
                    log::warn!("Cannot update Windows Composition backdrop: {error}");
                    self.frost = None;
                    self.fallback = true;
                }
            }
            if self.fallback {
                window.set_background_appearance(if blur == 0 {
                    WindowBackgroundAppearance::Transparent
                } else {
                    WindowBackgroundAppearance::Blurred
                });
            }
        }
        self.backdrop = Some(backdrop);
        // A Win32 region only has one bit of coverage. Multiplying the
        // composited client by a rounded quad preserves subpixel edges even
        // where the title, tabs and status bar reach the edge of the window.
        let smooth = gpui_windows::set_window_corner_radius(handle.raw(), radius as f32);
        let needs_region = radius > 0 && (!smooth || (glass && self.fallback && blur > 0));
        if self.applied == Some(key) && self.hard_region == needs_region {
            return;
        }
        if !needs_region {
            // Never change the native region on a normal resize or zoom.
            // SAFETY: only release a previously installed fallback region.
            if self.hard_region && unsafe { SetWindowRgn(hwnd, None, true) } == 0 {
                return;
            }
        } else {
            let mut frame = RECT::default();
            let mut client = RECT::default();
            let mut origin = POINT::default();
            // SAFETY: each output points to a live value with its native layout.
            unsafe {
                if GetWindowRect(hwnd, &raw mut frame).is_err()
                    || GetClientRect(hwnd, &raw mut client).is_err()
                    || !ClientToScreen(hwnd, &raw mut origin).as_bool()
                {
                    return;
                }
            }
            let x = origin.x - frame.left;
            let y = origin.y - frame.top;
            let client = RECT {
                left: x,
                top: y,
                right: x + client.right,
                bottom: y + client.bottom,
            };
            let Some(region) = outline(
                client,
                frame.right - frame.left,
                frame.bottom - frame.top,
                radius,
            ) else {
                return;
            };
            // SAFETY: ownership transfers to Windows only on success.
            if unsafe { SetWindowRgn(hwnd, Some(*region), true) } == 0 {
                return;
            }
            std::mem::forget(region);
        }
        self.hard_region = needs_region;
        self.applied = Some(key);
    }
}

/// Keep GPUI's non-client resize strips along the straight edges. The rounded part
/// starts at the visible client origin, where the title bar is laid out.
fn outline(client: RECT, width: i32, height: i32, radius: i32) -> Option<Owned<HRGN>> {
    let RECT {
        left,
        top,
        right,
        bottom,
    } = client;
    let diameter = radius * 2;
    if right - left <= diameter || bottom - top <= diameter {
        return None;
    }
    // SAFETY: each creation returns a fresh GDI handle. CreateRoundRectRgn excludes
    // the last pixel on the right and bottom, so include it in the supplied bounds.
    let shape = unsafe {
        Owned::new(CreateRoundRectRgn(
            left,
            top,
            right + 1,
            bottom + 1,
            diameter,
            diameter,
        ))
    };
    if shape.is_invalid() {
        return None;
    }
    for (x, y, end_x, end_y) in [
        (0, top + radius, width, bottom - radius),
        (left + radius, 0, right - radius, height),
    ] {
        // SAFETY: CombineRgn permits the first input as destination and copies the strip.
        unsafe {
            let strip = Owned::new(CreateRectRgn(x, y, end_x, end_y));
            if strip.is_invalid()
                || CombineRgn(Some(*shape), Some(*shape), Some(*strip), RGN_OR) == RGN_ERROR
            {
                return None;
            }
        }
    }
    Some(shape)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Graphics::Gdi::PtInRegion;

    #[test]
    fn corners_follow_the_client_and_keep_the_resize_edges() {
        for radius in [21, 26, 33, 39, 52] {
            let client = RECT {
                left: 8,
                top: 0,
                right: 768,
                bottom: 520,
            };
            let shape = outline(client, 776, 528, radius).unwrap();
            // SAFETY: shape owns the queried region throughout the test.
            let inside = |x, y| unsafe { PtInRegion(*shape, x, y) }.as_bool();
            assert!(inside(1, 240) && inside(775, 240) && inside(400, 527));
            for (x, y, dx, dy) in [
                (8, 0, 1, 1),
                (767, 0, -1, 1),
                (8, 519, 1, -1),
                (767, 519, -1, -1),
            ] {
                let at = |a, b| inside(x + dx * a, y + dy * b);
                assert!(!at(0, 0));
                assert!(at(radius, 0) && at(0, radius));
                assert!(!at(radius / 5, radius / 5));
                assert!(at(radius * 2 / 5, radius * 2 / 5));
            }
        }
    }
}
