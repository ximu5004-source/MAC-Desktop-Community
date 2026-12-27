//! The canvas transforms a bounded in-memory preview. File contents, application
//! zoom and OS-level mouse and keyboard handling are never changed.
use super::*;
use std::sync::Arc;

#[derive(Clone, Copy)]
pub(super) struct Lens {
    pub scale: f32,
    pub(super) pan: [f32; 2],
    grab: Option<[f32; 2]>,
}

impl Default for Lens {
    fn default() -> Self {
        Self {
            scale: 1.,
            pan: [0., 0.],
            grab: None,
        }
    }
}

fn point_xy(p: Point<Pixels>) -> [f32; 2] {
    [p.x.into(), p.y.into()]
}

fn space(viewport: Size<Pixels>) -> [f32; 2] {
    [
        (f32::from(viewport.width) - 20.).max(1.),
        (f32::from(viewport.height) - 94.).max(1.),
    ]
}

impl Lens {
    fn size(&self, img: &Picture, [w, h]: [f32; 2]) -> [f32; 2] {
        let dims = img.size(0);
        let width = dims.width.0.max(1) as f32;
        let height = dims.height.0.max(1) as f32;
        let fit = ((w - 16.).max(1.) / width).min((h - 16.).max(1.) / height);
        [width * fit * self.scale, height * fit * self.scale]
    }

    fn constrain(&mut self, picture: &Picture, viewport: Size<Pixels>) {
        let rect = space(viewport);
        let dimensions = self.size(picture, rect);
        for i in 0..2 {
            let limit = ((dimensions[i] - rect[i]) * 0.5).max(0.);
            self.pan[i] = self.pan[i].clamp(-limit, limit);
        }
    }

    fn scale_about(&mut self, factor: f32, anchor: [f32; 2]) {
        if !factor.is_finite() || factor <= 0. {
            return;
        }
        let next = (self.scale * factor).clamp(0.25, 8.);
        for (point, offset) in anchor.into_iter().zip(&mut self.pan) {
            *offset = point - (point - *offset) * next / self.scale;
        }
        self.scale = next;
        self.grab = None;
    }
}

impl Viewer {
    pub(super) fn image(&self) -> Option<&Picture> {
        match &self.preview.as_ref()?.content {
            Content::Image(p) => Some(p),
            _ => None,
        }
    }

    pub(super) fn zoom(
        &mut self,
        factor: f32,
        at: Option<Point<Pixels>>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        if self.image().is_none() {
            return;
        }
        let viewport = w.viewport_size();
        if factor == 0. {
            self.lens = Lens::default();
        } else {
            let focus = at.map_or([0., 0.], |p| {
                let [x, y] = point_xy(p);
                [
                    x - f32::from(viewport.width) * 0.5,
                    y - f32::from(viewport.height) * 0.5 - 5.,
                ]
            });
            self.lens.scale_about(factor, focus);
        }
        cx.notify();
    }

