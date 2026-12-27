//! Continuous page positions, shared by the keyboard, pointer and page dots.
use super::*;

#[derive(Clone, Copy)]
struct Slide {
    start: Instant,
    from: usize,
    to: usize,
    incoming: f32,
}
impl Slide {
    fn offsets(self, now: Instant) -> Option<[(usize, f32); 2]> {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / 0.285;
        if t >= 1. || !theme::motion_enabled() {
            return None;
        }
        let offset = self.incoming * (1. - motion::curve(t, 0.22, 0.78, 0.21, 1.));
        Some([
            (self.from, offset - self.incoming.signum()),
            (self.to, offset),
        ])
    }
}

#[derive(Default)]
pub(super) struct Pager {
    slide: Option<Slide>,
    last: Option<Instant>,
    step: Option<(Instant, isize)>,
    pixels: f32,
    pull: f32,
    consumed: bool,
}
impl Pager {
    pub fn shift(&mut self, old: usize, new: usize, now: Instant) {
        if old == new {
            return;
        }
        let direction = if new > old { 1. } else { -1. };
        let pull = std::mem::take(&mut self.pull);
        let mut incoming = if pull * direction < 0. {
            direction + pull
        } else {
            direction
        };
        self.pixels = 0.;
        if let Some(slide) = self.slide
            && slide.to == old
            && let Some([out, arriving]) = slide.offsets(now)
        {
            if new == out.0 {
                incoming = out.1;
                if incoming.abs() < 0.001 {
                    self.slide = None;
                    return;
                }
            } else if direction == slide.incoming.signum() {
                // Keep the more visible of the two pages when skipping ahead.
                if arriving.1.abs() > 0.5 {
                    self.slide = Some(Slide { to: new, ..slide });
                    return;
                }
            }
        }
        self.slide = Some(Slide {
            start: now,
            from: old,
            to: new,
            incoming,
        });
    }
    pub fn frames(
        &mut self,
        page: usize,
        pages: usize,
        now: Instant,
    ) -> (Option<(usize, f32)>, f32) {
        if let Some(slide) = self.slide
            && slide.to == page
            && slide.from < pages
            && let Some([out, inc]) = slide.offsets(now)
        {
            return (Some(out), inc.1);
        }
        self.slide = None;
        if self.pull.abs() > 0.0001 && pages > 1 {
            let offset = self.pull;
            let neighbor = page
                .saturating_add_signed(if offset < 0. { 1 } else { -1 })
                .min(pages - 1);
            if neighbor != page {
                // Windows Direct Manipulation ends with a zero-pixel event.
                // Some devices skip it, so an idle partial pull also settles.
                if self.last.is_none_or(|last| {
                    now.saturating_duration_since(last) >= Duration::from_millis(140)
                }) {
                    self.slide = Some(Slide {
                        start: now,
                        from: neighbor,
                        to: page,
                        incoming: offset,
                    });
                    self.pull = 0.;
                    self.pixels = 0.;
                }
                return (Some((neighbor, offset - offset.signum())), offset);
            }
            self.pull = 0.;
        }
        (None, 0.)
    }

    pub fn following(&self) -> bool {
        self.pull.abs() > 0.0001
    }

    pub fn scroll(&mut self, e: &ScrollEvent, now: Instant) -> Option<isize> {
        if e.control || matches!(e.touch_phase, TouchPhase::Cancelled | TouchPhase::Ended) {
            self.last = None;
            self.pixels = 0.;
            self.consumed = false;
            return None;
        }
        let (x, y, precise) = match e.delta {
            ScrollDelta::Lines(pt) => (pt.x, pt.y, false),
            ScrollDelta::Pixels(pt) => (pt.x.into(), pt.y.into(), true),
        };
        let v = if x.abs() > y.abs() { x } else { y };
        if !v.is_finite() || v.abs() < 0.01 {
            return None;
        }
        let direction = if v < 0. { 1 } else { -1 };
        if precise {
            if e.touch_phase == TouchPhase::Started
                || self.last.is_none_or(|last| {
                    now.saturating_duration_since(last) > Duration::from_millis(140)
                })
            {
                self.consumed = false;
                self.pixels = 0.;
            }
            self.last = Some(now);
            if self.consumed {
                return None;
            }
            self.pixels += v;
            if self.pixels.abs() < 42. {
                if self.slide.is_none() {
                    self.pull = self.pixels / 230.;
                }
                return None;
            }
            // A stream of inertial deltas belongs to the same swipe.
            self.consumed = true;
        } else if v.abs() < 0.12
            || self.step.is_some_and(|(prev, dir)| {
                dir == direction && now.saturating_duration_since(prev) < Duration::from_millis(210)
            })
        {
            return None;
        }
        self.step = Some((now, direction));
        Some(direction)
    }
}

