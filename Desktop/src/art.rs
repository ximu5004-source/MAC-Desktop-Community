use ::image;
use desktop_kit::assets::Icon;
use gpui::{RenderImage, *};
use std::sync::Arc;
mod cache;
pub(crate) mod folder;
pub(crate) mod portrait;
mod workers;
pub use cache::IconCache;
pub(crate) use workers::{Queue, ResultQueue};
#[cfg(test)]
mod release_icons;
mod system_icons;
pub use system_icons::SystemIcon;
pub type Picture = Arc<RenderImage>;

pub fn png(bytes: &[u8]) -> Option<Picture> {
    Some(from_rgba(image::load_from_memory(bytes).ok()?.into_rgba8()))
}
pub(crate) fn from_rgba(mut buffer: image::RgbaImage) -> Picture {
    for p in buffer.pixels_mut() {
        p.0.swap(0, 2)
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buffer)]))
}

/// The queue also carries raw tray art, which shares shortcut resolution
/// with the Launchpad but skips the app plate.
pub(crate) fn icon_target(path: &str) -> Option<String> {
    let source = path.strip_prefix("plain:").unwrap_or(path);
    let link = crate::shell::link_target(source);
    crate::shell::packaged::installed(link.as_deref().unwrap_or(source))
        .map(|app| app.file)
        .or(link)
}

pub fn load_icon(
    path: &str,
    target: Option<&str>,
    imported: &std::collections::HashMap<String, String>,
) -> Option<Picture> {
    use crate::shell;
    let (path, plain) = path
        .strip_prefix("plain:")
        .map_or((path, false), |p| (p, true));
    let current = shell::current_system_shortcut(path);
    let path = current.as_deref().unwrap_or(path);
    if let Some(icon) = SystemIcon::for_path(target.unwrap_or(path)) {
        return Some(icon.image());
    }
    let visible = |image: &Picture| {
        image
            .as_bytes(0)
            .is_some_and(|bytes| bytes.as_chunks::<4>().0.iter().any(|p| p[3] != 0))
    };
    let legacy = |file: &str| {
        imported
            .get(&file.replace('/', "\\").to_lowercase())
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| png(&bytes))
            .filter(visible)
    };
    if !desktop_kit::application::is_app(path)
        || target.is_some_and(|t| !desktop_kit::application::is_app(t))
    {
        return shell::thumbnail(path)
            .filter(visible)
            .or_else(|| legacy(path))
            .or_else(|| shell::icon(path).filter(visible));
    }
    let original = target
        .and_then(legacy)
        .or_else(|| legacy(path))
        .or_else(|| target.and_then(shell::icon).filter(visible))
        .or_else(|| shell::icon(path).filter(visible))?;
    if plain {
        return Some(original);
    }
    let dims = original.size(0);
    let mut source = image::RgbaImage::from_raw(
        dims.width.0 as u32,
        dims.height.0 as u32,
        original.as_bytes(0)?.to_vec(),
    )?;
    for p in source.pixels_mut() {
        p.0.swap(0, 2);
    }
    contrast_on_plate(&mut source);
    Some(from_rgba(desktop_kit::application::compose(&source, 160)))
}
/// Some Store entries supply only the white, transparent glyph intended for a
/// dark tile. Give those marks contrast against the light MAC UI backing.
/// Keep full tiles, multicolour artwork and the original alpha mask intact.
fn contrast_on_plate(image: &mut image::RgbaImage) {
    let mut count = 0_u64;
    let mut white = 0_u64;
    let (mut left, mut top) = image.dimensions();
    let (mut right, mut bottom) = (0, 0);
    for (x, y, p) in image.enumerate_pixels() {
        if p[3] < 128 {
            continue;
        }
        count += 1;
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
        let min = p[0].min(p[1]).min(p[2]);
        let max = p[0].max(p[1]).max(p[2]);
        if min >= 215 && max - min <= 24 {
            white += 1;
        }
    }
    if count == 0
        || white * 100 < count * 98
        || count * 100 >= u64::from(right - left) * u64::from(bottom - top) * 85
    {
        return;
    }
    for p in image.pixels_mut() {
        if p[3] != 0 {
            p.0[..3].copy_from_slice(&[24, 27, 34]);
        }
    }
}

/// Use the same source and rasterizer as the 1.0.0 Dock in all previews.
pub fn launchpad_icon() -> Picture {
    vector(include_bytes!(
        "../../MAC-UI/src/static/icons/launchpad.svg"
    ))
}

