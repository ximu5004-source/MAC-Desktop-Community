//! Recent readings stay in process. Disk history is opt-in and uses one
//! point per minute with time gaps preserved. Closing a chart never writes a
//! full-resolution capture, and no executable paths are recorded.
use crate::*;
use anyhow::{Context as _, Result, ensure};
use serde::{Deserialize, Serialize};
use std::{
    collections::{HashSet, VecDeque},
    fs::{self, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::Arc,
};
const LIVE: i64 = 600;
const HOUR: i64 = 3600;
const DAYS: i64 = 30;
// Bound I/O even with a directory of valid-looking but oversized logs.
const RESTORE_BYTES: u64 = 224 * 1024 * 1024;
const MAX_LOG: u64 = 4 * 1024 * 1024;
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Span {
    #[default]
    FiveMinutes,
    TenMinutes,
    Hour,
    Day,
    ThreeDays,
    Week,
    ThirtyDays,
}
impl Span {
    pub const ALL: [Self; 7] = [
        Self::FiveMinutes,
        Self::TenMinutes,
        Self::Hour,
        Self::Day,
        Self::ThreeDays,
        Self::Week,
        Self::ThirtyDays,
    ];
    pub fn seconds(self) -> i64 {
        match self {
            Self::FiveMinutes => 300,
            Self::TenMinutes => LIVE,
            Self::Hour => HOUR,
            Self::Day => 86400,
            Self::ThreeDays => 3 * 86400,
            Self::Week => 7 * 86400,
            Self::ThirtyDays => DAYS * 86400,
        }
    }
    pub fn label(self) -> &'static str {
        match self {
            Self::FiveMinutes => "5 分钟",
            Self::TenMinutes => "10 分钟",
            Self::Hour => "1 小时",
            Self::Day => "1 天",
            Self::ThreeDays => "3 天",
            Self::Week => "7 天",
            Self::ThirtyDays => "30 天",
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Counter {
    pub pid: u32,
    pub name: String,
    pub cpu: f32,
    pub memory: u64,
    pub io: u64,
    pub gpu: Option<f32>,
}
impl Counter {
    pub fn value(&self, metric: Metric) -> f64 {
        match metric {
            Metric::Cpu => self.cpu as f64,
            Metric::Memory => self.memory as f64,
            Metric::Disk => self.io as f64,
            Metric::Gpu => self.gpu.unwrap_or(-1.) as f64,
            Metric::Network => 0.,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Reading {
    pub at: i64,
    pub metrics: Metrics,
    pub top: Vec<Counter>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub battery: Option<u8>,
    #[serde(skip)]
    pub cores: Vec<f32>,
    #[serde(skip)]
    pub engines: Vec<(String, f32)>,
    #[serde(skip)]
    pub drives: Vec<(PathBuf, Bandwidth)>,
    #[serde(skip)]
    pub interfaces: Vec<(String, Bandwidth)>,
}
impl Reading {
    pub fn sample(frame: &Snapshot, record_names: bool, watched: &HashSet<String>) -> Self {
        let mut top = Vec::new();
        if record_names {
            let mut ranking = frame
                .tasks
                .iter()
                .filter(|p| p.id.pid != 0)
                .collect::<Vec<_>>();
            let mut seen = HashSet::new();
            let mut add = |p: &Task| {
                if top.len() < 28 && seen.insert(p.id) {
                    top.push(Counter {
                        pid: p.id.pid,
                        name: p.name.chars().take(192).collect(),
                        cpu: p.usage.cpu,
                        memory: p.usage.resident,
                        io: p.usage.io.total(),
                        gpu: p.usage.gpu,
                    })
                }
            };
            if !watched.is_empty() {
                for p in ranking
                    .iter()
                    .filter(|t| watched.contains(&t.key()))
                    .take(8)
                {
                    add(p)
                }
            }
            for metric in [Metric::Cpu, Metric::Memory, Metric::Disk, Metric::Gpu] {
                let get = |p: &Task| match metric {
                    Metric::Cpu => p.usage.cpu as f64,
                    Metric::Memory => p.usage.resident as f64,
                    Metric::Disk => p.usage.io.total() as f64,
                    Metric::Gpu => p.usage.gpu.unwrap_or(0.) as f64,
                    _ => 0.,
                };
                if ranking.len() > 5 {
                    ranking.select_nth_unstable_by(5, |a, b| {
                        get(b).total_cmp(&get(a)).then(a.id.cmp(&b.id))
                    });
                }
                for p in ranking.iter().take(5).filter(|p| get(p) > 0.) {
                    add(p)
                }
            }
        }
        Self {
            at: frame.time,
            metrics: frame.metrics,
            top,
            cores: frame.cpu.logical.clone(),
            engines: frame.engines.clone(),
            drives: frame
                .drives
                .iter()
                .map(|d| (d.mount.clone(), d.speed))
                .collect(),
            interfaces: frame
                .net
                .iter()
                .map(|n| (n.title.clone(), n.speed))
                .collect(),
            battery: frame.battery,
        }
    }
    pub fn ranked(&self, metric: Metric) -> Vec<&Counter> {
        let mut top: Vec<_> = self.top.iter().collect();
        top.sort_by(|a, b| {
            b.value(metric)
                .total_cmp(&a.value(metric))
                .then(a.pid.cmp(&b.pid))
        });
        top
    }
    fn compact(&self) -> Self {
        Self {
            at: self.at,
            metrics: self.metrics,
            top: self.top.clone(),
            battery: self.battery,
            cores: vec![],
            engines: vec![],
            drives: vec![],
            interfaces: vec![],
        }
    }
}
#[derive(Clone, Default)]
pub struct Timeline {
    pub live: VecDeque<Arc<Reading>>,
    pub minutes: VecDeque<Arc<Reading>>,
}
impl Timeline {
    pub fn clear(&mut self) {
        self.live.clear();
        self.minutes.clear()
    }
    pub fn update(&mut self, point: Arc<Reading>) {
        let now = point.at;
        while self.live.back().is_some_and(|p| p.at >= now) {
            self.live.pop_back();
        }
        while self.minutes.back().is_some_and(|p| p.at > now) {
            self.minutes.pop_back();
        }
        while self.live.front().is_some_and(|p| p.at < now - LIVE) {
            self.live.pop_front();
        }
        while self
            .minutes
            .front()
            .is_some_and(|p| p.at < now - DAYS * 86400)
        {
            self.minutes.pop_front();
        }
        if self.minutes.back().is_none_or(|p| p.at / 60 != now / 60) {
            self.minutes.push_back(Arc::new(point.compact()));
        }
        self.live.push_back(point)
    }
    /// Merge a delayed restore without replacing live observations from
    /// the same minute. Both queues are sorted and compacted by minute.
    pub fn merge(&mut self, mut restored: VecDeque<Arc<Reading>>) {
        if let Some(first) = self.minutes.front() {
            let keep = restored.partition_point(|r| r.at.div_euclid(60) < first.at.div_euclid(60));
            restored.truncate(keep);
        }
        restored.append(&mut self.minutes);
        self.minutes = restored;
    }
    pub fn trim(&mut self, days: u8) {
        if let Some(t) = self.live.back().or_else(|| self.minutes.back()) {
            let earliest = t.at.saturating_sub(i64::from(days.clamp(1, 30)) * 86400);
            while self.minutes.front().is_some_and(|p| p.at < earliest) {
                self.minutes.pop_front();
            }
        }
    }
    pub fn range(&self, at: i64, span: Span) -> Vec<&Reading> {
        let from = at.saturating_sub(span.seconds());
        let split = self.live.front().map_or(i64::MAX, |p| p.at);
        let start = self.minutes.partition_point(|p| p.at < from);
        let stop = self.minutes.partition_point(|p| p.at < split && p.at <= at);
        let live_from = self.live.partition_point(|p| p.at < from);
        let live_to = self.live.partition_point(|p| p.at <= at);
        self.minutes
            .range(start.min(stop)..stop)
            .chain(self.live.range(live_from.min(live_to)..live_to))
            .map(|p| p.as_ref())
            .collect()
    }
    pub fn nearest<'a>(rows: &[&'a Reading], at: i64) -> Option<&'a Reading> {
        let right = rows.partition_point(|p| p.at < at);
        let best = rows[right.saturating_sub(1)..(right + 1).min(rows.len())]
            .iter()
            .copied()
            .min_by_key(|p| p.at.abs_diff(at))?;
        (best.at.abs_diff(at) <= 60).then_some(best)
    }
}
pub struct Archive {
    root: PathBuf,
    previous: Option<i64>,
    days: i64,
    cleaned: Option<i64>,
}
impl Default for Archive {
    fn default() -> Self {
        Self::new(
            desktop_kit::profile::directory()
                .join("Activity")
                .join("History"),
        )
    }
}
fn regular(path: &Path, dir: bool) -> Result<()> {
    let meta = fs::symlink_metadata(path)?;
    ensure!(
        (meta.file_attributes() & 0x400) == 0 && if dir { meta.is_dir() } else { meta.is_file() },
        "历史位置不能是链接或重解析点"
    );
    Ok(())
}
impl Archive {
    pub fn new(root: PathBuf) -> Self {
        Self {
            root,
            previous: None,
            days: DAYS,
            cleaned: None,
        }
    }
    pub fn retention(&mut self, days: u8) {
        let days = i64::from(days).clamp(1, DAYS);
        if days != self.days {
            self.days = days;
            self.cleaned = None;
        }
    }
    fn files(&self) -> Result<Vec<(i64, PathBuf)>> {
        if !self.root.try_exists()? {
            return Ok(Vec::new());
        }
        regular(&self.root, true)?;
        let mut list = Vec::new();
        for it in fs::read_dir(&self.root)? {
            let it = it?;
            let name = it.file_name();
            let name = name.to_string_lossy();
            let Some(n) = name
                .strip_prefix("samples-")
                .and_then(|s| s.strip_suffix(".jsonl"))
            else {
                continue;
            };
            if !n.bytes().all(|c| c.is_ascii_digit()) || n.len() > 10 {
                continue;
            }
            let Ok(hour) = n.parse::<i64>() else { continue };
            let path = it.path();
            regular(&path, false)?;
            list.push((hour, path));
        }
        list.sort_unstable();
        Ok(list)
    }
    pub fn clear(&mut self) -> Result<()> {
        for (_, path) in self.files()? {
            fs::remove_file(path)?
        }
        self.previous = None;
        self.cleaned = None;
        Ok(())
    }
    pub fn restore(&mut self, now: i64) -> Result<VecDeque<Arc<Reading>>> {
        self.restore_if(now, || true)
    }
    pub(crate) fn restore_if(
        &mut self,
        now: i64,
        current: impl Fn() -> bool,
    ) -> Result<VecDeque<Arc<Reading>>> {
        let mut out = VecDeque::new();
        let since = now.saturating_sub(86400 * self.days);
        let mut budget = RESTORE_BYTES;
        let mut chosen = Vec::new();
        for (hour, path) in self.files()?.into_iter().rev() {
            if hour < since / HOUR || hour > now / HOUR {
                continue;
            }
            if !current() {
                return Ok(VecDeque::new());
            }
            let bytes = fs::metadata(&path)?.len();
            if bytes > MAX_LOG {
                continue;
            }
            if budget < bytes {
                break;
            }
            budget -= bytes;
            chosen.push((hour, path, bytes));
        }
        self.previous = None;
        for (hour, path, bytes) in chosen.into_iter().rev() {
            if !current() {
                return Ok(VecDeque::new());
            }
            let f = fs::File::open(path)?;
            for line in BufReader::new(std::io::Read::take(f, bytes))
                .split(b'\n')
                .take(150)
            {
                let line = line?;
                if line.len() > 48 * 1024 {
                    continue;
                }
                let Ok(r) = serde_json::from_slice::<Reading>(&line) else {
                    continue;
                };
                if r.at < since
                    || r.at > now
                    || r.at / HOUR != hour
                    || r.top.len() > 28
                    || r.top.iter().any(|t| t.name.len() > 800)
                {
                    continue;
                }
                if out
                    .back()
                    .is_some_and(|p: &Arc<Reading>| p.at / 60 >= r.at / 60)
                {
                    continue;
                }
                self.previous = Some(r.at);
                out.push_back(Arc::new(r))
            }
        }
        Ok(out)
    }
    pub fn append(&mut self, r: &Reading) -> Result<()> {
        let hour = r.at / HOUR;
        if self.cleaned != Some(hour) {
            fs::create_dir_all(&self.root)?;
            for (h, path) in self.files()? {
                if h < hour - 24 * self.days {
                    fs::remove_file(path)?
                }
            }
            self.cleaned = Some(hour);
        }
        if self.previous.is_some_and(|v| v / 60 == r.at / 60) {
            return Ok(());
        }
        regular(&self.root, true)?;
        let path = self.root.join(format!("samples-{hour}.jsonl"));
        if path.try_exists()? {
            regular(&path, false)?
        }
        let mut file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .context("无法写入历史记录")?;
        ensure!(file.metadata()?.len() < MAX_LOG, "历史文件超出大小限制");
        // A short last write must not join the following JSON object.
        let mut line = vec![b'\n'];
        serde_json::to_writer(&mut line, r)?;
        line.push(b'\n');
        file.write_all(&line)?;
        self.previous = Some(r.at);
        Ok(())
    }
}
pub fn export(path: &Path, rows: &[Arc<Reading>]) -> Result<()> {
    desktop_kit::profile::atomic(path, |f| {
        let mut w = std::io::BufWriter::new(f);
        w.write_all(b"\xef\xbb\xbfTime,CPU_pct,Memory_pct,IO_Read_Bps,IO_Write_Bps,Download_Bps,Upload_Bps,GPU_pct,Battery_pct\r\n")?;
        for r in rows {
            let m = &r.metrics;
            writeln!(
                w,
                "{},{:.2},{:.2},{},{},{},{},{},{}\r",
                timestamp(r.at, "%Y-%m-%d %H:%M:%S %:z"),
                m.cpu,
                m.memory,
                m.disk.input,
                m.disk.output,
                m.network.input,
                m.network.output,
                m.gpu.map(|x| format!("{x:.2}")).unwrap_or_default(),
                r.battery.map(|n| n.to_string()).unwrap_or_default()
            )?
        }
        w.flush()?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample(at: i64, record: bool) -> Arc<Reading> {
        let frame = Snapshot {
            time: at,
            tasks: (1..=40)
                .map(|n| Task {
                    id: Identity { pid: n, created: 1 },
                    name: format!("程序 - {n}"),
                    path: Some(format!("C:/private/{n}").into()),
                    usage: Usage {
                        cpu: n as f32,
                        resident: 50 - n as u64,
                        ..Default::default()
                    },
                    ..Default::default()
                })
                .collect(),
            ..Default::default()
        };
        Arc::new(Reading::sample(&frame, record, &HashSet::new()))
    }
    #[test]
    fn top_processes_ranges_gaps_and_clock_reversal() {
        let point = sample(86400, true);
        assert_eq!(point.ranked(Metric::Cpu)[0].pid, 40);
        assert_eq!(point.ranked(Metric::Memory)[0].pid, 1);
        let json = serde_json::to_string(&*point).unwrap();
        assert!(!json.contains("private"));
        assert!(sample(86400, false).top.is_empty());
        let mut t = Timeline::default();
        let mut p = (*point).clone();
        for at in 0..900 {
            p.at = at;
            t.update(Arc::new(p.clone()));
        }
        assert_eq!(t.live.len(), 601);
        assert_eq!(t.range(899, Span::FiveMinutes).len(), 301);
        p.at = 2200;
        t.update(Arc::new(p.clone()));
        let rows = t.range(2200, Span::Hour);
        assert!(Timeline::nearest(&rows, 1700).is_none());
        assert_eq!(Timeline::nearest(&rows, 2200).unwrap().at, 2200);
        p.at = 800;
        t.update(Arc::new(p));
        assert!(t.minutes.iter().all(|r| r.at <= 800))
    }
    #[test]
    fn delayed_restores_merge_by_minute_and_do_not_bridge_missing_samples() {
        let mut timeline = Timeline::default();
        timeline.update(sample(899, true));
        timeline.merge([sample(60, false), sample(300, false), sample(841, false)].into());
        assert_eq!(timeline.minutes.len(), 3);
        let rows = timeline.range(899, Span::ThirtyDays);
        assert_eq!(
            rows.iter().map(|p| p.at).collect::<Vec<_>>(),
            vec![60, 300, 899]
        );
        assert!(Timeline::nearest(&rows, 180).is_none());
        assert_eq!(Timeline::nearest(&rows, 120).unwrap().at, 60);
        assert!(Timeline::nearest(&[], 120).is_none());
        assert!(!rows.last().unwrap().top.is_empty());
        assert_eq!(Span::Week.seconds(), 604800);
        assert_eq!(Span::ThirtyDays.seconds(), 2592000);
        timeline.update(sample(899 + 8 * 86400, false));
        assert_eq!(timeline.range(899 + 8 * 86400, Span::Week).len(), 1);
        assert_eq!(timeline.range(899 + 8 * 86400, Span::ThirtyDays).len(), 4);
        timeline.trim(7);
        assert_eq!(timeline.minutes.len(), 1);
    }

    #[test]
    #[ignore = "writes 30 days of synthetic readings under a disposable directory"]
    fn month_of_history_round_trip() {
        use std::time::Instant;
        let d = tempfile::tempdir().unwrap();
        let mut archive = Archive::new(d.path().to_path_buf());
        let start = 1_800_000_000;
        let mut point = (*sample(start, true)).clone();
        let mut bytes = 0;
        for hour in 0..720 {
            let mut buf = Vec::new();
            for minute in 0..60 {
                point.at = start + hour * HOUR + minute * 60;
                point.metrics.cpu = (minute % 57) as f32;
                serde_json::to_writer(&mut buf, &point).unwrap();
                buf.push(b'\n');
            }
            bytes += buf.len();
            fs::write(
                d.path()
                    .join(format!("samples-{}.jsonl", start / HOUR + hour)),
                buf,
            )
            .unwrap();
        }
        assert!(archive.restore_if(point.at, || false).unwrap().is_empty());
        let begin = Instant::now();
        let data = archive.restore(point.at).unwrap();
        let elapsed = begin.elapsed();
        assert_eq!(data.len(), 43200);
        let mut t = Timeline::default();
        t.update(Arc::new(point.clone()));
        t.merge(data);
        let rows = t.range(point.at, Span::ThirtyDays);
        assert_eq!(rows.len(), 43200);
        let begin = Instant::now();
        for i in 0..100_000 {
            let pivot = start + ((i * 1097) % 43199) * 60;
            assert_eq!(Timeline::nearest(&rows, pivot + 30).unwrap().at, pivot);
        }
        eprintln!(
            "{} samples, {} bytes, restore {:?}, 100k selections {:?}",
            rows.len(),
            bytes,
            elapsed,
            begin.elapsed()
        );
        t.trim(1);
        assert_eq!(t.minutes.len(), 1441);
    }
    #[test]
    fn disk_expiry_truncation_clear_and_export() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("test");
        let mut archive = Archive::new(folder.clone());
        let start = 1_800_000_000;
        archive.append(&sample(start, true)).unwrap();
        archive.append(&sample(start, true)).unwrap();
        let path = archive.files().unwrap().pop().unwrap().1;
        let mut corrupt = OpenOptions::new().append(true).open(&path).unwrap();
        corrupt.write_all(b"{\"broken\":").unwrap();
        drop(corrupt);
        archive.append(&sample(start + 60, true)).unwrap();
        let mut readings = archive.restore(start + 100).unwrap();
        assert_eq!(readings.len(), 2);
        archive.append(&sample(start + 9 * 86400, false)).unwrap();
        assert_eq!(archive.restore(start + 9 * 86400).unwrap().len(), 3);
        archive.append(&sample(start + 31 * 86400, false)).unwrap();
        assert!(!path.exists());
        assert_eq!(archive.restore(start + 31 * 86400).unwrap().len(), 2);
        archive.retention(7);
        archive.append(&sample(start + 31 * 86400, false)).unwrap();
        assert_eq!(archive.files().unwrap().len(), 1);
        assert_eq!(archive.restore(start + 31 * 86400).unwrap().len(), 1);
        let csv = d.path().join("history.csv");
        export(&csv, readings.make_contiguous()).unwrap();
        let data = fs::read_to_string(&csv).unwrap();
        assert!(!data.contains("程序"));
        assert_eq!(data.lines().count(), 3);
        let keep = folder.join("other.jsonl");
        fs::write(&keep, "keep").unwrap();
        archive.clear().unwrap();
        assert_eq!(fs::read_to_string(keep).unwrap(), "keep");
        assert!(archive.files().unwrap().is_empty());
    }
}
