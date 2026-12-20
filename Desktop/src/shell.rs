pub(crate) mod packaged;
use crate::catalog::Entry;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
};
use windows::{
    Win32::{
        Foundation::*,
        Graphics::{Dwm::*, Gdi::*},
        System::{Com::*, Threading::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{BOOL, GUID, HSTRING, PCWSTR, PWSTR, w},
};

pub(crate) struct WindowRef(HWND);
impl WindowRef {
    pub(crate) fn raw(self) -> isize {
        self.0.0 as isize
    }
}
pub(crate) fn window_ref(window: &gpui::Window) -> Option<WindowRef> {
    hwnd(window).map(WindowRef)
}
pub fn hwnd(window: &gpui::Window) -> Option<HWND> {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(window).ok()?.as_raw() else {
        return None;
    };
    Some(HWND(h.hwnd.get() as _))
}

pub fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let p = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let value = p.to_string().ok();
        CoTaskMemFree(Some(p.0.cast()));
        value.map(PathBuf::from)
    }
}
#[cfg(test)]
pub(crate) static DESKTOP_FIXTURE: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();

pub fn desktop_path() -> PathBuf {
    #[cfg(test)]
    if let Some(directory) = DESKTOP_FIXTURE.get() {
        return directory.clone();
    }
    known(&FOLDERID_Desktop).unwrap_or_else(|| {
        PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_default()).join("Desktop")
    })
}
pub fn downloads() -> String {
    known(&FOLDERID_Downloads)
        .unwrap_or_else(desktop_path)
        .to_string_lossy()
        .into_owned()
}
pub fn label(path: &str) -> String {
    let p = Path::new(path);
    if p.file_name()
        .is_some_and(|s| s.eq_ignore_ascii_case("steamwebhelper.exe"))
    {
        return "Steam".into();
    }
    let ext = p
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_lowercase();
    let name = if matches!(ext.as_str(), "lnk" | "url" | "exe") {
        p.file_stem()
    } else {
        p.file_name()
    };
    name.map_or_else(|| path.to_owned(), |s| s.to_string_lossy().into_owned())
}
#[derive(Default, PartialEq)]
pub(crate) struct Listing {
    pub items: Vec<Entry>,
    pub directories: std::collections::HashSet<String>,
}

pub(crate) fn listing(dir: &Path) -> std::io::Result<Listing> {
    use std::os::windows::fs::MetadataExt;
    let mut directories = std::collections::HashSet::new();
    let mut files: Vec<_> = fs::read_dir(dir)?
        .flatten()
        .filter_map(|f| {
            let m = f.metadata().ok()?;
            if m.file_attributes() & 6 != 0 || f.file_name().eq_ignore_ascii_case("desktop.ini") {
                return None;
            }
            let path = f.path().to_string_lossy().to_string();
            // DirEntry already has these attributes from the directory read.
            // Directory reparse points also carry FILE_ATTRIBUTE_DIRECTORY.
            if m.file_attributes() & windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_DIRECTORY.0
                != 0
            {
                directories.insert(path.clone());
            }
            Some(Entry {
                name: label(&path),
                path,
            })
        })
        .collect();
    files.sort_by_cached_key(|e| e.name.to_lowercase());
    Ok(Listing {
        items: files,
        directories,
    })
}

pub fn entries(dir: &Path) -> Vec<Entry> {
    listing(dir).unwrap_or_default().items
}
pub fn special_name(p: &str) -> Option<String> {
    unsafe {
        let obj: IShellItem = SHCreateItemFromParsingName(&HSTRING::from(p), None).ok()?;
        let name = obj.GetDisplayName(SIGDN_NORMALDISPLAY).ok()?;
        let text = name.to_string().ok();
        CoTaskMemFree(Some(name.0.cast()));
        text
    }
}
pub fn desktop_entries() -> Vec<Entry> {
    desktop_listing().items
}

pub(crate) fn desktop_listing() -> Listing {
    let mut list = listing(&desktop_path()).unwrap_or_default();
    for (id, name) in [
        ("20D04FE0-3AEA-1069-A2D8-08002B30309D", "此电脑"),
        (BIN_ID, "回收站"),
        ("26EE0668-A00A-44D7-9371-BEB064C98683", "控制面板"),
        ("2CC5CA98-6485-489A-920E-B3E88A6CCE3", "桌面聚焦"),
    ] {
        let path = format!("::{{{id}}}");
        if let Some(display) = special_name(&path) {
            list.items.push(Entry {
                name: if display.is_empty() {
                    name.into()
                } else {
                    display
                },
                path,
            })
        }
    }
    if let Some(p) = known(&FOLDERID_PublicDesktop)
        && let Ok(public) = listing(&p)
    {
        list.items.extend(public.items);
        list.directories.extend(public.directories);
    }
    list
}
/// The Start Menu and AppsFolder can both refer to one application. Keep the
/// display names even for aliases omitted from the installed-app grid.
pub(crate) struct Applications {
    pub entries: Vec<Entry>,
    pub aliases: std::collections::HashMap<String, String>,
}