pub fn vector(bytes: &[u8]) -> Picture {
    let tree = resvg::usvg::Tree::from_data(bytes, &Default::default()).expect("embedded SVG");
    let mut pixmap = resvg::tiny_skia::Pixmap::new(128, 128).unwrap();
    let scale = 128. / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixmap.as_mut(),
    );
    png(&pixmap.encode_png().unwrap()).unwrap()
}
fn windows_avatar() -> Option<Picture> {
    use winreg::{RegKey, enums::HKEY_LOCAL_MACHINE};
    let machine = RegKey::predef(HKEY_LOCAL_MACHINE);
    let accounts = machine
        .open_subkey(r"SOFTWARE\Microsoft\Windows\CurrentVersion\AccountPicture\Users")
        .ok()?;
    let profile = std::env::var("USERPROFILE").ok()?;
    for id in accounts.enum_keys().flatten() {
        let key = machine.open_subkey(format!(
            r"SOFTWARE\Microsoft\Windows NT\CurrentVersion\ProfileList\{id}"
        ));
        if !key
            .and_then(|k| k.get_value::<String, _>("ProfileImagePath"))
            .is_ok_and(|p| p.eq_ignore_ascii_case(&profile))
        {
            continue;
        }
        let user = accounts.open_subkey(id).ok()?;
        for key in ["Image48", "Image96", "Image192"] {
            if let Ok(file) = user.get_value::<String, _>(key)
                && let Ok(bytes) = std::fs::read(file)
                && let Some(img) = png(&bytes)
            {
                return Some(img);
            }
        }
    }
    None
}
pub(crate) fn read_wallpaper(path: &str) -> Option<Picture> {
    if let Some(color) = crate::backgrounds::parse_color(path) {
        let [_, r, g, b] = color.to_be_bytes();
        return Some(from_rgba(image::RgbaImage::from_pixel(
            16,
            16,
            image::Rgba([r, g, b, 255]),
        )));
    }
    let image = decode_photo(std::path::Path::new(path))?;
    let image = if image.width() > 3200 || image.height() > 2000 {
        image.thumbnail(3200, 2000)
    } else {
        image
    };
    Some(from_rgba(image.into_rgba8()))
}
fn decode_photo(path: &std::path::Path) -> Option<image::DynamicImage> {
    use image::ImageDecoder;
    let file = std::fs::File::open(path).ok()?;
    let meta = file.metadata().ok()?;
    if !meta.is_file() || meta.len() > 128 << 20 {
        return None;
    }
    let mut decoder = image::ImageReader::new(std::io::BufReader::new(file))
        .with_guessed_format()
        .ok()?
        .into_decoder()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(30000);
    limits.max_image_height = Some(30000);
    limits.max_alloc = Some(256 << 20);
    decoder.set_limits(limits).ok()?;
    if decoder.total_bytes() > 256 << 20 {
        return None;
    }
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(tag) = orientation {
        image.apply_orientation(tag);
    }
    if image.width() == 0 || image.height() == 0 {
        return None;
    }
    Some(image)
}

pub(crate) fn wallpaper_placeholder() -> Picture {
    let buf = image::RgbaImage::from_pixel(1, 1, image::Rgba([115, 79, 43, 255]));
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}

