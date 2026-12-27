//! Read-only Windows inventory for devices, printers, fonts, and processes.

use std::mem::size_of;
use std::slice;

use windows::Win32::Devices::DeviceAndDriverInstallation::{
    CM_Get_DevNode_Status, CR_SUCCESS, DIGCF_ALLCLASSES, DIGCF_PRESENT, DN_HAS_PROBLEM, DN_STARTED,
    HDEVINFO, SP_DEVINFO_DATA, SPDRP_CLASS, SPDRP_DEVICEDESC, SPDRP_FRIENDLYNAME, SPDRP_MFG,
    SetupDiDestroyDeviceInfoList, SetupDiEnumDeviceInfo, SetupDiGetClassDevsW,
    SetupDiGetDeviceInstanceIdW, SetupDiGetDeviceRegistryPropertyW,
};
use windows::Win32::Foundation::{
    CloseHandle, ERROR_FILE_NOT_FOUND, ERROR_INSUFFICIENT_BUFFER, ERROR_NO_MORE_FILES,
    ERROR_NO_MORE_ITEMS, GetLastError, HANDLE,
};
use windows::Win32::Graphics::Printing::{
    EnumPrintersW, GetDefaultPrinterW, PRINTER_ENUM_CONNECTIONS, PRINTER_ENUM_LOCAL,
    PRINTER_INFO_4W,
};
use windows::Win32::System::Diagnostics::ToolHelp::{
    CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW, TH32CS_SNAPPROCESS,
};
use windows::Win32::System::ProcessStatus::{GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX};
use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_INFORMATION};
use windows::core::{HRESULT, PCWSTR, PWSTR};
use winreg::RegKey;
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE};

const FONTS_KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Fonts";
const MAX_DEVICE_PROPERTY_BYTES: u32 = 1024 * 1024;

pub struct HardwareDevice {
    pub name: String,
    pub detail: String,
    pub instance: String,
    pub status: String,
}
pub fn devices() -> Result<Vec<HardwareDevice>, String> {
    let handle = unsafe {
        SetupDiGetClassDevsW(None, PCWSTR::null(), None, DIGCF_PRESENT | DIGCF_ALLCLASSES)
    }
    .map_err(|error| format!("SetupDiGetClassDevsW: {error}"))?;
    let _handle = DeviceInfoSet(handle);

    let mut rows = Vec::new();
    let mut index = 0u32;
    loop {
        let mut info = SP_DEVINFO_DATA {
            cbSize: size_of::<SP_DEVINFO_DATA>() as u32,
            ..Default::default()
        };
        match unsafe { SetupDiEnumDeviceInfo(handle, index, &mut info) } {
            Ok(()) => {}
            Err(error) if is_win32_error(&error, ERROR_NO_MORE_ITEMS.0) => break,
            Err(error) => return Err(format!("SetupDiEnumDeviceInfo: {error}")),
        }

        let name = device_property(handle, &info, SPDRP_FRIENDLYNAME)
            .or_else(|| device_property(handle, &info, SPDRP_DEVICEDESC))
            .unwrap_or_else(|| "未知设备".to_owned());
        let detail = device_detail(
            device_property(handle, &info, SPDRP_CLASS),
            device_property(handle, &info, SPDRP_MFG),
        );
        let mut buf = [0u16; 512];
        let instance = if unsafe {
            SetupDiGetDeviceInstanceIdW(handle, &info, Some(&mut buf), None)
        }
        .is_ok()
        {
            decode_wide(&buf)
        } else {
            String::new()
        };
        let (mut flags, mut problem) = (Default::default(), Default::default());
        let code = unsafe { CM_Get_DevNode_Status(&mut flags, &mut problem, info.DevInst, 0) };
        let status = if code != CR_SUCCESS {
            "状态不可用".into()
        } else if flags.contains(DN_HAS_PROBLEM) {
            format!("设备问题代码 {}", problem.0)
        } else if flags.contains(DN_STARTED) {
            "已启动".into()
        } else {
            "已连接".into()
        };
        rows.push(HardwareDevice {
            name,
            detail,
            instance,
            status,
        });
        index = index.saturating_add(1);
    }

    rows.sort_by_cached_key(|v| v.name.to_lowercase());
    Ok(rows)
}

