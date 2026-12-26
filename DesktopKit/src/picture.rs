//! Fetch icons and thumbnails from the registered shell provider on an
//! apartment-initialised worker. WIC owns row conversion, stride and orientation.
use std::{ffi::OsStr, sync::Arc};
use windows::Win32::{
    Foundation::SIZE,
    Graphics::{
        Gdi::{DeleteObject, HBITMAP, HPALETTE},
        Imaging::*,
    },
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::Shell::{
        IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK, SIIGBF_ICONONLY,
        SIIGBF_THUMBNAILONLY,
    },
};

struct OwnedPicture(HBITMAP);
impl Drop for OwnedPicture {
    fn drop(&mut self) {
        unsafe {
            let _ = DeleteObject(self.0.into());
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Icon,
    Thumbnail,
}

/// No implicit thumbnail fallback. Callers can choose a shared icon for all
/// files of one type, even if only a few of them have cached thumbnails.
pub fn load(path: impl AsRef<OsStr>, side: i32, kind: Kind) -> Option<Arc<gpui::RenderImage>> {
    if !(1..=2048).contains(&side)
        || path.as_ref().is_empty()
        || path.as_ref().as_encoded_bytes().contains(&0)
    {
        return None;
    }
    let flags = match kind {
        Kind::Icon => SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK,
        Kind::Thumbnail => SIIGBF_THUMBNAILONLY,
    };
    unsafe {
        let item: IShellItemImageFactory =
            SHCreateItemFromParsingName(&crate::shell::parsing_name(path), None).ok()?;
        let picture = OwnedPicture(item.GetImage(SIZE { cx: side, cy: side }, flags).ok()?);
        let factory: IWICImagingFactory =
            CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let source = factory
            .CreateBitmapFromHBITMAP(
                picture.0,
                HPALETTE::default(),
                WICBitmapUsePremultipliedAlpha,
            )
            .ok()?;
        let (mut x, mut y) = (0, 0);
        source.GetSize(&mut x, &mut y).ok()?;
        if x == 0 || y == 0 || x.max(y) > 4096 {
            return None;
        }
        let mut pixels = image::RgbaImage::new(x, y);
        let bgra = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &source).ok()?;
        bgra.CopyPixels(std::ptr::null(), x * 4, pixels.as_mut())
            .ok()?;
        if pixels.pixels().all(|p| p[3] == 0) {
            // Old 32-bit thumbnails can have an unused fourth channel. Ask
            // WIC to deliver the original RGB rather than unpremultiply zero.
            let flat = factory
                .CreateBitmapFromHBITMAP(picture.0, HPALETTE::default(), WICBitmapIgnoreAlpha)
                .ok()?;
            let rgb = WICConvertBitmapSource(&GUID_WICPixelFormat32bppBGRA, &flat).ok()?;
            rgb.CopyPixels(std::ptr::null(), x * 4, pixels.as_mut())
                .ok()?;
        }
        Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
            pixels,
        )])))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn can_load_real_application_icon_without_touching_the_desktop() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        let init = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        let path = std::env::current_exe().unwrap();
        let image = load(&path, 48, Kind::Icon).expect("shell icon");
        assert!(
            image
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0)
        );
        if init.is_ok() {
            unsafe { CoUninitialize() }
        }
        assert!(load("", 0, Kind::Thumbnail).is_none());
    }
}
