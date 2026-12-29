//! Shared with Dock, Quick Look and the bundled file manager. Rasterize once per colour.
use super::{Picture, vector};
use std::sync::OnceLock;

const PALETTE: [(&str, [&str; 6]); 8] =
    include!("../../../Arke-Tahoe-Glass/Arke/crates/app/assets/folder-palette.in");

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
                for (from, to) in PALETTE[0].1.into_iter().zip(PALETTE[i].1) {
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