/// Installed local and connected printers as (printer name, is default printer).
pub fn printers() -> Result<Vec<(String, bool)>, String> {
    let default = default_printer()?;
    let mut required = 0u32;
    let mut returned = 0u32;
    let first = unsafe {
        EnumPrintersW(
            PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS,
            PCWSTR::null(),
            4,
            None,
            &mut required,
            &mut returned,
        )
    };

    if first.is_ok() && required == 0 {
        return Ok(Vec::new());
    }
    if required == 0 {
        return Err(format!(
            "EnumPrintersW: {}",
            first.err().map_or_else(
                || "no printer data returned".to_owned(),
                |error| error.to_string()
            )
        ));
    }

    // usize alignment is sufficient for PRINTER_INFO_4W on both 32-bit and 64-bit Windows.
    let mut storage = vec![0usize; (required as usize).div_ceil(size_of::<usize>())];
    let byte_len = storage.len() * size_of::<usize>();
    let bytes = unsafe { slice::from_raw_parts_mut(storage.as_mut_ptr().cast::<u8>(), byte_len) };
    unsafe {
        EnumPrintersW(
            PRINTER_ENUM_LOCAL | PRINTER_ENUM_CONNECTIONS,
            PCWSTR::null(),
            4,
            Some(bytes),
            &mut required,
            &mut returned,
        )
    }
    .map_err(|error| format!("EnumPrintersW: {error}"))?;

    let count = returned as usize;
    if count > byte_len / size_of::<PRINTER_INFO_4W>() {
        return Err("EnumPrintersW returned an invalid printer count".to_owned());
    }
    let entries =
        unsafe { slice::from_raw_parts(storage.as_ptr().cast::<PRINTER_INFO_4W>(), count) };
    let mut rows = entries
        .iter()
        .filter_map(|entry| {
            let name = unsafe { wide_ptr_to_string(entry.pPrinterName) };
            (!name.is_empty()).then(|| {
                let is_default = default
                    .as_deref()
                    .is_some_and(|printer| name.eq_ignore_ascii_case(printer));
                (name, is_default)
            })
        })
        .collect::<Vec<_>>();
    rows = sorted_dedup(rows);
    Ok(rows)
}

/// Installed fonts from the machine and current-user registry as (font name, file).
pub fn fonts() -> Vec<(String, String)> {
    let mut rows = Vec::new();
    append_fonts(HKEY_LOCAL_MACHINE, &mut rows);
    append_fonts(HKEY_CURRENT_USER, &mut rows);
    sorted_dedup(rows)
}

pub(crate) fn find_running(
    name_matches: impl Fn(&str) -> bool,
    path_matches: impl Fn(&str) -> bool,
) -> Option<String> {
    process_match(name_matches, |path, _| path_matches(path))
}
pub(crate) fn process_match(
    mut name_matches: impl FnMut(&str) -> bool,
    mut path_matches: impl FnMut(&str, HANDLE) -> bool,
) -> Option<String> {
    use windows::Win32::System::Threading::{
        PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
    };
    use windows::core::PWSTR;
    let snapshot = OwnedHandle(unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?);
    let mut e = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    unsafe { Process32FirstW(snapshot.0, &mut e) }.ok()?;
    loop {
        if name_matches(&decode_wide(&e.szExeFile))
            && let Ok(handle) =
                unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, e.th32ProcessID) }
        {
            let process = OwnedHandle(handle);
            let mut buf = [0u16; 2048];
            let mut n = buf.len() as u32;
            if unsafe {
                QueryFullProcessImageNameW(
                    process.0,
                    PROCESS_NAME_WIN32,
                    PWSTR(buf.as_mut_ptr()),
                    &mut n,
                )
            }
            .is_ok()
            {
                let path = String::from_utf16_lossy(&buf[..n as usize]);
                if path_matches(&path, process.0) {
                    return Some(path);
                }
            }
        }
        unsafe { Process32NextW(snapshot.0, &mut e) }.ok()?;
    }
}

