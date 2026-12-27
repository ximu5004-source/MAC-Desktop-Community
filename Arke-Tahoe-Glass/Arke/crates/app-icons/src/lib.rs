//! Application artwork geometry shared by MAC Desktop and the file manager.
use image::{Rgba, RgbaImage, imageops};
use std::path::Path;

/// Recognize application launchers and packaged Windows apps.
pub fn is_app(path: &str) -> bool {
    path.get(..17)
        .is_some_and(|s| s.eq_ignore_ascii_case("shell:AppsFolder\\"))
        || Path::new(path)
            .extension()
            .and_then(|s| s.to_str())
            .is_some_and(|ext| {
                ["exe", "lnk", "appref-ms", "url"]
                    .iter()
                    .any(|e| ext.eq_ignore_ascii_case(e))
            })
}

fn bounds(source: &RgbaImage, threshold: u8) -> Option<([u32; 4], u32)> {
    let (mut l, mut t) = source.dimensions();
    let (mut r, mut b, mut count) = (0, 0, 0);
    for (x, y, p) in source.enumerate_pixels() {
        if p[3] >= threshold {
            l = l.min(x);
            t = t.min(y);
            r = r.max(x + 1);
            b = b.max(y + 1);
            count += 1;
        }
    }
    (count > 0).then_some(([l, t, r, b], count))
}

fn is_tile(source: &RgbaImage) -> bool {
    let Some(([l, t, r, b], opaque)) = bounds(source, 128) else {
        return false;
    };
    let (w, h) = ((r - l) as f32, (b - t) as f32);
    w.min(h) >= 0.9 * w.max(h) && opaque as f32 >= 0.88 * w * h
}

fn plate(x: u32, y: u32, size: u32) -> Rgba<u8> {
    let t = (0.412 * x as f32 + 0.588 * y as f32) / size as f32;
    let (start, end, fraction) = if t < 0.7 {
        ([249., 252., 255.], [225., 234., 250.], t / 0.7)
    } else {
        ([225., 234., 250.], [200., 216., 237.], (t - 0.7) / 0.3)
    };
    let channel = |i: usize| (start[i] + (end[i] - start[i]) * fraction).round() as u8;
    Rgba([channel(0), channel(1), channel(2), 255])
}

/// Match AppGlassIcon's 64-point measurement, inset, and 24% corner radius.
pub fn compose(source: &RgbaImage, size: u32) -> RgbaImage {
    let size = size.clamp(1, 1024);
    let Some(([l, t, r, b], _)) = bounds(source, 16) else {
        return RgbaImage::new(size, size);
    };
    let tile = is_tile(source);
    let edge = source.width().max(source.height()) as f32;
    let side = (r - l).max(b - t) as f32;
    let margin = if tile { 0. } else { 2. * edge / 64. };
    let scale =
        (size as f32 / (side + margin)).min(2. * size as f32 / edge) * if tile { 1. } else { 0.84 };
    let mut mark = imageops::crop_imm(source, l, t, r - l, b - t).to_image();
    let dimension = |n: u32| ((n as f32 * scale).round() as u32).clamp(1, size);
    let (w, h) = (dimension(mark.width()), dimension(mark.height()));
    // Interpolate in premultiplied alpha to keep translucent contours clean.
    for p in mark.pixels_mut() {
        let a = u32::from(p[3]);
        for c in &mut p.0[..3] {
            *c = ((u32::from(*c) * a + 127) / 255) as u8;
        }
    }
    let mut art = imageops::resize(&mark, w, h, imageops::FilterType::Lanczos3);
    for p in art.pixels_mut() {
        let a = u32::from(p[3]);
        if a > 0 && a < 255 {
            for c in &mut p.0[..3] {
                *c = ((u32::from(*c) * 255 + a / 2) / a).min(255) as u8;
            }
        }
    }
    let mut out = if tile {
        RgbaImage::new(size, size)
    } else {
        RgbaImage::from_fn(size, size, |x, y| plate(x, y, size))
    };
    imageops::overlay(
        &mut out,
        &art,
        i64::from((size - w) / 2),
        i64::from((size - h) / 2),
    );
    let radius = size as f32 * 0.24;
    for (x, y, p) in out.enumerate_pixels_mut() {
        let distance = |v: u32| (radius - v.min(size - 1 - v) as f32 - 0.5).max(0.);
        let coverage = (radius + 0.5 - distance(x).hypot(distance(y))).clamp(0., 1.);
        p[3] = (p[3] as f32 * coverage).round() as u8;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_paths() {
        for p in [
            r"C:\Apps\ChatGPT.EXE",
            "微信.lnk",
            r"shell:AppsFolder\Microsoft.WindowsCalculator!App",
        ] {
            assert!(is_app(p));
        }
        assert!(!is_app("Chrome.png"));
    }
    #[test]
    fn tiles_preserve_original_color_and_transparency() {
        let ink = Rgba([201, 35, 98, 255]);
        let tile = RgbaImage::from_fn(64, 64, |x, y| {
            let d = |v: u32| ((v as f32 - 31.5).abs() - 13.).max(0.);
            if d(x).hypot(d(y)) <= 19. {
                ink
            } else {
                Rgba([255, 255, 255, 0])
            }
        });
        assert!(is_tile(&tile));
        for size in [24, 45, 65, 160] {
            let out = compose(&tile, size);
            assert_eq!(out[(0, 0)][3], 0);
            assert!(
                out.pixels()
                    .filter(|p| p[3] > 128)
                    .all(|p| p[1] < 55 && p[2] < 125)
            );
        }
    }
    #[test]
    fn faint_shadows_and_circles_are_not_tiles() {
        let circle = RgbaImage::from_fn(64, 64, |x, y| {
            if (x as f32 - 31.5).hypot(y as f32 - 31.5) < 30. {
                Rgba([18, 22, 32, 255])
            } else {
                Rgba([0, 0, 0, 32])
            }
        });
        assert!(!is_tile(&circle));
        let app = compose(&circle, 128);
        assert!(app[(64, 3)][0] > 225);
        assert_eq!(app[(64, 64)], Rgba([18, 22, 32, 255]));
    }
    #[test]
    fn transparent_and_offset_marks() {
        let mut logo = RgbaImage::new(80, 50);
        assert!(compose(&logo, 32).pixels().all(|p| p[3] == 0));
        for x in 16..42 {
            for y in 10..29 {
                logo.put_pixel(x, y, Rgba([33, 99, 240, 255]));
            }
        }
        let out = compose(&logo, 128);
        assert_eq!(out[(64, 64)], Rgba([33, 99, 240, 255]));
        assert_eq!(out[(0, 0)][3], 0);
    }
}
