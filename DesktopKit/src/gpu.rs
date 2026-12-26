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
}
impl Load {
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
}
// The two opaque PDH handles can be used by different worker threads in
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
    fn open() -> Option<Self> {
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
        }
        Some(m)
    }
    fn read(&mut self) -> Option<Load> {
        unsafe {
            if PdhCollectQueryData(self.query) != 0 {
                return None;
            }
            for _ in 0..3 {
                let (mut bytes, mut count) = (0, 0);
                if PdhGetFormattedCounterArrayW(
                    self.engine,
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
                    self.engine,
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
                let mut load = Load::default();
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
                        load.add(&instance, row.FmtValue.Anonymous.doubleValue);
                    }
                }
                return (!load.engines.is_empty()).then_some(load);
            }
        }
        None
    }
}
pub fn sample() -> Option<Load> {
    static QUERY: Mutex<Option<Meter>> = Mutex::new(None);
    let mut guard = QUERY.lock().ok()?;
    if guard.is_none() {
        *guard = Meter::open();
    }
    guard.as_mut()?.read()
}
pub fn usage() -> Option<f64> {
    sample().map(|v| v.total)
}

#[cfg(test)]
mod tests {
    use super::*;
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