/// Call on a COM-initialized worker thread. Shortcut resolution is deferred to
/// the installed-app filter, which also removes duplicate executable targets.
pub(crate) fn applications() -> Applications {
    let mut entries = crate::catalog::discover();
    if let Some(exe) = argus() {
        entries.push(Entry {
            name: "活动监视器 · Argus".into(),
            path: exe.to_string_lossy().into_owned(),
        });
    }
    let mut aliases = std::collections::HashMap::new();
    let mut names: std::collections::HashSet<_> =
        entries.iter().map(|e| e.name.to_lowercase()).collect();
    unsafe {
        if let Ok(folder) =
            SHGetKnownFolderItem::<IShellItem>(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)
            && let Ok(iter) = folder.BindToHandler::<_, IEnumShellItems>(None, &BHID_EnumItems)
        {
            let mut batch_size = 32;
            loop {
                let mut batch: [Option<IShellItem>; 32] = std::array::from_fn(|_| None);
                let mut count = 0;
                if iter
                    .Next(&mut batch[..batch_size], Some(&mut count))
                    .is_err()
                {
                    // Some shell extensions only implement single-item reads.
                    if batch_size == 1 {
                        break;
                    }
                    batch_size = 1;
                    continue;
                }
                if count == 0 {
                    break;
                }
                for node in batch.into_iter().take(count as usize).flatten() {
                    let get = |kind| {
                        let p = node.GetDisplayName(kind).ok()?;
                        let s = p.to_string().ok();
                        CoTaskMemFree(Some(p.0.cast()));
                        s
                    };
                    let Some(id) = get(SIGDN_PARENTRELATIVEPARSING) else {
                        continue;
                    };
                    if id.is_empty() || id.contains(['\\', '/']) {
                        continue;
                    }
                    let Some(name) = get(SIGDN_NORMALDISPLAY) else {
                        continue;
                    };
                    let path = format!(r"shell:AppsFolder\{id}");
                    aliases.insert(path.to_lowercase(), name.clone());
                    // A packaged application can share a desktop shortcut's name.
                    if names.insert(name.to_lowercase()) || id.contains('!') {
                        entries.push(Entry { name, path });
                    }
                }
            }
        }
    }
    entries.sort_by_cached_key(|e| e.name.to_lowercase());
    Applications { entries, aliases }
}
pub fn find(query: &str) -> Result<Vec<Entry>, String> {
    if windows_files() {
        return Ok(Vec::new());
    }
    use std::{io::Write, os::windows::process::CommandExt, process::Stdio};
    let mut cmd = Command::new(arke().ok_or("Arke 未安装")?);
    let mut child = cmd
        .args(["--api", "-"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let req = serde_json::json!({"v":1,"cmd":"search","query":query,"limit":6});
    if let Some(mut writer) = child.stdin.take() {
        let _ = writer.write_all(req.to_string().as_bytes());
    }
    let r = child.wait_with_output().map_err(|e| e.to_string())?;
    let reply: serde_json::Value = serde_json::from_slice(&r.stdout).map_err(|e| e.to_string())?;
    let items = reply["hits"].as_array().ok_or("Arke 索引当前不可用")?;
    Ok(items
        .iter()
        .filter_map(|v| {
            let path = v["path"].as_str()?;
            if !Path::new(path).is_absolute() {
                return None;
            }
            Some(Entry {
                name: label(path),
                path: path.into(),
            })
        })
        .collect())
}
pub const ARGUS: &str = "macdesktop:argus";

// Shell operations also run on COM workers without access to the GPUI entity.
// Publish the two preferences together, before dispatching any new work.
static WINDOWS_TOOLS: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);
pub(crate) fn configure_tools(layout: &crate::Layout) {
    let bits = u8::from(layout.windows_files) | (u8::from(layout.windows_task_manager) << 1);
    WINDOWS_TOOLS.store(bits, std::sync::atomic::Ordering::Relaxed);
}
fn windows_files() -> bool {
    WINDOWS_TOOLS.load(std::sync::atomic::Ordering::Relaxed) & 1 != 0
}
pub(crate) fn windows_tasks() -> bool {
    WINDOWS_TOOLS.load(std::sync::atomic::Ordering::Relaxed) & 2 != 0
}

fn argus() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let exe = here.join("argus.exe");
    if exe.is_file() {
        return Some(exe);
    }
    // Only a local Cargo build may look outside its own program directory.
    let target = here.parent()?;
    if target.file_name()? != "target" {
        return None;
    }
    let root = target.parent()?.parent()?;
    let candidate = root.join(r"build-argus\quick\argus.exe");
    candidate.is_file().then_some(candidate)
}

