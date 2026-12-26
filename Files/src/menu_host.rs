//! The Windows menu loads registered Shell extensions. Host them in a disposable
//! copy of the calling executable, with its own STA, window and message loop.
//! No extension is loaded in the file browser or dock for the menu.
use anyhow::{Context, Result, bail, ensure};
use desktop_kit::shell::{file_selection, parsing_name};
use std::{
    cell::RefCell,
    ffi::OsString,
    io::{Read, Write},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::PathBuf,
    process::{Command, Stdio},
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM},
        System::{
            Com::CoTaskMemFree,
            LibraryLoader::GetModuleHandleW,
            Ole::{OleInitialize, OleUninitialize},
        },
        UI::{HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{Interface, PCSTR, w},
};

pub const HOST: &str = "--native-file-menu";
const LIMIT: usize = 16 * 1024 * 1024;
const MAX_FILES: usize = 32_768;

// Only carry a selection and the point of the gesture. A handler can be
// invoked only by choosing its item in the actual Windows menu.
#[derive(serde::Serialize, serde::Deserialize)]
struct Payload {
    source: usize,
    pid: u32,
    front: usize,
    x: i32,
    y: i32,
    paths: Vec<Vec<u16>>,
}
impl Payload {
    fn paths(&self) -> Result<Vec<PathBuf>> {
        ensure!(
            (1..=MAX_FILES).contains(&self.paths.len()),
            "请选择较少的项目"
        );
        self.paths
            .iter()
            .map(|p| {
                ensure!(
                    !p.is_empty() && p.len() <= 32767 && !p.contains(&0),
                    "路径无效"
                );
                let path = PathBuf::from(OsString::from_wide(p));
                ensure!(
                    path.is_absolute()
                        || (self.paths.len() == 1
                            && path
                                .to_str()
                                .is_some_and(|s| s.starts_with("shell:") || s.starts_with("::{"))),
                    "请使用文件的完整路径"
                );
                Ok(path)
            })
            .collect()
    }
    fn valid(&self) -> bool {
        let mut pid = 0;
        let owner = HWND(self.source as _);
        unsafe {
            GetWindowThreadProcessId(owner, Some(&mut pid)) != 0 && pid != 0 && pid == self.pid
        }
    }
    fn still_active(&self) -> bool {
        if !self.valid() {
            return false;
        }
        let active = unsafe { GetForegroundWindow() };
        if active.0 as usize == self.front {
            return true;
        }
        let mut pid = 0;
        unsafe {
            GetWindowThreadProcessId(active, Some(&mut pid));
        }
        pid == self.pid
    }
}

/// Capture the point on the UI thread and run all IPC and waiting elsewhere.
pub struct Request {
    source: usize,
    front: usize,
    point: POINT,
    files: Vec<PathBuf>,
}
impl Request {
    pub fn capture(source: HWND, files: Vec<PathBuf>) -> Result<Self> {
        ensure!(
            (1..=MAX_FILES).contains(&files.len()),
            "请在选择 1 至 32768 个项目后重试"
        );
        let mut point = POINT::default();
        unsafe { GetCursorPos(&mut point)? };
        Ok(Self {
            source: source.0 as usize,
            front: unsafe { GetForegroundWindow() }.0 as usize,
            point,
            files,
        })
    }
    pub async fn open(self) -> Result<bool> {
        let (tx, rx) = async_channel::bounded(1);
        std::thread::Builder::new()
            .name("menu-request".into())
            .spawn(move || {
                let _ = tx.send_blocking(self.run());
            })?;
        rx.recv().await.context("Windows 菜单进程不可用")?
    }
    fn run(self) -> Result<bool> {
        let program = std::env::current_exe()?;
        let mut command = Command::new(&program);
        command
            .current_dir(program.parent().context("无法确定程序目录")?)
            .arg(HOST);
        self.send(command)
    }
    fn send(self, mut cmd: Command) -> Result<bool> {
        // Bound memory before collecting the UTF-16 representation too.
        ensure!(
            self.files
                .iter()
                .map(|p| p.as_os_str().len())
                .sum::<usize>()
                <= LIMIT,
            "选中的路径总长度超出菜单上限"
        );
        let payload = Payload {
            source: self.source,
            pid: std::process::id(),
            front: self.front,
            x: self.point.x,
            y: self.point.y,
            paths: self
                .files
                .iter()
                .map(|p| p.as_os_str().encode_wide().collect())
                .collect(),
        };
        let bytes = serde_json::to_vec(&payload)?;
        ensure!(bytes.len() <= LIMIT, "选中的路径总长度超出菜单上限");
        let mut child = cmd
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .spawn()
            .context("无法启动 Windows 菜单")?;
        // The host needs foreground permission from the application receiving
        // the user gesture. It rechecks the active window after loading.
        unsafe {
            let _ = AllowSetForegroundWindow(child.id());
        }
        let result = child
            .stdin
            .take()
            .context("无法传递选中项")?
            .write_all(&bytes);
        let status = child.wait()?;
        match status.code() {
            Some(0) => {
                result?;
                Ok(false)
            }
            Some(10) => {
                result?;
                Ok(true)
            }
            Some(11) => bail!("Windows 菜单加载时间过长，请检查已安装的右键扩展"),
            _ => bail!("Windows 菜单无法打开或扩展已退出，请重试"),
        }
    }
}

