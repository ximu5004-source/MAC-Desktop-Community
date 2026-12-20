//! The compact Control Center slider has a larger hit area than its rail.
//! Only the thumb's shape changes during a drag. Position follows the pointer
//! without easing, including when a hardware write is still in flight.
use super::*;

#[derive(Clone, Copy, Default)]
pub(super) struct Motion {
    from: f32,
    to: f32,
    since: Option<Instant>,
}

impl Motion {
    fn sample(self, now: Instant) -> f32 {
        let Some(start) = self.since else {
            return self.to;
        };
        let t = (now.saturating_duration_since(start).as_secs_f32() / 0.14).min(1.);
        self.from + (self.to - self.from) * (1. - (1. - t).powi(3))
    }

    fn advance(&mut self, hovered: bool, held: bool, now: Instant) -> (f32, bool) {
        let to = if held {
            1.
        } else if hovered {
            0.46
        } else {
            0.
        };
        let value = self.sample(now);
        if to != self.to {
            *self = Self {
                from: value,
                to,
                since: Some(now),
            };
        }
        if (value - to).abs() <= 0.001 {
            self.since = None;
            (to, false)
        } else {
            (value, true)
        }
    }
}

pub(super) fn draw(
    w: &mut Window,
    state: &Cell<Motion>,
    center: Point<Pixels>,
    width: Pixels,
    fraction: f32,
    hovered: bool,
    held: bool,
) {
    let mut motion = state.get();
    let (k, animating) = motion.advance(hovered, held, Instant::now());
    state.set(motion);
    if animating {
        w.on_next_frame(|w, _| w.refresh());
    }
    let radius = px(2.6 + 1.25 * k);
    let start = point(center.x, center.y - radius);
    for (length, color) in [
        (
            width,
            if theme::is_dark() {
                rgba(0xffffff42)
            } else {
                rgba(0x18233538)
            },
        ),
        (width * fraction, theme::signal()),
    ] {
        if length > px(0.) {
            let bounds = Bounds::new(start, size(length, radius * 2.));
            w.paint_quad(gpui::fill(bounds, color).corner_radii(radius.min(length * 0.5)));
        }
    }
    let rx = px(10. + 4. * k);
    let ry = px(7. + 3. * k);
    let thumb = Bounds::new(
        point(center.x + width * fraction - rx, center.y - ry),
        size(rx * 2., ry * 2.),
    );
    w.paint_drop_shadows(
        thumb,
        ry.into(),
        &[
            BoxShadow::new(px(0.), px(1.), rgba(0x02102b40).into()).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(1.5), rgba(0x02102b21).into()).blur_radius(px(4. + k * 2.)),
        ],
    );
    let fill = linear_gradient(
        165.,
        linear_color_stop(
            if held {
                rgba(0xffffffd1)
            } else {
                rgba(0xffffffff)
            },
            0.,
        ),
        linear_color_stop(
            if held {
                rgba(0xe2f1ff87)
            } else {
                rgba(0xf5f7fbfe)
            },
            1.,
        ),
    );
    w.paint_quad(
        gpui::fill(thumb, fill)
            .corner_radii(ry)
            .border_widths(px(1.))
            .border_color(rgba(0xffffffce)),
    );
    if k > 0.01 {
        w.paint_inset_shadows(
            thumb,
            ry.into(),
            &[
                BoxShadow::new(px(0.), px(1.), rgba(0xffffffcc).opacity(k).into())
                    .blur_radius(px(2.))
                    .inset(),
                BoxShadow::new(px(0.), px(-1.), rgba(0x31699747).opacity(k).into())
                    .blur_radius(px(2.))
                    .inset(),
            ],
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Motion};
    #[test]
    fn hover_press_and_reverse_have_no_position_jump_and_always_settle() {
        let mut motion = Motion::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        assert_eq!(motion.advance(false, false, start), (0., false));
        assert_eq!(motion.advance(true, false, start), (0., true));
        let hover = motion.sample(at(55));
        assert!(hover > 0. && hover < 0.46);
        assert_eq!(motion.advance(true, true, at(55)).0, hover);
        let held = motion.sample(at(105));
        assert!(held > hover && held < 1.);
        assert_eq!(motion.advance(false, false, at(105)).0, held);
        assert_eq!(motion.advance(false, false, at(260)), (0., false));
        motion.advance(false, true, at(270));
        assert_eq!(motion.advance(false, true, at(430)), (1., false));
    }
}