pub fn arke() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?.parent()?.to_path_buf();
    [
        here.join("arke.exe"),
        here.join(r"..\..\..\build-arke\release-fast\arke.exe"),
    ]
    .into_iter()
    .find(|p| p.is_file())
}
fn arke_window(exe: &Path) -> Command {
    // Keep desktop windows in the bundled build even if another Arke is resident.
    let mut cmd = Command::new(exe);
    cmd.arg("--no-resident");
    cmd
}
fn explorer_target(path: Option<&str>, query: Option<&str>) -> String {
    if let Some(query) = query.filter(|q| !q.is_empty()) {
        format!(
            "search-ms:query={}",
            crate::widget_data::percent_encode(query)
        )
    } else {
        path.unwrap_or("shell:MyComputerFolder").to_owned()
    }
}

pub fn file_manager(path: Option<&str>, query: Option<&str>) -> Result<(), String> {
    if windows_files() {
        return execute_native(&explorer_target(path, query), 0);
    }
    let exe = arke().ok_or_else(|| {
        crate::diagnostics::error("arke.launch", "missing_executable");
        "未找到 Arke，请将 arke.exe 放在桌面程序旁。"
    })?;
    let mut cmd = arke_window(&exe);
    if let Some(q) = query {
        cmd.arg("--search").arg(q);
    } else if let Some(p) = path {
        cmd.arg(p);
    }
    cmd.spawn().map(|_| ()).map_err(|e| {
        crate::diagnostics::io_error("arke.launch", &e);
        e.to_string()
    })
}
pub const RECYCLE_BIN: &str = "shell:RecycleBinFolder";
const BIN_ID: &str = "645FF040-5081-101B-9F08-00AA002F954E";

pub fn is_recycle_bin(path: &str) -> bool {
    let path = path.strip_prefix("plain:").unwrap_or(path);
    if path.eq_ignore_ascii_case(RECYCLE_BIN) {
        return true;
    }
    let name = match path.split_once(':') {
        Some((prefix, rest)) if prefix.eq_ignore_ascii_case("shell") => rest,
        _ => path,
    };
    name.strip_prefix("::{")
        .and_then(|s| s.strip_suffix('}'))
        .is_some_and(|id| id.eq_ignore_ascii_case(BIN_ID))
}

pub fn is_arke(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .is_some_and(|name| name.eq_ignore_ascii_case("arke.exe"))
}

pub(crate) fn current_system_shortcut(path: &str) -> Option<String> {
    let file = Path::new(path);
    let name = match file.file_name()?.to_str()?.to_ascii_lowercase().as_str() {
        "windows powershell ise.lnk" => "Windows PowerShell ISE 5.1.lnk",
        "windows powershell ise (x86).lnk" => "Windows PowerShell ISE 5.1 (x86).lnk",
        _ => return None,
    };
    let folder = known(&FOLDERID_CommonPrograms)?.join("Windows PowerShell");
    if file.exists()
        || !folder
            .to_str()?
            .eq_ignore_ascii_case(file.parent()?.to_str()?)
    {
        return None;
    }
    let current = folder.join(name);
    current
        .is_file()
        .then(|| current.to_string_lossy().into_owned())
}

