//! Read GPU engine occupancy from Windows Performance Data Helper. One query
//! is kept warm per process. Sampling is requested by the views that display it.
use std::{collections::HashMap, sync::Mutex};
use windows::{
    Win32::System::Performance::*,
    core::{PCWSTR, w},
};

#[derive(Default, Debug)]
pub struct Load {
    pub total: f64,
    pub processes: HashMap<u32, f64>,
    pub engines: HashMap<String, f64>,
    pub adapters: HashMap<String, Memory>,
    pub clients: HashMap<u32, Memory>,
}
#[derive(Default, Clone, Copy, Debug)]
pub struct Memory {
    pub dedicated: Option<u64>,
    pub shared: Option<u64>,
}
impl Memory {
    fn push(&mut self, shared: bool, bytes: u64) {
        let bucket = if shared {
            &mut self.shared
        } else {
            &mut self.dedicated
        };
        *bucket = Some(bucket.unwrap_or_default().saturating_add(bytes))
    }
}
impl Load {
    fn vram(&mut self, key: &str, shared: bool, value: f64) {
        if !value.is_finite() || value < 0. {
            return;
        }
        if let Some(luid) = key
            .strip_prefix("luid_")
            .and_then(|k| k.split_once("_phys_").map(|(adapter, _)| adapter))
        {
            self.adapters
                .entry(luid.to_ascii_lowercase())
                .or_default()
                .push(shared, value as u64);
        } else if let Some(pid) = key
            .strip_prefix("pid_")
            .and_then(|k| k.split_once("_luid_"))
            .and_then(|(id, _)| id.parse::<u32>().ok())
        {
            self.clients
                .entry(pid)
                .or_default()
                .push(shared, value as u64)
        }
    }
    fn add(&mut self, name: &str, percent: f64) {
        let Some((owner, device)) = name
            .strip_prefix("pid_")
            .and_then(|s| s.split_once("_luid_"))
        else {
            return;
        };
        let Ok(pid) = owner.parse() else { return };
        if !percent.is_finite() || percent < 0. {
            return;
        }
        let engine = device.split('#').next().unwrap_or(device);
        let slot = self.engines.entry(engine.to_owned()).or_default();
        *slot = (*slot + percent).min(100.);
        self.total = self.total.max(*slot);
        let busy = self.processes.entry(pid).or_default();
        *busy = busy.max(percent.min(100.));
    }
}
#[derive(Default)]
struct Meter {
    query: PDH_HQUERY,
    engine: PDH_HCOUNTER,
    memory: [PDH_HCOUNTER; 4],
}
// The opaque PDH handles can be used by different worker threads in
// this process. All accesses, including drop, are serialized under QUERY.
unsafe impl Send for Meter {}
impl Drop for Meter {
    fn drop(&mut self) {
        if !self.query.0.is_null() {
            unsafe {
                PdhCloseQuery(self.query);
            }
        }
    }
}
impl Meter {
    fn open(details: bool) -> Option<Self> {
        let mut m = Meter::default();
        unsafe {
            if PdhOpenQueryW(PCWSTR::null(), 0, &mut m.query) != 0 {
                return None;
            }
            if PdhAddEnglishCounterW(
                m.query,
                w!(r"\GPU Engine(*)\Utilization Percentage"),
                0,
                &mut m.engine,
            ) != 0
            {
                return None;
            }
            if details {
                let counters = [
                    w!(r"\GPU Adapter Memory(*)\Dedicated Usage"),
                    w!(r"\GPU Adapter Memory(*)\Shared Usage"),
                    w!(r"\GPU Process Memory(*)\Dedicated Usage"),
                    w!(r"\GPU Process Memory(*)\Shared Usage"),
                ];
                for (handle, path) in m.memory.iter_mut().zip(counters) {
                    if PdhAddEnglishCounterW(m.query, path, 0, handle) != 0 {
                        *handle = PDH_HCOUNTER::default()
                    }
                }
            }
        }
        Some(m)
    }
    fn read(&mut self) -> Option<Load> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
        }
        let mut load = Load::default();
        Self::values(self.engine, |name, value| load.add(name, value))?;
        for (i, &counter) in self.memory.iter().enumerate() {
            if !counter.0.is_null() {
                let _ = Self::values(counter, |name, value| load.vram(name, i % 2 == 1, value));
            }
        }
        (!load.engines.is_empty()).then_some(load)
    }
    fn values(counter: PDH_HCOUNTER, mut push: impl FnMut(&str, f64)) -> Option<()> {
        unsafe {
            for _ in 0..3 {
                let (mut bytes, mut count) = (0, 0);
                if PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut bytes,
                    &mut count,
                    None,
                ) != PDH_MORE_DATA
                {
                    return None;
                }
                if bytes == 0 || bytes > 32 * 1024 * 1024 {
                    return None;
                }
                let entries = (bytes as usize).div_ceil(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
                let mut data = vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); entries];
                let rc = PdhGetFormattedCounterArrayW(
                    counter,
                    PDH_FMT_DOUBLE,
                    &mut bytes,
                    &mut count,
                    Some(data.as_mut_ptr()),
                );
                if rc == PDH_MORE_DATA {
                    continue;
                }
                if rc != 0 || count as usize > data.len() {
                    return None;
                }
                for row in &data[..count as usize] {
                    if row.szName.is_null()
                        || !matches!(
                            row.FmtValue.CStatus,
                            PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
                        )
                    {
                        continue;
                    }
                    if let Ok(instance) = row.szName.to_string() {
                        push(&instance, row.FmtValue.Anonymous.doubleValue);
                    }
                }
                return Some(());
            }
        }
        None
    }
}
pub fn sample() -> Option<Load> {
    static QUERY: Mutex<Option<Meter>> = Mutex::new(None);
    let mut guard = QUERY.lock().ok()?;
    if guard.is_none() {
        *guard = Meter::open(true);
    }
    guard.as_mut()?.read()
}
pub fn usage() -> Option<f64> {
    static LIGHT: Mutex<Option<Meter>> = Mutex::new(None);
    let mut guard = LIGHT.lock().ok()?;
    if guard.is_none() {
        *guard = Meter::open(false)
    }
    guard.as_mut()?.read().map(|v| v.total)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn independent_memory_totals() {
        let mut v = Load::default();
        v.vram("luid_A_B_phys_0", false, 888.);
        v.vram("pid_3_luid_A_B_phys_0", false, 444.);
        v.vram("pid_3_luid_A_B_phys_0", true, 33.);
        v.vram("pid_3_luid_X_D_phys_0", false, 100.);
        assert_eq!(v.adapters["a_b"].dedicated, Some(888));
        assert_eq!(v.adapters["a_b"].shared, None);
        assert_eq!(v.clients[&3].shared, Some(33));
        assert_eq!(v.clients[&3].dedicated, Some(544));
    }
    #[test]
    fn busiest_engine_across_clients_not_sum_across_devices() {
        let mut v = Load::default();
        v.add("pid_35_luid_0_0_phys_0_eng_0_engtype_3D", 40.);
        v.add("pid_43_luid_0_0_phys_0_eng_0_engtype_3D", 26.);
        v.add("pid_35_luid_0_0_phys_0_eng_1_engtype_Copy", 31.);
        assert_eq!(v.total, 66.);
        assert_eq!(v.processes[&35], 40.);
    }
    #[test]
    #[ignore = "requires GPU engine performance counters"]
    fn read_host() {
        let _ = sample();
        std::thread::sleep(std::time::Duration::from_millis(350));
        let v = sample().expect("No GPU performance counters");
        assert!((0.0..=100.).contains(&v.total));
        println!(
            "GPU total={:.1} engines={} clients={}",
            v.total,
            v.engines.len(),
            v.processes.len()
        );
    }
}
