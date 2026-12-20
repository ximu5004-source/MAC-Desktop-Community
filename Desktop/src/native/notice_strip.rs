use super::surfaces::MENU_HEIGHT;
use crate::display::Screen;
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, POINT, RECT, SIZE},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::*,
    },
    core::{Owned, w},
};

#[derive(Default)]
pub(crate) struct NoticeStrip {
    hwnd: HWND,
    frame: Option<Frame>,
    opacity: u8,
}

impl NoticeStrip {
    // Only the caller's public label is drawn. Keep the native window title empty.
    pub(crate) fn update(&mut self, screen: Screen, label: &str, opacity: u8) {
        if opacity == 0 || label.is_empty() {
            self.hide();
            return;
        }
        if self
            .frame
            .as_ref()
            .is_none_or(|f| f.screen != screen || f.label != label)
        {
            self.frame = Frame::render(screen, label);
        } else if self.opacity == opacity {
            return;
        }
        if self.present(opacity).is_none() {
            self.hide();
        }
    }

    fn present(&mut self, opacity: u8) -> Option<()> {
        let frame = self.frame.as_ref()?;
        let pos = origin(frame.screen, frame.size);
        let first = self.hwnd.is_invalid();
        unsafe {
            if first {
                // WS_EX_TRANSPARENT on a layered window passes input through the entire bitmap.
                self.hwnd = CreateWindowExW(
                    WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!(""),
                    WS_POPUP,
                    pos.x,
                    pos.y,
                    frame.size.cx,
                    frame.size.cy,
                    None,
                    None,
                    None,
                    None,
                )
                .ok()?;
            }
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: opacity,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            UpdateLayeredWindow(
                self.hwnd,
                None,
                Some(&pos),
                Some(&frame.size),
                Some(frame.dc),
                Some(&POINT::default()),
                COLORREF(0),
                Some(&blend),
                ULW_ALPHA,
            )
            .ok()?;
            if first {
                SetWindowPos(
                    self.hwnd,
                    Some(HWND_TOPMOST),
                    0,
                    0,
                    0,
                    0,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_NOMOVE | SWP_NOSIZE,
                )
                .ok()?;
            }
        }
        self.opacity = opacity;
        Some(())
    }

    pub(crate) fn hide(&mut self) {
        if !self.hwnd.is_invalid() {
            let _ = unsafe { DestroyWindow(std::mem::take(&mut self.hwnd)) };
        }
        self.frame = None;
        self.opacity = 0;
    }
}

impl Drop for NoticeStrip {
    fn drop(&mut self) {
        self.hide();
    }
}

const INSET: f32 = 44.;

fn origin(screen: Screen, size: SIZE) -> POINT {
    let px = |n: f32| (n * screen.scale()).round() as i32;
    POINT {
        x: screen.left + screen.width - px(INSET) - size.cx,
        y: screen.top + (px(MENU_HEIGHT) - size.cy) / 2,
    }
}

struct Frame {
    screen: Screen,
    label: String,
    size: SIZE,
    dc: HDC,
    font: Owned<HFONT>,
    bitmap: Owned<HBITMAP>,
    #[cfg(test)]
    pixels: Vec<[u8; 4]>,
}

impl Drop for Frame {
    fn drop(&mut self) {
        // Release the private memory DC before dropping its selected GDI objects.
        if !self.dc.is_invalid() {
            let _ = unsafe { DeleteDC(self.dc) };
        }
    }
}

impl Frame {
    fn render(screen: Screen, label: &str) -> Option<Self> {
        let scale = screen.scale();
        let px = |n: f32| (n * scale).round() as i32;
        let limit = px(240.).min(screen.width - 2 * px(INSET));
        if limit < px(64.) || screen.height < px(MENU_HEIGHT) {
            return None;
        }
        let mut text: Vec<_> = label.encode_utf16().collect();
        unsafe {
            let dc = CreateCompatibleDC(None);
            let mut frame = Self {
                screen,
                label: label.into(),
                size: SIZE::default(),
                dc,
                font: Owned::new(CreateFontW(
                    -px(26.),
                    0,
                    0,
                    0,
                    FW_MEDIUM.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    ANTIALIASED_QUALITY,
                    0,
                    w!("Microsoft YaHei UI"),
                )),
                bitmap: Owned::default(),
                #[cfg(test)]
                pixels: Vec::new(),
            };
            let mut extent = SIZE::default();
            if dc.is_invalid()
                || frame.font.is_invalid()
                || SelectObject(dc, (*frame.font).into()).is_invalid()
                || !GetTextExtentPoint32W(dc, &text, &mut extent).as_bool()
            {
                return None;
            }
            // Rasterize at 2x, then reuse the upper left of the DIB as the layered window source.
            let (left, right) = (px(22.), px(12.));
            let width = (left + (extent.cx + 1) / 2 + right).min(limit);
            let height = px(25.);
            frame.size = SIZE {
                cx: width,
                cy: height,
            };
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER {
                    biSize: size_of::<BITMAPINFOHEADER>() as u32,
                    biWidth: 2 * width,
                    biHeight: -2 * height,
                    biPlanes: 1,
                    biBitCount: 32,
                    biCompression: BI_RGB.0,
                    ..Default::default()
                },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            frame.bitmap =
                Owned::new(CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?);
            if bits.is_null() || SelectObject(dc, (*frame.bitmap).into()).is_invalid() {
                return None;
            }
            let count = (4 * width * height) as usize;
            bits.write_bytes(0, count * 4);
            SetBkMode(dc, TRANSPARENT);
            SetTextColor(dc, COLORREF(0xffffff));
            let mut rect = RECT {
                left: 2 * left,
                top: 0,
                right: 2 * (width - right),
                bottom: 2 * height,
            };
            if DrawTextW(
                dc,
                &mut text,
                &mut rect,
                DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS,
            ) == 0
                || !GdiFlush().as_bool()
            {
                return None;
            }
            let pixels = std::slice::from_raw_parts_mut(bits.cast::<[u8; 4]>(), count);
            compose(pixels, width as usize, height as usize, scale);
            #[cfg(test)]
            for row in pixels
                .chunks_exact(2 * width as usize)
                .take(height as usize)
            {
                frame.pixels.extend_from_slice(&row[..width as usize]);
            }
            Some(frame)
        }
    }
}

