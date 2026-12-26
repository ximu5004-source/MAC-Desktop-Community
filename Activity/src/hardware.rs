//! Use the built-in DXGI and storage providers. CPU package readings are
//! optional and require a local WMI sensor provider. Never infer watts from
//! utilization or report an ACPI thermal zone as a CPU temperature.
use crate::native::{value, wide};
use anyhow::{Result, ensure};
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Graphics::Dxgi::*,
        System::{Com::*, SystemInformation::*, Variant::*, Wmi::*},
    },
    core::{BSTR, PCWSTR},
};
#[derive(Default, Debug, Clone)]
pub struct Adapter {
    pub name: String,
    pub dedicated: u64,
    pub shared: u64,
    pub luid: String,
    pub software: bool,
}
impl Adapter {
    pub fn owns(&self, counter: &str) -> bool {
        // DXGI and the installed PDH provider can use different hex case.
        counter
            .split_once("_phys_")
            .is_some_and(|(key, _)| !key.is_empty() && key.eq_ignore_ascii_case(&self.luid))
    }
}
#[derive(Default, Debug, Clone)]
pub struct Physical {
    pub number: String,
    pub name: String,
    pub size: Option<u64>,
    pub kind: &'static str,
    pub health: &'static str,
    pub temp: Option<u64>,
    pub hours: Option<u64>,
    pub wear: Option<u64>,
    pub read_errors: Option<u64>,
    pub write_errors: Option<u64>,
}
#[derive(Default, Debug, Clone)]
pub struct Core {
    pub group: u16,
    pub logical: u8,
    pub core: u8,
    pub efficiency: u8,
}
#[derive(Default, Debug, Clone)]
pub struct Devices {
    pub adapters: Vec<Adapter>,
    pub drives: Vec<Physical>,
    pub cores: Vec<Core>,
    pub memory: Vec<(u64, u64)>,
    pub warnings: Vec<String>,
}
#[derive(Default, Debug, Clone, Copy)]
pub struct Thermal {
    pub degrees: Option<f32>,
    pub watts: Option<f32>,
}
fn adapters() -> Result<Vec<Adapter>> {
    let mut list = Vec::new();
    let dxgi: IDXGIFactory1 = unsafe { CreateDXGIFactory1() }?;
    for i in 0..64 {
        let Ok(device) = (unsafe { dxgi.EnumAdapters1(i) }) else {
            break;
        };
        let info = unsafe { device.GetDesc1() }?;
        list.push(Adapter {
            software: info.Flags & DXGI_ADAPTER_FLAG_SOFTWARE.0 as u32 != 0,
            name: value(&info.Description),
            dedicated: info.DedicatedVideoMemory as u64,
            shared: info.SharedSystemMemory as u64,
            luid: format!(
                "0x{:08x}_0x{:08x}",
                info.AdapterLuid.HighPart, info.AdapterLuid.LowPart
            ),
        })
    }
    Ok(list)
}
fn cores() -> Vec<Core> {
    let mut bytes = 0;
    unsafe {
        let _ = GetSystemCpuSetInformation(None, 0, &mut bytes, None, None);
    }
    let mut out = Vec::new();
    if bytes == 0 || bytes > 1024 * 1024 {
        return out;
    }
    let mut data = vec![0u64; (bytes as usize).div_ceil(8)];
    let first = data.as_mut_ptr().cast::<u8>();
    if !unsafe { GetSystemCpuSetInformation(Some(first.cast()), bytes, &mut bytes, None, None) }
        .as_bool()
    {
        return out;
    }
    let mut cursor = 0;
    let size = size_of::<SYSTEM_CPU_SET_INFORMATION>();
    while cursor + size <= (bytes as usize).min(data.len() * 8) {
        let r = unsafe {
            first
                .add(cursor)
                .cast::<SYSTEM_CPU_SET_INFORMATION>()
                .read_unaligned()
        };
        if r.Size < size as u32 {
            break;
        }
        if r.Type == CpuSetInformation {
            let details = unsafe { r.Anonymous.CpuSet };
            out.push(Core {
                group: details.Group,
                logical: details.LogicalProcessorIndex,
                core: details.CoreIndex,
                efficiency: details.EfficiencyClass,
            })
        }
        cursor += r.Size as usize
    }
    out.sort_by_key(|c| (c.group, c.logical));
    out
}
struct Com;
impl Com {
    fn start() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self)
    }
}
impl Drop for Com {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}
struct Provider(IWbemServices);
struct Item(IWbemClassObject);
impl Item {
    fn field(&self, key: &str) -> Option<VARIANT> {
        let mut v = VARIANT::default();
        unsafe {
            self.0
                .Get(PCWSTR(wide(key).as_ptr()), 0, &mut v, None, None)
        }
        .ok()?;
        match unsafe { v.Anonymous.Anonymous.vt } {
            VT_EMPTY | VT_NULL => None,
            _ => Some(v),
        }
    }
    fn number(&self, key: &str) -> Option<u64> {
        unsafe { VariantToUInt64(&self.field(key)?) }.ok()
    }
    fn float(&self, key: &str) -> Option<f32> {
        unsafe { VariantToDouble(&self.field(key)?) }
            .ok()
            .filter(|v| v.is_finite())
            .map(|v| v as f32)
    }
    fn text(&self, key: &str) -> Option<String> {
        let mut buf = [0u16; 1024];
        unsafe { VariantToString(&self.field(key)?, &mut buf) }.ok()?;
        Some(value(&buf).trim().to_owned())
    }
}
impl Provider {
    fn open(space: &str) -> Result<Self> {
        let locator: IWbemLocator =
            unsafe { CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER) }?;
        let null = BSTR::new();
        let svc = unsafe {
            locator.ConnectServer(
                &BSTR::from(space),
                &null,
                &null,
                &null,
                WBEM_FLAG_CONNECT_USE_MAX_WAIT.0,
                &null,
                None,
            )
        }?;
        // Local NT authentication with impersonation, no supplied credentials.
        unsafe {
            CoSetProxyBlanket(
                &svc,
                10,
                0,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
        }?;
        Ok(Self(svc))
    }
    fn query(&self, sql: &str) -> Result<Vec<Item>> {
        let result = unsafe {
            self.0.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(sql),
                WBEM_FLAG_RETURN_IMMEDIATELY | WBEM_FLAG_FORWARD_ONLY,
                None,
            )
        }?;
        let start = Instant::now();
        let mut rows = Vec::new();
        for _ in 0..1024 {
            let mut n = 0;
            let mut item = [None];
            let status = unsafe { result.Next(900, &mut item, &mut n) };
            status.ok()?;
            ensure!(
                status.0 != WBEM_S_TIMEDOUT.0 && start.elapsed() < Duration::from_secs(4),
                "设备读取超时"
            );
            if n == 0 {
                break;
            }
            if let Some(c) = item[0].take() {
                rows.push(Item(c))
            }
        }
        Ok(rows)
    }
}
fn storage(dev: &mut Devices) -> Result<()> {
    let p = Provider::open(r"ROOT\Microsoft\Windows\Storage")?;
    let rows =
        p.query("SELECT DeviceId,FriendlyName,Size,HealthStatus,MediaType FROM MSFT_PhysicalDisk")?;
    let extra=p.query("SELECT DeviceId,Temperature,PowerOnHours,Wear,ReadErrorsTotal,WriteErrorsTotal FROM MSFT_StorageReliabilityCounter");
    if let Err(ref error) = extra {
        let message = match error
            .downcast_ref::<windows::core::Error>()
            .map(|e| e.code().0 as u32)
        {
            Some(0x80070005 | 0x80041003) => "当前权限无法读取磁盘温度与寿命".into(),
            Some(0x80041010 | 0x8004100e | 0x8004100c) => "此设备未提供磁盘可靠性计数器".into(),
            _ => format!("磁盘可靠性 · {error}"),
        };
        dev.warnings.push(message)
    }
    let counters: HashMap<_, _> = extra
        .unwrap_or_default()
        .into_iter()
        .filter_map(|r| Some((r.text("DeviceId")?, r)))
        .collect();
    for row in rows {
        let number = row.text("DeviceId").unwrap_or_default();
        let get = |name| counters.get(&number)?.number(name);
        dev.drives.push(Physical {
            name: row
                .text("FriendlyName")
                .unwrap_or_else(|| format!("物理磁盘 {number}")),
            size: row.number("Size"),
            kind: match row.number("MediaType") {
                Some(3) => "HDD",
                Some(4) => "SSD",
                Some(5) => "持久内存",
                _ => "磁盘",
            },
            health: match row.number("HealthStatus") {
                Some(0) => "正常",
                Some(1) => "需留意",
                Some(2) => "异常",
                _ => "未知",
            },
            temp: get("Temperature").filter(|v| *v > 0 && *v <= 150),
            hours: get("PowerOnHours"),
            wear: get("Wear").filter(|v| *v <= 100),
            read_errors: get("ReadErrorsTotal"),
            write_errors: get("WriteErrorsTotal"),
            number,
        })
    }
    dev.drives.sort_by_key(|s| s.number.parse::<u32>().ok());
    Ok(())
}
impl Devices {
    pub fn read() -> Self {
        let mut dev = Self {
            cores: cores(),
            ..Default::default()
        };
        match adapters() {
            Ok(rows) => dev.adapters = rows,
            Err(e) => dev.warnings.push(format!("图形适配器 · {e}")),
        }
        let Ok(_apt) = Com::start() else {
            dev.warnings.push("无法初始化本地传感器".into());
            return dev;
        };
        if let Ok(rows) = Provider::open(r"ROOT\CIMV2").and_then(|p| {
            p.query("SELECT Capacity, ConfiguredClockSpeed FROM Win32_PhysicalMemory")
        }) {
            dev.memory = rows
                .iter()
                .filter_map(|r| {
                    Some((
                        r.number("Capacity")?,
                        r.number("ConfiguredClockSpeed").unwrap_or_default(),
                    ))
                })
                .collect()
        }
        if let Err(e) = storage(&mut dev) {
            dev.warnings.push(format!("磁盘健康 · {e}"))
        }
        dev
    }
}
/// Read on a separate, low frequency worker. Do not load kernel drivers.
pub fn sensors() -> Thermal {
    let mut result = Thermal::default();
    let Ok(_apt) = Com::start() else {
        return result;
    };
    for provider in [r"ROOT\LibreHardwareMonitor", r"ROOT\OpenHardwareMonitor"] {
        let Ok(p) = Provider::open(provider) else {
            continue;
        };
        let Ok(rows)=p.query("SELECT Name,SensorType,Value FROM Sensor WHERE SensorType='Temperature' OR SensorType='Power'")else{continue};
        for row in rows {
            let Some(name) = row.text("Name") else {
                continue;
            };
            if !matches!(
                name.as_str(),
                "CPU Package"
                    | "CPU Package Power"
                    | "CPU Package Temperature"
                    | "CPU (Tctl/Tdie)"
                    | "CPU Cores (max)"
            ) {
                continue;
            }
            let Some(n) = row.float("Value") else {
                continue;
            };
            match row.text("SensorType").as_deref() {
                Some("Temperature") if (0.1..=150.).contains(&n) => {
                    result.degrees = Some(result.degrees.unwrap_or_default().max(n))
                }
                Some("Power") if (0.0..=2500.).contains(&n) => result.watts = Some(n),
                _ => (),
            }
        }
        if result.degrees.is_some() || result.watts.is_some() {
            break;
        }
    }
    result
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads only local, already present hardware providers"]
    fn live_devices() {
        let start = Instant::now();
        let d = Devices::read();
        let th = sensors();
        eprintln!(
            "adapters={} cores={} modules={} physical={} drive_sensor={} cpu_temp={} watts={} duration={:?} errors={}",
            d.adapters.len(),
            d.cores.len(),
            d.memory.len(),
            d.drives.len(),
            d.drives.iter().filter(|v| v.temp.is_some()).count(),
            th.degrees.is_some(),
            th.watts.is_some(),
            start.elapsed(),
            d.warnings.len()
        );
        if !d.warnings.is_empty() {
            eprintln!("{:?}", d.warnings)
        }
        assert!(!d.cores.is_empty());
        assert!(!d.adapters.is_empty() || !d.memory.is_empty());
    }
}