pub(crate) fn running(target: &str) -> bool {
    if target
        .get(.."shell:AppsFolder\\".len())
        .is_some_and(|p| p.eq_ignore_ascii_case("shell:AppsFolder\\"))
    {
        return process_match(
            |_| true,
            |_, process| {
                crate::shell::app_id(process).is_some_and(|id| id.eq_ignore_ascii_case(target))
            },
        )
        .is_some();
    }
    let Some(file) = std::path::Path::new(target)
        .file_name()
        .and_then(|s| s.to_str())
    else {
        return false;
    };
    find_running(
        |s| file.eq_ignore_ascii_case(s),
        |s| crate::shell::packaged::same_executable(target, s),
    )
    .is_some()
}

#[derive(Ord, PartialOrd, PartialEq, Eq)]
pub struct ProcessInfo {
    pub name: String,
    pub pid: u32,
    pub bytes: u64,
    pub created: u64,
}
pub fn processes() -> Result<Vec<ProcessInfo>, String> {
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }
        .map_err(|error| format!("CreateToolhelp32Snapshot: {error}"))?;
    let _snapshot = OwnedHandle(snapshot);

    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    match unsafe { Process32FirstW(snapshot, &mut entry) } {
        Ok(()) => {}
        Err(error) if is_win32_error(&error, ERROR_NO_MORE_FILES.0) => return Ok(Vec::new()),
        Err(error) => return Err(format!("Process32FirstW: {error}")),
    }

    let mut rows = Vec::new();
    loop {
        let name = decode_wide(&entry.szExeFile);
        if !name.is_empty() {
            let pid = entry.th32ProcessID;
            let (bytes, created) = process_stats(pid);
            rows.push(ProcessInfo {
                name,
                pid,
                bytes,
                created,
            });
        }

        entry.dwSize = size_of::<PROCESSENTRY32W>() as u32;
        match unsafe { Process32NextW(snapshot, &mut entry) } {
            Ok(()) => {}
            Err(error) if is_win32_error(&error, ERROR_NO_MORE_FILES.0) => break,
            Err(error) => return Err(format!("Process32NextW: {error}")),
        }
    }

    Ok(sorted_dedup(rows))
}

struct DeviceInfoSet(HDEVINFO);

impl Drop for DeviceInfoSet {
    fn drop(&mut self) {
        let _ = unsafe { SetupDiDestroyDeviceInfoList(self.0) };
    }
}

struct OwnedHandle(HANDLE);

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn device_property(
    handle: HDEVINFO,
    info: &SP_DEVINFO_DATA,
    property: windows::Win32::Devices::DeviceAndDriverInstallation::SETUP_DI_REGISTRY_PROPERTY,
) -> Option<String> {
    let mut required = 0u32;
    let _ = unsafe {
        SetupDiGetDeviceRegistryPropertyW(handle, info, property, None, None, Some(&mut required))
    };
    if required == 0 || required > MAX_DEVICE_PROPERTY_BYTES {
        return None;
    }

    let mut buffer = vec![0u8; required as usize];
    let mut actual = 0u32;
    unsafe {
        SetupDiGetDeviceRegistryPropertyW(
            handle,
            info,
            property,
            None,
            Some(&mut buffer),
            Some(&mut actual),
        )
    }
    .ok()?;

    let bytes = &buffer[..(actual as usize).min(buffer.len())];
    let wide = bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect::<Vec<_>>();
    let value = decode_wide(&wide).trim().to_owned();
    (!value.is_empty()).then_some(value)
}

fn default_printer() -> Result<Option<String>, String> {
    let mut required = 0u32;
    let succeeded = unsafe { GetDefaultPrinterW(None, &mut required) }.as_bool();
    if !succeeded {
        let error = unsafe { GetLastError() };
        if error == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if error != ERROR_INSUFFICIENT_BUFFER {
            return Err(format!("GetDefaultPrinterW: {error:?}"));
        }
    }
    if required == 0 {
        return Ok(None);
    }

    let mut buffer = vec![0u16; required as usize];
    if !unsafe { GetDefaultPrinterW(Some(PWSTR(buffer.as_mut_ptr())), &mut required) }.as_bool() {
        let error = unsafe { GetLastError() };
        if error == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        return Err(format!("GetDefaultPrinterW: {error:?}"));
    }
    Ok(Some(decode_wide(&buffer)))
}

