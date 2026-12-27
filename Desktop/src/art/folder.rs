//! Shared with Dock, Quick Look and the bundled file manager. Rasterize once per colour.
use super::{Picture, vector};
use std::sync::OnceLock;

const BLUE: [&str; 6] = [
    "#0660ca", "#218dfa", "#42b4ff", "#53caff", "#65cfff", "#92e5ff",
];

const PALETTE: [(&str, [&str; 6]); 8] = [
    ("蓝色", BLUE),
    (
        "紫色",
        [
            "#6328b8", "#9e5fe7", "#ba83f4", "#ca92fb", "#d3a8ff", "#e5c9ff",
        ],
    ),
    (
        "粉色",
        [
            "#b72160", "#f0518a", "#fc78a8", "#ff91bd", "#ffa2c5", "#ffcada",
        ],
    ),
    (
        "红色",
        [
            "#bd231e", "#f44034", "#ff6d5d", "#ff8770", "#ff9582", "#ffc4ae",
        ],
    ),
    (
        "橙色",
        [
            "#cc5907", "#ff8a17", "#ffa933", "#ffbd56", "#ffcb6f", "#ffdf94",
        ],
    ),
    (
        "黄色",
        [
            "#bb8606", "#f6b600", "#ffd534", "#ffdf51", "#ffe879", "#fff3ae",
        ],
    ),
    (
        "绿色",
        [
            "#00824e", "#21b858", "#52d67d", "#72e59a", "#89ecaf", "#b2f8cc",
        ],
    ),
    (
        "石墨色",
        [
            "#424752", "#747a86", "#979daa", "#adb4c0", "#c0c7d0", "#e0e5ec",
        ],
    ),
];

pub(crate) fn index(tone: u8) -> usize {
    if usize::from(tone) < PALETTE.len() {
        tone as usize
    } else {
        0
    }
}

pub(crate) fn image(tone: u8) -> Picture {
    static IMAGES: [OnceLock<Picture>; PALETTE.len()] = [const { OnceLock::new() }; PALETTE.len()];
    let i = index(tone);
    IMAGES[i]
        .get_or_init(|| {
            let mut svg =
                include_str!("../../../Arke-Tahoe-Glass/Arke/crates/app/assets/folder.svg")
                    .to_owned();
            if i != 0 {
                for (from, to) in BLUE.into_iter().zip(PALETTE[i].1) {
                    svg = svg.replace(from, to);
                }
            }
            vector(svg.as_bytes())
        })
        .clone()
}

pub(crate) fn choices() -> impl Iterator<Item = (u8, &'static str)> {
    PALETTE
        .iter()
        .enumerate()
        .map(|(i, (name, _))| (i as u8, *name))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn art_is_cached_and_older_layouts_default_to_the_blue_folder() {
        let legacy: crate::Layout = serde_json::from_str("{}").unwrap();
        assert_eq!(legacy.folder_tone, 0);
        let blue = image(0);
        assert!(std::sync::Arc::ptr_eq(&blue, &image(255)));
        for (i, _) in choices() {
            let art = image(i);
            assert_eq!(std::sync::Arc::ptr_eq(&blue, &art), i == 0);
            assert!(std::sync::Arc::ptr_eq(&art, &image(i)));
            let pixels = art.as_bytes(0).unwrap();
            assert!(
                pixels
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .filter(|p| p[3] > 200)
                    .count()
                    > 8400
            );
            if i != 0 {
                assert_ne!(
                    pixels[33_024..33_028],
                    blue.as_bytes(0).unwrap()[33_024..33_028]
                );
            }
        }
    }
}
