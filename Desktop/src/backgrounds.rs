//! Custom backgrounds are drawn only on the desktop surfaces. The user's
//! Windows wallpaper and any active live-wallpaper provider remain untouched.
use crate::{Layout, Picture, art};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

pub const COLORS: [(&str, u32); 9] = [
    ("夜幕", 0x152137),
    ("靛蓝", 0x304fa1),
    ("雾蓝", 0x92b5d6),
    ("松石", 0x237777),
    ("鼠尾草", 0x91af96),
    ("沙丘", 0xe0bea2),
    ("珊瑚", 0xca6565),
    ("葡萄", 0x654d83),
    ("石墨", 0x3e4046),
];
pub const SPEEDS: [(&str, u32); 4] = [
    ("手动", 0),
    ("5 分钟", 300),
    ("30 分钟", 1800),
    ("1 小时", 3600),
];
pub const LIMIT: usize = 256;
pub fn color_path(value: u32) -> String {
    format!("macdesktop:color:{value:06x}")
}
pub fn parse_color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix("macdesktop:color:")?;
    if hex.len() != 6 {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}
pub fn title(value: Option<&str>) -> String {
    let Some(p) = value else {
        return "跟随系统".into();
    };
    if let Some(rgb) = parse_color(p) {
        return COLORS
            .iter()
            .find(|i| i.1 == rgb)
            .map_or_else(|| format!("#{rgb:06X}"), |c| c.0.into());
    }
    std::path::Path::new(p)
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_else(|| "自定义图片".into())
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Album {
    pub photos: Vec<String>,
    pub seconds: u32,
    pub shuffle: bool,
}
impl Default for Album {
    fn default() -> Self {
        Self {
            photos: vec![],
            seconds: 1800,
            shuffle: false,
        }
    }
}
impl Album {
    pub fn clean(&mut self) {
        let mut seen = HashSet::new();
        self.photos.truncate(LIMIT);
        self.photos
            .retain(|p| std::path::Path::new(p).is_absolute() && seen.insert(p.to_lowercase()));
        if self.photos.len() < 2 {
            self.photos.clear()
        }
        if !SPEEDS.iter().any(|s| s.1 == self.seconds) {
            self.seconds = 0
        }
    }
    pub fn rotating(&self) -> bool {
        self.seconds != 0 && self.photos.len() > 1
    }
    fn choices(&self, from: Option<&str>, seed: u64) -> Vec<&str> {
        let n = self.photos.len();
        if n == 0 {
            return vec![];
        }
        let current = self.photos.iter().position(|s| Some(s.as_str()) == from);
        let jump = if self.shuffle && n > 1 {
            1 + (seed as usize % (n - 1))
        } else {
            1
        };
        let first = current.map_or(0, |i| (i + jump) % n);
        (0..n)
            .map(|i| (i + first) % n)
            .filter(|&i| Some(i) != current)
            .map(|i| self.photos[i].as_str())
            .collect()
    }
}
pub enum Selection {
    Single(Option<String>),
    New(Vec<String>),
    Next(Album, Option<String>),
}
impl Selection {
    pub fn is_custom(&self) -> bool {
        !matches!(self, Self::Single(None))
    }
    /// The first decodable photo becomes the commit point. Neither a cancelled
    /// picker nor a removed removable drive discards the previous image.
    pub fn prepare(self) -> Option<(Option<String>, Option<Album>, Picture)> {
        match self {
            Self::Single(None) => Some((None, Some(Album::default()), art::system_wallpaper())),
            Self::Single(Some(path)) => {
                let pic = art::read_wallpaper(&path)?;
                Some((Some(path), Some(Album::default()), pic))
            }
            Self::New(paths) => {
                if paths.len() > LIMIT {
                    return None;
                }
                let first = paths.first()?.clone();
                let mut a = Album {
                    photos: paths,
                    ..Album::default()
                };
                a.clean();
                if a.photos.len() < 2 {
                    return Self::Single(Some(first)).prepare();
                }
                let (path, pic) = a
                    .choices(None, 0)
                    .into_iter()
                    .find_map(|p| Some((p.to_owned(), art::read_wallpaper(p)?)))?;
                Some((Some(path), Some(a), pic))
            }
            Self::Next(a, current) => {
                let seed = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_nanos() as u64;
                let (path, pic) = a
                    .choices(current.as_deref(), seed)
                    .into_iter()
                    .find_map(|p| Some((p.to_owned(), art::read_wallpaper(p)?)))?;
                Some((Some(path), None, pic))
            }
        }
    }
}
impl Layout {
    pub fn next_photo(&self) -> Selection {
        Selection::Next(self.album.clone(), self.wallpaper.clone())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_and_colors_round_trip() {
        for (label, rgb) in COLORS {
            let p = color_path(rgb);
            assert_eq!(title(Some(&p)), label);
            assert_eq!(parse_color(&p), Some(rgb));
            assert!(art::read_wallpaper(&p).is_some());
        }
        assert_eq!(parse_color("macdesktop:color:FF00XX"), None);
    }
    #[test]
    fn rotate_skips_missing_files_and_never_repeats_current() {
        let mut a = Album {
            photos: ["C:/a", "C:/B", "C:/c", "c:/b", " ./d"]
                .map(String::from)
                .to_vec(),
            ..Default::default()
        };
        a.clean();
        assert_eq!(a.choices(Some("C:/B"), 30), ["C:/c", "C:/a"]);
        a.shuffle = true;
        for seed in 0..200 {
            let order = a.choices(Some("C:/c"), seed);
            assert_eq!(order.len(), 2);
            assert!(!order.contains(&"C:/c"));
            assert_ne!(order[0], order[1]);
        }
        a.seconds = 1;
        a.clean();
        assert!(!a.rotating());
        a.photos.truncate(1);
        a.clean();
        assert!(a.photos.is_empty());
    }
    #[test]
    fn selection_decodes_before_replacing_and_skips_unavailable_pictures() {
        let dir = std::env::temp_dir().join(format!(
            "mac-photo-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        std::fs::create_dir(&dir).unwrap();
        let files = ["missing.jpg", "one.png", "two.png"]
            .map(|name| dir.join(name).to_string_lossy().into_owned());
        for p in &files[1..] {
            image::RgbImage::new(24, 18).save(p).unwrap();
        }
        let (path, a, _) = Selection::New(files.to_vec()).prepare().unwrap();
        assert_eq!(path.as_ref(), Some(&files[1]));
        let a = a.unwrap();
        let (p, keep, _) = Selection::Next(a.clone(), path.clone()).prepare().unwrap();
        assert!(keep.is_none());
        assert_eq!(p.as_ref(), Some(&files[2]));
        for f in &files[1..] {
            std::fs::remove_file(f).unwrap()
        }
        assert!(Selection::Next(a, path).prepare().is_none());
        std::fs::remove_dir(dir).unwrap();
    }
}
