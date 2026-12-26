//! Small, single-colour symbols authored for a 24-unit grid.
//! A stable URL lets GPUI cache the mask for each scale and tint it at draw time.
use gpui::{AssetSource, SharedString};
use std::borrow::Cow;

pub struct Assets;

macro_rules! symbols {
    ($($key:ident => $drawing:literal),+ $(,)?) => {
        #[derive(Debug, Copy, Clone, PartialEq, Eq, Hash)]
        pub enum Icon { $($key),+ }
        impl Icon {
            pub const ALL: &'static [Self] = &[$(Icon::$key),+];
            pub const fn path(self)->&'static str {
                match self {$(Self::$key=>concat!("marks/",stringify!($key),".svg")),+}
            }
            fn source(self) -> &'static [u8] {
                match self {$(Self::$key=>concat!(
                    r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24" viewBox="0 0 24 24"><path fill="none" stroke="white" stroke-width="1.75" stroke-linejoin="round" stroke-linecap="round" d=""#,
                    $drawing,
                    r#""/></svg>"#
                ).as_bytes()),+}
            }
        }
    };
}
symbols! {
    Search => "M17 10a7 7 0 1 1-14 0a7 7 0 0 1 14 0M15 15l6 6",
    Check => "M4 12l5 5L20 6",
    Plus => "M4 12h16M12 4v16",
    Close => "M5 5l14 14M5 19L19 5",
    More => "M4.5 11.2a.8.8 0 1 1 0 1.6a.8.8 0 1 1 0-1.6m7.5 0a.8.8 0 1 1 0 1.6a.8.8 0 1 1 0-1.6m7.5 0a.8.8 0 1 1 0 1.6a.8.8 0 1 1 0-1.6",
    Refresh => "M20 10a8 8 0 1 0-1 6M20 4v6h-6",
    ArrowUp => "M12 20V4M5 11l7-7 7 7",
    ChevronRight => "M9 5l7 7-7 7",
    ChevronLeft => "M15 5l-7 7 7 7",
    ChevronDown => "M5 9l7 7 7-7",
    External => "M10 5H6a2 2 0 0 0-2 2v11a2 2 0 0 0 2 2h11a2 2 0 0 0 2-2v-4M11 13l9-9m-6 0h6v6",
    Info => "M21 12a9 9 0 1 0-18 0a9 9 0 1 0 18 0M11.9 7.5h.2M11 11h1v5h1",
    Calendar => "M4 5h16q1 0 1 2v12q0 2-2 2H5q-2 0-2-2V7q0-2 1-2M7 3v4M17 3v4M3 10h18M7 14h1m3 0h1m3 0h1M7 17h1m3 0h1",
    Clock => "M21 12a9 9 0 1 0-18 0a9 9 0 1 0 18 0M12 6v6l4 2",
    Bolt => "M14 2L5 14h6l-1 8 9-12h-6z",
    Lock => "M7.5 10V7a4.5 4.5 0 0 1 9 0v3M6 10h12q2 0 2 2v7q0 2-2 2H6q-2 0-2-2v-7q0-2 2-2M12 14v3",
    Globe => "M21 12a9 9 0 1 0-18 0a9 9 0 1 0 18 0M3 12h18M12 3C7 6 7 18 12 21C17 18 17 6 12 3",
    Sun => "M16.5 12a4.5 4.5 0 1 0-9 0a4.5 4.5 0 1 0 9 0M12 2v2m0 16v2M2 12h2m16 0h2M5 5l1.5 1.5m11 11L19 19M5 19l1.5-1.5m11-11L19 5",
    Volume => "M3 9h4l5-4v14l-5-4H3zM16 9q3 3 0 6M19 6q5 6 0 12",
    VolumeMuted => "M3 9h4l5-4v14l-5-4H3zM16 10l5 5m0-5l-5 5",
    Settings => "M9.5 5L10 2.5h4l.5 2.5 2 1.1 2.5-.8 2 3.5-2 1.7v3l2 1.7-2 3.5-2.5-.8-2 1.1-.5 2.5h-4L9.5 19l-2-1.1-2.5.8-2-3.5 2-1.7v-3L3 8.8l2-3.5 2.5.8zM15.5 12a3.5 3.5 0 1 0-7 0a3.5 3.5 0 1 0 7 0",
    Drive => "M3 14l2-8q.2-1 2-1h10q1.8 0 2 1l2 8v3q0 2-2 2H5q-2 0-2-2v-3h18m-4 2.5h.2",
    Folder => "M2.5 6q0-2 2-2h5l2 2.5h8q2 0 2 2V18q0 2-2 2h-15q-2 0-2-2zM3 10h18",
    Tray => "M2 14l4-9h12l4 9v4q0 2-2 2H4q-2 0-2-2zM2 14h6l1.5 2h5l1.5-2h6",
    Trash => "M3 6h18M9 6V3h6v3M5.5 6l1 14q.1 1 2 1h7q1.9 0 2-1l1-14M10 10v7m4-7v7",
    Paste => "M8 5H6q-2 0-2 2v12q0 2 2 2h9q2 0 2-2V7q0-2-2-2h-2M8 3h5v4H8zM8 12h5m-5 4h4",
    FtDoc => "M5 3h9l5 5v13H5zM14 3v5h5",
    FtText => "M5 3h9l5 5v13H5zM14 3v5h5M9 12h6M9 16h4",
    Image => "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M4 17l5-5 3 3 4-4 5 5M14 8h.1",
    FtApp => "M6 3h12q3 0 3 3v12q0 3-3 3H6q-3 0-3-3V6q0-3 3-3M7.5 16l5-9m-1 0 5 9M7 13h10",
    KfDesktop => "M4 4h16q2 0 2 2v10q0 1-2 1H4q-2 0-2-1V6q0-2 2-2M12 17v3m-4 0h8",
    KfMusic => "M9 17V6l11-3v11M9 17a3 2.5 0 1 0-6 1a3 2.5 0 0 0 6-1M20 14a3 2.5 0 1 0-6 1a3 2.5 0 0 0 6-1M9 10l11-3",
    Menu => "M4 6h16M4 12h16M4 18h16",
    Sidebar => "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M9 4v16M5.5 8H6m-.5 3H6",
    ViewGrid => "M3 3h7v7H3zM14 3h7v7h-7zM3 14h7v7H3zM14 14h7v7h-7z",
    ViewList => "M3 6h1m4 0h13M3 12h1m4 0h13M3 18h1m4 0h13",
    Columns => "M3 4h18v16H3zM9 4v16M15 4v16",
    Window => "M5 4h14q2 0 2 2v12q0 2-2 2H5q-2 0-2-2V6q0-2 2-2M3 9h18",
    WinClose => "M5 5l14 14M5 19L19 5",
    WinMax => "M5 5h14v14H5z",
    WinMin => "M5 12h14",
    Star => "M12 2.5l3 6 6.5 1-4.7 4.7 1 6.5-5.8-3-5.8 3 1-6.5L2.5 9.5l6.5-1z",
    Chart => "M2 12h5l3-8 4 16 3-8h5",
    Filter => "M3 5h18M6 12h12M10 19h4",
    Pin => "M9 4h6M10 4v6l-4 4v1h12v-1l-4-4V4M12 15v6",
    Play => "M6 4v16l14-8z",
    Pause => "M8 5v14M16 5v14",
    Copy => "M8 8h12v13H8zM4 16V3h11",
    Stack => "M2 8l10-5 10 5-10 5zM2 12l10 5 10-5M2 16l10 5 10-5",
}
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        Ok(Icon::ALL
            .iter()
            .find(|i| i.path() == path)
            .map(|i| Cow::Borrowed(i.source())))
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        Ok(Icon::ALL
            .iter()
            .map(|i| i.path())
            .filter(|p| p.starts_with(path))
            .map(Into::into)
            .collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn every_symbol_has_distinct_address_and_ink() {
        let mut paths = std::collections::HashSet::new();
        for icon in Icon::ALL {
            assert!(paths.insert(icon.path()));
            let bytes = Assets.load(icon.path()).unwrap().unwrap();
            let face = resvg::usvg::Tree::from_data(bytes.as_ref(), &Default::default()).unwrap();
            let mut pixmap = resvg::tiny_skia::Pixmap::new(24, 24).unwrap();
            resvg::render(&face, Default::default(), &mut pixmap.as_mut());
            assert!(
                pixmap.pixels().iter().filter(|p| p.alpha() > 64).count() > 12,
                "{icon:?}"
            );
        }
    }
}