fn append_fonts(root: winreg::HKEY, rows: &mut Vec<(String, String)>) {
    let root = RegKey::predef(root);
    let Ok(key) = root.open_subkey(FONTS_KEY) else {
        return;
    };

    for item in key.enum_values() {
        let Ok((name, _)) = item else {
            continue;
        };
        let Ok(file) = key.get_value::<String, _>(&name) else {
            continue;
        };
        let name = name.trim().to_owned();
        let file = file.trim().trim_matches('\0').to_owned();
        if !name.is_empty() && !file.is_empty() {
            rows.push((name, file));
        }
    }
}

fn process_stats(pid: u32) -> (u64, u64) {
    use windows::Win32::{
        Foundation::FILETIME,
        System::Threading::{GetProcessTimes, PROCESS_QUERY_LIMITED_INFORMATION},
    };
    let Ok(process) = (unsafe {
        OpenProcess(PROCESS_QUERY_INFORMATION, false, pid)
            .or_else(|_| OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid))
    }) else {
        return (0, 0);
    };
    let _process = OwnedHandle(process);
    let [mut birth, mut exit, mut kernel, mut user] = [FILETIME::default(); 4];
    let created =
        if unsafe { GetProcessTimes(process, &mut birth, &mut exit, &mut kernel, &mut user) }
            .is_ok()
        {
            ((birth.dwHighDateTime as u64) << 32) | birth.dwLowDateTime as u64
        } else {
            0
        };
    let mut counters = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    if unsafe {
        GetProcessMemoryInfo(
            process,
            (&mut counters as *mut PROCESS_MEMORY_COUNTERS_EX).cast(),
            size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        )
    }
    .is_ok()
    {
        (counters.WorkingSetSize as u64, created)
    } else {
        (0, created)
    }
}

fn device_detail(class: Option<String>, manufacturer: Option<String>) -> String {
    match (class, manufacturer) {
        (Some(class), Some(manufacturer)) if !class.eq_ignore_ascii_case(&manufacturer) => {
            format!("{class} / {manufacturer}")
        }
        (Some(class), _) => class,
        (_, Some(manufacturer)) => manufacturer,
        (None, None) => String::new(),
    }
}

fn decode_wide(wide: &[u16]) -> String {
    let end = wide
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

unsafe fn wide_ptr_to_string(value: PWSTR) -> String {
    if value.0.is_null() {
        return String::new();
    }
    let mut length = 0usize;
    // The printer API returns pointers to NUL-terminated strings in its output buffer.
    while unsafe { *value.0.add(length) } != 0 {
        length += 1;
    }
    let wide = unsafe { slice::from_raw_parts(value.0, length) };
    decode_wide(wide)
}

fn is_win32_error(error: &windows::core::Error, code: u32) -> bool {
    error.code() == HRESULT::from_win32(code)
}

fn sorted_dedup<T: Ord>(mut rows: Vec<T>) -> Vec<T> {
    rows.sort();
    rows.dedup();
    rows
}

#[cfg(test)]
mod tests {
    use super::{decode_wide, device_detail, sorted_dedup};

    #[test]
    fn settings_capture_a_stable_process_identity() {
        let pid = std::process::id();
        let me = super::processes()
            .unwrap()
            .into_iter()
            .find(|t| t.pid == pid)
            .unwrap();
        assert!(me.created > 0);
        assert_eq!(me.created, super::process_stats(pid).1);
    }

    #[test]
    fn wide_strings_stop_at_the_first_nul() {
        assert_eq!(decode_wide(&[65, 114, 107, 101, 0, 33]), "Arke");
        assert_eq!(decode_wide(&[0, 65]), "");
    }

    #[test]
    fn device_detail_combines_class_and_manufacturer() {
        assert_eq!(
            device_detail(Some("Display".to_owned()), Some("Example Co.".to_owned())),
            "Display / Example Co."
        );
        assert_eq!(
            device_detail(Some("Display".to_owned()), Some("display".to_owned())),
            "Display"
        );
    }

    #[test]
    fn inventory_rows_are_sorted_and_deduplicated() {
        assert_eq!(
            sorted_dedup(vec![
                ("B".to_owned(), 2),
                ("A".to_owned(), 1),
                ("A".to_owned(), 1)
            ]),
            vec![("A".to_owned(), 1), ("B".to_owned(), 2)]
        );
    }
}
