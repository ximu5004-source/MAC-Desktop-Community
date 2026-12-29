// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Icons in full color on screen: the pictures of file types ([`crate::file_art`]) and of places
//! ([`arke_ui::place_art`]), drawn once for each look and size and kept.
//!
//! They are drawn at exactly the pixels they take on the display (GPUI's own SVG images are drawn
//! bigger and shrunk), so the small form's edges stay on whole pixels at 100%. Drawing one takes
//! a fraction of a millisecond and a screen of files needs only a few, so it is done when first
//! shown, as GPUI does for every other icon.

use std::collections::HashMap;
use std::sync::Arc;

use arke_core::Entry;
use arke_core::file_look::Look;
use arke_core::thumbs::Thumbnail;
use arke_ui::place_art;
use gpui::{
    AnyElement, App, Global, Pixels, RenderImage, SvgRenderer, SvgSize, Window, img, prelude::*,
    size,
};

use crate::assets::Icon;
use crate::theme;

/// Icons drawn up to this size (at 100% interface scale) take the small form.
const SMALL_UP_TO: f32 = 24.;
/// Drawn icons kept; past it (sizing the icons view with the slider makes many) they are drawn
/// again as needed.
const KEPT: usize = 256;

/// What an icon shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Picture {
    Folder(FolderLayer, u8),
    /// A type of file, in its small or its large form.
    File {
        look: Look,
        small: bool,
    },
    /// A place, in the dark theme's colors or the light one's.
    Place {
        icon: Icon,
        dark: bool,
    },
}

/// Use the same outline for a regular folder and one with a live preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum FolderLayer {
    Whole,
    Back,
    Pocket,
}

