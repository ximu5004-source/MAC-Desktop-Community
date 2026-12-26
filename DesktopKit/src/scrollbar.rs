//! Narrow, overlay scroll indicator with local pointer tracking. No native
//! mouse capture or process-wide hooks. Wheel events still reach the list.
use crate::theme;
use gpui::{prelude::*, *};
use std::{cell::Cell, rc::Rc};
#[derive(Default, Clone)]
pub struct ScrollbarDrag(Rc<Cell<Option<f32>>>);
#[derive(Clone, Copy)]
struct Track {
    top: f32,
    thumb: f32,
    travel: f32,
    extent: f32,
}
impl Track {
    fn new(height: f32, extent: f32, offset: f32) -> Option<Self> {
        if extent < 0.5 || height <= 8. {
            return None;
        }
        let span = height - 6.;
        let thumb = (height / (height + extent) * span).clamp(22f32.min(span), span);
        let travel = span - thumb;
        Some(Self {
            top: 3. + travel * (-offset / extent).clamp(0., 1.),
            thumb,
            travel,
            extent,
        })
    }
    fn to_offset(self, position: f32, grab: f32) -> Pixels {
        px(-self.extent * ((position - grab - 3.) / self.travel.max(1.)).clamp(0., 1.))
    }
}
pub fn scrollbar(handle: ScrollHandle, drag: ScrollbarDrag) -> impl IntoElement {
    canvas(
        move |bounds, w, _| {
            let track = Track::new(
                bounds.size.height.into(),
                handle.max_offset().y.into(),
                handle.offset().y.into(),
            )?;
            Some((
                track,
                w.insert_hitbox(bounds, HitboxBehavior::Normal),
                handle,
                drag,
            ))
        },
        move |bounds, s, w, _| {
            let Some((track, hit, handle, drag)) = s else {
                return;
            };
            let thick = hit.is_hovered(w) || drag.0.get().is_some();
            let width = if thick { 7. } else { 4. };
            let thumb = Bounds::new(
                point(
                    bounds.right() - px(3. + width),
                    bounds.top() + px(track.top),
                ),
                size(px(width), px(track.thumb)),
            );
            w.paint_quad(
                fill(
                    thumb,
                    if thick {
                        theme::pick(0x15182280, 0xffffff88)
                    } else {
                        theme::pick(0x15182246, 0xffffff4d)
                    },
                )
                .corner_radii(px(width / 2.)),
            );
            let update = move |pos: Pixels, grab: f32, w: &mut Window| {
                let y = track.to_offset((pos - bounds.top()).into(), grab);
                let offset = handle.offset();
                if offset.y != y {
                    handle.set_offset(point(offset.x, y));
                    w.refresh();
                }
            };
            let start = drag.clone();
            let jump = update.clone();
            w.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                if phase.bubble() && e.button == MouseButton::Left && hit.is_hovered(w) {
                    let within = f32::from(e.position.y - bounds.top()) - track.top;
                    let grab = if (0.0..=track.thumb).contains(&within) {
                        within
                    } else {
                        track.thumb / 2.
                    };
                    start.0.set(Some(grab));
                    jump(e.position.y, grab, w);
                    w.prevent_default();
                    cx.stop_propagation();
                }
            });
            let active = drag.clone();
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                if phase.capture()
                    && let Some(grab) = active.0.get()
                {
                    if e.dragging() {
                        update(e.position.y, grab, w);
                        cx.stop_propagation()
                    } else {
                        active.0.set(None)
                    }
                }
            });
            w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                if phase.capture() && e.button == MouseButton::Left && drag.0.take().is_some() {
                    cx.stop_propagation();
                    w.refresh();
                }
            });
        },
    )
    .absolute()
    .top_0()
    .bottom_0()
    .right_0()
    .w(px(12.))
}

#[cfg(test)]
mod tests {
    use super::Track;
    #[test]
    fn scrollbar_roundtrip() {
        assert!(Track::new(800., 0., 0.).is_none());
        for extent in [5., 50., 1_000., 200_000.] {
            for n in 0..=100 {
                let expected = -extent * n as f32 / 100.;
                let track = Track::new(320., extent, expected).unwrap();
                let actual = f32::from(track.to_offset(track.top + 8., 8.));
                assert!((expected - actual).abs() < 0.1);
            }
        }
    }
}
