//! Service Control Manager. Open with minimum access for each operation and
//! re-evaluate the selected state immediately before a confirmed change.
use crate::native::wide;
use anyhow::{Context as _, Result, bail, ensure};
use std::time::{Duration, Instant};
use windows::{
    Win32::{Foundation::ERROR_MORE_DATA, System::Services::*},
    core::PCWSTR,
};
struct ServiceHandle(SC_HANDLE);
impl Drop for ServiceHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseServiceHandle(self.0) };
    }
}
fn manager(rights: u32) -> Result<ServiceHandle> {
    Ok(ServiceHandle(
        unsafe { OpenSCManagerW(None, None, rights) }.context("无法访问本机服务")?,
    ))
}
fn open(m: &ServiceHandle, key: &str, rights: u32) -> Result<ServiceHandle> {
    ensure!(!key.is_empty() && !key.contains('\0'), "服务标识无效");
    let name = wide(key);
    Ok(ServiceHandle(
        unsafe { OpenServiceW(m.0, PCWSTR(name.as_ptr()), rights) }
            .context("无法打开此服务，请检查权限或刷新列表")?,
    ))
}
/// Byte buffer aligned for pointers in variable-size SCM records.
struct Buffer(Vec<usize>);
impl Buffer {
    fn new(bytes: usize) -> Self {
        Self(vec![0; bytes.div_ceil(size_of::<usize>())])
    }
    fn bytes(&mut self) -> &mut [u8] {
        unsafe {
            std::slice::from_raw_parts_mut(
                self.0.as_mut_ptr().cast(),
                self.0.len() * size_of::<usize>(),
            )
        }
    }
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Startup {
    Auto,
    Delayed,
    Manual,
    Disabled,
    #[default]
    Unavailable,
}
impl Startup {
    pub const ALL: [Self; 4] = [Self::Auto, Self::Delayed, Self::Manual, Self::Disabled];
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "自动",
            Self::Delayed => "延迟启动",
            Self::Manual => "手动",
            Self::Disabled => "已禁用",
            Self::Unavailable => "—",
        }
    }
}
#[derive(Clone, Debug, Default)]
pub struct Service {
    pub key: String,
    pub name: String,
    pub description: String,
    pub pid: u32,
    pub state: u32,
    pub startup: Startup,
    pub stoppable: bool,
}
impl Service {
    pub fn label(&self) -> &'static str {
        match self.state {
            1 => "已停止",
            2 => "启动中",
            3 => "停止中",
            4 => "运行中",
            5 => "恢复中",
            6 => "暂停中",
            7 => "已暂停",
            _ => "未知",
        }
    }
    pub fn running(&self) -> bool {
        self.state == SERVICE_RUNNING.0
    }
    pub fn contains(&self, q: &str) -> bool {
        q.is_empty()
            || self.key.to_lowercase().contains(q)
            || self.name.to_lowercase().contains(q)
            || self.description.to_lowercase().contains(q)
            || (self.pid > 0 && self.pid.to_string().contains(q))
    }
    pub fn permits(&self, change: Change) -> bool {
        match change {
            Change::Start => self.state == 1 && self.startup != Startup::Disabled,
            Change::Stop => self.stoppable && (self.state == 4 || self.state == 7),
            Change::Restart => self.permits(Change::Stop) && self.startup != Startup::Disabled,
            Change::Configure(mode) => {
                self.startup != Startup::Unavailable
                    && self.startup != mode
                    && mode != Startup::Unavailable
            }
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    Start,
    Stop,
    Restart,
    Configure(Startup),
}
impl Change {
    pub fn label(self) -> &'static str {
        match self {
            Self::Start => "启动",
            Self::Stop => "停止",
            Self::Restart => "重新启动",
            Self::Configure(next) => next.label(),
        }
    }
    fn rights(self) -> u32 {
        (match self {
            Self::Start => SERVICE_START,
            Self::Stop => SERVICE_STOP,
            Self::Restart => SERVICE_START | SERVICE_STOP,
            Self::Configure(_) => SERVICE_CHANGE_CONFIG | SERVICE_QUERY_CONFIG,
        }) | SERVICE_QUERY_STATUS
    }
}
fn config(h: SC_HANDLE, b: &mut Buffer) -> Result<Startup> {
    let mut size = 0;
    let data = b.bytes();
    let out = data.as_mut_ptr().cast::<QUERY_SERVICE_CONFIGW>();
    unsafe { QueryServiceConfigW(h, Some(out), data.len() as u32, &mut size)? }
    match unsafe { (*out).dwStartType } {
        SERVICE_AUTO_START => {
            unsafe {
                QueryServiceConfig2W(
                    h,
                    SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                    Some(data),
                    &mut size,
                )?
            }
            let flag = unsafe {
                (*data.as_ptr().cast::<SERVICE_DELAYED_AUTO_START_INFO>()).fDelayedAutostart
            };
            Ok(if flag.as_bool() {
                Startup::Delayed
            } else {
                Startup::Auto
            })
        }
        SERVICE_DEMAND_START => Ok(Startup::Manual),
        SERVICE_DISABLED => Ok(Startup::Disabled),
        _ => Ok(Startup::Unavailable),
    }
}
fn description(h: SC_HANDLE, b: &mut Buffer) -> Result<String> {
    let mut size = 0;
    unsafe { QueryServiceConfig2W(h, SERVICE_CONFIG_DESCRIPTION, Some(b.bytes()), &mut size)? }
    let p = unsafe { (*b.0.as_ptr().cast::<SERVICE_DESCRIPTIONW>()).lpDescription };
    if p.is_null() {
        return Ok(String::new());
    }
    Ok(unsafe { p.to_string() }
        .unwrap_or_default()
        .replace(['\r', '\n'], " "))
}
pub fn list() -> Result<Vec<Service>> {
    let manager = manager(SC_MANAGER_CONNECT | SC_MANAGER_ENUMERATE_SERVICE)?;
    let mut table = Buffer::new(256 * 1024);
    let mut temp = Buffer::new(8192);
    let mut out = Vec::new();
    let mut cursor = 0;
    loop {
        let mut count = 0;
        let mut need = 0;
        let old = cursor;
        let res = unsafe {
            EnumServicesStatusExW(
                manager.0,
                SC_ENUM_PROCESS_INFO,
                SERVICE_WIN32,
                SERVICE_STATE_ALL,
                Some(table.bytes()),
                &mut need,
                &mut count,
                Some(&mut cursor),
                None,
            )
        };
        if let Err(ref e) = res {
            if e.code() != ERROR_MORE_DATA.to_hresult() {
                return Err(e.clone().into());
            }
            ensure!(cursor != old && count > 0, "无法继续读取服务列表")
        }
        ensure!(
            count as usize <= table.bytes().len() / size_of::<ENUM_SERVICE_STATUS_PROCESSW>(),
            "服务列表不完整"
        );
        let records = unsafe {
            std::slice::from_raw_parts(
                table.0.as_ptr().cast::<ENUM_SERVICE_STATUS_PROCESSW>(),
                count as usize,
            )
        };
        for row in records {
            let key = unsafe { row.lpServiceName.to_string() }?;
            let name = unsafe { row.lpDisplayName.to_string() }.unwrap_or_else(|_| key.clone());
            let mut item = Service {
                key,
                name,
                pid: row.ServiceStatusProcess.dwProcessId,
                state: row.ServiceStatusProcess.dwCurrentState.0,
                stoppable: row.ServiceStatusProcess.dwControlsAccepted & SERVICE_ACCEPT_STOP != 0,
                ..Default::default()
            };
            if let Ok(s) = open(&manager, &item.key, SERVICE_QUERY_CONFIG) {
                item.startup = config(s.0, &mut temp).unwrap_or_default();
                item.description = description(s.0, &mut temp).unwrap_or_default()
            }
            out.push(item)
        }
        if res.is_ok() {
            break;
        }
    }
    out.sort_by_cached_key(|s| s.name.to_lowercase());
    Ok(out)
}
fn status(h: SC_HANDLE) -> Result<SERVICE_STATUS_PROCESS> {
    let mut read = 0;
    let mut data = Buffer::new(size_of::<SERVICE_STATUS_PROCESS>());
    unsafe { QueryServiceStatusEx(h, SC_STATUS_PROCESS_INFO, Some(data.bytes()), &mut read)? };
    Ok(unsafe { *data.0.as_ptr().cast::<SERVICE_STATUS_PROCESS>() })
}
fn await_state(h: SC_HANDLE, to: SERVICE_STATUS_CURRENT_STATE) -> Result<()> {
    let start = Instant::now();
    loop {
        let info = status(h)?;
        if info.dwCurrentState == to {
            return Ok(());
        }
        if to == SERVICE_RUNNING
            && info.dwCurrentState == SERVICE_STOPPED
            && info.dwWin32ExitCode != 0
        {
            bail!("服务启动失败 · {}", info.dwWin32ExitCode)
        }
        ensure!(
            start.elapsed() < Duration::from_secs(16),
            "服务响应超时，请刷新以查看实际状态"
        );
        std::thread::sleep(Duration::from_millis(180))
    }
}
fn set_start(h: SC_HANDLE, mode: Startup) -> Result<()> {
    let value = match mode {
        Startup::Auto | Startup::Delayed => SERVICE_AUTO_START,
        Startup::Manual => SERVICE_DEMAND_START,
        Startup::Disabled => SERVICE_DISABLED,
        Startup::Unavailable => bail!("启动方式无效"),
    };
    let none = PCWSTR::null();
    unsafe {
        ChangeServiceConfigW(
            h,
            ENUM_SERVICE_TYPE(SERVICE_NO_CHANGE),
            value,
            SERVICE_ERROR(SERVICE_NO_CHANGE),
            none,
            none,
            None,
            none,
            none,
            none,
            none,
        )?
    }
    if value == SERVICE_AUTO_START {
        let info = SERVICE_DELAYED_AUTO_START_INFO {
            fDelayedAutostart: (mode == Startup::Delayed).into(),
        };
        unsafe {
            ChangeServiceConfig2W(
                h,
                SERVICE_CONFIG_DELAYED_AUTO_START_INFO,
                Some((&raw const info).cast()),
            )?
        }
    }
    ensure!(config(h, &mut Buffer::new(8192))? == mode, "启动方式未生效");
    Ok(())
}
pub fn change(item: &Service, action: Change) -> Result<String> {
    ensure!(item.permits(action), "当前状态不支持这个操作");
    let manager = manager(SC_MANAGER_CONNECT)?;
    let svc = open(&manager, &item.key, action.rights())?;
    let actual = status(svc.0)?;
    ensure!(
        actual.dwCurrentState.0 == item.state && actual.dwProcessId == item.pid,
        "服务状态已变更，请刷新"
    );
    if let Change::Configure(next) = action {
        ensure!(
            config(svc.0, &mut Buffer::new(8192))? == item.startup,
            "启动方式已改变，请刷新"
        );
        if let Err(e) = set_start(svc.0, next) {
            if config(svc.0, &mut Buffer::new(8192)).ok() != Some(item.startup) {
                set_start(svc.0, item.startup).context("设置失败，恢复原启动方式时出错")?;
            }
            return Err(e);
        }
        return Ok(format!("启动方式已设为{}", next.label()));
    }
    if matches!(action, Change::Stop | Change::Restart) {
        unsafe { ControlService(svc.0, SERVICE_CONTROL_STOP, &mut SERVICE_STATUS::default())? }
        await_state(svc.0, SERVICE_STOPPED)?
    }
    if matches!(action, Change::Start | Change::Restart) {
        unsafe { StartServiceW(svc.0, None) }.context(if action == Change::Restart {
            "服务已停止，重新启动失败"
        } else {
            "启动失败"
        })?;
        await_state(svc.0, SERVICE_RUNNING)?
    }
    Ok(format!("已{} {}", action.label(), item.name))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn states_protect_transitions() {
        let mut item = Service {
            state: 4,
            stoppable: false,
            startup: Startup::Manual,
            ..Default::default()
        };
        assert!(!item.permits(Change::Start));
        assert!(!item.permits(Change::Stop));
        item.stoppable = true;
        assert!(item.permits(Change::Restart));
        item.startup = Startup::Disabled;
        assert!(!item.permits(Change::Restart));
        assert!(item.permits(Change::Stop));
        assert!(!item.permits(Change::Configure(Startup::Disabled)));
        assert!(change(&item, Change::Start).is_err())
    }
    #[test]
    #[ignore = "read-only service list and status round-trip"]
    fn live_services() {
        let start = Instant::now();
        let items = list().unwrap();
        let m = manager(SC_MANAGER_CONNECT).unwrap();
        let n = items
            .iter()
            .filter(|s| s.startup != Startup::Unavailable)
            .count();
        let d = items.iter().filter(|s| !s.description.is_empty()).count();
        assert!(n > 0 && d > 0);
        let mut checked = 0;
        for item in items.iter().take(20) {
            if let Ok(s) = open(&m, &item.key, SERVICE_QUERY_STATUS) {
                if status(s.0).unwrap().dwCurrentState.0 == item.state {
                    checked += 1
                }
            }
        }
        assert!(checked > 0);
        eprintln!(
            "services={} configured={} descriptions={} checked={} elapsed={:?}",
            items.len(),
            n,
            d,
            checked,
            start.elapsed()
        );
    }
}