// Convert the grayscale glyph mask to premultiplied BGRA. Each destination pixel
// precedes the next unread 2x2 sample, so composing in place needs no extra bitmap.
fn compose(pixels: &mut [[u8; 4]], width: usize, height: usize, scale: f32) {
    let stride = 2 * width;
    let radius = height as f32 / 2.;
    for row in 0..height {
        let y = row as f32 + 0.5 - radius;
        for col in 0..width {
            let x = col as f32 + 0.5;
            let dx = x - x.clamp(radius, width as f32 - radius);
            let inside = radius - dx.hypot(y);
            let edge = (inside + 0.5).clamp(0., 1.);
            let black = 5. + 24. * (0.5 + 0.8 * scale - inside).clamp(0., 1.);
            let dot = (3.3 * scale + 0.5 - (x - 12.5 * scale).hypot(y)).clamp(0., 1.);
            let i = 2 * (row * stride + col);
            let mask = [i, i + 1, i + stride, i + stride + 1]
                .map(|j| pixels[j][0] as f32)
                .iter()
                .sum::<f32>()
                / 1020.;
            let ink = (mask + mask.sqrt()) * 0.5;
            let channel = |red: f32| {
                let base = black + (red - black) * dot;
                ((base + (255. - base) * ink) * edge).round() as u8
            };
            let alpha = ((216. + 39. * ink.max(dot)) * edge).round() as u8;
            pixels[row * stride + col] = [channel(48.), channel(59.), channel(255.), alpha];
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(dpi: u32) -> Screen {
        Screen {
            handle: 1,
            device: [0; 32],
            primary: false,
            dpi,
            left: -2560,
            top: -480,
            width: 2560,
            height: 1440,
        }
    }

    #[test]
    fn centers_on_a_negative_origin_monitor() {
        let p = origin(screen(144), SIZE { cx: 180, cy: 38 });
        assert_eq!((p.x, p.y), (-246, -474));
    }

    #[test]
    fn layer_has_clear_corners_red_dot_and_white_glyphs() {
        for dpi in [96, 120, 144, 192] {
            let frame = Frame::render(screen(dpi), "微信 · 新消息").unwrap();
            assert_eq!(frame.pixels[0], [0; 4]);
            assert!(frame.pixels.contains(&[48, 59, 255, 255]));
            assert!(frame.pixels.iter().any(|p| p[0] > 200 && p[0] == p[2]));
            assert!(
                frame
                    .pixels
                    .iter()
                    .all(|p| p[..3].iter().all(|&c| c <= p[3]))
            );
        }
    }

    #[test]
    #[ignore]
    fn isolated_strip_is_click_through_and_expires() {
        use windows::Win32::UI::Input::KeyboardAndMouse::GetActiveWindow;
        crate::native::stress::isolated(|| unsafe {
            let area = Screen {
                left: 0,
                top: 0,
                width: 640,
                ..screen(96)
            };
            let point = POINT { x: 550, y: 16 };
            let active = GetActiveWindow();
            let target = WindowFromPoint(point);
            let mut strip = NoticeStrip::default();
            strip.update(area, "微信 · 新消息", 128);
            let hwnd = strip.hwnd;
            assert!(IsWindowVisible(hwnd).as_bool());
            let dc = strip.frame.as_ref().unwrap().dc;
            strip.update(area, "微信 · 新消息", 255);
            assert_eq!(strip.hwnd, hwnd);
            assert_eq!(strip.frame.as_ref().unwrap().dc, dc);
            assert_eq!(GetActiveWindow(), active);
            assert_eq!(WindowFromPoint(point), target);
            strip.update(area, "微信 · 新消息", 0);
            assert!(!IsWindow(Some(hwnd)).as_bool());
            assert!(strip.frame.is_none());
        });
    }

    #[test]
    #[ignore]
    fn render_notice_strip_png() {
        let folder = std::path::PathBuf::from(std::env::var_os("MAC_DESKTOP_STRIP_PNG").unwrap());
        std::fs::create_dir_all(&folder).unwrap();
        for (dpi, name) in [(96, "notice-strip-1x.png"), (144, "notice-strip-1.5x.png")] {
            let frame = Frame::render(screen(dpi), "微信 · 新消息").unwrap();
            let (w, h) = (frame.size.cx as u32, frame.size.cy as u32);
            image::RgbaImage::from_fn(w, h, |x, y| {
                let [b, g, r, a] = frame.pixels[(y * w + x) as usize];
                let color = |c: u8| ((c as u32 * 255 + a as u32 / 2) / a.max(1) as u32) as u8;
                image::Rgba([color(r), color(g), color(b), a])
            })
            .save(folder.join(name))
            .unwrap();
        }
    }
}
