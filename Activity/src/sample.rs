//! A single collector owns deltas for the lifetime of a session. No rate is
//! derived by subtracting unrelated samples after a PID or adapter is reused.
use crate::*;
use desktop_kit::gpu;
use std::{
    collections::{HashMap, VecDeque},
    time::{Duration, Instant},
};
use sysinfo::{DiskRefreshKind, Disks, Networks, System};

#[derive(Clone, Copy)]
struct Mark {
    at: Instant,
    commit: u64,
    handles: u32,
}
#[derive(Default)]
struct Pattern(VecDeque<Mark>);
impl Pattern {
    fn update(&mut self, now: Instant, task: &Task) -> Option<Trend> {
        if self
            .0
            .back()
            .is_none_or(|p| now.saturating_duration_since(p.at) >= Duration::from_secs(30))
        {
            self.0.push_back(Mark {
                at: now,
                commit: task.usage.private,
                handles: task.usage.handles,
            });
            while self.0.len() > 11 {
                self.0.pop_front();
            }
        }
        if self.0.len() < 7 {
            return None;
        }
        let first = self.0.front()?;
        let last = self.0.back()?;
        let seconds = last.at.saturating_duration_since(first.at).as_secs();
        if !(180..=420).contains(&seconds) {
            return None;
        }
        let mut mem = 0;
        let mut handles = 0;
        for (prev, current) in self.0.iter().zip(self.0.iter().skip(1)) {
            mem += usize::from(current.commit > prev.commit + 512 * 1024);
            handles += usize::from(current.handles > prev.handles + 2)
        }
        let rising = |n: usize| n * 5 >= (self.0.len() - 1) * 4;
        let bytes = if rising(mem) {
            last.commit.saturating_sub(first.commit)
        } else {
            0
        };
        let added = if rising(handles) {
            last.handles.saturating_sub(first.handles)
        } else {
            0
        };
        (bytes >= 96 * 1024 * 1024 || added >= 300).then_some(Trend {
            seconds,
            bytes,
            handles: added,
        })
    }
}
fn name(s: &std::ffi::OsStr) -> String {
    s.to_string_lossy().into_owned()
}
fn pct(v: f32) -> f32 {
    if v.is_finite() { v.clamp(0., 100.) } else { 0. }
}
fn cpu(now: u64, last: u64, dt: f64, n: usize) -> f32 {
    if n == 0 || dt <= 0.001 {
        return 0.;
    }
    pct((now.saturating_sub(last) as f64 / 100_000. / (n as f64 * dt)) as f32)
}

