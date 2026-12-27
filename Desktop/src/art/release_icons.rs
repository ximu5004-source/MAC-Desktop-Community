//! The preview must go through the same Picture objects as the live Dock.
//! No test-only copies or substitute SVGs for Finder, Launchpad or Settings.
use super::{Picture, SystemIcon, folder, launchpad_icon};
use image::{
    Rgba, RgbaImage,
    imageops::{FilterType, overlay, resize},
};

fn rgba(picture: &Picture) -> RgbaImage {
    let size = picture.size(0);
    let mut tile = RgbaImage::from_raw(
        size.width.0 as u32,
        size.height.0 as u32,
        picture.as_bytes(0).unwrap().to_vec(),
    )
    .unwrap();
    for p in tile.pixels_mut() {
        p.0.swap(0, 2);
    }
    tile
}

#[test]
fn dock_and_preview_use_the_original_three_release_icons() {
    let tiles = [
        SystemIcon::Finder.image(),
        launchpad_icon(),
        SystemIcon::Settings.image(),
        folder::image(0),
    ]
    .map(|icon| rgba(&icon));
    let mut sheet = RgbaImage::from_fn(608, 292, |_, y| {
        if y < 166 {
            Rgba([237, 241, 247, 255])
        } else {
            Rgba([26, 35, 51, 255])
        }
    });
    for (index, tile) in tiles.iter().enumerate() {
        let dim = [160, 128, 160, 128][index];
        assert_eq!(tile.dimensions(), (dim, dim));
        assert!(tile[(0, 0)][3] < 32);
        for (edge, center) in [(128, 83), (56, 205), (28, 259)] {
            let sample = resize(tile, edge, edge, FilterType::Lanczos3);
            let ink = sample.pixels().filter(|p| p[3] > 80).count() as u32;
            assert!(ink * 100 > edge * edge * 38);
            overlay(
                &mut sheet,
                &sample,
                (76 + index as i64 * 152) - i64::from(edge) / 2,
                center - i64::from(edge) / 2,
            );
        }
    }
    if let Some(path) = std::env::var_os("MAC_DESKTOP_ICON_SHEET") {
        sheet.save(path).unwrap();
    }
}
