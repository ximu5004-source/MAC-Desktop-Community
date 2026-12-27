use crate::motion::curve;
use std::time::{Duration, Instant};

#[derive(Default)]
pub struct Slide {
    pub offset: f32,
    hidden: bool,
    maximized: bool,
    pending: Option<Instant>,
    transition: Option<(Instant, f32, f32)>,
}

#[derive(PartialEq, Debug)]
pub enum Frame {
    Rest,
    Wake(Duration),
    Animate,
}

impl Slide {
    // Only bypass the pointer-leave delay on entry. After a bottom-edge
    // reveal, the same monitor still needs its normal grace period.
    pub fn entered_maximize(&mut self, maximized: bool) -> bool {
        let previous = std::mem::replace(&mut self.maximized, maximized);
        maximized && !previous
    }

    pub fn suspend(&mut self) {
        self.maximized = false;
        self.hidden = true;
        self.offset = 1.;
        self.transition = None;
        self.pending = None;
    }
    // Accessibility removes travel but retains the intentional edge delay.
    pub fn presentation(&mut self, frame: Frame, reduced: bool) -> Frame {
        if reduced
            && frame == Frame::Animate
            && let Some((_, _, goal)) = self.transition.take()
        {
            self.offset = goal;
            return Frame::Rest;
        }
        frame
    }
    fn sample(&mut self, now: Instant) {
        let Some((start, from, to)) = self.transition else {
            return;
        };
        // CSS ease-in-out. Reversals traverse only the remaining distance.
        let duration = 0.2 * (to - from).abs();
        let t = now.saturating_duration_since(start).as_secs_f32() / duration;
        if t >= 1. {
            self.offset = to;
            self.transition = None;
        } else {
            self.offset = from + (to - from) * curve(t, 0.42, 0., 0.58, 1.);
        }
    }