pub fn open(path: &str) -> Result<(), String> {
    open_with_mask(path, 0)
}
/// A GPUI background worker has no shell message pump after this call. Finish
/// DDE activation before returning it to the executor.
pub(crate) fn open_on_worker(path: &str) -> Result<(), String> {
    let com =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    let start = std::time::Instant::now();
    let result = open_with_mask(path, SEE_MASK_NOASYNC);
    if com {
        unsafe { CoUninitialize() }
    }
    crate::diagnostics::info(
        "shell.open",
        format_args!(
            "accepted={} elapsed_ms={}",
            result.is_ok(),
            start.elapsed().as_millis()
        ),
    );
    result
}
fn open_with_mask(path: &str, mask: u32) -> Result<(), String> {
    if path == ARGUS {
        if windows_tasks() {
            return execute_native("taskmgr.exe", mask);
        }
        let exe = argus().ok_or("没有找到随桌面提供的 argus.exe，请检查安装目录。")?;
        let mut cmd = Command::new(&exe);
        if let Some(parent) = exe.parent() {
            cmd.current_dir(parent);
        }
        return cmd.spawn().map(|_| ()).map_err(|e| {
            crate::diagnostics::io_error("argus.launch", &e);
            format!("无法打开活动监视器，{e}")
        });
    }
    let current = current_system_shortcut(path)
        .or_else(|| packaged::installed(path).map(|app| app.entry.unwrap_or(app.file)));
    let path = current.as_deref().unwrap_or(path);
    if windows_files() {
        // Let Windows preserve shortcut arguments and the user's explicit
        // choice to launch an application, including a separate Arke install.
        return execute_native(
            if is_recycle_bin(path) {
                RECYCLE_BIN
            } else {
                path
            },
            mask,
        );
    }
    let link = link_details(path);
    if path.eq_ignore_ascii_case(r"shell:AppsFolder\Microsoft.Windows.Explorer")
        || path.eq_ignore_ascii_case("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}")
        || system_explorer(path)
        || link
            .as_ref()
            .is_some_and(|(target, args)| !args && system_explorer(target))
        || is_arke(path)
        || (Path::new(path)
            .file_name()
            .is_some_and(|n| n.eq_ignore_ascii_case("Arke.lnk"))
            && link.as_ref().is_some_and(|(target, _)| is_arke(target)))
    {
        return file_manager(None, None);
    }

    if is_recycle_bin(path) {
        return file_manager(Some(RECYCLE_BIN), None);
    }
    if Path::new(path).is_dir() {
        return file_manager(Some(path), None);
    }
    if let Some((ref target, _)) = link
        && Path::new(target).is_dir()
    {
        return file_manager(Some(target), None);
    }
    execute_native(path, mask)
}
fn execute_native(path: &str, mask: u32) -> Result<(), String> {
    let file = HSTRING::from(path);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: mask,
        lpVerb: w!("open"),
        lpFile: PCWSTR(file.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    unsafe { ShellExecuteExW(&mut info) }
        .map_err(|e| format!("无法打开 {}，错误代码 0x{:08X}", label(path), e.code().0))
}
pub fn properties(path: &str) -> Result<(), String> {
    if !windows_files()
        && Path::new(path).is_absolute()
        && let Some(exe) = arke()
        && arke_window(&exe)
            .arg("--properties")
            .arg(path)
            .spawn()
            .is_ok()
    {
        return Ok(());
    }
    windows_properties(path)
}
pub fn reveal(path: &str) -> Result<(), String> {
    let target = link_target(path).or_else(|| packaged::installed(path).map(|app| app.file));
    let file = target
        .as_deref()
        .filter(|p| Path::new(p).is_absolute())
        .unwrap_or(path);
    let path = Path::new(file);
    if path.parent().is_none() {
        return file_manager(Some(file), None);
    }
    if windows_files() {
        // An absolute PIDL with no children selects this item in its parent.
        unsafe {
            let mut pidl = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(file), None, &mut pidl, 0, None)
                .map_err(|e| format!("无法定位文件，{e}"))?;
            let result = SHOpenFolderAndSelectItems(pidl, None, 0);
            CoTaskMemFree(Some(pidl.cast()));
            return result.map_err(|e| format!("无法打开文件所在位置，{e}"));
        }
    }
    let exe = arke().ok_or("未找到 Arke，请将 arke.exe 放在桌面程序旁。")?;
    arke_window(&exe)
        .arg("--select")
        .arg(path)
        .spawn()
        .map(|_| ())
        .map_err(|e| e.to_string())
}
pub fn windows_properties(path: &str) -> Result<(), String> {
    if unsafe { SHObjectProperties(None, SHOP_FILEPATH, &HSTRING::from(path), PCWSTR::null()) }
        .as_bool()
    {
        Ok(())
    } else {
        Err("无法读取项目属性".into())
    }
}
pub fn new_folder() -> Result<(), String> {
    let desktop = desktop_path();
    for i in 1..1000 {
        let name = if i == 1 {
            "新建文件夹".to_owned()
        } else {
            format!("新建文件夹 ({i})")
        };
        match fs::create_dir(desktop.join(name)) {
            Ok(()) => return Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.to_string()),
        }
    }
    Err("没有可用的文件夹名称".into())
}

#[derive(Clone, PartialEq, Debug)]
pub struct Task {
    pub handle: isize,
    pub pid: u32,
    pub title: String,
    pub path: String,
    pub app_id: Option<String>,
}
impl Task {
    pub fn matches(&self, target: &str) -> bool {
        packaged::same_executable(&self.path, target)
            || self
                .app_id
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(target))
    }
}

pub(crate) fn app_id(h: HANDLE) -> Option<String> {
    use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
    let mut buf = [0u16; 256];
    let mut len = buf.len() as u32;
    unsafe { GetApplicationUserModelId(h, &mut len, Some(PWSTR(buf.as_mut_ptr()))) }
        .ok()
        .ok()?;
    let id = String::from_utf16_lossy(&buf[..(len as usize).min(buf.len())]);
    let id = id.trim_end_matches(char::from(0));
    (!id.is_empty()).then(|| format!("shell:AppsFolder\\{id}"))
}

// Browser apps can share both an executable and a process with ordinary tabs.
// Use the window's explicit AppUserModelID when it identifies a web app.
fn web_app_id(h: HWND) -> Option<String> {
    use windows::Win32::System::Com::StructuredStorage::{
        PropVariantClear, PropVariantToStringAlloc,
    };
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };
    const APP_ID: PROPERTYKEY = PROPERTYKEY {
        fmtid: GUID::from_u128(0x9f4c2855_9f79_4b39_a8d0_e1d42de1d5f3),
        pid: 5,
    };
    unsafe {
        let store: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let mut value = store.GetValue(&APP_ID).ok()?;
        let text = PropVariantToStringAlloc(&value);
        let _ = PropVariantClear(&mut value);
        let text = text.ok()?;
        let id = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        id.filter(|s| s.contains("_crx_"))
    }
}

#[derive(Default)]
struct WindowScan {
    windows: Vec<Task>,
    // Process IDs can be reused after this enumeration. Never cache them globally.
    processes: std::collections::HashMap<u32, (String, Option<String>)>,
}

