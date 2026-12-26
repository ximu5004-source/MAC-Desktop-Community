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
    let r = half * 0.46;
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
    for (x, y, p) in source.enumerate_pixels() {
        if p[3] > 45 {
            x0 = x0.min(x);
            y0 = y0.min(y);
            x1 = x1.max(x + 1);
            y1 = y1.max(y + 1);
            ink += p[3] as u64;
        }
    }
    if ink == 0 {
        return out;
    }
    let width = x1 - x0;
    let height = y1 - y0;
    let solid = ink as f64 / (255. * width as f64 * height as f64) > 0.84
        && width.abs_diff(height) as f32 <= (width.max(height) as f32 * 0.12);
    let half = edge as f32 / 2.;
    if !solid {
        for (_, y, p) in out.enumerate_pixels_mut() {
            let tone = (254. - y as f32 * 16. / edge as f32).round() as u8;
            *p = Rgba([tone.saturating_sub(2), tone, tone.saturating_add(4), 255]);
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
    let scale = edge as f32 / width.max(height) as f32 * if solid { 1. } else { 0.79 };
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