impl FolderLayer {
    fn svg(self) -> String {
        let art = include_str!("../assets/folder.svg");
        let keep = match self {
            Self::Whole => return art.to_owned(),
            Self::Back => "#back",
            Self::Pocket => "#pocket",
        };
        // Only select the root layers. Nested uses (the rim and the
        // clipping path) belong to the definitions, even for a single layer.
        let (defs, _) = art
            .split_once("</defs>")
            .expect("embedded folder definitions");
        format!(r#"{defs}</defs><use xlink:href="{keep}"/></svg>"#)
    }
}

pub(crate) fn folder(layer: FolderLayer, side: Pixels) -> AnyElement {
    colored_folder(layer, side, crate::folder_colors::default_tone())
}

pub(crate) fn colored_folder(layer: FolderLayer, side: Pixels, tone: u8) -> AnyElement {
    picture(
        Picture::Folder(layer, crate::folder_colors::valid(tone)),
        side,
    )
}

impl Picture {
    fn svg(self) -> Option<String> {
        match self {
            Self::Folder(layer, tone) => Some(crate::folder_colors::tint(layer.svg(), tone)),
            Self::File { look, small } => Some(crate::file_art::svg(&look, small)),
            Self::Place { icon, .. } => place_art::svg(icon, place_art::colors(icon)?),
        }
    }
}

/// A picture and the side in pixels it was drawn at.
type Key = (Picture, i32);

#[derive(Default)]
struct Drawn(HashMap<Key, Arc<RenderImage>>);

impl Global for Drawn {}

/// The icon of `look`, `side` wide.
pub(crate) fn icon(look: Look, side: Pixels) -> AnyElement {
    let small = side <= theme::scaled_px(SMALL_UP_TO);
    picture(Picture::File { look, small }, side)
}

/// The large icon of `entry`'s type as `side` pixels each way, for a picture put together in the
/// background.
pub(crate) fn drawn_type(entry: &Entry, side: u32, renderer: &SvgRenderer) -> Option<Thumbnail> {
    let look = Look::of(arke_core::filetype::file_kind(entry), entry.extension());
    let picture = Picture::File { look, small: false };
    let image = render(picture, i32::try_from(side).ok()?, renderer)?;
    let mut rgba = image.as_bytes(0)?.to_vec();
    for pixel in rgba.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(Thumbnail {
        width: side,
        height: side,
        rgba,
    })
}

/// The icon of a place, `side` wide; `None` for an icon that isn't one, a line in the text color.
pub(crate) fn place(icon: Icon, side: Pixels) -> Option<AnyElement> {
    place_art::colors(icon)?;
    let dark = theme::is_dark();
    Some(picture(Picture::Place { icon, dark }, side))
}

/// Keep small symbols pixel-exact. For large artwork, reuse the same SVG
/// raster across nearby tile widths during a live resize. Layout stays exact.
fn raster_side(pixels: f32) -> i32 {
    let side = pixels.round().clamp(1., 1024.) as i32;
    match side {
        ..=128 => side,
        ..=512 => ((side + 31) / 32) * 32,
        _ => ((side + 63) / 64) * 64,
    }
}

fn picture(picture: Picture, side: Pixels) -> AnyElement {
    let shown = img(move |window: &mut Window, cx: &mut App| {
        let px = raster_side(f32::from(side) * window.scale_factor());
        drawn((picture, px), window, cx).map(Ok)
    });
    let shown = shown.size(side).flex_none();
    match picture {
        Picture::File { .. } => shown.into_any_element(),
        Picture::Folder(_, tone) => shown
            .debug_selector(move || format!("folder-tone-{tone}"))
            .into_any_element(),
        Picture::Place { icon, .. } => shown
            .debug_selector(move || format!("place-icon {icon:?}"))
            .into_any_element(),
    }
}

/// `picture` drawn `px` pixels each way.
fn render(picture: Picture, px: i32, renderer: &SvgRenderer) -> Option<Arc<RenderImage>> {
    let side = gpui::DevicePixels(px);
    renderer
        .parse_svg(picture.svg()?.as_bytes())
        .and_then(|svg| renderer.render_parsed(&svg, SvgSize::ExactSize(size(side, side))))
        .inspect_err(|err| log::warn!("icon {picture:?}: {err}"))
        .ok()
}

fn drawn(key: Key, window: &mut Window, cx: &mut App) -> Option<Arc<RenderImage>> {
    if let Some(image) = cx.default_global::<Drawn>().0.get(&key) {
        return Some(Arc::clone(image));
    }
    let (picture, px) = key;
    let image = render(picture, px, &cx.svg_renderer())?;
    let kept = &mut cx.default_global::<Drawn>().0;
    let old = if kept.len() >= KEPT {
        std::mem::take(kept)
    } else {
        HashMap::new()
    };
    kept.insert(key, Arc::clone(&image));
    for (_, image) in old {
        // Also out of GPU memory; what is on screen is drawn again.
        cx.drop_image(image, Some(window));
    }
    Some(image)
}

#[cfg(test)]
mod glass_folders {
    use super::*;
    use arke_core::folder_pictures::compose;
    use image::{Rgba, RgbaImage, imageops::overlay};

    #[test]
    fn resize_reuses_large_art_instead_of_caching_every_pixel() {
        for n in 1..=128 {
            assert_eq!(raster_side(n as f32), n);
        }
        let mut sizes = (129..=4096)
            .map(|n| raster_side(n as f32))
            .collect::<Vec<_>>();
        sizes.dedup();
        assert_eq!(sizes.len(), 20);
        assert_eq!(raster_side(341.), raster_side(350.));
        assert_eq!(raster_side(4096.), 1024);
    }

