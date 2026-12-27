//! Application icon normalization. Keep the publisher's colours and shape;
//! never replace a missing icon with an unrelated application.
use image::{Rgba, RgbaImage, imageops};
use std::path::Path;
pub fn is_app(s: &str) -> bool {
    let s = s.strip_prefix("plain:").unwrap_or(s);
    if s.get(..17)
        .is_some_and(|p| p.eq_ignore_ascii_case(r"shell:AppsFolder\"))
    {
        return true;
    }
    Path::new(s)
        .extension()
        .and_then(|v| v.to_str())
        .is_some_and(|ext| {
            [
                "exe",
                "lnk",
                "appref-ms",
                "appx",
                "com",
                "msc",
                "cpl",
                "msix",
            ]
            .iter()
            .any(|v| v.eq_ignore_ascii_case(ext))
        })
}
/// Coverage of a rounded tile at a pixel centre (coordinates measured from centre).
fn tile_coverage(x: f32, y: f32, half: f32) -> f32 {
    let r = half * 0.48;
    let dx = (x.abs() - half + r).max(0.);
    let dy = (y.abs() - half + r).max(0.);
    (r + 0.5 - dx.hypot(dy)).clamp(0., 1.)
}
pub fn compose(source: &RgbaImage, edge: u32) -> RgbaImage {
    let mut out = RgbaImage::new(edge, edge);
    if edge == 0 {
        return out;
    }
    let (mut x0, mut y0) = source.dimensions();
    let (mut x1, mut y1, mut ink) = (0, 0, 0u64);
    let (mut left, mut top, mut right, mut bottom) = (x0, y0, 0, 0);
    for (x, y, p) in source.enumerate_pixels() {
        if p[3] >= 128 {
            ink += 1;
            left = left.min(x);
            right = right.max(x + 1);
            top = top.min(y);
            bottom = bottom.max(y + 1);
        }
        if p[3] >= 16 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return out;
    }
    // MAC UI 1.0 uses the opaque footprint to distinguish an existing tile
    // from a free-standing mark with a translucent shadow.
    let (w, h) = (
        right.saturating_sub(left) as u64,
        bottom.saturating_sub(top) as u64,
    );
    let base = source.width().max(source.height());
    let solid = ink != 0
        && 10 * w.min(h) >= 9 * w.max(h)
        && 100 * ink >= 88 * w * h
        && 4 * w.max(h) >= u64::from(base);
    // Shell providers sometimes place an intact 24px tile in a 64px bitmap,
    // or include a very wide, low-alpha shadow. Fit that tile by its opaque
    // footprint. Keep the original 1.0 padding on ordinary tiles and marks.
    if solid && 10 * w.min(h) < 9 * u64::from((x1 - x0).max(y1 - y0)) {
        (x0, y0, x1, y1) = (left, top, right, bottom);
    }
    let width = x1 - x0;
    let height = y1 - y0;
    let half = edge as f32 / 2.;
    if !solid {
        for (x, y, p) in out.enumerate_pixels_mut() {
            let t = (x as f32 * 0.412 + y as f32 * 0.588) / edge as f32;
            let a = (t / 0.7).min(1.);
            let b = ((t - 0.7) / 0.3).max(0.);
            *p = Rgba([
                (249. - 24. * a - 25. * b).round() as u8,
                (252. - 18. * a - 18. * b).round() as u8,
                (255. - 5. * a - 13. * b).round() as u8,
                255,
            ]);
        }
    }
    // Premultiplied interpolation avoids a white or black halo around translucent artwork.
    let mut crop = imageops::crop_imm(source, x0, y0, width, height).to_image();
    for p in crop.pixels_mut() {
        let a = p[3] as u32;
        for c in &mut p.0[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    // A mark occupies 84% of a 64-point base with two points of optical padding.
    let side = width.max(height) as f32;
    let scale = if solid {
        edge as f32 / side
    } else {
        let base = base as f32;
        edge as f32 * 0.84 / (side + base / 32.).max(base * 0.5)
    };
    let w = (width as f32 * scale).round().clamp(1., edge as f32) as u32;
    let h = (height as f32 * scale).round().clamp(1., edge as f32) as u32;
    let mut artwork = imageops::resize(&crop, w, h, imageops::FilterType::Lanczos3);
    for p in artwork.pixels_mut() {
        let a = p[3] as u32;
        if let Some(alpha) = std::num::NonZeroU32::new(a) {
            for c in &mut p.0[..3] {
                *c = ((*c as u32 * 255 + a / 2) / alpha).min(255) as u8;
            }
        }
    }
    imageops::overlay(
        &mut out,
        &artwork,
        ((edge - w) / 2) as i64,
        ((edge - h) / 2) as i64,
    );
    for (x, y, p) in out.enumerate_pixels_mut() {
        let mask = tile_coverage(x as f32 + 0.5 - half, y as f32 + 0.5 - half, half);
        p[3] = (p[3] as f32 * mask).round() as u8;
    }
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn distinguish_files_and_shortcuts() {
        assert!(is_app(r"shell:AppsFolder\Package!App"));
        assert!(is_app("plain:Launch.LNK"));
        assert!(!is_app(r"C:\press\file.PDF"));
    }
    #[test]
    fn small_shell_tiles_fill_the_frame_without_a_plate_or_faint_outer_halo() {
        for padding in [0, 20, 47] {
            let mut input = RgbaImage::from_pixel(64, 64, Rgba([200, 0, 0, padding]));
            let tile = Rgba([19, 183, 82, 255]);
            for y in 20..44 {
                for x in 20..44 {
                    input[(x, y)] = tile;
                }
            }
            let out = compose(&input, 160);
            for p in [(80, 0), (0, 80), (159, 80), (80, 159), (80, 80)] {
                assert_eq!(out[p], tile);
            }
            assert_eq!(out[(0, 0)][3], 0);
        }
    }

    #[test]
    fn full_colour_tile_has_no_light_plate() {
        let mut input = RgbaImage::new(40, 40);
        for (x, y, p) in input.enumerate_pixels_mut() {
            if (4..36).contains(&x) && (4..36).contains(&y) {
                *p = Rgba([243, 27, 88, 255])
            }
        }
        let out = compose(&input, 160);
        assert_eq!(out[(80, 0)], Rgba([243, 27, 88, 255]));
        assert_eq!(out[(0, 0)][3], 0);
        assert_eq!(out[(80, 80)][3], 255);
        assert!(
            compose(&RgbaImage::new(1, 1), 64)
                .pixels()
                .all(|p| p[3] == 0)
        );
    }
}
