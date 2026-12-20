//! A maximized window may show a brief cue. Fullscreen windows remain undisturbed.
use super::{fullscreen, notice_strip::NoticeStrip};
use crate::{Desktop, tray::attention::Announcement};
use gpui::Context;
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
