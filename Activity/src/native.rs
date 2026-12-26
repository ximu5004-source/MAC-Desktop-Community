//! Short-lived Windows handles. Record identity before collecting optional
//! attributes. Restricted processes stay visible even without a handle.
use crate::*;
use anyhow::{Context as _, Result, ensure};
use std::{collections::HashMap, ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
use windows::{
    Win32::{
        Foundation::{CloseHandle, ERROR_NO_MORE_FILES, FILETIME, HANDLE, HWND, LPARAM},
        System::{
            Diagnostics::ToolHelp::*, ProcessStatus::*, RemoteDesktop::ProcessIdToSessionId,
            Threading::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, PWSTR},
};

pub(crate) struct Owned(pub HANDLE);
impl Drop for Owned {
    fn drop(&mut self) {
        if !self.0.is_invalid() {
            let _ = unsafe { CloseHandle(self.0) };
        }
    }
}
pub(crate) fn value(data: &[u16]) -> String {
    String::from_utf16_lossy(&data[..data.iter().position(|c| *c == 0).unwrap_or(data.len())])
}
pub(crate) fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
pub(crate) fn stamp(f: FILETIME) -> u64 {
    (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64
}
pub(crate) fn times(h: HANDLE) -> Result<(u64, u64)> {
    let (mut a, mut b, mut k, mut u) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    unsafe {
        GetProcessTimes(h, &mut a, &mut b, &mut k, &mut u)?;
    }
    Ok((stamp(a), stamp(k).saturating_add(stamp(u))))
}
pub(crate) fn checked(id: Identity, access: PROCESS_ACCESS_RIGHTS) -> Result<Owned> {
    ensure!(id.can_address(), "无法确认该进程的启动时间");
    let target = Owned(
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | access, false, id.pid) }
            .context("无法访问该进程，可能已退出或权限不足")?,
    );
    ensure!(
        times(target.0)?.0 == id.created,
        "进程已更换，请刷新后再选择"
    );
    Ok(target)
}
pub fn identity(pid: u32) -> Result<Identity> {
    let p = Owned(unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)? });
    Ok(Identity {
        pid,
        created: times(p.0)?.0,
    })
}
pub(crate) fn path(h: HANDLE) -> Option<PathBuf> {
    let mut v = [0u16; 1024];
    let mut n = v.len() as u32;
    if unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(v.as_mut_ptr()), &mut n) }
        .is_ok()
    {
        return Some(OsString::from_wide(&v[..n as usize]).into());
    }
    if std::io::Error::last_os_error().raw_os_error() != Some(122) {
        return None;
    }
    let mut long = vec![0u16; 32768];
    n = long.len() as u32;
    unsafe { QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(long.as_mut_ptr()), &mut n) }
        .ok()?;
    Some(OsString::from_wide(&long[..n as usize]).into())
}
pub(crate) fn session(pid: u32) -> Option<u32> {
    let mut id = 0;
    unsafe { ProcessIdToSessionId(pid, &mut id) }.ok()?;
    Some(id)
}
pub(crate) fn eco(h: HANDLE) -> Option<bool> {
    let mut state = PROCESS_POWER_THROTTLING_STATE {
        Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
        ..Default::default()
    };
    unsafe {
        GetProcessInformation(
            h,
            ProcessPowerThrottling,
            (&raw mut state).cast(),
            size_of_val(&state) as u32,
        )
    }
    .ok()?;
    Some(state.ControlMask & state.StateMask & PROCESS_POWER_THROTTLING_EXECUTION_SPEED != 0)
}
pub(crate) fn priority(h: HANDLE) -> Class {
    match PROCESS_CREATION_FLAGS(unsafe { GetPriorityClass(h) }) {
        IDLE_PRIORITY_CLASS => Class::Idle,
        BELOW_NORMAL_PRIORITY_CLASS => Class::Below,
        NORMAL_PRIORITY_CLASS => Class::Normal,
        ABOVE_NORMAL_PRIORITY_CLASS => Class::Above,
        HIGH_PRIORITY_CLASS => Class::High,
        REALTIME_PRIORITY_CLASS => Class::Realtime,
        _ => Class::Unknown,
    }
}
pub(crate) fn counters(h: HANDLE, task: &mut Task) {
    let mut io = IO_COUNTERS::default();
    if unsafe { GetProcessIoCounters(h, &mut io) }.is_ok() {
        task.counters = Bandwidth {
            input: io.ReadTransferCount,
            output: io.WriteTransferCount,
        };
    }
    let _ = unsafe { GetProcessHandleCount(h, &mut task.usage.handles) };
    let mut mem = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    if unsafe { GetProcessMemoryInfo(h, (&raw mut mem).cast(), mem.cb) }.is_ok() {
        task.usage.resident = mem.WorkingSetSize as u64;
        task.usage.private = mem.PrivateUsage as u64
    }
}
/// Only process and owner HWND. Never collect titles, keystrokes or window contents.
fn applications() -> HashMap<u32, isize> {
    unsafe extern "system" fn visit(h: HWND, ctx: LPARAM) -> BOOL {
        unsafe {
            if IsWindowVisible(h).as_bool()
                && GetWindow(h, GW_OWNER).is_err()
                && GetWindowLongW(h, GWL_EXSTYLE) as u32 & WS_EX_TOOLWINDOW.0 == 0
            {
                let mut pid = 0;
                if GetWindowThreadProcessId(h, Some(&mut pid)) != 0 && pid > 4 {
                    let items = &mut *(ctx.0 as *mut HashMap<u32, isize>);
                    items.entry(pid).or_insert(h.0 as isize);
                }
            }
        }
        true.into()
    }
    let mut result = HashMap::new();
    let _ = unsafe { EnumWindows(Some(visit), LPARAM((&raw mut result) as isize)) };
    result
}
pub fn tasks() -> Result<Vec<Task>> {
    let windows = applications();
    let snapshot = Owned(
        unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.context("无法获取进程列表")?,
    );
    let mut current = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    let mut rows = Vec::with_capacity(256);
    unsafe { Process32FirstW(snapshot.0, &mut current) }?;
    loop {
        let pid = current.th32ProcessID;
        let mut item = Task {
            id: Identity { pid, created: 0 },
            name: value(&current.szExeFile),
            parent: current.th32ParentProcessID,
            window: windows.get(&pid).copied(),
            session: session(pid),
            usage: Usage {
                threads: current.cntThreads,
                ..Default::default()
            },
            ..Default::default()
        };
        if let Ok(handle) = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) } {
            let h = Owned(handle);
            if let Ok((when, cpu)) = times(handle) {
                item.id.created = when;
                item.cpu_time = cpu;
                item.path = path(h.0);
                item.class = priority(h.0);
                item.eco = eco(h.0);
                counters(h.0, &mut item);
            }
        }
        if item.name.is_empty() {
            item.name = if pid == 0 {
                "系统空闲进程".into()
            } else {
                format!("进程 {pid}")
            }
        }
        rows.push(item);
        if let Err(e) = unsafe { Process32NextW(snapshot.0, &mut current) } {
            if e.code() == ERROR_NO_MORE_FILES.to_hresult() {
                break;
            }
            return Err(e.into());
        }
    }
    Ok(rows)
}
pub fn performance(frame: &mut Snapshot) {
    let mut info = PERFORMANCE_INFORMATION {
        cb: size_of::<PERFORMANCE_INFORMATION>() as u32,
        ..Default::default()
    };
    if unsafe { GetPerformanceInfo(&mut info, info.cb) }.is_ok() {
        let bytes = |pages: usize| pages.saturating_mul(info.PageSize) as u64;
        frame.memory.cache = bytes(info.SystemCache);
        frame.memory.commit = bytes(info.CommitTotal);
        frame.memory.limit = bytes(info.CommitLimit);
        frame.memory.peak = bytes(info.CommitPeak);
        frame.memory.paged = bytes(info.KernelPaged);
        frame.memory.fixed = bytes(info.KernelNonpaged);
        frame.total_threads = info.ThreadCount;
        frame.total_handles = info.HandleCount;
    }
}
pub fn activate(id: Identity, raw: isize) -> Result<()> {
    let _guard = checked(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
    let h = HWND(raw as *mut _);
    unsafe {
        let mut pid = 0;
        ensure!(
            GetWindowThreadProcessId(h, Some(&mut pid)) != 0
                && pid == id.pid
                && IsWindowVisible(h).as_bool(),
            "目标窗口已经改变"
        );
        if IsIconic(h).as_bool() {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
        ensure!(
            SetForegroundWindow(h).as_bool(),
            "Windows 未允许切换到目标窗口"
        );
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn confirm_identity_and_reject_reassigned_pid() {
        let mut id = identity(std::process::id()).unwrap();
        assert!(id.time().unwrap() > 1_600_000_000);
        assert!(checked(id, PROCESS_QUERY_LIMITED_INFORMATION).is_ok());
        id.created += 1;
        assert!(checked(id, PROCESS_QUERY_LIMITED_INFORMATION).is_err())
    }
    #[test]
    fn own_row_agrees_with_os_snapshot() {
        let id = identity(std::process::id()).unwrap();
        let items = tasks().unwrap();
        let us = items.iter().find(|x| x.id == id).unwrap();
        assert_eq!(
            us.path.as_deref(),
            Some(std::env::current_exe().unwrap().as_path())
        );
        assert!(us.usage.threads >= 1 && us.usage.handles > 1 && us.usage.resident > 0);
        assert_ne!(us.parent, id.pid);
    }
}

/// Check the token used by this process. The monitor does not auto-elevate.
pub fn elevated() -> bool {
    use windows::Win32::Security::{
        GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    };
    let mut token = HANDLE::default();
    if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) }.is_err() {
        return false;
    }
    let h = Owned(token);
    let mut size = 0;
    let mut data = TOKEN_ELEVATION::default();
    unsafe {
        GetTokenInformation(
            h.0,
            TokenElevation,
            Some((&raw mut data).cast()),
            size_of_val(&data) as u32,
            &mut size,
        )
    }
    .is_ok()
        && data.TokenIsElevated != 0
}