pub fn system_wallpaper() -> Picture {
    let system = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(r"Control Panel\Desktop")
        .and_then(|k| k.get_value::<String, _>("WallPaper"))
        .ok();
    if let Some(pic) = system.as_deref().and_then(read_wallpaper) {
        return pic;
    }
    // Each ridge is lit along its crest and falls into the shadow of the next one.
    let (w, h) = (1760, 1100);
    let mut img = image::RgbaImage::new(w, h);
    let mix = |a: [f32; 3], b: [f32; 3], t: f32| -> [f32; 3] {
        let t = t.clamp(0., 1.);
        std::array::from_fn(|i| a[i] * (1. - t) + b[i] * t)
    };
    for i in 0..w {
        let x = i as f32 / w as f32;
        let ridges = [
            (
                0.11 + (x - 0.36).powi(2) * 1.15 + 0.065 * (x * 8.).sin(),
                [235., 233., 255.],
                [112., 159., 248.],
                0.3,
            ),
            (
                0.43 - 0.39 * x + 0.065 * (x * 6. + 1.).sin(),
                [160., 226., 253.],
                [29., 101., 235.],
                0.3,
            ),
            (
                0.35 + 0.19 * (x * 4.8 - 0.2).sin() + 0.15 * x,
                [84., 211., 249.],
                [7., 80., 202.],
                0.35,
            ),
            (
                0.61 + 0.15 * (x * 5.2).sin() - 0.31 * x,
                [115., 248., 249.],
                [10., 112., 204.],
                0.32,
            ),
            (
                0.65 - 0.19 * (x * 5. + 2.6).sin() - 0.10 * x,
                [20., 170., 226.],
                [14., 48., 163.],
                0.35,
            ),
            (
                0.8 + 0.16 * (x * 6. + 0.6).sin() - 0.2 * x,
                [60., 121., 255.],
                [18., 18., 107.],
                0.31,
            ),
            (
                0.86 - 0.13 * (x * 6. + 1.).sin() + 0.1 * x,
                [76., 85., 220.],
                [29., 22., 100.],
                0.28,
            ),
        ];
        for j in 0..h {
            let y = j as f32 / h as f32;
            let mut c = mix([62., 108., 211.], [215., 224., 255.], 0.1 + 0.76 * x + y);
            for (k, (line, light, deep, extent)) in ridges.iter().enumerate() {
                let d = y - line;
                if d < -0.14 {
                    continue;
                }
                let fade = (d / extent).max(0.);
                let surface = mix(
                    *light,
                    *deep,
                    fade.sqrt() * 0.86 + 0.13 * (x * 5. + k as f32).cos(),
                );
                let glow = 0.12 * (-d.abs() * 175.).exp();
                c = mix(c, surface, 0.5 + d * if k == 0 { 13. } else { 420. });
                c = mix(c, [224., 250., 255.], glow);
            }
            let grain =
                ((i.wrapping_mul(379) + j.wrapping_mul(199) + i.wrapping_mul(j).wrapping_mul(31))
                    % 17) as f32
                    / 10.
                    - 0.8;
            img.put_pixel(
                i,
                j,
                image::Rgba([
                    (c[2] + grain) as u8,
                    (c[1] + grain) as u8,
                    (c[0] + grain) as u8,
                    255,
                ]),
            );
        }
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(img)]))
}
pub fn glyph(icon: Icon, s: f32, color: impl Into<Hsla>) -> Svg {
    svg()
        .path(icon.path())
        .size(px(s))
        .flex_none()
        .text_color(color)
}
pub fn tile(icon: Icon, s: f32, color: u32) -> AnyElement {
    let base = rgb(color);
    let light = Rgba {
        r: base.r * 0.76 + 0.24,
        g: base.g * 0.76 + 0.24,
        b: base.b * 0.76 + 0.24,
        a: 1.,
    };
    let mut node = div()
        .size(px(s))
        .rounded(px(s * 0.242))
        .overflow_hidden()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(linear_gradient(
            178.,
            linear_color_stop(light, 0.),
            linear_color_stop(base, 1.),
        ))
        .border_1()
        .border_color(rgba(0xffffff52))
        .shadow_sm();
    if icon == Icon::ViewGrid {
        let mut stack = div().flex().flex_col().gap(px(s * 0.047));
        for row in [
            [0xfc5656, 0xffb72a, 0x41c570],
            [0x0998ff, 0xffffff, 0x6358dc],
            [0x4ec6ff, 0xef589d, 0xff8c1c],
        ] {
            let mut line = div().flex().gap(px(s * 0.047));
            for color in row {
                line = line.child(
                    div()
                        .size(px(s * 0.187))
                        .rounded(px(s * 0.055))
                        .bg(rgb(color)),
                )
            }
            stack = stack.child(line);
        }
        node = node.child(stack);
    } else {
        node = node.child(glyph(icon, s * 0.64, rgb(0xffffff)));
    }
    node.into_any_element()
}
pub fn picture(img: Picture, s: f32) -> AnyElement {
    gpui::img(img)
        .size(px(s))
        .flex_none()
        .object_fit(ObjectFit::Contain)
        .into_any_element()
}
pub fn text_clip(text: &str, length: usize) -> String {
    if text.chars().count() <= length {
        text.to_owned()
    } else {
        format!(
            "{}…",
            text.chars()
                .take(length.saturating_sub(1))
                .collect::<String>()
        )
    }
}
pub fn surface() -> Rgba {
    if desktop_kit::theme::is_dark() {
        rgba(0x20232bf9)
    } else {
        rgba(0xf4f6fcfa)
    }
}
pub fn sheet() -> Div {
    crate::glass::panel(crate::glass::sheet_radius())
}

#[cfg(test)]
mod contrast_tests {
    use super::contrast_on_plate;
    #[test]
    fn only_near_white_cutout_icons_need_a_contrast_correction() {
        use image::{Rgba, RgbaImage};
        let solid = RgbaImage::from_pixel(24, 24, Rgba([251, 251, 251, 255]));
        let mut tile = solid.clone();
        contrast_on_plate(&mut tile);
        assert_eq!(tile, solid);
        for c in [[21, 28, 41, 220], [245, 116, 45, 255], [255, 255, 255, 230]] {
            let mut source = RgbaImage::from_fn(24, 24, |x, y| {
                if x == y || x + y == 23 {
                    Rgba(c)
                } else {
                    Rgba([0; 4])
                }
            });
            let initial = source.clone();
            contrast_on_plate(&mut source);
            if c[0] == 255 {
                assert_eq!(source[(2, 2)].0, [24, 27, 34, 230]);
                assert_eq!(source[(0, 2)], initial[(0, 2)]);
            } else {
                assert_eq!(source, initial);
            }
        }
    }
}