fn process_info(pid: u32) -> (String, Option<String>) {
    unsafe {
        let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return Default::default();
        };
        let mut buf = [0u16; 2048];
        let mut n = buf.len() as u32;
        let path =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut n)
                .map(|()| String::from_utf16_lossy(&buf[..n as usize]))
                .unwrap_or_default();
        let id = self::app_id(h);
        let _ = CloseHandle(h);
        (path, id)
    }
}

unsafe extern "system" fn visit(window: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let scan = &mut *(data.0 as *mut WindowScan);
        if !IsWindowVisible(window).as_bool()
            || GetWindowLongPtrW(window, GWL_EXSTYLE) as u32
                & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0)
                != 0
            || (!IsIconic(window).as_bool() && !has_area(window))
        {
            return BOOL(1);
        }
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == std::process::id() || pid == 0 || window == GetShellWindow() {
            return BOOL(1);
        }
        if GetWindow(window, GW_OWNER).is_ok()
            && GetWindowLongPtrW(window, GWL_EXSTYLE) & WS_EX_APPWINDOW.0 as isize == 0
        {
            return BOOL(1);
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(window, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4);
        if cloaked != 0 {
            return BOOL(1);
        }
        let mut name = [0u16; 512];
        let len = GetWindowTextW(window, &mut name);
        if len <= 0 {
            return BOOL(1);
        }
        let title = String::from_utf16_lossy(&name[..len as usize]);
        let (path, mut app_id) = scan
            .processes
            .entry(pid)
            .or_insert_with(|| process_info(pid))
            .clone();
        if !path.is_empty()
            && !path.ends_with(r"\ShellExperienceHost.exe")
            && !path.ends_with(r"\SearchHost.exe")
        {
            if path
                .rsplit('\\')
                .next()
                .is_some_and(|s| s.eq_ignore_ascii_case("chrome.exe"))
            {
                app_id = web_app_id(window).or(app_id);
            }
            scan.windows.push(Task {
                handle: window.0 as isize,
                app_id,
                pid,
                title,
                path,
            });
        }
        BOOL(1)
    }
}
pub(crate) fn window_executable(window: HWND) -> Option<PathBuf> {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(window, Some(&mut pid));
        if pid == 0 || pid == std::process::id() {
            return None;
        }
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut size = buf.len() as u32;
        let result =
            QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut size);
        let _ = CloseHandle(h);
        result.ok()?;
        Some(PathBuf::from(String::from_utf16_lossy(
            &buf[..size as usize],
        )))
    }
}
fn system_host(window: HWND) -> Option<String> {
    let path = window_executable(window)?;
    let root = PathBuf::from(std::env::var_os("SystemRoot")?).join("SystemApps");
    if !path
        .to_str()?
        .to_ascii_lowercase()
        .starts_with(&format!("{}\\", root.display()).to_ascii_lowercase())
    {
        return None;
    }
    Some(path.file_name()?.to_str()?.to_ascii_lowercase())
}
fn start_visible() -> bool {
    unsafe {
        let mut after = None;
        while let Ok(h) = FindWindowExW(None, after, w!("Windows.UI.Core.CoreWindow"), None) {
            after = Some(h);
            if !IsWindowVisible(h).as_bool() {
                continue;
            }
            let mut cloaked = 0u32;
            if DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).is_ok()
                && cloaked == 0
                && system_host(h).as_deref() == Some("startmenuexperiencehost.exe")
            {
                return true;
            }
        }
    }
    false
}
pub fn application_in_front(main: isize, preview: bool) -> Option<bool> {
    unsafe {
        let h = GetForegroundWindow();
        if h.is_invalid() || !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() {
            return None;
        }
        if h.0 as isize == main {
            return preview.then_some(false);
        }
        if (!preview && crate::native::board_selected(h))
            || crate::native::is_board(h)
            || h == GetShellWindow()
        {
            return Some(false);
        }
        let mut class = [0u16; 100];
        let n = GetClassNameW(h, &mut class);
        match String::from_utf16_lossy(&class[..n as usize]).as_str() {
            "WorkerW" | "Progman" => Some(false),
            "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "NotifyIconOverflowWindow" | "#32768" => {
                None
            }
            _ => {
                let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
                (ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0).then_some(true)
            }
        }
    }
}
pub fn system_panel(fg: HWND) -> Option<crate::Panel> {
    match system_host(fg)?.as_str() {
        "startmenuexperiencehost.exe" => Some(crate::Panel::Launch),
        "searchhost.exe" | "searchapp.exe" => Some(if start_visible() {
            crate::Panel::Launch
        } else {
            crate::Panel::Search
        }),
        _ => None,
    }
}
fn explorer_class(class: &str) -> bool {
    matches!(class, "CabinetWClass" | "ExploreWClass")
}
fn system_explorer(path: &str) -> bool {
    if !Path::new(path)
        .file_name()
        .is_some_and(|n| n.eq_ignore_ascii_case("explorer.exe"))
    {
        return false;
    }
    let Some(root) = std::env::var_os("SystemRoot") else {
        return false;
    };
    PathBuf::from(root)
        .join("explorer.exe")
        .to_string_lossy()
        .eq_ignore_ascii_case(path)
}
pub(crate) fn is_explorer(t: &Task) -> bool {
    if !system_explorer(&t.path) {
        return false;
    }
    let mut class = [0u16; 128];
    let n = unsafe { GetClassNameW(HWND(t.handle as _), &mut class) };
    explorer_class(&String::from_utf16_lossy(&class[..n as usize]))
}
pub fn explorer_windows() -> Vec<Task> {
    tasks().into_iter().filter(is_explorer).collect()
}
pub fn built_in_app(t: &Task) -> Option<&'static str> {
    if is_explorer(t) {
        return Some("文件资源管理器");
    }
    let path = Path::new(&t.path);
    let name = path.file_name()?.to_str()?.to_ascii_lowercase();
    let root = std::env::var_os("SystemRoot")?;
    let system = Path::new(&root);
    let package = PathBuf::from(std::env::var_os("ProgramFiles")?).join("WindowsApps");
    let path = t.path.to_ascii_lowercase();
    if ![system, package.as_path()]
        .iter()
        .any(|base| path.starts_with(&format!("{}\\", base.display()).to_ascii_lowercase()))
    {
        return None;
    }
    match name.as_str() {
        "systemsettings.exe" => Some("Windows 设置"),
        "notepad.exe" => Some("记事本"),
        "calculatorapp.exe" | "calc.exe" => Some("计算器"),
        "mspaint.exe" => Some("画图"),
        "photos.exe" | "microsoft.photos.exe" => Some("照片"),
        "snippingtool.exe" => Some("截图工具"),
        "control.exe" => Some("控制面板"),
        _ => None,
    }
}
pub fn close_window(task: &Task) -> Result<(), String> {
    unsafe {
        let mut pid = 0;
        let h = HWND(task.handle as _);
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid != task.pid {
            return Err("窗口已经关闭".into());
        }
        PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0)).map_err(|e| e.to_string())
    }
}
pub(crate) fn tasks_in_worker() -> Vec<Task> {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = tasks();
    if com {
        unsafe { CoUninitialize() };
    }
    result
}
pub fn tasks() -> Vec<Task> {
    let mut scan = WindowScan::default();
    unsafe {
        #[cfg(test)]
        if let Some(desktop) = crate::native::stress::test_desktop() {
            use windows::Win32::System::StationsAndDesktops::EnumDesktopWindows;
            // A freshly created desktop may have no windows to enumerate.
            let _ =
                EnumDesktopWindows(Some(desktop), Some(visit), LPARAM((&raw mut scan) as isize));
            return scan.windows;
        }
        let _ = EnumWindows(Some(visit), LPARAM((&raw mut scan) as isize));
    }
    scan.windows
}
fn has_area(window: HWND) -> bool {
    let mut rect = RECT::default();
    (unsafe { GetWindowRect(window, &mut rect).is_ok() })
        && rect.right > rect.left
        && rect.bottom > rect.top
}
pub fn foreground_handle() -> isize {
    unsafe { GetForegroundWindow() }.0 as isize
}
pub fn foreground_changed(previous: isize, task: &Task) -> bool {
    let current = foreground_handle();
    current != 0 && current != previous && current != task.handle
}
pub(crate) fn can_minimize(task: &Task) -> bool {
    let h = HWND(task.handle as _);
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        pid != 0
            && pid == task.pid
            && IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && has_area(h)
    }
}
pub fn in_front(task: &Task) -> bool {
    owns_window(task, foreground_handle())
}
pub(crate) fn owns_window(task: &Task, active: isize) -> bool {
    if active == 0 {
        return false;
    }
    unsafe {
        let h = HWND(active as _);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        pid == task.pid
            && (h.0 as isize == task.handle
                || GetAncestor(h, GA_ROOTOWNER).0 as isize == task.handle)
            && IsWindowVisible(h).as_bool()
            && !IsIconic(h).as_bool()
            && has_area(h)
    }
}
pub(crate) fn wechat_main_class(task: &Task) -> bool {
    let h = HWND(task.handle as _);
    let mut class = [0u16; 64];
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid != task.pid {
            return false;
        }
        let n = GetClassNameW(h, &mut class) as usize;
        matches!(
            String::from_utf16_lossy(&class[..n]).as_str(),
            "WeChatMainWndForPC" | "WeixinMainWndForPC"
        )
    }
}
pub(crate) fn window_state_command(task: &Task, minimize: bool) -> Result<(), String> {
    // Use the normal system command for apps that handle their own frame or
    // minimize to the tray. Never wait for a third party's message loop.
    let h = HWND(task.handle as _);
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
        if pid == 0 || pid != task.pid {
            return Err("窗口已关闭".into());
        }
        if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() == minimize {
            return Ok(());
        }
        let command = if minimize { SC_MINIMIZE } else { SC_RESTORE };
        PostMessageW(Some(h), WM_SYSCOMMAND, WPARAM(command as usize), LPARAM(0))
    }
    .map_err(|e| {
        crate::diagnostics::error(
            "dock.command",
            format_args!("minimize={minimize} failed={}", e.code().0),
        );
        "系统未允许切换此窗口".to_owned()
    })
}

