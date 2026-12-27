//! Only the test owner's HWND, never a screen grab or desktop switch.
//! Some drivers do not provide pixels for off-screen DirectComposition;
//! in that case report no capture instead of treating a black frame as proof.
use super::*;
use windows::Win32::Graphics::Gdi::*;
#[link(name = "user32")]
unsafe extern "system" {
    fn PrintWindow(hwnd: HWND, dc: HDC, flags: u32) -> BOOL;
}

pub(super) fn save(hwnd: HWND, path: &Path) {
    let mut rect = RECT::default();
    unsafe {
        GetClientRect(hwnd, &mut rect).unwrap();
    }
    let (w, h) = (rect.right, rect.bottom);
    assert!((1..=8192).contains(&w) && (1..=8192).contains(&h));
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    let pixels = unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, bitmap.into());
        let frame = (!old.is_invalid() && !bits.is_null() && PrintWindow(hwnd, dc, 3).as_bool())
            .then(|| {
                let _ = GdiFlush();
                std::slice::from_raw_parts(bits.cast::<u8>(), (w * h * 4) as usize).to_vec()
            });
        let _ = SelectObject(dc, old);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        frame
    };
    if let Some(mut data) = pixels
        && data.as_chunks::<4>().0.iter().any(|s| s[..3] != data[..3])
    {
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.swap(0, 2);
            pixel[3] = 255;
        }
        image::save_buffer(path, &data, w as u32, h as u32, image::ColorType::Rgba8).unwrap();
        println!("private app frame {}x{}", w, h);
    } else {
        println!("private application frame unavailable");
    }
}
