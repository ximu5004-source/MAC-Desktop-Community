//! Each monitor owns two independent, non-activating windows. A menu fade never
//! moves or resizes the island, and the hidden strip has no input region.
use super::*;
use crate::native::fullscreen::{MenuMode, menu_mode};
use std::cell::RefCell;

const HIDE_DURATION: Duration = Duration::from_millis(215);

#[derive(Default)]
pub(super) struct Presentation {
    opacity: Fade,
    controls: crate::panels::MenuRegions,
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
        let duration = (if show {
            0.255
        } else {
            HIDE_DURATION.as_secs_f32()
        }) * (to - self.from).abs().sqrt();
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

    fn finish_hide(&mut self, started: Instant) -> bool {
        if self.target == Some(false) && self.start == Some(started) {
            self.start = None;
            return true;
        }
        false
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

fn visible(mode: MenuMode, role: Role, desktop: &Desktop) -> bool {
    if role == Role::Island {
        mode.shows_island(desktop.layout.hide_island_with_menu)
    } else {
        mode == MenuMode::Visible
    }
}

impl Surface {
    // A Win32 region survives skipped GPUI frames. Start the clock at the
    // visibility change, and release the HWND before returning from a hard hide.
    pub(super) fn sync_visibility(&mut self, change: Redraw, cx: &mut Context<Self>) {
        let id = self.screen.handle;
        let mode = menu_mode(id);
        let desktop = self.state.read(cx);
        let show = visible(mode, self.role, desktop);
        let fade = &mut self.menu.opacity;
        let now = Instant::now();
        // The island preference was switched off while already maximized.
        // An ordinary maximize arrives as Chrome/Strip and keeps its fade.
        let switched_off = matches!(change, Redraw::IslandVisibility) && !show;
        let immediate = mode.clears_strip() || switched_off || desktop.attention.reduced();
        let previous = fade.start;
        let alpha = fade.update(show, immediate, now);
        if show {
            return;
        }
        if alpha <= 0. {
            self.clear_unless_notifying(cx);
        } else if let Some(started) = fade.start
            && fade.start != previous
        {
            // A minimized/occluded surface may never receive its last frame.
            // Ignore obsolete deadlines on rapid reversals or monitor removal.
            let delay = cx.background_executor().timer(HIDE_DURATION);
            cx.spawn(async move |weak, cx| {
                delay.await;
                let _ = weak.update(cx, |s, cx| {
                    if s.menu.opacity.finish_hide(started) {
                        s.clear_unless_notifying(cx);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
    }

    fn clear_unless_notifying(&mut self, cx: &App) {
        let id = self.screen.handle;
        if self.role == Role::Island
            && !menu_mode(id).clears_strip()
            && self
                .state
                .read(cx)
                .island_message_at(id, Instant::now())
                .is_some()
        {
            return;
        }
        self.menu.clear(HWND(self.raw as _));
    }
}

impl Presentation {
    fn clear(&self, h: HWND) -> bool {
        let empty = Mask::default();
        if self.region.borrow().as_ref() != Some(&empty) {
            if !empty.apply(h) {
                diagnostics::error("menu.clip", "clear_region_failed");
                return false;
            }
            self.region.replace(Some(empty));
        }
        true
    }

    pub(super) fn render(
        &mut self,
        desktop: &mut Desktop,
        monitor: isize,
        mode: MenuMode,
        role: Role,
        window: &mut Window,
        cx: &Context<Desktop>,
    ) -> AnyElement {
        let now = Instant::now();
        let island = role == Role::Island;
        let visible = visible(mode, role, desktop);
        let reduced = mode.clears_strip() || desktop.attention.reduced();
        let alpha = self.opacity.update(visible, reduced, now);
        let expanded = island
            && desktop.panel == Panel::Island
            && crate::native::overlay_screen().is_none_or(|s| s.handle == monitor);
        let message = if island && !expanded && !mode.clears_strip() {
            desktop.island_message(monitor, window)
        } else {
            None
        };
        let cap = if island && !expanded {
            alpha.max(message.map_or(0., |m| m.progress))
        } else {
            0.
        };
        let sides = if island { 0. } else { alpha };
        if self.opacity.start.is_some()
            || (sides > 0. && !desktop.layout.paused() && desktop.attention.animating())
        {
            window.on_next_frame(|w, _| w.refresh());
        }
        if cap <= 0. && sides <= 0. {
            if !shell::hwnd(window).is_some_and(|h| self.clear(h)) {
                window.on_next_frame(|w, _| w.refresh());
            }
            return div().into_any_element();
        }

        let region = self.region.clone();
        let controls = self.controls.clone();
        let measured = desktop.island_cap_width();
        let draw_cap = cap > 0.;
        div()
            .absolute()
            .inset_0()
            .child(desktop.menu_frame(sides, cap, message, (!island).then(|| controls.clone()), cx))
            // This canvas runs after the capsule has measured its exact width.
            // Keep side controls out of the input region once they disappear.
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        let (width, height) = (f32::from(b.size.width), f32::from(b.size.height));
                        let mask = if sides > 0. {
                            Mask::bar(&controls.borrow(), width, height, w.scale_factor())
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
    use super::{Duration, Fade, Instant, MenuMode};
    #[test]
    fn missing_final_frame_and_stale_hide_deadlines() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut fade = Fade::default();
        fade.update(true, false, t);
        fade.update(false, false, at(10));
        assert!(fade.finish_hide(at(10)));
        assert_eq!(fade.sample(at(250)), 0.);
        assert!(!fade.finish_hide(at(10)));

        for i in 1..=500 {
            let n = i * 1000;
            fade.update(true, false, at(n));
            fade.update(false, false, at(n + 300));
            fade.update(true, false, at(n + 400));
            assert!(!fade.finish_hide(at(n + 300)));
            fade.update(false, false, at(n + 470));
            assert!(!fade.finish_hide(at(n + 300)));
            assert!(fade.finish_hide(at(n + 470)));
            assert_eq!(fade.sample(at(n + 800)), 0.);
        }
    }

    #[test]
    fn restored_caption_releases_input_even_during_a_reveal() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        let mut bar = Fade::default();
        let hide = MenuMode::CaptionOverlap.clears_strip();
        assert_eq!(bar.update(true, false, t), 1.);
        assert_eq!(bar.update(false, hide, at(2)), 0.);
        assert!(bar.start.is_none());
        assert_eq!(bar.update(true, false, at(10)), 0.);
        assert!((0.0..1.).contains(&bar.update(true, false, at(85))));
        assert_eq!(bar.update(false, hide, at(86)), 0.);
        assert!(bar.start.is_none());
        assert!(!MenuMode::Maximized.clears_strip());
    }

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
