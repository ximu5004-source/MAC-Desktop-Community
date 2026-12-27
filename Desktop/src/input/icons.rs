use super::{Key, Picture};
use std::{path::PathBuf, sync::Arc};
use windows::{
    Win32::{
        Graphics::Gdi::*,
        UI::{Shell::ExtractIconExW, WindowsAndMessaging::*},
    },
    core::{GUID, HSTRING},
};
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE},
};

const PINYIN: GUID = GUID::from_u128(0x81d4e9c9_1d3b_41bc_9e6c_4b40bf79e35e);
const WUBI: GUID = GUID::from_u128(0x6a498709_e00b_4c45_a018_8f9e4081ae40);

#[derive(Clone)]
pub(super) struct Artwork {
    pub system: bool,
    pub icon: Option<Picture>,
}

fn built_in(key: Key, name: &str, resource: &str) -> bool {
    key.class == GUID::zeroed()
        || matches!(key.class, PINYIN | WUBI)
        || [
            "Microsoft ",
            "微软",
            "微軟",
            "マイクロソフト",
            "마이크로소프트",
        ]
        .iter()
        .any(|prefix| name.starts_with(prefix))
        || std::env::var_os("SystemRoot").is_some_and(|root| {
            let shared = PathBuf::from(root).join(r"System32\InputMethod\Shared\ResourceDll.dll");
            resource.eq_ignore_ascii_case(&shared.to_string_lossy())
        })
}

impl Artwork {
    pub fn load(key: Key) -> Self {
        let profile = format!(
            r"SOFTWARE\Microsoft\CTF\TIP\{{{:?}}}\LanguageProfile\0x{:08x}\{{{:?}}}",
            key.class, key.lang, key.profile
        );
        let mut artwork = Self {
            system: true,
            icon: None,
        };
        if key.class == GUID::zeroed() {
            return artwork;
        }
        artwork.system = built_in(key, "", "");
        for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
            let Ok(reg) = RegKey::predef(hive).open_subkey(&profile) else {
                continue;
            };
            let name = reg
                .get_value::<String, _>("Description")
                .unwrap_or_default();
            let resource = reg.get_value::<String, _>("IconFile").unwrap_or_default();
            artwork.system |= built_in(key, &name, &resource);
            if artwork.icon.is_none() && !resource.is_empty() {
                let index = reg.get_value::<u32, _>("IconIndex").unwrap_or_default() as i32;
                artwork.icon = extract(&resource, index)
                    .or_else(|| (index != 0).then(|| extract(&resource, 0)).flatten());
            }
        }
        if artwork.icon.is_none() && !artwork.system {
            let path = format!(r"SOFTWARE\Classes\CLSID\{{{:?}}}\InprocServer32", key.class);
            artwork.icon = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE]
                .into_iter()
                .find_map(|hive| {
                    let module = RegKey::predef(hive)
                        .open_subkey(&path)
                        .ok()?
                        .get_value::<String, _>("")
                        .ok()?;
                    extract(&module, 0)
                });
        }
        artwork
    }
}

fn extract(file: &str, index: i32) -> Option<Picture> {
    let file = file.trim().trim_matches('"');
    let mut expanded = [0u16; 1024];
    let n = unsafe {
        windows::Win32::System::Environment::ExpandEnvironmentStringsW(
            &HSTRING::from(file),
            Some(&mut expanded),
        )
    } as usize;
    if n < 2 || n > expanded.len() {
        return None;
    }
    let path = String::from_utf16_lossy(&expanded[..n - 1]);
    if !std::path::Path::new(&path).is_absolute() || path.starts_with(['\\', '/']) {
        return None;
    }
    let mut icon = HICON::default();
    unsafe {
        if ExtractIconExW(&HSTRING::from(path), index, Some(&mut icon), None, 1) != 1
            || icon.is_invalid()
        {
            return None;
        }
        let result = raster(icon);
        let _ = DestroyIcon(icon);
        result
    }
}

fn raster(icon: HICON) -> Option<Picture> {
    const SIDE: i32 = 32;
    let info = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: SIDE,
            biHeight: -SIDE,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    };
    unsafe {
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0).ok()?;
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            let _ = DeleteObject(bitmap.into());
            return None;
        }
        let saved = SelectObject(dc, bitmap.into());
        let draw = |value: u8| -> Option<Vec<u8>> {
            if saved.is_invalid() || bits.is_null() {
                return None;
            }
            let len = (SIDE * SIDE * 4) as usize;
            bits.write_bytes(value, len);
            DrawIconEx(dc, 0, 0, icon, SIDE, SIDE, 0, None, DI_NORMAL).ok()?;
            let _ = GdiFlush();
            Some(std::slice::from_raw_parts(bits.cast::<u8>(), len).to_vec())
        };
        // Composite twice so legacy AND masks and 32-bit alpha icons share the same output.
        let samples = draw(0).zip(draw(255));
        let _ = SelectObject(dc, saved);
        let _ = DeleteDC(dc);
        let _ = DeleteObject(bitmap.into());
        let (mut black, white) = samples?;
        let mut visible = false;
        for (p, w) in black
            .as_chunks_mut::<4>()
            .0
            .iter_mut()
            .zip(white.as_chunks::<4>().0)
        {
            let alpha = 255 - w[0].saturating_sub(p[0]);
            p[3] = alpha;
            if alpha > 0 {
                visible = true;
                for c in &mut p[..3] {
                    *c = ((u32::from(*c) * 255 + u32::from(alpha) / 2) / u32::from(alpha)).min(255)
                        as u8;
                }
            }
        }
        if !visible {
            return None;
        }
        let pixels = image::RgbaImage::from_raw(SIDE as u32, SIDE as u32, black)?;
        Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
            pixels,
        )])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_services_use_the_provider_not_the_language() {
        let mut key = Key {
            lang: 0x804,
            class: PINYIN,
            ..Default::default()
        };
        assert!(built_in(key, "", ""));
        key.class = WUBI;
        assert!(built_in(key, "", ""));
        key.class = GUID::from_u128(0xe7ea138e_69f8_11d7_a6ea_00065b844310);
        assert!(!built_in(
            key,
            "搜狗拼音输入法",
            r"C:\Windows\System32\SogouTSF.ime"
        ));
        assert!(!built_in(key, "第三方输入法", ""));
    }
}
