//! A maximized window may show a brief cue. Fullscreen windows remain undisturbed.
use super::{fullscreen, notice_strip::NoticeStrip};
use crate::{
    Desktop, Panel, Redraw, motion,
    tray::attention::{Announcement, message_label},
};
use gpui::{Context, Task, Window};
use std::time::{Duration, Instant};

const LIFETIME: u64 = 3400;
fn frame(ms: u64, reduced: bool) -> Option<(u8, Duration)> {
    if ms >= LIFETIME {
        return None;
    }
    let remaining = LIFETIME - ms;
    let fade = if reduced {
        1.
    } else {
        (ms as f32 / 150.).min(remaining as f32 / 240.).min(1.)
    };
    let wait = if fade < 1. { 16 } else { 90 };
    Some((
        (255. * fade).round().max(1.) as u8,
        Duration::from_millis(wait.min(remaining)),
    ))
}

impl Desktop {
    pub(crate) fn announce_maximized(&mut self, event: Announcement, cx: &mut Context<Self>) {
        if self.preview || self.layout.quiet_badges {
            return;
        }
        if let Announcement::Messages(clients) = event {
            let allowed = self.layout.experience.island_clients(clients);
            if allowed.contains(&true) {
                self.announce_in_island(allowed, cx);
            }
            return;
        }
        let reduced = self.attention.reduced();
        // Each monitor owns one cue so entering fullscreen cancels it immediately
        // without cutting short an announcement on the other monitor.
        self.maximized_notices.clear();
        for screen in self
            .monitors
            .iter()
            .map(|m| m.screen)
            .filter(|s| fullscreen::menu_mode(s.handle) == fullscreen::MenuMode::Maximized)
        {
            let task = cx.spawn(async move |weak, cx| {
                let mut strip = NoticeStrip::default();
                let start = Instant::now();
                while let Some((alpha, wait)) = frame(start.elapsed().as_millis() as u64, reduced) {
                    let Ok(Some(label)) = weak.update(cx, |d, _| {
                        if d.layout.quiet_badges
                            || fullscreen::menu_mode(screen.handle)
                                != fullscreen::MenuMode::Maximized
                            || !d.monitors.iter().any(|m| m.screen == screen)
                        {
                            return None;
                        }
                        d.attention.label(event)
                    }) else {
                        break;
                    };
                    strip.update(screen, label, alpha);
                    cx.background_executor().timer(wait).await;
                }
            });
            self.maximized_notices.insert(screen.handle, task);
        }
    }
}

#[test]
fn cue_stops_even_when_motion_is_disabled() {
    assert!(frame(30, false).unwrap().0 < frame(90, false).unwrap().0);
    assert_eq!(frame(200, false).unwrap().0, 255);
    assert!(frame(LIFETIME - 40, false).unwrap().0 < 64);
    assert_eq!(frame(0, true).unwrap().0, 255);
    for reduced in [true, false] {
        assert_eq!(frame(LIFETIME, reduced), None);
    }
}

const IN: Duration = Duration::from_millis(240);
const HOLD: Duration = Duration::from_secs(5);
const OUT: Duration = Duration::from_millis(320);

#[derive(Clone, Copy)]
struct Envelope {
    start: Instant,
    release: Instant,
    from: f32,
    reduced: bool,
}

impl Envelope {
    fn begin(now: Instant, reduced: bool, previous: Option<Self>) -> Self {
        let from = previous.and_then(|p| p.sample(now)).unwrap_or_default();
        let intro = if reduced || from >= 1. {
            Duration::ZERO
        } else {
            IN
        };
        Self {
            start: now,
            release: now + intro + HOLD,
            from,
            reduced,
        }
    }

    fn sample(self, now: Instant) -> Option<f32> {
        if now >= self.release {
            let elapsed = now.duration_since(self.release);
            if self.reduced || elapsed >= OUT {
                return None;
            }
            return Some(
                1. - motion::curve(
                    elapsed.as_secs_f32() / OUT.as_secs_f32(),
                    0.34,
                    0.,
                    0.22,
                    1.,
                ),
            );
        }
        let elapsed = now.saturating_duration_since(self.start);
        if self.reduced || elapsed >= IN || self.from >= 1. {
            return Some(1.);
        }
        Some(
            self.from
                + (1. - self.from)
                    * motion::curve(
                        elapsed.as_secs_f32() / IN.as_secs_f32(),
                        0.18,
                        0.8,
                        0.32,
                        1.,
                    ),
        )
    }
}

/// Use the real envelope in Settings, with no Win32 toast, badge change,
/// synthetic unread counts or access to any message data.
pub(crate) fn demo_frame(
    w: &mut Window,
    cx: &gpui::App,
    generation: u32,
    clients: [bool; 3],
) -> Option<MessageFrame> {
    let label = message_label(clients)?;
    w.with_global_id("island-example".into(), |key, w| {
        w.with_element_state(
            key,
            |last: Option<(u32, &'static str, Envelope, Task<()>)>, w| {
                let now = Instant::now();
                let reduced = motion::reduced(cx);
                let state = last
                    .filter(|s| s.0 == generation && s.1 == label && s.2.reduced == reduced)
                    .unwrap_or_else(|| {
                        let animation = Envelope::begin(now, reduced, None);
                        let wait = animation.release.saturating_duration_since(now);
                        let task = w.spawn(cx, async move |cx| {
                            cx.background_executor().timer(wait).await;
                            let _ = cx.update(|w, _| w.refresh());
                        });
                        (generation, label, animation, task)
                    });
                let frame = state.2.sample(now).map(|progress| {
                    if !reduced && (progress < 1. || now >= state.2.release) {
                        w.on_next_frame(|w, _| w.refresh());
                    }
                    MessageFrame { label, progress }
                });
                (frame, state)
            },
        )
    })
}

