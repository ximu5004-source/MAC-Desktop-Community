//! Locally sampled material for custom wallpaper and windowed previews.
//! The live desktop uses the compositor and never captures other windows.
use super::*;
use image::imageops::{self, FilterType};

pub(super) struct Textures {
    center: Picture,
    rim: Option<Picture>,
    backdrop: Option<(Region, Bounds<Pixels>, Picture)>,
}

fn feather(position: f32, extent: f32, start: f32, end: f32) -> f32 {
    let t = (position / start)
        .min((extent - position) / end)
        .clamp(0., 1.);
    t * t * (3. - 2. * t)
}

// Sample the already filtered wallpaper at its natural location. Only the
// preview needs this small opacity mask. Live windows use the compositor.
fn backdrop_texture(
    center: &Picture,
    region: Region,
    cover: Bounds<Pixels>,
    scale: f32,
) -> Option<Picture> {
    let [l, t, r, b] = backdrop_fades(region.width, region.height, scale);
    let size = center.size(0);
    let blurred = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        size.width.0 as u32,
        size.height.0 as u32,
        center.as_bytes(0)?,
    )?;
    let cols = (region.width / (3. * scale)).ceil().max(2.) as u32;
    let rows = (region.height / (3. * scale)).ceil().max(2.) as u32;
    let at = |v: f32, start: Pixels, length: Pixels| {
        ((v / scale - f32::from(start)) / f32::from(length)).clamp(0., 1.)
    };
    let pixels = image::RgbaImage::from_fn(cols, rows, |x, y| {
        let dx = region.width * x as f32 / (cols - 1) as f32;
        let dy = region.height * y as f32 / (rows - 1) as f32;
        let u = at(region.left + dx, cover.left(), cover.size.width);
        let v = at(region.top + dy, cover.top(), cover.size.height);
        let mut color = imageops::sample_bilinear(&blurred, u, v).unwrap_or(image::Rgba([0; 4]));
        let a = feather(dx, region.width, l, r) * feather(dy, region.height, t, b);
        color[3] = (color[3] as f32 * a).round() as u8;
        color
    });
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(pixels)])))
}

pub(super) struct Paper {
    source: Picture,
    factor: f32,
    blur: f32,
    refining: bool,
    textures: Textures,
}

/// The live desktop needs just one sharp detail texture per static wallpaper.
/// Filter on the wallpaper worker, never on mouse move or window activation.
pub(super) fn reflection(image: &Picture) -> Option<Picture> {
    let dimensions = image.size(0);
    let source = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
        dimensions.width.0 as u32,
        dimensions.height.0 as u32,
        image.as_bytes(0)?,
    )?;
    let long = source.width().max(source.height());
    if source.width().min(source.height()) < 32 {
        return None;
    }
    let factor = (1440. / long as f32).min(1.);
    let small = imageops::resize(
        &source,
        (source.width() as f32 * factor).round().max(1.) as u32,
        (source.height() as f32 * factor).round().max(1.) as u32,
        FilterType::Triangle,
    );
    Some(texture(&small, 0.8, crate::frost::GLASS_CHROMA))
}

fn texture(small: &image::RgbaImage, sigma: f32, chroma: f32) -> Picture {
    let mut frame = imageops::blur(small, sigma.clamp(0.5, 14.));
    // GPUI stores sampled bitmaps as BGRA.
    for p in frame.pixels_mut() {
        let gray = p[2] as f32 * 0.2126 + p[1] as f32 * 0.7152 + p[0] as f32 * 0.0722;
        for c in &mut p.0[..3] {
            *c = (gray + (*c as f32 - gray) * chroma).round().clamp(0., 255.) as u8;
        }
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(frame)]))
}

impl Textures {
    fn render(image: &Picture, factor: f32, blur: f32, quick: bool) -> Option<Self> {
        let size = image.size(0);
        if size.width.0 <= 0 || size.height.0 <= 0 {
            return None;
        }
        let pixels = image::ImageBuffer::<image::Rgba<u8>, _>::from_raw(
            size.width.0 as u32,
            size.height.0 as u32,
            image.as_bytes(0)?,
        )?;
        // Cap even a panoramic background. At startup a small approximation is
        // enough for the first frame while the full pair is being filtered.
        let limit = if quick { 160. } else { 1440. };
        let ratio = (factor / 5.)
            .min(1.)
            .min(limit / pixels.width().max(pixels.height()).max(1) as f32);
        let width = ((pixels.width() as f32 * ratio).round() as u32).max(1);
        let height = ((pixels.height() as f32 * ratio).round() as u32).max(1);
        let small = if quick {
            // Avoid even a nearest-neighbour separable pass over all source
            // scanlines on the UI thread. Sample only the output pixel centers.
            let at = |index, n, extent| ((index * 2 + 1) * extent) / (2 * n);
            image::RgbaImage::from_fn(width, height, |x, y| {
                *pixels.get_pixel(at(x, width, pixels.width()), at(y, height, pixels.height()))
            })
        } else {
            imageops::resize(&pixels, width, height, FilterType::Triangle)
        };
        let sigma = blur * ratio / factor.max(0.01);
        // Preserve thin lines for the optical band. Sharing the diffuse
        // image's 5:1 reduction erased them before they reached the shader.
        let rim = (!quick).then(|| {
            let ratio = (factor * 0.66)
                .min(1.)
                .min(1600. / pixels.width().max(pixels.height()) as f32);
            let sharp = imageops::resize(
                &pixels,
                (pixels.width() as f32 * ratio).round().max(1.) as u32,
                (pixels.height() as f32 * ratio).round().max(1.) as u32,
                FilterType::Triangle,
            );
            texture(
                &sharp,
                (blur * ratio / factor.max(0.01) * 0.075).max(0.6),
                crate::frost::GLASS_CHROMA,
            )
        });
        Some(Self {
            center: texture(&small, sigma, crate::frost::GLASS_CHROMA),
            rim,
            backdrop: None,
        })
    }

