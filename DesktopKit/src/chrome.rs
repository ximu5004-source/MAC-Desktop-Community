//! Our views paint the rounded surface. DWM should not draw a second border.
//! Only touch composition settings on a real change of state.
use gpui::{Window, WindowBackgroundAppearance, WindowDecorations};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{Foundation::HWND, Graphics::Dwm::*};
pub const DECORATIONS: WindowDecorations = WindowDecorations::Client;

#[derive(Default)]
pub struct WindowCorners {
    last: Option<(isize, bool, u32)>,
}
impl WindowCorners {
    pub fn sync(&mut self, w: &Window, background: WindowBackgroundAppearance, radius: f32) {
        let Ok(handle) = HasWindowHandle::window_handle(w) else {
            return;
        };
        let RawWindowHandle::Win32(win) = handle.as_raw() else {
            return;
        };
        let hwnd = HWND(win.hwnd.get() as *mut _);
        let square = w.is_maximized() || w.is_fullscreen();
        let transparent = matches!(background, WindowBackgroundAppearance::Transparent);
        let radius = if square || !transparent {
            0
        } else {
            (radius * w.scale_factor()).round() as u32
        };
        let key = (win.hwnd.get(), transparent, radius);
        if self.last == Some(key) {
            return;
        }
        if gpui_windows::set_window_corner_radius(win.hwnd.get(), radius as f32) {
            self.last = Some(key);
        }
        let mode = if square {
            DWMWCP_DONOTROUND
        } else {
            DWMWCP_ROUND
        };
        let edge = if transparent {
            DWMWA_COLOR_NONE
        } else {
            DWMWA_COLOR_DEFAULT
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                (&raw const mode).cast(),
                size_of_val(&mode) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_BORDER_COLOR,
                (&raw const edge).cast(),
                size_of_val(&edge) as u32,
            );
        }
    }
}