impl Desktop {
    pub(crate) fn turn_page(&mut self, n: usize) {
        self.launch.pager.shift(self.launch_page, n, Instant::now());
        self.launch_page = n;
        self.selected = n * self.geometry().1;
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, Pager, ScrollDelta, ScrollEvent, TouchPhase, point, px};
    #[test]
    fn page_reversal_preserves_both_positions() {
        let t = Instant::now();
        for step in 1..280 {
            let mut p = Pager::default();
            p.shift(2, 3, t);
            let instant = t + Duration::from_millis(step);
            let (out, inc) = p.frames(3, 5, instant);
            let (page, offset) = out.unwrap();
            assert_eq!(page, 2);
            assert!((inc - offset - 1.).abs() < 0.0001);
            p.shift(3, 2, instant);
            let (back, pos) = p.frames(2, 5, instant);
            assert!((pos - offset).abs() < 0.002);
            if let Some((page, x)) = back {
                assert_eq!(page, 3);
                assert!((inc - x).abs() < 0.002);
            }
            assert_eq!(
                p.frames(2, 5, instant + Duration::from_millis(310)),
                (None, 0.)
            );
        }
    }
    #[test]
    fn partial_swipes_follow_contact_reverse_and_settle_without_a_jump() {
        let t = Instant::now();
        for end in [TouchPhase::Ended, TouchPhase::Cancelled, TouchPhase::Moved] {
            let mut p = Pager::default();
            let mut e = ScrollEvent {
                delta: ScrollDelta::Pixels(point(px(-15.), px(0.))),
                touch_phase: TouchPhase::Moved,
                ..Default::default()
            };
            assert_eq!(p.scroll(&e, t), None);
            let (out, first) = p.frames(1, 3, t);
            assert!(first < 0. && out.unwrap().0 == 2);
            e.delta = ScrollDelta::Pixels(point(px(6.), px(0.)));
            assert_eq!(p.scroll(&e, t), None);
            let pulled = p.frames(1, 3, t);
            assert!(pulled.1 < 0. && pulled.1 > first);
            e.touch_phase = end;
            e.delta = ScrollDelta::Pixels(point(px(0.), px(0.)));
            assert_eq!(p.scroll(&e, t), None);
            let release = if end == TouchPhase::Moved {
                t + Duration::from_millis(170)
            } else {
                t
            };
            assert_eq!(p.frames(1, 3, release), pulled);
            assert_eq!(
                p.frames(1, 3, release + Duration::from_millis(300)),
                (None, 0.)
            );
        }
    }
    #[test]
    fn completing_a_swipe_starts_from_the_displayed_position() {
        let mut p = Pager::default();
        let t = Instant::now();
        let e = ScrollEvent {
            delta: ScrollDelta::Pixels(point(px(-27.), px(0.))),
            touch_phase: TouchPhase::Moved,
            ..Default::default()
        };
        assert_eq!(p.scroll(&e, t), None);
        let (next, here) = p.frames(0, 3, t);
        assert_eq!(p.scroll(&e, t), Some(1));
        p.shift(0, 1, t);
        let (previous, arriving) = p.frames(1, 3, t);
        assert!((arriving - next.unwrap().1).abs() < 0.0001);
        assert!((previous.unwrap().1 - here).abs() < 0.0001);
    }
    #[test]
    fn a_swipe_or_a_wheel_burst_just_turns_one_page() {
        let mut p = Pager::default();
        let start = Instant::now();
        let mut e = ScrollEvent {
            delta: ScrollDelta::Pixels(point(px(-3.), px(0.))),
            ..Default::default()
        };
        let steps: Vec<_> = (0..75)
            .filter_map(|n| p.scroll(&e, start + Duration::from_millis(n * 8)))
            .collect();
        assert_eq!(steps, [1]);
        e.touch_phase = TouchPhase::Started;
        e.delta = ScrollDelta::Pixels(point(px(50.), px(0.)));
        assert_eq!(p.scroll(&e, start + Duration::from_millis(601)), Some(-1));
        e.touch_phase = TouchPhase::Moved;
        e.delta = ScrollDelta::Lines(point(0., -1.));
        assert_eq!(p.scroll(&e, start + Duration::from_millis(650)), Some(1));
        assert_eq!(p.scroll(&e, start + Duration::from_millis(755)), None);
        e.modifiers.control = true;
        assert_eq!(p.scroll(&e, start + Duration::from_secs(5)), None);
    }
}
