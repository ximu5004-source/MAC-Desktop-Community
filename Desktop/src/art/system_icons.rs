use super::{Picture, from_rgba};
use image::{RgbaImage, imageops};
use std::sync::OnceLock;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemIcon {
    Finder,
    Settings,
}
impl SystemIcon {
    pub fn for_path(path: &str) -> Option<Self> {
        if path.eq_ignore_ascii_case(r"shell:AppsFolder\Microsoft.Windows.Explorer") {
            return Some(Self::Finder);
        }
        const SETTINGS: &str = r"shell:AppsFolder\Windows.ImmersiveControlPanel_";
        if path
            .get(..SETTINGS.len())
            .is_some_and(|prefix| prefix.eq_ignore_ascii_case(SETTINGS))
        {
            return Some(Self::Settings);
        }
        let root = std::env::var_os("SystemRoot")?;
        let path = std::path::Path::new(path);
        let relative = path.strip_prefix(&root).ok()?.to_str()?;
        if relative.eq_ignore_ascii_case("explorer.exe") {
            Some(Self::Finder)
        } else if relative.eq_ignore_ascii_case(r"ImmersiveControlPanel\SystemSettings.exe") {
            Some(Self::Settings)
        } else {
            None
        }
    }
    fn source(self) -> &'static [u8] {
        match self {
            Self::Finder => include_bytes!("../../../DesktopKit/assets/finder.svg"),
            Self::Settings => include_bytes!("../../../DesktopKit/assets/settings.svg"),
        }
    }
    pub fn image(self) -> Picture {
        static FINDER: OnceLock<Picture> = OnceLock::new();
        static SETTINGS: OnceLock<Picture> = OnceLock::new();
        let cache = match self {
            Self::Finder => &FINDER,
            Self::Settings => &SETTINGS,
        };
        cache
            .get_or_init(|| from_rgba(render(self.source())))
            .clone()
    }
}

fn render(svg: &[u8]) -> RgbaImage {
    const EDGE: u32 = 320;
    let tree =
        resvg::usvg::Tree::from_data(svg, &Default::default()).expect("embedded system icon");
    let mut pixels = resvg::tiny_skia::Pixmap::new(EDGE, EDGE).unwrap();
    let scale = EDGE as f32 / tree.size().width().max(tree.size().height());
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut pixels.as_mut(),
    );
    let image = RgbaImage::from_raw(EDGE, EDGE, pixels.take()).unwrap();
    let (mut left, mut top, mut right, mut bottom) = (EDGE, EDGE, 0, 0);
    for (x, y, _) in image.enumerate_pixels().filter(|(_, _, p)| p[3] >= 84) {
        left = left.min(x);
        top = top.min(y);
        right = right.max(x + 1);
        bottom = bottom.max(y + 1);
    }
    let crop = imageops::crop_imm(&image, left, top, right - left, bottom - top);
    let mut out = imageops::resize(&*crop, 160, 160, imageops::FilterType::Lanczos3);
    for p in out.pixels_mut() {
        let a = u32::from(p[3]);
        if a != 0 && a < 255 {
            for c in &mut p.0[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{SystemIcon, render};
    #[test]
    fn maps_only_known_system_entries() {
        assert_eq!(
            SystemIcon::for_path(r"shell:AppsFolder\Microsoft.Windows.Explorer"),
            Some(SystemIcon::Finder)
        );
        assert_eq!(
            SystemIcon::for_path(
                r"shell:AppsFolder\windows.immersivecontrolpanel_cw5n1h2txyewy!app"
            ),
            Some(SystemIcon::Settings)
        );
        for path in [
            r"D:\Program Files\Arke\desktop-files.exe",
            r"D:\Other\explorer.exe",
            r"D:\Other\SystemSettings.exe",
            r"设置.lnk",
            r"C:\Apps\ChatGPT.exe",
        ] {
            assert_eq!(SystemIcon::for_path(path), None);
        }
    }
    #[test]
    fn system_icons_fill_the_tile_and_retain_clear_corners() {
        for key in [SystemIcon::Finder, SystemIcon::Settings] {
            let img = render(key.source());
            assert_eq!(img.dimensions(), (160, 160));
            assert!(img[(0, 0)][3] < 32);
            assert!(img[(80, 3)][3] > 180);
            assert!(img[(80, 80)][3] > 180);
        }
    }
}