    pub(super) fn canvas(&mut self, viewport: Size<Pixels>, cx: &Context<Self>) -> AnyElement {
        let picture = self.image().expect("image canvas").clone();
        self.lens.constrain(&picture, viewport);
        let [w, h] = space(viewport);
        let [width, height] = self.lens.size(&picture, [w, h]);
        let [dx, dy] = self.lens.pan;
        div()
            .id("quick-canvas")
            .relative()
            .size_full()
            .overflow_hidden()
            .when(width > w || height > h, |d| {
                d.cursor(if self.lens.grab.is_some() {
                    CursorStyle::ClosedHand
                } else {
                    CursorStyle::OpenHand
                })
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, e: &MouseDownEvent, w, cx| {
                    if e.click_count == 2 {
                        s.zoom(
                            if s.lens.scale > 1. { 0. } else { 2. },
                            Some(e.position),
                            w,
                            cx,
                        );
                    } else {
                        s.lens.grab = Some(point_xy(e.position));
                    }
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|s, _, _, cx| {
                    if s.lens.grab.take().is_some() {
                        cx.notify()
                    }
                }),
            )
            .on_mouse_move(cx.listener(|s, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button != Some(MouseButton::Left) {
                    if s.lens.grab.take().is_some() {
                        cx.notify()
                    }
                    return;
                }
                if let Some(last) = s.lens.grab {
                    let here = point_xy(e.position);
                    s.lens.grab = Some(here);
                    s.lens.pan[0] += here[0] - last[0];
                    s.lens.pan[1] += here[1] - last[1];
                    cx.notify();
                }
            }))
            .on_scroll(cx.listener(|s, e: &ScrollEvent, w, cx| {
                let [dx, dy] = match e.delta {
                    ScrollDelta::Pixels(p) => point_xy(p),
                    ScrollDelta::Lines(p) => [p.x * 22., p.y * 22.],
                };
                if e.modifiers.control {
                    s.zoom((dy / 200.).clamp(-1., 1.).exp(), Some(e.position), w, cx);
                } else if s.lens.scale > 1. {
                    s.lens.pan[0] += dx;
                    s.lens.pan[1] += dy;
                    cx.notify();
                }
            }))
            .child(
                img(picture)
                    .absolute()
                    .left(px((w - width) * 0.5 + dx))
                    .top(px((h - height) * 0.5 + dy))
                    .w(px(width))
                    .h(px(height))
                    .object_fit(ObjectFit::Contain),
            )
            .into_any_element()
    }

    pub(super) fn rotate(&mut self, right: bool, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let Some(image) = self.image().cloned() else {
            return;
        };
        self.busy = true;
        let epoch = self.epoch;
        let turned = cx.background_spawn(async move { rotated(&image, right) });
        cx.spawn(async move |weak, cx| {
            let turned = turned.await;
            let _ = weak.update(cx, |s, cx| {
                s.busy = false;
                if s.epoch != epoch {
                    s.start_read(cx);
                } else if let Some(new) = turned
                    && let Some(Preview {
                        content: Content::Image(shown),
                        ..
                    }) = &mut s.preview
                {
                    let old = std::mem::replace(shown, new);
                    cx.drop_image(old, None);
                    s.lens = Lens::default();
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

// RenderImage stores BGRA. Permute whole pixels and preserve that byte order.
fn rotated(picture: &Picture, right: bool) -> Option<Picture> {
    use ::image::{Frame, ImageBuffer, Rgba, imageops};
    let size = picture.size(0);
    let src = ImageBuffer::<Rgba<u8>, _>::from_raw(
        size.width.0 as u32,
        size.height.0 as u32,
        picture.as_bytes(0)?,
    )?;
    let out = if right {
        imageops::rotate90(&src)
    } else {
        imageops::rotate270(&src)
    };
    Some(Arc::new(RenderImage::new(vec![Frame::new(out)])))
}

#[cfg(test)]
mod tests {
    use super::{Lens, art, rotated};
    #[test]
    fn zoom_preserves_anchor_and_bounds() {
        let mut lens = Lens::default();
        lens.scale_about(2., [35., -18.]);
        assert_eq!(lens.pan, [-35., 18.]);
        lens.scale_about(0.5, [35., -18.]);
        assert_eq!(lens.pan, [0., 0.]);
        lens.scale_about(f32::NAN, [0., 0.]);
        assert_eq!(lens.scale, 1.);
        lens.scale_about(20., [0., 0.]);
        assert_eq!(lens.scale, 8.);
        lens.scale_about(0.001, [0., 0.]);
        assert_eq!(lens.scale, 0.25);
    }
    #[test]
    fn preview_rotation_preserves_pixel_format_and_source() {
        let source = art::from_rgba(::image::RgbaImage::from_fn(3, 2, |x, y| {
            ::image::Rgba([x as u8, 14, y as u8, 180])
        }));
        let left = rotated(&source, false).unwrap();
        assert_eq!(left.size(0).width.0, 2);
        assert_eq!(&left.as_bytes(0).unwrap()[..4], &[0, 14, 2, 180]);
        let restored = rotated(&left, true).unwrap();
        assert_eq!(source.as_bytes(0), restored.as_bytes(0));
    }
}
