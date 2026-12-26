//! On-demand, read-only process diagnostics. No memory contents, window
//! titles, arguments or names of open documents enter the sampler.
use crate::{native::*, *};
use anyhow::{Context as _, Result, ensure};
use std::{collections::BTreeMap, mem::size_of};
use windows::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, FILETIME, HANDLE, WIN32_ERROR},
    System::{
        Diagnostics::{ProcessSnapshotting::*, ToolHelp::*},
        Threading::*,
    },
};
#[derive(Clone, Debug, Default)]
pub struct Module {
    pub name: String,
    pub path: String,
    pub bytes: u32,
}
#[derive(Clone, Debug, Default)]
pub struct Thread {
    pub id: u32,
    pub priority: i32,
    pub cpu_ms: Option<u64>,
}
#[derive(Clone, Debug, Default)]
pub struct Inspector {
    pub id: Identity,
    pub threads: Vec<Thread>,
    pub modules: Vec<Module>,
    pub handles: Vec<(String, usize)>,
    pub user: u32,
    pub peak_user: u32,
    pub gdi: u32,
    pub peak_gdi: u32,
    pub affinity: Option<(usize, usize)>,
    pub warnings: Vec<String>,
}
fn threads(pid: u32) -> Result<Vec<Thread>> {
    let list = Owned(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0)? });
    let mut row = THREADENTRY32 {
        dwSize: size_of::<THREADENTRY32>() as u32,
        ..Default::default()
    };
    let mut out = Vec::new();
    unsafe { Thread32First(list.0, &mut row)? }
    loop {
        if row.th32OwnerProcessID == pid {
            let id = row.th32ThreadID;
            let cpu_ms = (|| -> Option<u64> {
                let thread =
                    Owned(unsafe { OpenThread(THREAD_QUERY_LIMITED_INFORMATION, false, id) }.ok()?);
                if unsafe { GetProcessIdOfThread(thread.0) } != pid {
                    return None;
                }
                let mut time = [FILETIME::default(); 4];
                unsafe {
                    GetThreadTimes(
                        thread.0,
                        &mut time[0],
                        &mut time[1],
                        &mut time[2],
                        &mut time[3],
                    )
                }
                .ok()?;
                Some(stamp(time[2]).saturating_add(stamp(time[3])) / 10_000)
            })();
            out.push(Thread {
                id,
                priority: row.tpBasePri,
                cpu_ms,
            });
        }
        row.dwSize = size_of::<THREADENTRY32>() as u32;
        if let Err(e) = unsafe { Thread32Next(list.0, &mut row) } {
            if e.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
                return Err(e.into());
            }
            break;
        }
    }
    out.sort_by_key(|t| std::cmp::Reverse(t.cpu_ms));
    Ok(out)
}
fn modules(pid: u32) -> Result<Vec<Module>> {
    let mut tries = 0;
    let list = loop {
        match unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPMODULE | TH32CS_SNAPMODULE32, pid) } {
            Ok(s) => break Owned(s),
            Err(e)
                if e.code() == windows::Win32::Foundation::ERROR_BAD_LENGTH.to_hresult()
                    && tries < 3 =>
            {
                tries += 1
            }
            Err(e) => return Err(e.into()),
        }
    };
    let mut row = MODULEENTRY32W {
        dwSize: size_of::<MODULEENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Module32FirstW(list.0, &mut row)? }
    let mut out = Vec::new();
    loop {
        out.push(Module {
            name: value(&row.szModule),
            path: value(&row.szExePath),
            bytes: row.modBaseSize,
        });
        if let Err(e) = unsafe { Module32NextW(list.0, &mut row) } {
            if e.code() != windows::Win32::Foundation::ERROR_NO_MORE_FILES.to_hresult() {
                return Err(e.into());
            }
            break;
        }
    }
    out.sort_by_key(|m| std::cmp::Reverse(m.bytes));
    Ok(out)
}
struct Token(HPSS);
struct Marker(HPSSWALK);
impl Drop for Token {
    fn drop(&mut self) {
        unsafe {
            PssFreeSnapshot(GetCurrentProcess(), self.0);
        }
    }
}
impl Drop for Marker {
    fn drop(&mut self) {
        unsafe {
            PssWalkMarkerFree(self.0);
        }
    }
}
fn handles(h: HANDLE) -> Result<Vec<(String, usize)>> {
    let mut snap = HPSS::default();
    let flags = PSS_CAPTURE_HANDLES | PSS_CAPTURE_HANDLE_BASIC_INFORMATION;
    WIN32_ERROR(unsafe { PssCaptureSnapshot(h, flags, None, &mut snap) }).ok()?;
    let token = Token(snap);
    let mut marker = HPSSWALK::default();
    WIN32_ERROR(unsafe { PssWalkMarkerCreate(None, &mut marker) }).ok()?;
    let marker = Marker(marker);
    let mut classes = BTreeMap::new();
    loop {
        let mut entry = std::mem::MaybeUninit::<PSS_HANDLE_ENTRY>::zeroed();
        // The API requires a native aligned output buffer. We keep only
        // object class counts and drop the entire local snapshot afterwards.
        let row = unsafe {
            std::slice::from_raw_parts_mut(
                entry.as_mut_ptr().cast::<u8>(),
                size_of::<PSS_HANDLE_ENTRY>(),
            )
        };
        let code =
            WIN32_ERROR(unsafe { PssWalkSnapshot(token.0, PSS_WALK_HANDLES, marker.0, Some(row)) });
        if code == ERROR_NO_MORE_ITEMS {
            break;
        }
        code.ok()?;
        let kind = match unsafe { entry.assume_init() }.ObjectType {
            PSS_OBJECT_TYPE_EVENT => "事件",
            PSS_OBJECT_TYPE_PROCESS => "进程",
            PSS_OBJECT_TYPE_THREAD => "线程",
            PSS_OBJECT_TYPE_SEMAPHORE => "信号量",
            PSS_OBJECT_TYPE_SECTION => "内存映射",
            PSS_OBJECT_TYPE_MUTANT => "互斥量",
            _ => "其他对象",
        };
        *classes.entry(kind.to_string()).or_default() += 1
    }
    let mut classes = classes.into_iter().collect::<Vec<_>>();
    classes.sort_by_key(|kv| std::cmp::Reverse(kv.1));
    Ok(classes)
}
pub fn read(id: Identity) -> Result<Inspector> {
    let p = checked(id, PROCESS_QUERY_INFORMATION)?;
    let mut check = Inspector {
        id,
        affinity: operate::affinity(id).ok(),
        ..Default::default()
    };
    match threads(id.pid) {
        Ok(rows) => check.threads = rows,
        Err(e) => check.warnings.push(format!("线程 · {e}")),
    }
    match modules(id.pid) {
        Ok(rows) => check.modules = rows,
        Err(e) => check.warnings.push(format!("模块 · {e}")),
    }
    match checked(id, PROCESS_QUERY_INFORMATION | PROCESS_DUP_HANDLE).and_then(|p| handles(p.0)) {
        Ok(rows) => check.handles = rows,
        Err(e) => check.warnings.push(format!("句柄 · {e}")),
    }
    unsafe {
        check.user = GetGuiResources(p.0, GR_USEROBJECTS);
        check.peak_user = GetGuiResources(p.0, GR_USEROBJECTS_PEAK);
        check.gdi = GetGuiResources(p.0, GR_GDIOBJECTS);
        check.peak_gdi = GetGuiResources(p.0, GR_GDIOBJECTS_PEAK)
    }
    ensure!(
        identity(id.pid).context("查询期间进程已退出")? == id,
        "进程已更换"
    );
    Ok(check)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inspect_only_current_test() {
        let id = identity(std::process::id()).unwrap();
        let r = read(id).unwrap();
        assert!(
            r.threads
                .iter()
                .any(|t| t.id == unsafe { GetCurrentThreadId() })
        );
        assert!(
            r.modules
                .iter()
                .any(|m| m.name.to_lowercase().ends_with(".exe"))
        );
        assert!(
            r.handles.iter().map(|kv| kv.1).sum::<usize>() > 0,
            "{:?}",
            r.warnings
        );
        assert!(
            read(Identity {
                created: id.created - 1,
                ..id
            })
            .is_err()
        )
    }
}