    #[test]
    fn folder_colors_keep_every_layer_aligned_and_distinct() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let mut proof = RgbaImage::from_pixel(1152, 288, Rgba([244, 246, 250, 255]));
        for (x, y, pixel) in proof.enumerate_pixels_mut() {
            if y >= 144 {
                *pixel = Rgba([21, 28 + (x / 100) as u8, 42, 255]);
            }
        }
        for layer in [FolderLayer::Whole, FolderLayer::Back, FolderLayer::Pocket] {
            for side in [16, 24, 48, 128, 256] {
                let mut first = None;
                let mut unique = std::collections::HashSet::new();
                for tone in crate::folder_colors::TONES {
                    let pic = Picture::Folder(layer, tone);
                    if tone == 0 {
                        assert_eq!(pic.svg().unwrap(), layer.svg());
                    }
                    let rendered = render(pic, side, &renderer).expect("a colored folder layer");
                    let mut bytes = rendered.as_bytes(0).unwrap().to_vec();
                    let alpha = bytes.iter().skip(3).step_by(4).copied().collect::<Vec<_>>();
                    assert_eq!(
                        &alpha,
                        first.get_or_insert_with(|| alpha.clone()),
                        "{layer:?}/{tone}/{side}"
                    );
                    if side == 128 && layer == FolderLayer::Whole {
                        for px in bytes.as_chunks_mut::<4>().0 {
                            px.swap(0, 2);
                        }
                        let tile = RgbaImage::from_raw(128, 128, bytes.clone()).unwrap();
                        for y in [8, 152] {
                            overlay(&mut proof, &tile, 8 + i64::from(tone) * 144, y);
                        }
                    }
                    assert!(
                        unique.insert(bytes),
                        "duplicate folder {layer:?}/{tone}/{side}"
                    );
                }
            }
        }
        if let Some(output) = std::env::var_os("ARKE_COLOR_SHEET") {
            proof.save(output).unwrap();
        }
    }

    #[test]
    fn glass_layers_keep_the_preview_inside_the_same_silhouette() {
        let renderer = SvgRenderer::new(Arc::new(()));
        let picture = |rgb: [u8; 3]| Thumbnail {
            width: 12,
            height: 12,
            rgba: [rgb[0], rgb[1], rgb[2], 255].repeat(12 * 12),
        };
        let mut proof = RgbaImage::from_pixel(832, 272, Rgba([244, 246, 250, 255]));
        for side in [16_u32, 24, 36, 48, 96, 128, 256] {
            let layer = |key| {
                let image =
                    render(Picture::Folder(key, 0), side as i32, &renderer).expect("folder layer");
                let mut bytes = image.as_bytes(0).unwrap().to_vec();
                for px in bytes.as_chunks_mut::<4>().0 {
                    px.swap(0, 2);
                }
                RgbaImage::from_raw(side, side, bytes).unwrap()
            };
            let whole = layer(FolderLayer::Whole);
            let mut empty = layer(FolderLayer::Back);
            let glass = layer(FolderLayer::Pocket);
            let mut with_pictures = empty.clone();
            let prints =
                compose(&[picture([255, 170, 90]), picture([90, 195, 150])], side).unwrap();
            let images = RgbaImage::from_raw(side, side, prints.rgba).unwrap();
            overlay(&mut with_pictures, &images, 0, 0);
            overlay(&mut with_pictures, &glass, 0, 0);
            overlay(&mut empty, &glass, 0, 0);
            let opening = (side * 5 / 8, side * 5 / 16);
            assert_eq!(glass[opening][3], 0);
            assert_ne!(with_pictures[opening], empty[opening]);
            assert_ne!(whole[opening], empty[opening]);
            let middle = glass[(side / 2, side / 2)];
            assert!(middle[2] > middle[0] && (100..255).contains(&middle[3]));
            for (i, tile) in [&empty, &whole, &with_pictures].into_iter().enumerate() {
                assert_eq!(tile[(0, 0)][3], 0);
                // Straight-alpha composition can round a fully covered pixel down by one.
                assert!(tile[(side / 2, side / 2)][3] >= 254);
                if side == 256 {
                    overlay(&mut proof, tile, 16 + i as i64 * 272, 8);
                }
            }
        }
        if let Some(output) = std::env::var_os("ARKE_FOLDER_SHEET") {
            proof.save(output).unwrap();
        }
    }
}