pub(crate) struct IslandMessage {
    clients: [bool; 3],
    animation: Envelope,
    // Dropping the cue on a mode change also cancels the pending wake-up.
    _wake: Task<()>,
}

#[derive(Clone, Copy)]
pub(crate) struct MessageFrame {
    pub label: &'static str,
    pub progress: f32,
}

impl Desktop {
    pub(crate) fn refresh_island_messages(&self, cx: &mut Context<Self>) {
        cx.emit(Redraw::Menu);
        if self.panel == Panel::Island {
            cx.emit(Redraw::Overlay);
        }
    }

    fn announce_in_island(&mut self, incoming: [bool; 3], cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut changed = false;
        for monitor in &self.monitors {
            let id = monitor.screen.handle;
            if !fullscreen::accepts_messages(id) {
                continue;
            }
            let previous = self.island_messages.get(&id);
            let animation = Envelope::begin(
                now,
                self.attention.reduced() || cx.reduce_motion(),
                previous.map(|m| m.animation),
            );
            let clients =
                std::array::from_fn(|i| incoming[i] || previous.is_some_and(|m| m.clients[i]));
            let wake = cx.spawn(async move |weak, cx| {
                cx.background_executor()
                    .timer(animation.release.saturating_duration_since(Instant::now()))
                    .await;
                let _ = weak.update(cx, |desktop, cx| desktop.refresh_island_messages(cx));
            });
            self.island_messages.insert(
                id,
                IslandMessage {
                    clients,
                    animation,
                    _wake: wake,
                },
            );
            changed = true;
        }
        if changed {
            self.refresh_island_messages(cx);
        }
    }

    pub(crate) fn prune_island_messages(&mut self, now: Instant, cx: &mut Context<Self>) {
        let mut changed = false;
        self.island_messages.retain(|&id, message| {
            let clients = self
                .attention
                .unacknowledged(message.clients, message.animation.start);
            let clients = self.layout.experience.island_clients(clients);
            let retain = !self.layout.quiet_badges
                && clients.contains(&true)
                && message.animation.sample(now).is_some()
                && fullscreen::accepts_messages(id)
                && self.monitors.iter().any(|m| m.screen.handle == id);
            changed |= !retain || clients != message.clients;
            message.clients = clients;
            retain
        });
        if changed {
            self.refresh_island_messages(cx);
        }
    }

    pub(crate) fn island_message(&self, id: isize, w: &mut Window) -> Option<MessageFrame> {
        let msg = self.island_messages.get(&id)?;
        if self.layout.quiet_badges || !fullscreen::accepts_messages(id) {
            return None;
        }
        let now = Instant::now();
        let progress = msg.animation.sample(now)?;
        if !msg.animation.reduced && (progress < 1. || now >= msg.animation.release) {
            w.on_next_frame(|w, _| w.refresh());
        }
        Some(MessageFrame {
            label: message_label(msg.clients)?,
            progress,
        })
    }
}

#[cfg(test)]
mod island_tests {
    use super::*;
    #[test]
    fn five_seconds_at_full_opacity_in_addition_to_both_transitions() {
        let t = Instant::now();
        let cue = Envelope::begin(t, false, None);
        assert_eq!(cue.release, t + IN + HOLD);
        let mut prev = 0.;
        for ms in 0..=240 {
            let v = cue.sample(t + Duration::from_millis(ms)).unwrap();
            assert!((prev..=1.).contains(&v));
            prev = v;
        }
        assert_eq!(cue.sample(t + IN), Some(1.));
        assert_eq!(
            cue.sample(t + IN + HOLD - Duration::from_millis(1)),
            Some(1.)
        );
        for ms in 0..320 {
            let v = cue.sample(cue.release + Duration::from_millis(ms)).unwrap();
            assert!((0.0..=prev).contains(&v));
            prev = v;
        }
        assert_eq!(cue.sample(cue.release + OUT), None);
    }

    #[test]
    fn second_message_renews_hold_and_reverses_a_fade_without_a_flash() {
        let start = Instant::now();
        let first = Envelope::begin(start, false, None);
        let second = Envelope::begin(start + Duration::from_secs(2), false, Some(first));
        assert_eq!(second.release, start + Duration::from_secs(7));
        let during = second.release + OUT / 2;
        let third = Envelope::begin(during, false, Some(second));
        assert_eq!(third.sample(during), second.sample(during));
        assert!(third.sample(during + IN).unwrap() > third.sample(during).unwrap());
        let still = Envelope::begin(start, true, None);
        assert_eq!(still.sample(start), Some(1.));
        assert_eq!(still.sample(start + HOLD), None);
    }
}