    fn release(self, w: &mut Window) {
        let _ = w.drop_image(self.center);
        if let Some((_, _, field)) = self.backdrop {
            let _ = w.drop_image(field);
        }
        if let Some(rim) = self.rim {
            let _ = w.drop_image(rim);
        }
    }

    pub(super) fn paint(
        &self,
        w: &mut Window,
        b: Bounds<Pixels>,
        cover: Bounds<Pixels>,
        radius: Pixels,
    ) -> bool {
        if radius < px(4.) {
            return w
                .paint_image(b, cover, radius.into(), self.center.clone(), 0, false)
                .is_ok();
        }
        if w.paint_glass_image(b, cover, radius, self.center.clone(), false)
            .is_err()
        {
            return false;
        }
        if let Some(rim) = &self.rim {
            // A soft transition using the same ray as the diffuse body. A
            // missing detail texture should never punch a hole in the lens.
            let _ = w.paint_glass_image(b, cover, radius, rim.clone(), true);
        }
        true
    }
}

impl Paper {
    pub(super) fn release(self, w: &mut Window) {
        self.textures.release(w);
    }

    pub(super) fn paint(&self, w: &mut Window, b: Bounds<Pixels>, region: Region) -> bool {
        let (_, bounds) = cover(w, &self.source);
        self.textures
            .paint(w, b, bounds, px(region.radius / w.scale_factor()))
    }

    pub(super) fn paint_backdrop(
        &mut self,
        w: &mut Window,
        b: Bounds<Pixels>,
        region: Region,
    ) -> bool {
        let (_, bounds) = cover(w, &self.source);
        let textures = &mut self.textures;
        if textures
            .backdrop
            .as_ref()
            .is_none_or(|(r, c, _)| *r != region || *c != bounds)
        {
            let Some(field) = backdrop_texture(&textures.center, region, bounds, w.scale_factor())
            else {
                return false;
            };
            if let Some((_, _, old)) = textures.backdrop.replace((region, bounds, field)) {
                let _ = w.drop_image(old);
            }
        }
        let (_, _, field) = textures.backdrop.as_ref().unwrap();
        w.paint_image(b, b, px(0.).into(), field.clone(), 0, false)
            .is_ok()
    }

    fn needs_update(&self, factor: f32, blur: f32) -> bool {
        !self.refining && ((factor - self.factor).abs() > 0.15 * self.factor || blur != self.blur)
    }

    pub(super) fn prepare(
        slot: &mut Option<Self>,
        index: usize,
        image: &Picture,
        blur: f32,
        w: &mut Window,
        cx: &App,
    ) {
        let (factor, _) = cover(w, image);
        if let Some(paper) = slot.as_mut().filter(|p| p.source == *image) {
            if !paper.needs_update(factor, blur) {
                return;
            }
            paper.factor = factor;
            paper.blur = blur;
            paper.refining = true;
        } else {
            if let Some(old) = slot.take() {
                old.release(w);
            }
            let Some(textures) = Textures::render(image, factor, blur, true) else {
                return;
            };
            *slot = Some(Self {
                source: image.clone(),
                factor,
                blur,
                refining: true,
                textures,
            });
        }
        let handle = w.window_handle();
        let source = image.clone();
        let input = source.clone();
        let job = cx.background_spawn(async move {
            let start = Instant::now();
            let result = Textures::render(&input, factor, blur, false);
            if diagnostics::Timing::enabled() {
                diagnostics::info(
                    "glass.filter",
                    format_args!("elapsed_us={}", start.elapsed().as_micros()),
                );
            }
            result
        });
        cx.spawn(async move |cx| {
            let textures = job.await;
            let _ = handle.update(cx, |_, w, _| {
                SURFACES.with(|map| {
                    let mut map = map.borrow_mut();
                    let Some(paper) = map.get_mut(&key(w)).and_then(|s| s.paper[index].as_mut())
                    else {
                        return;
                    };
                    if paper.source != source
                        || paper.factor != factor
                        || paper.blur != blur
                        || !paper.refining
                    {
                        return;
                    }
                    paper.refining = false;
                    if let Some(textures) = textures {
                        std::mem::replace(&mut paper.textures, textures).release(w);
                        w.refresh();
                    }
                });
            });
        })
        .detach();
    }
}

