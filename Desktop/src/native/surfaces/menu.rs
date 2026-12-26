//! The menu has its own clock on each display. Keep the capsule at a fixed
//! position while the two ends move. Never resize the desktop for each frame.
use super::*;
use crate::native::fullscreen::MenuMode;
use std::cell::RefCell;

#[derive(Default)]
pub(super) struct Presentation {
    sides: Fade,
    island: Fade,
    region: Rc<RefCell<Option<Mask>>>,
}

#[derive(Default)]
struct Fade {
    target: Option<bool>,
    from: f32,
    start: Option<Instant>,
}

impl Fade {
    fn sample(&mut self, now: Instant) -> f32 {
        let show = self.target.unwrap_or(true);
        let to = if show { 1. } else { 0. };
        let Some(start) = self.start else {
            return to;
        };
        let duration = (if show { 0.255 } else { 0.215 }) * (to - self.from).abs().sqrt();
        let elapsed = now.saturating_duration_since(start).as_secs_f32();
        if elapsed >= duration {
            self.start = None;
            return to;
        }
        let t = elapsed / duration;
        let mix = if show {
            motion::curve(t, 0.22, 0.76, 0.27, 1.)
        } else {
            motion::curve(t, 0.38, 0., 0.3, 1.)
        };
        self.from + (to - self.from) * mix
    }

    fn update(&mut self, show: bool, reduced: bool, now: Instant) -> f32 {
        if self.target != Some(show) {
            self.from = self.sample(now);
            self.start = self.target.map(|_| now);
            self.target = Some(show);
        }
        if reduced {
            self.start = None;
        }
        self.sample(now)
    }
}

impl Presentation {
    pub(super) fn render(
        &mut self,
        desktop: &mut Desktop,
        monitor: isize,
        mode: MenuMode,
        window: &mut Window,
        cx: &Context<Desktop>,
    ) -> AnyElement {
        let now = Instant::now();
        let hidden = mode != MenuMode::Visible;
        let reduced = mode == MenuMode::Fullscreen || desktop.attention.reduced();
        let sides = self.sides.update(!hidden, reduced, now);
        let keep =
            !hidden || (mode == MenuMode::Maximized && !desktop.layout.hide_island_with_menu);
        let cap = self.island.update(keep, reduced, now);
        let expanded_here = desktop.panel == Panel::Island
            && crate::native::overlay_screen().is_none_or(|s| s.handle == monitor);
        let message = if expanded_here {
            None
        } else {
            desktop.island_message(monitor, window)
        };
        let cap = if expanded_here {
            0.
        } else {
            cap.max(message.map_or(0., |m| m.progress))
        };
        if mode == MenuMode::Fullscreen {
            let empty = Mask::default();
            if self.region.borrow().as_ref() != Some(&empty)
                && shell::hwnd(window).is_some_and(|h| empty.apply(h))
            {
                self.region.replace(Some(empty));
            }
            return div().into_any_element();
        }
        if self.sides.start.is_some()
            || self.island.start.is_some()
            || (!hidden && !desktop.layout.quiet_badges && desktop.attention.animating())
        {
            window.on_next_frame(|w, _| w.refresh());
        }

        let region = self.region.clone();
        let measured = desktop.island_cap_width();
        let draw_cap = cap > 0.;
        div()
            .absolute()
            .inset_0()
            .child(desktop.menu_frame(sides, cap, message, cx))
            // This canvas runs after the capsule has measured its exact width.
            // Keep side controls out of the input region once they disappear.
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
                        let mask = if sides > 0. {
                            Mask::bar(width, height, w.scale_factor())
                        } else if draw_cap {
                            Mask::island(width, height, measured.get(), w.scale_factor())
                        } else {
                            Mask::default()
                        };
                        if region.borrow().as_ref() == Some(&mask) {
                            return;
                        }
                        if shell::hwnd(w).is_some_and(|h| mask.apply(h)) {
                            region.replace(Some(mask));
                        } else {
                            diagnostics::error("menu.clip", "set_region_failed");
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Fade, Instant};
    #[test]
    fn reversals_keep_the_current_opacity_and_each_display_has_its_own_clock() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut one = Fade::default();
        let mut two = Fade::default();
        assert_eq!(one.update(true, false, t), 1.);
        assert_eq!(one.update(false, false, t), 1.);
        let mid = one.update(false, false, at(94));
        assert!(mid > 0. && mid < 1.);
        assert!((one.update(true, false, at(94)) - mid).abs() < 0.001);
        assert_eq!(two.update(false, false, at(94)), 0.);
        assert_eq!(one.update(true, false, at(400)), 1.);
        assert_eq!(one.update(false, true, at(420)), 0.);
        assert!(one.start.is_none());
    }
}
