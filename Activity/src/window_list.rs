//! On-demand control of one top-level document at a time. Do not add
//! captions to Task, process snapshots, logs, saved history or MCP.
use crate::{Identity, native};
use anyhow::{Result, ensure};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Activate,
    Minimize,
    Maximize,
    Restore,
    Close,
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Standard,
    Minimized,
    Maximized,
}
impl State {
    pub fn label(self) -> &'static str {
        match self {
            Self::Standard => "正常",
            Self::Minimized => "已最小化",
            Self::Maximized => "已最大化",
        }
    }
}
#[derive(Clone, Debug)]
pub struct Target {
    pub process: Identity,
    raw: isize,
    thread: u32,
    class: u16,
    pub caption: String,
    pub state: State,
    pub can_minimize: bool,
    pub can_maximize: bool,
}
fn visible(hwnd: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(hwnd).as_bool() {
            return false;
        }
        let flags = GetWindowLongW(hwnd, GWL_EXSTYLE) as u32;
        if flags & (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0 != 0
            || (flags & WS_EX_APPWINDOW.0 == 0 && GetWindow(hwnd, GW_OWNER).is_ok())
        {
            return false;
        }
        let mut cloaked = 0u32;
        let _ = DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&raw mut cloaked).cast(),
            size_of::<u32>() as u32,
        );
        cloaked == 0
    }
}
fn target(hwnd: HWND, process: Identity) -> Option<Target> {
    unsafe {
        let mut pid = 0;
        let thread = GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if thread == 0 || pid != process.pid || !visible(hwnd) {
            return None;
        }
        let class = GetClassLongW(hwnd, GCW_ATOM) as u16;
        let style = GetWindowLongW(hwnd, GWL_STYLE) as u32;
        let mut buffer = [0u16; 1025];
        GetWindowTextW(hwnd, &mut buffer);
        Some(Target {
            process,
            thread,
            class,
            raw: hwnd.0 as _,
            caption: native::value(&buffer),
            can_minimize: style & WS_MINIMIZEBOX.0 != 0,
            can_maximize: style & WS_MAXIMIZEBOX.0 != 0,
            state: if IsIconic(hwnd).as_bool() {
                State::Minimized
            } else if IsZoomed(hwnd).as_bool() {
                State::Maximized
            } else {
                State::Standard
            },
        })
    }
}
pub fn list(id: Identity) -> Result<Vec<Target>> {
    ensure!(
        id.pid != std::process::id(),
        "请使用活动监视器的窗口控制按钮"
    );
    let _guard = native::checked(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
    unsafe extern "system" fn visit(hwnd: HWND, ctx: LPARAM) -> BOOL {
        let (id, targets) = unsafe { &mut *(ctx.0 as *mut (Identity, Vec<Target>)) };
        if let Some(t) = target(hwnd, *id) {
            targets.push(t)
        }
        true.into()
    }
    let mut ctx = (id, Vec::<Target>::new());
    unsafe { EnumWindows(Some(visit), LPARAM((&raw mut ctx) as isize))? }
    ctx.1.sort_by(|a, b| a.caption.cmp(&b.caption));
    Ok(ctx.1)
}
impl Target {
    pub fn title(&self) -> &str {
        if self.caption.trim().is_empty() {
            "未命名窗口"
        } else {
            &self.caption
        }
    }
    pub fn apply(&self, op: Command) -> Result<()> {
        let _guard = native::checked(self.process, PROCESS_QUERY_LIMITED_INFORMATION)?;
        let hwnd = HWND(self.raw as _);
        let current = target(hwnd, self.process)
            .filter(|t| t.class == self.class && t.thread == self.thread)
            .ok_or_else(|| anyhow::anyhow!("窗口已关闭或已更换，请刷新"))?;
        let value = match op {
            Command::Activate => return native::activate(self.process, self.raw),
            Command::Close => {
                ensure!(
                    self.caption == current.caption,
                    "窗口标题已变动，请刷新并重新确认"
                );
                SC_CLOSE
            }
            Command::Minimize => {
                ensure!(current.can_minimize, "此窗口不支持最小化");
                SC_MINIMIZE
            }
            Command::Maximize => {
                ensure!(current.can_maximize, "此窗口不支持最大化");
                SC_MAXIMIZE
            }
            Command::Restore => SC_RESTORE,
        };
        // The target handles its normal system command, including any save prompt.
        unsafe { PostMessageW(Some(hwnd), WM_SYSCOMMAND, WPARAM(value as usize), LPARAM(0))? }
        Ok(())
    }
}

/// Translate the captured button-up in the monitor client area, even for
/// another screen to the left or above it. No global input sampling.
pub fn pick(origin: HWND, x: i32, y: i32) -> Option<Identity> {
    use windows::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};
    unsafe {
        let mut pt = POINT { x, y };
        if !ClientToScreen(origin, &mut pt).as_bool() {
            return None;
        }
        let root = GetAncestor(WindowFromPoint(pt), GA_ROOT);
        if root.is_invalid() || root == GetDesktopWindow() || root == GetShellWindow() {
            return None;
        }
        let mut pid = 0;
        if GetWindowThreadProcessId(root, Some(&mut pid)) == 0
            || pid <= 4
            || pid == std::process::id()
        {
            return None;
        }
        native::identity(pid).ok()
    }
}
#[cfg(feature = "visual-tests")]
pub mod fixture {
    use super::*;
    use desktop_kit::test_host;
    use std::{
        os::windows::process::CommandExt,
        process::{Child, Command as Run},
        time::{Duration, Instant},
    };
    use windows::core::w;
    pub fn launch(name: &str) -> Fixture {
        test_host::assert_worker_desktop();
        Fixture(
            Run::new(std::env::current_exe().unwrap())
                .env(FIXTURE, "1")
                .args(["--exact", name, "--ignored", "--nocapture"])
                .creation_flags(0x08000000)
                .spawn()
                .unwrap(),
        )
    }
    const FIXTURE: &str = "ACTIVITY_WINDOW_LIST_FIXTURE";
    pub fn window_pair() {
        if std::env::var_os(FIXTURE).is_none() {
            return;
        }
        test_host::isolated(|| {
            test_host::assert_worker_desktop();
            unsafe {
                let mut pair = vec![];
                for (x, title) in [(50, w!("Document A")), (410, w!("文稿乙"))] {
                    let hwnd = CreateWindowExW(
                        WS_EX_APPWINDOW,
                        w!("STATIC"),
                        title,
                        WS_OVERLAPPEDWINDOW | WS_VISIBLE,
                        x,
                        100,
                        315,
                        180,
                        None,
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    pair.push(hwnd);
                }
                let start = Instant::now();
                while pair.iter().any(|h| IsWindow(Some(*h)).as_bool())
                    && start.elapsed() < Duration::from_secs(15)
                {
                    let mut msg = MSG::default();
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = DispatchMessageW(&msg);
                    }
                    std::thread::sleep(Duration::from_millis(4));
                }
            }
        })
    }
    pub struct Fixture(pub Child);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.0.kill();
            let _ = self.0.wait();
        }
    }
}
#[cfg(all(test, feature = "visual-tests"))]
mod tests {
    use super::*;
    use desktop_kit::test_host;
    use std::time::{Duration, Instant};
    #[test]
    #[ignore = "private-window fixture"]
    fn window_pair() {
        fixture::window_pair()
    }
    fn until(mut check: impl FnMut() -> bool) {
        let start = Instant::now();
        while !check() {
            assert!(
                start.elapsed() < Duration::from_secs(4),
                "window transition timed out"
            );
            std::thread::sleep(Duration::from_millis(16));
        }
    }
    #[test]
    #[ignore = "two windows owned by separate process on isolated desktop"]
    fn live_control_documents() {
        test_host::isolated(|| {
            test_host::assert_worker_desktop();
            let mut app = fixture::launch("window_list::tests::window_pair");
            let id = native::identity(app.0.id()).unwrap();
            until(|| list(id).is_ok_and(|v| v.len() == 2));
            let rows = list(id).unwrap();
            let (a, b) = (&rows[0], &rows[1]);
            assert_eq!(a.title(), "Document A");
            assert_eq!(b.title(), "文稿乙");
            assert_eq!(pick(HWND(b.raw as _), -320, 60), Some(id));
            for _ in 0..16 {
                for (op, want) in [
                    (Command::Minimize, State::Minimized),
                    (Command::Restore, State::Standard),
                    (Command::Maximize, State::Maximized),
                    (Command::Restore, State::Standard),
                ] {
                    a.apply(op).unwrap();
                    until(|| list(id).unwrap()[0].state == want);
                    assert_eq!(list(id).unwrap()[1].state, State::Standard);
                }
            }
            let mut stale = a.clone();
            stale.process.created += 1;
            assert!(stale.apply(Command::Close).is_err());
            stale = a.clone();
            stale.thread += 1;
            assert!(stale.apply(Command::Close).is_err());
            stale = a.clone();
            stale.caption.push('!');
            assert!(stale.apply(Command::Close).is_err());
            assert_eq!(list(id).unwrap().len(), 2);
            a.apply(Command::Close).unwrap();
            until(|| list(id).unwrap().len() == 1);
            assert_eq!(list(id).unwrap()[0].title(), b.title());
            assert!(a.apply(Command::Close).is_err());
            b.apply(Command::Close).unwrap();
            until(|| app.0.try_wait().unwrap().is_some_and(|r| r.success()));
            assert!(b.apply(Command::Activate).is_err());
        });
    }
}