pub fn activate(task: &Task, minimize: bool) -> Result<(), String> {
    let h = HWND(task.handle as _);
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(h, Some(&mut pid));
        if pid != task.pid || !IsWindow(Some(h)).as_bool() {
            return Err("窗口已关闭".into());
        }
        if minimize {
            if !ShowWindowAsync(h, SW_MINIMIZE).as_bool() {
                crate::diagnostics::info("dock.minimize", "async_request_rejected");
                return window_state_command(task, true);
            }
        } else {
            if IsIconic(h).as_bool() {
                if thread == GetCurrentThreadId() {
                    let _ = ShowWindow(h, SW_RESTORE);
                } else if !ShowWindowAsync(h, SW_RESTORE).as_bool() {
                    crate::diagnostics::info("dock.restore", "async_request_rejected");
                    window_state_command(task, false)?;
                }
            }
            let popup = GetLastActivePopup(h);
            let prefer_main = crate::dock_apps::main_window(task)
                && GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_DISABLED.0 == 0;
            let focus = if !prefer_main
                && popup != h
                && IsWindowVisible(popup).as_bool()
                && GetAncestor(popup, GA_ROOTOWNER) == h
            {
                popup
            } else {
                h
            };
            if !SetForegroundWindow(focus).as_bool() && GetForegroundWindow() != focus {
                return Err("无法将窗口切换到前台".into());
            }
        }
    }
    Ok(())
}
pub fn link_target(path: &str) -> Option<String> {
    link_details(path).map(|(target, _)| target)
}

