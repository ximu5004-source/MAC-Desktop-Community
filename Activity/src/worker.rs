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
// One writer preserves ordering across restore, append and clear. Sampling
// never waits for the disk, even during a cold 30-day restore. Only enqueue
// a reading once per minute. A settings change invalidates outstanding reads.
enum JournalJob {
    Point(u64, u8, Arc<Reading>),
    Clear,
}
struct Journal {
    tx: mpsc::SyncSender<JournalJob>,
    revision: Arc<std::sync::atomic::AtomicU64>,
    minute: Option<i64>,
}
impl Journal {
    fn start(mut archive: Archive, out: Sink) -> std::io::Result<Self> {
        let (tx, rx) = mpsc::sync_channel(8);
        let revision = Arc::new(std::sync::atomic::AtomicU64::new(0));
        let token = revision.clone();
        std::thread::Builder::new()
            .name("activity-history".into())
            .spawn(move || {
                let mut loaded = false;
                let mut blocked = None;
                for job in rx {
                    if out.is_closed() {
                        break;
                    }
                    match job {
                        JournalJob::Clear => match archive.clear() {
                            Ok(()) => {
                                loaded = true;
                                blocked = None;
                                let _ = out.send_blocking(Event::Cleared);
                            }
                            Err(e) => {
                                let _ = out.send_blocking(Event::Notice(format!(
                                    "部分历史记录无法删除 · {e}"
                                )));
                            }
                        },
                        JournalJob::Point(generation, days, point) => {
                            let stale =
                                || generation != token.load(std::sync::atomic::Ordering::Acquire);
                            if stale() || blocked == Some(generation) {
                                continue;
                            }
                            archive.retention(days);
                            if !loaded {
                                match archive.restore_if(point.at, || !stale() && !out.is_closed())
                                {
                                    Ok(rows) => {
                                        if stale() {
                                            continue;
                                        }
                                        loaded = true;
                                        if !rows.is_empty() {
                                            let _ = out.send_blocking(Event::Archive(rows));
                                        }
                                    }
                                    Err(e) => {
                                        blocked = Some(generation);
                                        let _ = out.send_blocking(Event::Notice(format!(
                                            "历史记录读取失败 · {e}"
                                        )));
                                        continue;
                                    }
                                }
                            }
                            if !stale()
                                && let Err(e) = archive.append(&point)
                            {
                                blocked = Some(generation);
                                let _ = out.send_blocking(Event::Notice(format!(
                                    "历史记录写入已暂停 · {e}"
                                )));
                            }
                        }
                    }
                }
            })?;
        Ok(Self {
            tx,
            revision,
            minute: None,
        })
    }
    fn invalidate(&mut self) {
        self.revision
            .fetch_add(1, std::sync::atomic::Ordering::AcqRel);
        self.minute = None;
    }
    fn record(&mut self, days: u8, point: &Arc<Reading>) -> bool {
        let minute = point.at.div_euclid(60);
        if self.minute == Some(minute) {
            return true;
        }
        self.minute = Some(minute);
        let rev = self.revision.load(std::sync::atomic::Ordering::Acquire);
        self.tx
            .try_send(JournalJob::Point(rev, days, point.clone()))
            .is_ok()
    }
    fn clear(&mut self) -> bool {
        self.invalidate();
        self.tx.try_send(JournalJob::Clear).is_ok()
    }
}
fn run(mut prefs: Preferences, requests: mpsc::Receiver<Command>, out: Sink) {
    let mut poll = Collector::default();
    // PDH and sysinfo need two samples to compute deltas. Keep their
    // unpaired first values out of the UI, alert thresholds and journal.
    let _ = poll.read();
    std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL.max(Duration::from_millis(240)));
    let mut journal = Journal::start(Archive::default(), out.clone()).ok();
    let mut rules = Runner::default();
    let mut cpu = Limit::default();
    let mut ram = Limit::default();
    let mut sensors = SensorLoop::default();
    let mut hidden = false;
    let notice = |s| {
        let _ = out.send_blocking(Event::Notice(s));
    };
    if journal.is_none() {
        notice("历史记录写入线程无法启动".into());
    }
    loop {
        if out.is_closed() {
            return;
        }
        let start = Instant::now();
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
            && let Some(storage) = journal.as_mut()
            && !storage.record(prefs.history_days, &point)
        {
            notice("历史记录队列忙，已跳过本分钟的写入".into())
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
                    let changed = prefs.persist != next.persist
                        || prefs.history_days != next.history_days
                        || prefs.processes_in_history != next.processes_in_history;
                    if changed && let Some(storage) = journal.as_mut() {
                        storage.invalidate();
                    }
                    if changed || prefs.rules != next.rules || prefs.sensors != next.sensors {
                        force = true
                    }
                    prefs = *next;
                }
                Ok(Command::ClearHistory) => {
                    if journal.as_mut().is_none_or(|j| !j.clear()) {
                        notice("无法安排清除历史记录，请稍后重试".into())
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
    fn journal_is_ordered_bounded_and_suppresses_duplicates() {
        let d = tempfile::tempdir().unwrap();
        let mut archive = Archive::new(d.path().into());
        let sample = |time| {
            Arc::new(Reading::sample(
                &Snapshot {
                    time,
                    ..Default::default()
                },
                false,
                &std::collections::HashSet::new(),
            ))
        };
        let time = 1_800_000_000;
        archive.append(&sample(time)).unwrap();
        let (out, events) = async_channel::bounded(2);
        let mut j = Journal::start(archive, out).unwrap();
        assert!(j.record(7, &sample(time + 60)));
        assert!(matches!(events.recv_blocking(),Ok(Event::Archive(rows)) if rows.len()==1));
        for i in 0..1000 {
            assert!(j.record(7, &sample(time + 60 + i % 60)));
        }
        assert!(j.clear());
        assert!(j.record(7, &sample(time + 120)));
        assert!(matches!(events.recv_blocking(), Ok(Event::Cleared)));
        drop(j);
        assert!(events.recv_blocking().is_err());
        let mut storage = Archive::new(d.path().into());
        let restored = storage.restore(time + 180).unwrap();
        assert_eq!(restored.len(), 1);
        assert_eq!(restored[0].at, time + 120);
    }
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
