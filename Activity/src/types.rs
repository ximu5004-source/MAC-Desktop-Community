use serde::{Deserialize, Serialize};
use std::{collections::HashMap, path::PathBuf};

/// The creation stamp comes directly from GetProcessTimes, in units of 100ns.
/// PIDs can be reused even while a confirmation sheet is still visible.
#[derive(
    Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Default, Serialize, Deserialize,
)]
pub struct Identity {
    pub pid: u32,
    pub created: u64,
}
impl Identity {
    pub fn time(self) -> Option<i64> {
        self.created
            .checked_sub(116_444_736_000_000_000)
            .map(|v| (v / 10_000_000) as i64)
    }
    pub fn can_address(self) -> bool {
        self.pid > 4 && self.created != 0
    }
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Class {
    Idle,
    Below,
    Normal,
    Above,
    High,
    Realtime,
    #[default]
    Unknown,
}
impl Class {
    pub const SELECTABLE: [Self; 5] = [
        Self::Idle,
        Self::Below,
        Self::Normal,
        Self::Above,
        Self::High,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Idle => "低",
            Self::Below => "低于正常",
            Self::Normal => "正常",
            Self::Above => "高于正常",
            Self::High => "高",
            Self::Realtime => "实时",
            Self::Unknown => "—",
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Bandwidth {
    pub input: u64,
    pub output: u64,
}
impl Bandwidth {
    pub fn total(self) -> u64 {
        self.input.saturating_add(self.output)
    }
    pub fn speed(self, last: Self, seconds: f64) -> Self {
        if !seconds.is_finite() || seconds < 0.01 {
            return Self::default();
        }
        let delta = |next: u64, prev| (next.saturating_sub(prev) as f64 / seconds).round() as u64;
        Self {
            input: delta(self.input, last.input),
            output: delta(self.output, last.output),
        }
    }
}
impl std::ops::AddAssign for Bandwidth {
    fn add_assign(&mut self, rhs: Self) {
        self.input = self.input.saturating_add(rhs.input);
        self.output = self.output.saturating_add(rhs.output)
    }
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    pub cpu: f32,
    pub resident: u64,
    pub private: u64,
    pub io: Bandwidth,
    pub gpu: Option<f32>,
    pub handles: u32,
    pub threads: u32,
}
impl std::ops::AddAssign for Usage {
    fn add_assign(&mut self, b: Self) {
        self.cpu = (self.cpu + b.cpu).clamp(0., 100.);
        self.resident = self.resident.saturating_add(b.resident);
        self.private = self.private.saturating_add(b.private);
        self.io += b.io;
        self.handles = self.handles.saturating_add(b.handles);
        self.threads = self.threads.saturating_add(b.threads);
        if let Some(a) = b.gpu {
            self.gpu = Some((self.gpu.unwrap_or(0.) + a).clamp(0., 100.))
        }
    }
}
#[derive(Default, Clone, Debug)]
pub struct Task {
    pub id: Identity,
    pub parent: u32,
    pub name: String,
    pub path: Option<PathBuf>,
    pub window: Option<isize>,
    pub session: Option<u32>,
    pub class: Class,
    pub eco: Option<bool>,
    pub usage: Usage,
    pub cpu_time: u64,
    pub counters: Bandwidth,
    pub trend: Option<Trend>,
}
impl Task {
    pub fn app_name(&self) -> &str {
        let n = &self.name;
        if n.get(n.len().saturating_sub(4)..)
            .is_some_and(|s| s.eq_ignore_ascii_case(".exe"))
        {
            &n[..n.len() - 4]
        } else {
            n
        }
    }
    pub fn key(&self) -> String {
        match &self.path {
            Some(p) => p.to_string_lossy().to_lowercase(),
            None => format!(
                "{}:{}",
                self.name.to_lowercase(),
                self.session.unwrap_or_default()
            ),
        }
    }
    pub fn system(&self) -> bool {
        self.id.pid <= 4 || self.session == Some(0)
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Trend {
    pub seconds: u64,
    pub bytes: u64,
    pub handles: u32,
}
#[derive(Default, Clone, Debug, Serialize, Deserialize)]
pub struct Ram {
    pub physical: u64,
    pub used: u64,
    pub available: u64,
    pub swap: u64,
    pub swapped: u64,
    pub cache: u64,
    pub commit: u64,
    pub limit: u64,
    pub peak: u64,
    pub paged: u64,
    pub fixed: u64,
}
impl Ram {
    pub fn percent(&self) -> f32 {
        percent(self.used, self.physical)
    }
}
#[derive(Default, Clone, Debug)]
pub struct Network {
    pub title: String,
    pub speed: Bandwidth,
    pub cumulative: Bandwidth,
    pub errors: u64,
    pub addresses: Vec<String>,
    pub capacity: u64,
}
#[derive(Default, Clone, Debug)]
pub struct Volume {
    pub mount: PathBuf,
    pub label: String,
    pub kind: String,
    pub format: String,
    pub size: u64,
    pub available: u64,
    pub removable: bool,
    pub speed: Bandwidth,
    pub cumulative: Bandwidth,
}
#[derive(Default, Clone, Debug)]
pub struct Cpu {
    pub brand: String,
    pub logical: Vec<f32>,
    pub mhz: Vec<u64>,
    pub physical: usize,
}
impl Cpu {
    pub fn frequency(&self) -> u64 {
        let n = self.mhz.iter().filter(|&&v| v > 0).count() as u64;
        if n == 0 {
            0
        } else {
            self.mhz.iter().sum::<u64>() / n
        }
    }
}
#[derive(Default, Clone, Debug)]
pub struct Snapshot {
    pub time: i64,
    pub uptime: u64,
    pub metrics: Metrics,
    pub battery: Option<u8>,
    pub cpu: Cpu,
    pub memory: Ram,
    pub tasks: Vec<Task>,
    pub net: Vec<Network>,
    pub drives: Vec<Volume>,
    pub engines: Vec<(String, f32)>,
    pub gpu_memory: HashMap<String, desktop_kit::gpu::Memory>,
    pub video_clients: HashMap<u32, desktop_kit::gpu::Memory>,
    pub errors: Vec<String>,
    pub total_threads: u32,
    pub total_handles: u32,
    pub cycle_ms: u32,
}
impl Snapshot {
    pub fn by_pid(&self) -> HashMap<u32, &Task> {
        self.tasks.iter().map(|p| (p.id.pid, p)).collect()
    }
    pub fn task(&self, id: Identity) -> Option<&Task> {
        self.tasks.iter().find(|p| p.id == id)
    }
    pub fn pid(&self, pid: u32) -> Option<&Task> {
        self.tasks.iter().find(|p| p.id.pid == pid)
    }
}
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Metrics {
    pub cpu: f32,
    pub memory: f32,
    pub disk: Bandwidth,
    pub network: Bandwidth,
    pub gpu: Option<f32>,
    pub busy: Option<f32>,
    pub power: Option<f32>,
    pub degrees: Option<f32>,
}
#[derive(Default, Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
pub enum Metric {
    #[default]
    Cpu,
    Memory,
    Disk,
    Network,
    Gpu,
}
impl Metric {
    pub const ALL: [Self; 5] = [
        Self::Cpu,
        Self::Memory,
        Self::Disk,
        Self::Network,
        Self::Gpu,
    ];
    pub const fn label(self) -> &'static str {
        match self {
            Self::Cpu => "CPU",
            Self::Memory => "内存",
            Self::Disk => "磁盘",
            Self::Network => "网络",
            Self::Gpu => "GPU",
        }
    }
    pub fn read(self, m: &Metrics) -> Option<f32> {
        match self {
            Self::Cpu => Some(m.cpu),
            Self::Memory => Some(m.memory),
            Self::Disk => Some(m.disk.total() as f32),
            Self::Network => Some(m.network.total() as f32),
            Self::Gpu => m.gpu,
        }
    }
    pub fn describe(self, m: &Metrics) -> String {
        match self {
            Self::Disk => rate(m.disk.total()),
            Self::Network => rate(m.network.total()),
            _ => ratio(self.read(m)),
        }
    }
    pub fn percent(self) -> bool {
        !matches!(self, Self::Disk | Self::Network)
    }
}
pub fn percent(value: u64, base: u64) -> f32 {
    if base == 0 {
        0.
    } else {
        (value as f64 * 100. / base as f64).clamp(0., 100.) as f32
    }
}
pub fn ratio(v: Option<f32>) -> String {
    v.filter(|n| n.is_finite())
        .map(|v| format!("{:.1}%", v.clamp(0., 100.)))
        .unwrap_or_else(|| "—".into())
}
pub fn bytes(n: u64) -> String {
    if n < 1024 {
        return format!("{n} B");
    }
    let mut v = n as f64;
    for label in ["KB", "MB", "GB", "TB", "PB", "EB"] {
        v /= 1024.;
        if v < 1024. || label == "EB" {
            return if v >= 100. {
                format!("{v:.0} {label}")
            } else {
                format!("{v:.1} {label}")
            };
        }
    }
    unreachable!()
}
pub fn rate(speed: u64) -> String {
    format!("{}/s", bytes(speed))
}
pub fn elapsed(n: u64) -> String {
    if n >= 86400 {
        format!(
            "{} 天 {:02}:{:02}:{:02}",
            n / 86400,
            n / 3600 % 24,
            n / 60 % 60,
            n % 60
        )
    } else {
        format!("{:02}:{:02}:{:02}", n / 3600, n / 60 % 60, n % 60)
    }
}
pub fn timestamp(seconds: i64, format: &str) -> String {
    chrono::DateTime::from_timestamp(seconds, 0)
        .map(|v| v.with_timezone(&chrono::Local).format(format).to_string())
        .unwrap_or_else(|| "—".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn checked_rates_and_clock() {
        let data = Bandwidth {
            input: 5,
            output: 6,
        };
        assert_eq!(
            data.speed(
                Bandwidth {
                    input: 9,
                    output: 1
                },
                0.5
            ),
            Bandwidth {
                input: 0,
                output: 10
            }
        );
        assert_eq!(data.speed(Default::default(), 0.), Bandwidth::default());
        assert_eq!(
            Identity {
                pid: 1,
                created: 116444736010000000
            }
            .time(),
            Some(1)
        );
        assert_eq!(Identity::default().time(), None);
        assert_eq!(ratio(None), "—");
        assert_eq!(ratio(Some(f32::NAN)), "—");
        assert_eq!(elapsed(90061), "1 天 01:01:01");
        assert_eq!(bytes(u64::MAX), "16.0 EB");
    }
}
