use crate::{
    hardware::Thermal,
    history::{Archive, Reading},
    operate::Runner,
    prefs::Preferences,
    sample::Collector,
    *,
};
use std::{
    collections::VecDeque,
    sync::{
        Arc,
        mpsc::{self, RecvTimeoutError},
    },
    time::{Duration, Instant},
};
pub type Feed = async_channel::Receiver<Event>;
type Sink = async_channel::Sender<Event>;
pub enum Command {
    Preferences(Box<Preferences>),
    Refresh,
    Background(bool),
    ClearHistory,
}
pub enum Event {
    Archive(VecDeque<Arc<Reading>>),
    Cleared,
    Sample(Arc<Snapshot>, Arc<Reading>),
    Notice(String),
    Alert(String),
}
pub struct Worker {
    tx: mpsc::Sender<Command>,
}
impl Worker {
    pub fn send(&self, c: Command) {
        let _ = self.tx.send(c);
    }
    pub fn start(prefs: Preferences) -> anyhow::Result<(Self, Feed)> {
        let (tx, rx) = mpsc::channel();
        // The consumer detaches on window close. Bound the queue to keep a
        // modal OS dialog from accumulating unlimited snapshots.
        let (sink, feed) = async_channel::bounded(8);
        std::thread::Builder::new()
            .name("activity-sampler".into())
            .spawn(move || run(prefs, rx, sink))?;
        Ok((Self { tx }, feed))
    }
}
#[derive(Default)]
struct Limit {
    since: Option<Instant>,
    last: u8,
    notified: bool,
}
impl Limit {
    fn crossing(&mut self, value: f32, bound: u8, now: Instant) -> bool {
        if self.last != bound || bound == 0 {
            *self = Self {
                last: bound,
                ..Default::default()
            };
            if bound == 0 {
                return false;
            }
        }
        if value < bound as f32 {
            self.since = None;
            if value <= bound.saturating_sub(5) as f32 {
                self.notified = false
            }
            return false;
        }
        let start = *self.since.get_or_insert(now);
        if !self.notified && now.saturating_duration_since(start) >= Duration::from_secs(6) {
            self.notified = true;
            return true;
        }
        false
    }
}
#[derive(Default)]
struct SensorLoop {
    data: Option<(Instant, Thermal)>,
    rx: Option<mpsc::Receiver<Thermal>>,
    last: Option<Instant>,
}
impl SensorLoop {
    fn update(&mut self, enabled: bool, frame: &mut Snapshot) {
        if !enabled {
            self.data = None;
            return;
        }
        if let Some(rx) = self.rx.as_ref() {
            match rx.try_recv() {
                Ok(reading) => {
                    self.rx = None;
                    self.data = Some((Instant::now(), reading))
                }
                Err(mpsc::TryRecvError::Disconnected) => self.rx = None,
                _ => (),
            }
        }
        if let Some((when, s)) = self.data
            && when.elapsed() < Duration::from_secs(12)
        {
            frame.metrics.degrees = s.degrees;
            frame.metrics.power = s.watts;
        }
        let active = self
            .data
            .is_some_and(|(_, s)| s.degrees.is_some() || s.watts.is_some());
        if self.rx.is_none()
            && self
                .last
                .is_none_or(|t| t.elapsed() >= Duration::from_secs(if active { 3 } else { 60 }))
        {
            let (tx, rx) = mpsc::channel();
            self.last = Some(Instant::now());
            if std::thread::Builder::new()
                .name("device-sensors".into())
                .spawn(move || {
                    let _ = tx.send(hardware::sensors());
                })
                .is_ok()
            {
                self.rx = Some(rx)
            }
        }
    }
}
fn run(mut prefs: Preferences, requests: mpsc::Receiver<Command>, out: Sink) {
    let mut poll = Collector::default();
    // PDH and sysinfo need two samples to compute deltas. Keep their
    // unpaired first values out of the UI, alert thresholds and journal.
    let _ = poll.read();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(240)));
    let mut archive = Archive::default();
    let mut rules = Runner::default();
    let mut cpu = Limit::default();
    let mut ram = Limit::default();
    let mut sensors = SensorLoop::default();
    let mut hidden = false;
    let mut storage_blocked = false;
    let mut loaded = false;
    let notice = |s| {
        let _ = out.send_blocking(Event::Notice(s));
    };
    loop {
        if out.is_closed() {
            return;
        }
        let start = Instant::now();
        if prefs.persist && !loaded {
            loaded = true;
            match archive.restore(chrono::Local::now().timestamp()) {
                Ok(rows) => {
                    let _ = out.send_blocking(Event::Archive(rows));
                }
                Err(e) => {
                    storage_blocked = true;
                    notice(format!("历史记录读取失败 · {e}"))
                }
            }
        }
        let mut frame = poll.read();
        sensors.update(prefs.sensors, &mut frame);
        if let Some(error) = rules.update(&frame.tasks, &prefs.rules).first() {
            notice(format!("应用规则 · {error}"))
        }
        let point = Arc::new(Reading::sample(
            &frame,
            prefs.processes_in_history,
            &prefs.outline.watched,
        ));
        if prefs.persist
            && !storage_blocked
            && let Err(e) = archive.append(&point)
        {
            storage_blocked = true;
            notice(format!("历史记录写入已暂停 · {e}"))
        }
        for (label, limit, value, bound) in [
            ("CPU", &mut cpu, frame.metrics.cpu, prefs.cpu_warn),
            ("内存", &mut ram, frame.metrics.memory, prefs.ram_warn),
        ] {
            if limit.crossing(value, bound, start) {
                let _ =
                    out.send_blocking(Event::Alert(format!("{label} 使用率已持续超过 {bound}%")));
            }
        }
        frame.cycle_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
        if out
            .send_blocking(Event::Sample(Arc::new(frame), point))
            .is_err()
        {
            return;
        }
        let mut force = false;
        loop {
            let pace = if hidden && prefs.background_slow && !prefs.floating && !prefs.hud {
                prefs.interval_ms.max(5000)
            } else {
                prefs.interval_ms
            };
            let delay = if force {
                Duration::ZERO
            } else {
                Duration::from_millis(pace.clamp(500, 30000)).saturating_sub(start.elapsed())
            };
            match requests.recv_timeout(delay) {
                Ok(Command::Refresh) => {
                    poll.refresh();
                    force = true
                }
                Ok(Command::Background(next)) => {
                    hidden = next;
                    if !hidden {
                        force = true
                    }
                }
                Ok(Command::Preferences(next)) => {
                    if prefs.persist != next.persist {
                        storage_blocked = false
                    }
                    if prefs.persist != next.persist
                        || prefs.rules != next.rules
                        || prefs.sensors != next.sensors
                    {
                        force = true
                    }
                    prefs = *next;
                }
                Ok(Command::ClearHistory) => {
                    match archive.clear() {
                        Ok(()) => {
                            loaded = true;
                            storage_blocked = false;
                            let _ = out.send_blocking(Event::Cleared);
                        }
                        Err(e) => notice(format!("部分历史记录无法删除 · {e}")),
                    }
                    force = true
                }
                Err(RecvTimeoutError::Timeout) => break,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn short_spikes_do_not_trigger_alerts_and_cooldown_rearms() {
        let mut l = Limit::default();
        let start = Instant::now();
        for (t, v, result) in [
            (0, 91., false),
            (3, 88., false),
            (6, 92., false),
            (9, 95., false),
            (12, 95., true),
            (16, 95., false),
            (18, 89., false),
            (19, 91., false),
            (30, 98., false),
            (31, 82., false),
            (33, 93., false),
            (39, 99., true),
        ] {
            assert_eq!(l.crossing(v, 90, start + Duration::from_secs(t)), result)
        }
        assert!(!l.crossing(99., 0, start + Duration::from_secs(90)))
    }
}