pub struct Collector {
    machine: System,
    disks: Disks,
    net: Networks,
    physical: usize,
    last: Option<Instant>,
    enumerated: Option<Instant>,
    counters: HashMap<Identity, (u64, Bandwidth)>,
    usage: HashMap<String, Bandwidth>,
    growth: HashMap<Identity, Pattern>,
}
impl Default for Collector {
    fn default() -> Self {
        Self {
            machine: System::new(),
            disks: Disks::new(),
            net: Networks::new(),
            physical: System::physical_core_count().unwrap_or(0),
            last: None,
            enumerated: None,
            counters: Default::default(),
            usage: Default::default(),
            growth: Default::default(),
        }
    }
}
impl Collector {
    pub fn refresh(&mut self) {
        self.enumerated = None
    }
    pub fn read(&mut self) -> Snapshot {
        let start = Instant::now();
        let seconds = self
            .last
            .replace(start)
            .map_or(0., |t| start.saturating_duration_since(t).as_secs_f64());
        let mut next = Snapshot {
            time: chrono::Local::now().timestamp(),
            uptime: System::uptime(),
            ..Default::default()
        };
        let enumerate = self
            .enumerated
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(30));
        self.machine.refresh_memory();
        self.machine.refresh_cpu_all();
        let m = &self.machine;
        next.cpu.physical = self.physical;
        next.cpu.brand = m
            .cpus()
            .first()
            .map_or_else(String::new, |c| c.brand().trim().to_owned());
        next.cpu.logical = m.cpus().iter().map(|c| pct(c.cpu_usage())).collect();
        next.cpu.mhz = m.cpus().iter().map(|c| c.frequency()).collect();
        next.memory = Ram {
            physical: m.total_memory(),
            used: m.used_memory(),
            available: m.available_memory(),
            swap: m.total_swap(),
            swapped: m.used_swap(),
            ..Default::default()
        };
        native::performance(&mut next);
        use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
        let mut ps = SYSTEM_POWER_STATUS::default();
        if unsafe { GetSystemPowerStatus(&mut ps) }.is_ok()
            && ps.BatteryFlag & 128 == 0
            && ps.BatteryLifePercent <= 100
        {
            next.battery = Some(ps.BatteryLifePercent)
        }
        next.metrics.cpu = pct(m.global_cpu_usage());
        next.metrics.memory = next.memory.percent();
        if enumerate {
            self.enumerated = Some(start);
            self.disks.refresh(true);
        } else {
            for disk in self.disks.list_mut() {
                disk.refresh_specifics(DiskRefreshKind::nothing().with_io_usage().with_storage());
            }
        }
        self.net.refresh(true);
        let mut live = HashMap::new();
        let mut rate = |key: String, bytes: Bandwidth| {
            let speed = self
                .usage
                .get(&key)
                .map_or_else(Bandwidth::default, |last| bytes.speed(*last, seconds));
            live.insert(key, bytes);
            speed
        };
        for d in self.disks.list() {
            let total = d.usage();
            let cumulative = Bandwidth {
                input: total.total_read_bytes,
                output: total.total_written_bytes,
            };
            let speed = rate(
                format!("d:{}:{}", d.mount_point().display(), name(d.name())),
                cumulative,
            );
            next.metrics.disk += speed;
            let kind = match d.kind() {
                sysinfo::DiskKind::SSD => "固态硬盘",
                sysinfo::DiskKind::HDD => "机械硬盘",
                _ => "存储卷",
            };
            next.drives.push(Volume {
                mount: d.mount_point().into(),
                label: name(d.name()),
                kind: kind.into(),
                format: name(d.file_system()),
                size: d.total_space(),
                available: d.available_space(),
                removable: d.is_removable(),
                speed,
                cumulative,
            });
        }
        next.drives.sort_by(|a, b| a.mount.cmp(&b.mount));
        for (title, d) in self.net.list() {
            let cumulative = Bandwidth {
                input: d.total_received(),
                output: d.total_transmitted(),
            };
            let speed = rate(format!("n:{title}:{}", d.mac_address()), cumulative);
            next.metrics.network += speed;
            next.net.push(Network {
                title: title.to_string(),
                speed,
                cumulative,
                errors: d
                    .total_errors_on_received()
                    .saturating_add(d.total_errors_on_transmitted()),
                addresses: d.ip_networks().iter().map(|n| n.to_string()).collect(),
                capacity: 0,
            })
        }
        next.net.sort_by(|a, b| {
            b.cumulative
                .total()
                .cmp(&a.cumulative.total())
                .then_with(|| a.title.cmp(&b.title))
        });
        self.usage = live;
        let graphics = gpu::sample();
        if let Some(g) = &graphics {
            next.metrics.gpu = Some(pct(g.total as f32));
            next.gpu_memory = g.adapters.clone();
            next.video_clients = g.clients.clone();
            next.engines = g
                .engines
                .iter()
                .map(|(id, load)| (id.to_owned(), pct(*load as f32)))
                .collect();
            next.engines.sort_by(|a, b| {
                engine_index(&a.0)
                    .cmp(&engine_index(&b.0))
                    .then_with(|| a.0.cmp(&b.0))
            })
        }
        let mut updates = HashMap::with_capacity(self.counters.len());
        match native::tasks() {
            Ok(mut tasks) => {
                for p in &mut tasks {
                    if !p.id.can_address() {
                        continue;
                    }
                    if let Some((ticks, bytes)) = self.counters.get(&p.id) {
                        p.usage.cpu = cpu(p.cpu_time, *ticks, seconds, next.cpu.logical.len());
                        p.usage.io = p.counters.speed(*bytes, seconds);
                    }
                    p.usage.gpu = graphics
                        .as_ref()
                        .map(|g| pct(g.processes.get(&p.id.pid).copied().unwrap_or(0.) as f32));
                    p.trend = self.growth.entry(p.id).or_default().update(start, p);
                    updates.insert(p.id, (p.cpu_time, p.counters));
                }
                next.tasks = tasks;
                self.growth.retain(|id, _| updates.contains_key(id));
            }
            Err(e) => next.errors.push(format!("{e:#}")),
        }
        self.counters = updates;
        next.cycle_ms = start.elapsed().as_millis().min(u32::MAX as u128) as u32;
        next
    }
}
fn engine_index(counter: &str) -> (&str, u32) {
    let Some((adapter, rest)) = counter.split_once("_eng_") else {
        return (counter, 0);
    };
    let n = rest
        .split('_')
        .next()
        .and_then(|s| s.parse().ok())
        .unwrap_or(u32::MAX);
    (adapter, n)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn normalized_per_core_utilization_and_counter_reset() {
        assert_eq!(cpu(5000000, 0, 1., 4), 12.5);
        assert_eq!(cpu(0, 5000000, 1., 4), 0.);
        assert_eq!(cpu(100000000, 0, 1., 2), 100.);
        assert_eq!(cpu(100, 0, 0., 2), 0.);
    }
    #[test]
    fn sustained_growth_requires_time_and_repeated_increases() {
        let start = Instant::now();
        for growing in [true, false] {
            let mut watch = Pattern::default();
            let mut p = Task::default();
            let mut trend = None;
            for i in 0..7 {
                p.usage.private = if growing || i == 6 {
                    (i + 1) * 20 * 1024 * 1024
                } else {
                    10
                };
                trend = watch.update(start + Duration::from_secs(i * 30), &p);
                if i < 6 {
                    assert_eq!(trend, None)
                }
            }
            assert_eq!(trend.is_some(), growing)
        }
    }
    #[test]
    fn adapter_keys_and_natural_engine_order() {
        let adapter = crate::hardware::Adapter {
            luid: "0x00000000_0x0000da7f".into(),
            ..Default::default()
        };
        let a = "0x00000000_0x0000DA7F_phys_0_eng_2_engtype_3D";
        let b = "0x00000000_0x0000DA7F_phys_0_eng_10_engtype_Copy";
        assert!(adapter.owns(a) && adapter.owns(b));
        assert!(!adapter.owns("0x00000000_0x0000DA7F1_phys_0_eng_1"));
        assert!(engine_index(a) < engine_index(b));
    }
    #[test]
    #[ignore = "collects local performance counters, reports counts but no process labels"]
    fn live_sample() {
        let mut poll = Collector::default();
        let mut times = Vec::new();
        let me = native::identity(std::process::id()).unwrap();
        for i in 0..14 {
            let snapshot = poll.read();
            times.push(snapshot.cycle_ms);
            let task = snapshot.task(me).unwrap();
            assert!(task.usage.resident > 0 && task.usage.threads > 0);
            assert!(!snapshot.cpu.logical.is_empty() && snapshot.memory.physical > 0);
            assert!(snapshot.total_handles > 0 && snapshot.total_threads > 0);
            if i == 13 {
                eprintln!(
                    "rows={} handles={} cores={} ram_gb={} devices={} interfaces={} engines={} own_threads={} own_kib={} ms={times:?}",
                    snapshot.tasks.len(),
                    snapshot.total_handles,
                    snapshot.cpu.logical.len(),
                    snapshot.memory.physical >> 30,
                    snapshot.drives.len(),
                    snapshot.net.len(),
                    snapshot.engines.len(),
                    task.usage.threads,
                    task.usage.resident >> 10
                )
            }
            std::thread::sleep(Duration::from_millis(360));
        }
    }
}