/// Settings only needs a small crop. Reuse it across repaints until the
/// slider moves or the sample is resized.
pub(super) struct Sample {
    source: Picture,
    factor: f32,
    blur: f32,
    texture: Picture,
}
impl Sample {
    pub(super) fn release(self, w: &mut Window) {
        let _ = w.drop_image(self.texture);
    }

    pub(super) fn get(
        slot: &mut Option<Self>,
        image: &Picture,
        factor: f32,
        blur: f32,
        w: &mut Window,
    ) -> Option<Textures> {
        // The preview wallpaper is already in the atlas. Reuse it only for
        // the thin, sharper refracted rim and keep ownership with the view.
        let pair = |texture: Picture| Textures {
            center: texture,
            rim: Some(image.clone()),
            backdrop: None,
        };
        if let Some(s) = slot
            && s.source == *image
            && s.factor == factor
            && s.blur == blur
        {
            return Some(pair(s.texture.clone()));
        }
        let texture = Textures::render(image, factor, blur, true)?.center;
        if let Some(old) = slot.replace(Self {
            source: image.clone(),
            factor,
            blur,
            texture: texture.clone(),
        }) {
            old.release(w);
        }
        Some(pair(texture))
    }
}

#[cfg(test)]
mod tests {
    use super::{DEFAULT_BLUR, Paper, Textures};
    use gpui::RenderImage;
    use std::sync::Arc;

    #[test]
    fn backdrop_is_seamless_at_all_four_edges_and_full_between_tiles() {
        use super::*;
        let pattern = image::RgbaImage::from_pixel(100, 140, image::Rgba([72, 94, 135, 255]));
        let source = Arc::new(RenderImage::new(vec![image::Frame::new(pattern)]));
        for scale in [1., 1.25, 1.5, 2.] {
            let area = Region {
                left: 18. * scale,
                top: 33. * scale,
                width: 430. * scale,
                height: 624. * scale,
                radius: 0.,
                clip: None,
            };
            let bounds = Bounds::new(point(px(0.), px(0.)), size(px(448.), px(680.)));
            let mask = backdrop_texture(&source, area, bounds, scale).unwrap();
            let width = mask.size(0).width.0 as usize;
            let height = mask.size(0).height.0 as usize;
            let pixels = mask.as_bytes(0).unwrap().as_chunks::<4>().0;
            let alpha = |x: usize, y: usize| pixels[y * width + x][3];
            for x in 0..width {
                assert_eq!((alpha(x, 0), alpha(x, height - 1)), (0, 0));
            }
            for y in 0..height {
                assert_eq!((alpha(0, y), alpha(width - 1, y)), (0, 0));
            }
            assert_eq!(alpha(width / 2, height / 2), 255);
            assert!((1..255).contains(&alpha(16, height / 2)));
            assert!((1..255).contains(&alpha(width / 2, height - 12)));
        }
    }

    #[test]
    fn rim_retains_detail_and_resize_coalesces_while_refining() {
        let pattern = image::RgbaImage::from_fn(1200, 120, |x, _| {
            let level = if x % 100 < 50 { 32 } else { 224 };
            image::Rgba([level, level, level, 255])
        });
        let source = Arc::new(RenderImage::new(vec![image::Frame::new(pattern)]));
        let quick = Textures::render(&source, 1., DEFAULT_BLUR, true).unwrap();
        assert!(quick.center.size(0).width.0 <= 160 && quick.rim.is_none());
        let pair = Textures::render(&source, 1., DEFAULT_BLUR, false).unwrap();
        let center = pair.center.as_bytes(0).unwrap();
        let rim = pair.rim.as_ref().unwrap().as_bytes(0).unwrap();
        assert!(center.as_chunks::<4>().0.iter().all(|p| p[3] == 255));
        assert!(rim.len() > center.len());
        // Measure well inside adjacent stripes, away from the texture border.
        let contrast = |bytes: &[u8]| bytes[85 * 4].abs_diff(bytes[95 * 4]);
        let sharp = |x: f32| rim[((x * 0.66).round() as usize) * 4];
        assert!(sharp(425.).abs_diff(sharp(475.)) > contrast(center) + 60);
        let clear = Textures::render(&source, 1., 7., false).unwrap();
        let dense = Textures::render(&source, 1., 36., false).unwrap();
        assert!(contrast(clear.center.as_bytes(0).unwrap()) > contrast(center));
        assert!(contrast(dense.center.as_bytes(0).unwrap()) < contrast(center));
        let mut paper = Paper {
            source,
            factor: 1.,
            blur: DEFAULT_BLUR,
            refining: true,
            textures: pair,
        };
        assert!(!paper.needs_update(2.4, 7.));
        paper.refining = false;
        assert!(!paper.needs_update(1.1, DEFAULT_BLUR));
        assert!(paper.needs_update(2.4, DEFAULT_BLUR));
        assert!(paper.needs_update(1., 7.));
    }
}