/// Match only one ordinary directory. Shell commands, namespace paths, files
/// and Explorer switches such as /select must keep their native semantics.
fn explorer_folder(args: &str) -> Option<&str> {
    let s = args.trim();
    let s = if let Some(start) = s.strip_prefix('"') {
        start.strip_suffix('"')?
    } else {
        s
    };
    if s.contains('"') || s.starts_with(r"\\?\") || s.starts_with(r"\\.\") {
        return None;
    }
    let p = Path::new(s);
    (p.is_absolute() && p.is_dir()).then_some(s)
}
pub(crate) fn link_details(path: &str) -> Option<(String, bool)> {
    if !path.to_ascii_lowercase().ends_with(".lnk") {
        return None;
    }
    unsafe {
        use windows::core::Interface;
        let link: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).ok()?;
        let file: IPersistFile = link.cast().ok()?;
        let current = current_system_shortcut(path);
        file.Load(
            &HSTRING::from(current.as_deref().unwrap_or(path)),
            STGM_READ,
        )
        .ok()?;
        let mut out = [0u16; 2048];
        link.GetPath(&mut out, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)
            .ok()?;
        let n = out.iter().position(|c| *c == 0)?;
        let target = String::from_utf16_lossy(&out[..n]);
        let has_arguments = if system_explorer(&target) {
            out.fill(0);
            if link.GetArguments(&mut out).is_err() {
                true
            } else if let Some(count) = out.iter().position(|c| *c == 0) {
                let args = String::from_utf16_lossy(&out[..count]);
                if let Some(folder) = explorer_folder(&args) {
                    return Some((folder.to_owned(), true));
                }
                !args.trim().is_empty()
            } else {
                true
            }
        } else if crate::tray::steam_exe(&target) {
            out[0] = 0;
            link.GetArguments(&mut out).is_err() || out[0] != 0
        } else {
            false
        };
        (n > 0).then_some((target, has_arguments))
    }
}
pub fn thumbnail(path: &str) -> Option<Arc<gpui::RenderImage>> {
    let extension = Path::new(path).extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        extension.as_str(),
        "jpg" | "jpeg" | "gif" | "png" | "webp" | "bmp" | "heic" | "tif" | "tiff" | "avif"
    ) {
        return None;
    }
    shell_picture(path, SIIGBF_THUMBNAILONLY)
}
pub fn icon(path: &str) -> Option<Arc<gpui::RenderImage>> {
    shell_picture(path, SIIGBF_ICONONLY | SIIGBF_BIGGERSIZEOK)
}
fn shell_picture(path: &str, flags: SIIGBF) -> Option<Arc<gpui::RenderImage>> {
    unsafe {
        let factory: IShellItemImageFactory =
            SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()?;
        let bitmap = factory.GetImage(SIZE { cx: 64, cy: 64 }, flags).ok()?;
        let result = read_bitmap(bitmap);
        let _ = DeleteObject(bitmap.into());
        result
    }
}
fn read_bitmap(bitmap: HBITMAP) -> Option<Arc<gpui::RenderImage>> {
    let mut b = BITMAP::default();
    unsafe {
        if GetObjectW(
            bitmap.into(),
            size_of::<BITMAP>() as i32,
            Some((&raw mut b).cast()),
        ) == 0
        {
            return None;
        }
        let (width, height) = (b.bmWidth, b.bmHeight);
        if !(1..=512).contains(&width) || !(1..=512).contains(&height) {
            return None;
        }
        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bytes = vec![0u8; (width * height * 4) as usize];
        let dc = CreateCompatibleDC(None);
        if dc.is_invalid() {
            return None;
        }
        let n = GetDIBits(
            dc,
            bitmap,
            0,
            height as u32,
            Some(bytes.as_mut_ptr().cast()),
            &mut info,
            DIB_RGB_COLORS,
        );
        let _ = DeleteDC(dc);
        if n != height {
            return None;
        }
        let pixels = image::RgbaImage::from_raw(width as u32, height as u32, bytes)?;
        Some(Arc::new(gpui::RenderImage::new(vec![image::Frame::new(
            pixels,
        )])))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_ordinary_explorer_directory_arguments_are_redirected() {
        let path = std::env::temp_dir();
        let folder = path.to_str().unwrap();
        assert_eq!(explorer_folder(folder), Some(folder));
        assert_eq!(explorer_folder(&format!("  \"{folder}\" ")), Some(folder));
        for arg in [
            String::new(),
            format!("/select,\"{folder}\""),
            format!(" /e,\"{folder}\""),
            format!("\"{folder}\" /separate"),
            format!("\"{folder}\" \"{folder}\""),
            format!("\"{folder}"),
            "shell:AppsFolder".to_owned(),
            "relative".to_owned(),
            std::env::current_exe().unwrap().display().to_string(),
        ] {
            assert!(explorer_folder(&arg).is_none());
        }
        let root = PathBuf::from(std::env::var_os("SystemRoot").unwrap());
        assert!(system_explorer(root.join("EXPLORER.EXE").to_str().unwrap()));
        assert!(!system_explorer(
            root.join("other").join("explorer.exe").to_str().unwrap()
        ));
    }
    #[test]
    fn recycle_bin_paths_share_one_live_icon() {
        for path in [
            RECYCLE_BIN,
            "::{645ff040-5081-101b-9f08-00aa002f954e}",
            "shell:::{645FF040-5081-101B-9F08-00AA002F954E}",
            "plain:shell:RecycleBinFolder",
        ] {
            assert!(is_recycle_bin(path));
        }
        assert!(!is_recycle_bin("::{20D04FE0-3AEA-1069-A2D8-08002B30309D}"));
        assert!(!is_recycle_bin(r"C:\回收站"));
    }

    #[test]
    fn only_the_file_manager_uses_the_bundled_executable() {
        assert!(is_arke(r"D:\Program Files\Arke\Arke.EXE"));
        assert!(is_arke("arke.exe"));
        assert!(!is_arke(r"C:\Apps\OtherArke.exe"));
        assert!(!is_arke("Arke.txt"));
    }
    #[test]
    fn explorer_routes_preserve_paths_and_encode_search_as_one_query() {
        assert_eq!(explorer_target(None, None), "shell:MyComputerFolder");
        assert_eq!(explorer_target(Some(RECYCLE_BIN), None), RECYCLE_BIN);
        let dir = r"D:\我的文件\设计 & 资料";
        assert_eq!(explorer_target(Some(dir), None), dir);
        assert_eq!(
            explorer_target(None, Some("图 &a#%")),
            "search-ms:query=%E5%9B%BE%20%26a%23%25"
        );
    }
    #[test]
    fn desktop_windows_use_the_supplied_arke_copy() {
        let path = Path::new(r"C:\Desktop Preview\arke.exe");
        let cmd = arke_window(path);
        assert_eq!(cmd.get_program(), path);
        assert_eq!(cmd.get_args().collect::<Vec<_>>(), ["--no-resident"]);
    }
    #[test]
    fn only_folder_windows_can_close_on_start() {
        for class in [
            "Progman",
            "WorkerW",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Windows.UI.Core.CoreWindow",
            "",
        ] {
            assert!(!explorer_class(class))
        }
        for class in ["CabinetWClass", "ExploreWClass"] {
            assert!(explorer_class(class))
        }
    }
    #[test]
    fn shell_names() {
        assert_eq!(label(r"C:\A\A.B.LNK"), "A.B");
        assert_eq!(label(r"C:\A\photo.jpg"), "photo.jpg");
    }
    #[test]
    #[ignore = "samples current top-level application windows without activation"]
    fn live_task_scan_cost() {
        let mut samples = Vec::with_capacity(160);
        let mut count = 0;
        for _ in 0..160 {
            let start = std::time::Instant::now();
            let tasks = tasks_in_worker();
            samples.push(start.elapsed().as_micros());
            count = count.max(tasks.len());
        }
        samples.sort_unstable();
        println!(
            "task scan iterations={} peak_windows={count} p50_us={} p95_us={} max_us={}",
            samples.len(),
            samples[79],
            samples[151],
            samples[159]
        );
    }

    #[test]
    fn queries_real_desktop() {
        assert!(desktop_path().is_absolute());
        let _ = desktop_entries();
        let _ = tasks();
    }
}
