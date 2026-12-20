//! Optional frame preparation cadence. No input data, target identities or extra
//! redraws. Enabled only for a diagnostic run with MAC_DESKTOP_FRAME_METRICS=1.
use gpui::{Div, ParentElement, Styled, canvas};
use std::{sync::OnceLock, time::Instant};

/// Aggregate on GPUI's UI thread. No handles, titles, input events or per-frame
/// writes. Separating the main monitor from the rest exposes broadcast redraws.
#[derive(Clone, Copy)]
pub(crate) enum View {
    Board,
    Bar,
    Dock,
    Overlay,
    Settings,
}

#[derive(Default, Clone, Copy)]
struct Counts {
    main: [u64; 5],
    other: [u64; 5],
    since: Option<Instant>,
}
thread_local! {
    static COUNTS: std::cell::Cell<Counts> = std::cell::Cell::default();
}
impl Counts {
    fn record(&mut self, view: View, primary: bool) {
        self.since.get_or_insert_with(Instant::now);
        let slots = if primary {
            &mut self.main
        } else {
            &mut self.other
        };
        slots[view as usize] += 1;
    }
}

impl View {
    pub(crate) fn record(self, primary: bool) {
        if Timing::enabled() {
            let mut counts = COUNTS.get();
            counts.record(self, primary);
            COUNTS.set(counts);
        }
    }

    pub(crate) fn report() {
        if !Timing::enabled() {
            return;
        }
        let now = Instant::now();
        let counts = COUNTS.replace(Counts {
            since: Some(now),
            ..Counts::default()
        });
        let Some(start) = counts.since else { return };
        let [board, bar, dock, overlay, settings] = counts.main;
        let [other_board, other_bar, other_dock, ..] = counts.other;
        super::info(
            "frame.views",
            format_args!(
                "elapsed_ms={} board={board} bar={bar} dock={dock} other_board={other_board} other_bar={other_bar} other_dock={other_dock} overlay={overlay} settings={settings}",
                now.saturating_duration_since(start).as_millis(),
            ),
        );
    }
}

/// Mark the last GPUI paint callback. Avoid requesting extra frames or
/// attributing idle time between two redraws to rendering the view.
pub(crate) fn trace_scene(root: Div, start: Option<Instant>) -> Div {
    let Some(start) = start else { return root };
    let built = Instant::now();
    root.child(
        canvas(
            |_, _, _| Instant::now(),
            move |_, layout, _, cx| {
                let painted = Instant::now();
                cx.defer(move |_| {
                    let finish = Instant::now();
                    if finish.duration_since(start).as_millis() < 12 {
                        return;
                    }
                    super::info(
                        "frame.work",
                        format_args!(
                            "build_us={} layout_us={} paint_us={} deferred_us={}",
                            built.duration_since(start).as_micros(),
                            layout.duration_since(built).as_micros(),
                            painted.duration_since(layout).as_micros(),
                            finish.duration_since(painted).as_micros()
                        ),
                    );
                });
            },
        )
        .absolute()
        .inset_0(),
    )
}

#[derive(Default)]
pub(crate) struct Timing {
    previous: Option<(&'static str, Instant)>,
    intervals: Vec<u32>,
}

impl Timing {
    /// Only report named phases and elapsed time, never file names or contents.
    pub(crate) fn startup<T>(stage: &'static str, run: impl FnOnce() -> T) -> T {
        let start = Self::enabled().then(Instant::now);
        let result = run();
        if let Some(start) = start {
            super::info(
                "startup.work",
                format_args!("stage={stage} us={}", start.elapsed().as_micros()),
            );
        }
        result
    }

    pub(crate) fn enabled() -> bool {
        static ENABLED: OnceLock<bool> = OnceLock::new();
        *ENABLED
            .get_or_init(|| std::env::var_os("MAC_DESKTOP_FRAME_METRICS").is_some_and(|s| s == "1"))
    }

    pub(crate) fn frame(&mut self, phase: Option<&'static str>, now: Instant) {
        if !Self::enabled() {
            return;
        }
        self.sample(phase, now);
    }

    fn sample(&mut self, phase: Option<&'static str>, now: Instant) {
        if let Some((last, at)) = self.previous {
            if phase == Some(last) && self.intervals.len() < 240 {
                let us = now.saturating_duration_since(at).as_micros();
                self.intervals.push(us.min(u32::MAX as u128) as u32);
            } else {
                self.report(last);
            }
        }
        self.previous = phase.map(|name| (name, now));
    }

    fn report(&mut self, phase: &'static str) {
        if !self.intervals.is_empty() {
            let slowest = self
                .intervals
                .iter()
                .enumerate()
                .max_by_key(|v| v.1)
                .unwrap()
                .0;
            self.intervals.sort_unstable();
            let n = self.intervals.len();
            super::info(
                "frame.intervals",
                format_args!(
                    "phase={phase} intervals={n} p50_us={} p95_us={} max_us={} over_25ms={} slowest_at={slowest}",
                    self.intervals[n / 2],
                    self.intervals[n * 95 / 100],
                    self.intervals[n - 1],
                    self.intervals.iter().filter(|&&t| t > 25_000).count()
                ),
            );
            self.intervals.clear();
        }
    }
}
impl Drop for Timing {
    fn drop(&mut self) {
        if let Some((last, _)) = self.previous {
            self.report(last);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Instant, Timing};
    use std::time::Duration;
    #[test]
    fn view_counts_are_independent_of_display_and_input_rate() {
        use super::{Counts, View};
        let mut batch = Counts::default();
        batch.record(View::Board, true);
        for _ in 0..100_000 {
            batch.record(View::Overlay, true);
            batch.record(View::Bar, false);
        }
        assert_eq!(batch.main, [1, 0, 0, 100_000, 0]);
        assert_eq!(batch.other, [0, 100_000, 0, 0, 0]);
    }
    #[test]
    fn frame_metrics_exclude_time_between_animations_and_keep_bounded_storage() {
        let now = Instant::now();
        let mut f = Timing::default();
        for i in 0..10_000 {
            f.sample(Some("sample"), now + Duration::from_millis(i * 10));
            assert!(f.intervals.len() <= 240);
        }
        f.sample(None, now + Duration::from_secs(600));
        assert!(f.intervals.is_empty());
        f.sample(Some("other"), now + Duration::from_secs(700));
        f.sample(Some("other"), now + Duration::from_millis(700_018));
        assert_eq!(f.intervals, [18_000]);
    }
}