pub fn host() -> i32 {
    let result = (|| -> Result<_> {
        let mut data = vec![];
        std::io::stdin()
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut data)?;
        ensure!(data.len() <= LIMIT, "选择过长");
        let payload: Payload = serde_json::from_slice(&data)?;
        let paths = payload.paths()?;
        ensure!(payload.valid(), "源窗口已关闭");
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            OleInitialize(None)?;
        }
        let result = show(payload, paths);
        unsafe { OleUninitialize() };
        result
    })();
    match result {
        Ok(true) => 10,
        Ok(false) => 0,
        Err(_) => 1,
    }
}

struct Menu(HMENU);
impl Drop for Menu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}
struct Owner(HWND);
impl Drop for Owner {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
        ACTIVE.with(|v| {
            v.take();
        });
    }
}
thread_local! {
    static ACTIVE:RefCell<Option<IContextMenu>>=const{RefCell::new(None)};
}
unsafe extern "system" fn route(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        #[cfg(all(test, feature = "visual-tests"))]
        if msg == WM_ENTERMENULOOP {
            ENTRIES.with(|v| v.set(v.get() + 1));
            let _ = PostMessageW(Some(hwnd), WM_CANCELMODE, WPARAM(0), LPARAM(0));
        }
        if matches!(
            msg,
            WM_INITMENUPOPUP | WM_DRAWITEM | WM_MEASUREITEM | WM_MENUCHAR
        ) && let Some(obj) = ACTIVE.with(|v| v.borrow().clone())
        {
            let mut result = LRESULT(0);
            if let Ok(m3) = obj.cast::<IContextMenu3>() {
                if m3.HandleMenuMsg2(msg, wp, lp, Some(&mut result)).is_ok() {
                    return result;
                }
            } else if msg != WM_MENUCHAR
                && let Ok(m2) = obj.cast::<IContextMenu2>()
                && m2.HandleMenuMsg(msg, wp, lp).is_ok()
            {
                return LRESULT(isize::from(msg != WM_INITMENUPOPUP));
            }
        }
        DefWindowProcW(hwnd, msg, wp, lp)
    }
}
fn owner(p: &Payload) -> Result<Owner> {
    unsafe {
        let module = GetModuleHandleW(None)?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(route),
            lpszClassName: w!("DesktopFiles.NativeMenu.1"),
            hInstance: module.into(),
            ..Default::default()
        };
        ensure!(RegisterClassW(&class) != 0, "菜单窗口不可用");
        let window = Owner(CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_LAYERED,
            class.lpszClassName,
            None,
            WS_POPUP,
            p.x,
            p.y,
            1,
            1,
            None,
            None,
            Some(class.hInstance),
            None,
        )?);
        SetLayeredWindowAttributes(window.0, COLORREF(0), 0, LWA_ALPHA)?;
        Ok(window)
    }
}
fn handler(owner: HWND, paths: &[PathBuf]) -> Result<IContextMenu> {
    unsafe {
        if let [one] = paths {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&parsing_name(one), None, &mut id, 0, None)?;
            let mut child = std::ptr::null_mut();
            let result = SHBindToParent::<IShellFolder>(id, Some(&mut child))
                .and_then(|parent| parent.GetUIObjectOf::<IContextMenu>(owner, &[child], None));
            CoTaskMemFree(Some(id.cast()));
            return Ok(result?);
        }
        let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(&file_selection(paths)?)?;
        Ok(items.BindToHandler(None, &BHID_SFUIObject)?)
    }
}
fn show(p: Payload, paths: Vec<PathBuf>) -> Result<bool> {
    // Only the load stage has a timeout. A selected command may legitimately
    // wait for user input or perform a long-running operation.
    let (done, gate) = std::sync::mpsc::channel();
    std::thread::Builder::new()
        .name("menu-load".into())
        .spawn(move || {
            if matches!(
                gate.recv_timeout(Duration::from_secs(12)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                std::process::exit(11);
            }
        })?;
    #[cfg(all(test, feature = "visual-tests"))]
    match std::env::var("DESKTOP_TEST_EXTENSION").as_deref() {
        Ok("stalled") => std::thread::sleep(Duration::from_secs(16)),
        Ok("failed") => std::process::exit(18),
        _ => {}
    }
    let window = owner(&p)?;
    let commands = handler(window.0, &paths)?;
    ACTIVE.with(|v| {
        v.replace(Some(commands.clone()));
    });
    unsafe {
        let menu = Menu(CreatePopupMenu()?);
        commands
            .QueryContextMenu(menu.0, 0, 1, 0x6fff, CMF_NORMAL)
            .ok()?;
        let _ = done.send(());
        if !p.still_active() {
            return Ok(false);
        }
        let _ = ShowWindow(window.0, SW_SHOWNOACTIVATE);
        let _ = SetForegroundWindow(window.0);
        let answer = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            p.x,
            p.y,
            None,
            window.0,
            None,
        )
        .0;
        if !(1..=0x6fff).contains(&answer) || !p.valid() {
            return Ok(false);
        }
        let command = CMINVOKECOMMANDINFO {
            cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
            fMask: SEE_MASK_NOASYNC,
            hwnd: window.0,
            lpVerb: PCSTR((answer as usize - 1) as *const u8),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        commands.InvokeCommand(&command)?;
    }
    Ok(true)
}

#[cfg(test)]
#[test]
fn menu_payload_keeps_utf16_and_rejects_incomplete_paths() {
    let make = |path: &str| path.encode_utf16().collect::<Vec<_>>();
    let mut p = Payload {
        source: 0,
        pid: 0,
        front: 0,
        x: -1920,
        y: 100,
        paths: vec![make(r"C:\资料 & 素材\目录 1.txt")],
    };
    assert_eq!(
        p.paths().unwrap()[0],
        PathBuf::from(r"C:\资料 & 素材\目录 1.txt")
    );
    p.paths[0].push(0xd800);
    assert_eq!(
        p.paths().unwrap()[0]
            .as_os_str()
            .encode_wide()
            .collect::<Vec<_>>(),
        p.paths[0]
    );
    p.paths[0].push(0);
    assert!(p.paths().is_err());
    p.paths = vec![make(r"..\资料.txt")];
    assert!(p.paths().is_err());
    p.paths = vec![make(r"shell:RecycleBinFolder")];
    assert!(p.paths().is_ok());
    p.paths.push(make(r"shell:RecycleBinFolder"));
    assert!(p.paths().is_err());
    assert!(!p.valid());
}
#[cfg(all(test, feature = "visual-tests"))]
thread_local! {
    static ENTRIES:std::cell::Cell<u32>=const{std::cell::Cell::new(0)};
}
#[cfg(all(test, feature = "visual-tests"))]
mod tests {
    use super::*;
    #[test]
    #[ignore = "private menu subprocess"]
    fn child() {
        if std::env::var_os("MAC_DESKTOP_TEST_DESKTOP").is_none() {
            return;
        }
        desktop_kit::test_host::isolated(|| {
            desktop_kit::test_host::assert_worker_desktop();
            assert_eq!(host(), 0);
            assert_eq!(ENTRIES.with(|v| v.get()), 1);
            eprintln!(
                "Child recorded WM_ENTERMENULOOP, PID {}",
                std::process::id()
            );
        })
    }

    #[test]
    #[ignore = "isolated windows shell extension menu"]
    fn live_disposable_popup() {
        desktop_kit::test_host::isolated(|| {
            desktop_kit::test_host::assert_worker_desktop();
            let folder = tempfile::tempdir().unwrap();
            let one = folder.path().join("预览 1.txt");
            let two = folder.path().join("测试 2.txt");
            std::fs::write(&one, b"one").unwrap();
            std::fs::write(&two, b"two").unwrap();
            unsafe {
                let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            }
            let parent = Owner(unsafe {
                CreateWindowExW(
                    WS_EX_TOOLWINDOW,
                    w!("STATIC"),
                    w!("menu test"),
                    WS_POPUP | WS_VISIBLE,
                    40,
                    80,
                    640,
                    360,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap()
            });
            for (n, paths) in [
                vec![one.clone()],
                vec![one.clone(), two.clone()],
                vec![folder.path().to_owned()],
            ]
            .into_iter()
            .enumerate()
            {
                let req = Request {
                    source: parent.0.0 as usize,
                    front: unsafe { GetForegroundWindow() }.0 as usize,
                    point: POINT { x: 103, y: 108 },
                    files: paths,
                };
                let mut c = Command::new(std::env::current_exe().unwrap());
                c.args([
                    "--ignored",
                    "--exact",
                    "menu_host::tests::child",
                    "--nocapture",
                ]);
                assert!(!req.send(c).unwrap());
                assert!(unsafe { IsWindow(Some(parent.0)) }.as_bool());
                eprintln!("Isolated native Windows menu {n} shown and cancelled");
            }
            for mode in ["failed", "stalled"] {
                let mut c = Command::new(std::env::current_exe().unwrap());
                c.args([
                    "--ignored",
                    "--exact",
                    "menu_host::tests::child",
                    "--nocapture",
                ])
                .env("DESKTOP_TEST_EXTENSION", mode);
                let req = Request {
                    source: parent.0.0 as usize,
                    front: unsafe { GetForegroundWindow() }.0 as usize,
                    point: POINT { x: 103, y: 108 },
                    files: vec![one.clone()],
                };
                let start = std::time::Instant::now();
                let error = req.send(c).unwrap_err().to_string();
                assert_eq!(error.contains("时间过长"), mode == "stalled", "{error}");
                assert!(unsafe { IsWindow(Some(parent.0)) }.as_bool());
                eprintln!("Parent survived {mode} extension in {:?}", start.elapsed());
            }
            assert_eq!(std::fs::read(&one).unwrap(), b"one");
            assert_eq!(std::fs::read(&two).unwrap(), b"two");
        });
    }
}