#[cfg(test)]
mod artwork_checks {
    use image::{Rgba, RgbaImage, imageops::overlay};
    #[test]
    fn artwork_renders_at_dock_scales() {
        let icons = [
            include_bytes!("../assets/finder.svg").as_slice(),
            include_bytes!("../assets/launch.svg"),
            include_bytes!("../assets/folder.svg"),
            include_bytes!("../assets/files.svg"),
            include_bytes!("../assets/settings.svg"),
            include_bytes!("../assets/activity.svg"),
            include_bytes!("../assets/bin-empty.svg"),
            include_bytes!("../assets/bin-full.svg"),
        ];
        let mut sheet = RgbaImage::from_fn(1152, 286, |_, y| {
            if y >= 207 {
                Rgba([27, 39, 54, 255])
            } else {
                Rgba([220, 226, 235, 255])
            }
        });
        for (i, data) in icons.iter().enumerate() {
            let tree = resvg::usvg::Tree::from_data(data, &Default::default()).unwrap();
            for (edge, top) in [(128_u32, 10_i64), (40, 154), (56, 216)] {
                let mut output = resvg::tiny_skia::Pixmap::new(edge, edge).unwrap();
                let factor = edge as f32 / 256.;
                resvg::render(
                    &tree,
                    resvg::tiny_skia::Transform::from_scale(factor, factor),
                    &mut output.as_mut(),
                );
                let tile = image::load_from_memory(&output.encode_png().unwrap())
                    .unwrap()
                    .into_rgba8();
                let coverage = tile.pixels().filter(|p| p[3] > 80).count() as u32;
                assert!(
                    coverage * 100 > edge * edge * 38,
                    "icon {i}, coverage {coverage}"
                );
                overlay(
                    &mut sheet,
                    &tile,
                    144 * i as i64 + (144 - edge as i64) / 2,
                    top,
                );
            }
        }
        if let Some(path) = std::env::var_os("MAC_DESKTOP_ICON_SHEET") {
            sheet.save(path).unwrap();
        }
    }
}
