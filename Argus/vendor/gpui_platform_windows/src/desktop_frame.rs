//! Frame policy for the main MAC Desktop window only. Popups, tooltips and
//! legacy native swap chains keep their own system presentation.
use super::{GraphicsRenderer, WindowsWindowInner};
use gpui::WindowBackgroundAppearance;
use windows::Win32::{Foundation::POINT, Graphics::Dwm::*, UI::WindowsAndMessaging::*};

const RADIUS: f32 = 26.;

impl WindowsWindowInner {
    fn desktop_frame(&self) -> bool {
        self.hide_title_bar
            && self.is_resizable
            && self.is_minimizable
            && self.state.background_appearance.get() == WindowBackgroundAppearance::Transparent
    }

    pub(super) fn prepare_desktop_frame(&self) {
        if !self.desktop_frame() {
            return;
        }
        // Do not let the system frame fill the clear arc outside the client.
        // SAFETY: this window is live and each attribute is a 32-bit DWM value.
        unsafe {
            for (attribute, value) in [
                (DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE.0 as u32),
                (DWMWA_NCRENDERING_POLICY, DWMNCRP_DISABLED.0 as u32),
                (DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND.0 as u32),
                (DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE),
            ] {
                let _ = DwmSetWindowAttribute(
                    self.hwnd,
                    attribute,
                    (&raw const value).cast(),
                    size_of_val(&value) as u32,
                );
            }
        }
    }

    pub(super) fn sync_desktop_frame(&self, renderer: &mut GraphicsRenderer) {
        if !self.desktop_frame() {
            return;
        }
        let radius = if self.state.is_fullscreen() || self.state.is_maximized() {
            0.
        } else {
            RADIUS * self.state.scale_factor.get()
        };
        if let Err(error) = renderer.sync_desktop_frame(radius) {
            log::warn!("Could not update desktop window outline: {error}");
        }
    }

    pub(crate) fn desktop_corner_hit(&self, point: POINT) -> Option<isize> {
        if !self.desktop_frame() {
            return None;
        }
        let scale = self.state.scale_factor.get();
        let size = self.state.logical_size.get();
        let hit = corner(
            f32::from(size.width),
            f32::from(size.height),
            (point.x as f32 + 0.5) / scale,
            (point.y as f32 + 0.5) / scale,
        )?;
        (!self.state.is_maximized()).then_some(hit)
    }
}

// Preserve diagonal resizing along the visible curve without stealing any
// of the native caption buttons or the pin's client-area target.
fn corner(width: f32, height: f32, x: f32, y: f32) -> Option<isize> {
    let dx = RADIUS - x.min(width - x);
    let dy = RADIUS - y.min(height - y);
    if dx <= 0. || dy <= 0. {
        return None;
    }
    let d2 = dx * dx + dy * dy;
    if d2 < (RADIUS - 3.).powi(2) {
        return None;
    }
    if d2 > (RADIUS + 5.).powi(2) {
        return Some(HTTRANSPARENT as isize);
    }
    Some(match (x < width / 2., y < height / 2.) {
        (true, true) => HTTOPLEFT,
        (false, true) => HTTOPRIGHT,
        (true, false) => HTBOTTOMLEFT,
        (false, false) => HTBOTTOMRIGHT,
    } as isize)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn corners_clear_the_entire_title_controls() {
        for w in [480., 800., 1432.] {
            let test = |x, y| corner(w, 720., x, y);
            for x in 16..76 {
                for y in 10..42 {
                    assert_eq!(test(x as f32, y as f32), None);
                }
            }
            for x in 10..42 {
                for y in 10..42 {
                    assert_eq!(test(w - x as f32, y as f32), None);
                }
            }
            assert_eq!(test(0., 0.), Some(HTTRANSPARENT as isize));
            assert_eq!(test(8., 8.), Some(HTTOPLEFT as isize));
            assert_eq!(test(w - 8., 8.), Some(HTTOPRIGHT as isize));
            assert_eq!(test(8., 712.), Some(HTBOTTOMLEFT as isize));
            assert_eq!(test(w - 8., 712.), Some(HTBOTTOMRIGHT as isize));
        }
    }
}