    pub fn step(&mut self, hide: bool, force: bool, delay_ms: u32, now: Instant) -> Frame {
        let was_moving = self.transition.is_some();
        self.sample(now);
        let goal = if hide { 1. } else { 0. };
        let mut wake = if was_moving && self.transition.is_none() {
            self.pending.map(|due| due.saturating_duration_since(now))
        } else {
            None
        };
        if hide != self.hidden || (force && self.pending.is_some()) {
            self.hidden = hide;
            self.pending = None;
            if self.transition.map_or(self.offset, |(_, _, to)| to) != goal {
                let delay = if force {
                    Duration::ZERO
                } else {
                    Duration::from_millis(delay_ms as u64)
                };
                self.pending = Some(now + delay);
                wake = Some(delay);
            }
        }
        if let Some(start) = self.pending
            && now >= start
        {
            self.pending = None;
            if self.offset != goal {
                self.transition = Some((start, self.offset, goal));
                self.sample(now);
            } else {
                self.transition = None;
            }
        }
        if self.transition.is_some() {
            Frame::Animate
        } else if let Some(wait) = wake.filter(|t| !t.is_zero()) {
            Frame::Wake(wait)
        } else {
            Frame::Rest
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn reduced_motion_retains_the_edge_delay_without_sliding() {
        let t = Instant::now();
        let mut slide = Slide::default();
        let mut frame = slide.step(true, false, 480, t);
        frame = slide.presentation(frame, true);
        assert!(matches!(frame,Frame::Wake(d) if d==Duration::from_millis(480)));
        assert_eq!(slide.offset, 0.);
        let frame = slide.step(true, false, 480, t + Duration::from_millis(480));
        assert!(slide.presentation(frame, true) == Frame::Rest);
        assert_eq!(slide.offset, 1.);
        let frame = slide.step(false, true, 480, t + Duration::from_millis(500));
        assert!(slide.presentation(frame, true) == Frame::Rest);
        assert_eq!(slide.offset, 0.);
    }

    #[test]
    fn maximize_starts_sliding_immediately_but_edge_reveals_keep_their_delay() {
        let mut slide = Slide::default();
        let t = Instant::now();
        let mut tick = |ms, maximized, hide| {
            let enter = slide.entered_maximize(maximized);
            slide.step(
                hide,
                !maximized || (enter && hide),
                if hide { 800 } else { 100 },
                t + Duration::from_millis(ms),
            )
        };
        assert_eq!(tick(0, true, true), Frame::Animate);
        assert_eq!(tick(220, true, true), Frame::Rest);
        assert_eq!(
            tick(250, true, false),
            Frame::Wake(Duration::from_millis(100))
        );
        assert_eq!(tick(570, true, false), Frame::Rest);
        assert_eq!(
            tick(620, true, true),
            Frame::Wake(Duration::from_millis(800))
        );
        assert_eq!(tick(650, false, false), Frame::Rest);
        assert_eq!(tick(720, true, true), Frame::Animate);
    }
    #[test]
    fn game_cancels_pending_edge_reveal_and_releases_on_focus_change() {
        let mut slide = Slide::default();
        let t = Instant::now();
        slide.suspend();
        assert_eq!(
            slide.step(false, false, 100, t),
            Frame::Wake(Duration::from_millis(100))
        );
        slide.suspend();
        assert_eq!(
            slide.step(true, false, 800, t + Duration::from_millis(500)),
            Frame::Rest
        );
        assert_eq!(slide.offset, 1.);
        slide.step(false, false, 100, t + Duration::from_millis(510));
        slide.step(false, false, 100, t + Duration::from_millis(690));
        assert!(slide.offset > 0. && slide.offset < 1.);
        slide.suspend();
        assert_eq!(slide.offset, 1.);
        slide.step(false, false, 100, t + Duration::from_millis(750));
        slide.step(false, false, 100, t + Duration::from_millis(1100));
        assert_eq!(slide.offset, 0.);
    }
    #[test]
    fn mac_ui_waits_then_slides_the_whole_plate() {
        let mut s = Slide::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        assert_eq!(
            s.step(true, false, 800, t),
            Frame::Wake(Duration::from_millis(800))
        );
        s.step(true, false, 800, at(799));
        assert_eq!(s.offset, 0.);
        assert_eq!(s.step(true, false, 800, at(800)), Frame::Animate);
        s.step(true, false, 800, at(850));
        assert!((s.offset - 0.1292).abs() < 0.001);
        s.step(true, false, 800, at(900));
        assert!((s.offset - 0.5).abs() < 0.001);
        assert_eq!(s.step(true, false, 800, at(1000)), Frame::Rest);
        assert_eq!(s.offset, 1.);
        s.step(false, false, 100, at(1100));
        s.step(false, false, 100, at(1199));
        assert_eq!(s.offset, 1.);
        s.step(false, false, 100, at(1300));
        assert!((s.offset - 0.5).abs() < 0.001);
        s.step(false, false, 100, at(1400));
        assert_eq!(s.offset, 0.);
    }
    #[test]
    fn returning_during_a_slide_preserves_the_new_delay() {
        let mut s = Slide::default();
        let at = Instant::now();
        s.step(true, false, 0, at);
        s.step(false, false, 100, at + Duration::from_millis(160));
        assert_eq!(
            s.step(false, false, 100, at + Duration::from_millis(200)),
            Frame::Wake(Duration::from_millis(60))
        );
        assert_eq!(
            s.step(false, false, 100, at + Duration::from_millis(260)),
            Frame::Animate
        );
        assert_eq!(
            s.step(false, false, 100, at + Duration::from_millis(460)),
            Frame::Rest
        );
        assert_eq!(s.offset, 0.);
    }
    #[test]
    fn brief_edge_contacts_cancel_and_reversals_stay_continuous() {
        let mut s = Slide::default();
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        s.step(true, false, 800, t);
        s.step(false, false, 100, at(650));
        s.step(false, false, 100, at(1100));
        assert_eq!(s.offset, 0.);
        s.step(true, true, 800, at(1200));
        s.step(true, true, 800, at(1300));
        let mid = s.offset;
        s.step(false, true, 100, at(1300));
        assert_eq!(s.offset, mid);
        s.step(false, true, 100, at(1410));
        assert_eq!(s.offset, 0.);
    }
}
