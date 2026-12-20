//! Opt-in check that shows a normal window, hides it while keeping a test tray
//! icon registered, then restores and destroys the window.
//!
//! Run with `cargo run --example dock_presence_check -- --run`.
//! Use --listen to activate via a manual tray click, or --probe from the
//! round-trip integration test (non-activating and offscreen).

use std::{
    cell::Cell,
    error::Error,
    io,
    mem::size_of,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::{GetWindowRgnBox, NULLREGION},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, FindWindowW,
                IDI_APPLICATION, IsWindow, IsWindowVisible, LoadIconW, MSG, PM_REMOVE,
                PeekMessageW, PostQuitMessage, RegisterClassW, SW_HIDE, SW_RESTORE, SW_SHOW,
                ShowWindow, TranslateMessage, WM_DESTROY, WM_QUIT, WNDCLASSW, WS_OVERLAPPEDWINDOW,
            },
        },
    },
    core::{Error as WindowsError, Result as WindowsResult, w},
};

const TRAY_MESSAGE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 131;
thread_local! {
    static PROBE: Cell<bool> = const { Cell::new(false) };
}
const PHASE_DURATION: Duration = Duration::from_millis(3500);
static STOP: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
const TRAY_ICON_ID: u32 = 0x4d41_0063;

struct OwnedWindow(HWND);

impl OwnedWindow {
    fn close(&mut self) -> WindowsResult<()> {
        if self.0.0.is_null() {
            return Ok(());
        }
        unsafe { DestroyWindow(self.0)? };
        self.0 = HWND::default();
        Ok(())
    }
}

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = DestroyWindow(self.0);
            }
        }
    }
}

struct TrayIcon(NOTIFYICONDATAW);

impl TrayIcon {
    fn add(owner: HWND) -> WindowsResult<Self> {
        let icon = unsafe { LoadIconW(None, IDI_APPLICATION)? };
        let mut data = NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: owner,
            uID: TRAY_ICON_ID,
            uFlags: NIF_ICON | NIF_TIP | NIF_MESSAGE,
            uCallbackMessage: TRAY_MESSAGE,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, unit) in data
            .szTip
            .iter_mut()
            .zip("dock_presence_check".encode_utf16())
        {
            *slot = unit;
        }
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err(WindowsError::from_thread());
        }
        Ok(Self(data))
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.0);
        }
    }
}

fn main() {
    match run() {
        Ok(()) => {}
        Err(error) => {
            eprintln!("dock_presence_check: {error}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    match args.as_slice() {
        [] => {
            println!("Opt-in only. Run with: cargo run --example dock_presence_check -- --run");
            return Ok(());
        }
        [arg] if arg == "--run" || arg == "--background-cycle" => {}
        [arg] if arg == "--listen" || arg == "--probe" => {}
        _ => {
            let help = "expected --run, --background-cycle, --listen or --probe";
            return Err(io::Error::other(help).into());
        }
    }

    let instance: HINSTANCE = unsafe { GetModuleHandleW(None)? }.into();
    let class = WNDCLASSW {
        hInstance: instance,
        lpszClassName: w!("MACDesktopDockPresenceCheck"),
        lpfnWndProc: Some(window_proc),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(WindowsError::from_thread().into());
    }

    let cycle = args[0] == "--background-cycle";
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            w!("MAC Desktop Dock presence check"),
            WS_OVERLAPPEDWINDOW,
            if cycle { -30000 } else { 120 },
            if cycle { -30000 } else { 100 },
            520,
            320,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    let mut window = OwnedWindow(window);
    let original_hwnd = window.0;
    let tray = TrayIcon::add(window.0)?;
    if !cycle && args[0] != "--run" {
        let probe = args[0] == "--probe";
        PROBE.set(probe);
        if probe {
            thread::spawn(|| {
                use std::io::Read;
                let _ = std::io::stdin().read(&mut [0u8]);
                STOP.store(true, std::sync::atomic::Ordering::Release);
            });
        }
        println!("ready");
        wait_with_message_pump(Duration::from_secs(if probe { 60 } else { 240 }))?;
        return Ok(());
    }
    let dock = unsafe { FindWindowW(None, w!("MAC Desktop Dock")) }
        .ok()
        .filter(|hwnd| !hwnd.0.is_null());
    let started = Instant::now();

    use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNOACTIVATE;
    unsafe {
        let _ = ShowWindow(window.0, if cycle { SW_SHOWNOACTIVATE } else { SW_SHOW });
    }
    log_state(started, "visible", window.0, dock, true);
    wait_with_message_pump(PHASE_DURATION)?;

    unsafe {
        let _ = ShowWindow(window.0, SW_HIDE);
    }
    log_state(started, "hidden_to_tray", window.0, dock, true);
    wait_with_message_pump(PHASE_DURATION)?;

    unsafe {
        let _ = ShowWindow(window.0, if cycle { SW_SHOWNOACTIVATE } else { SW_RESTORE });
    }
    log_state(started, "restored", window.0, dock, true);
    wait_with_message_pump(PHASE_DURATION)?;

    drop(tray);
    window.close()?;
    println!(
        "[+{:.3}s] phase=destroyed window_exists={} tray_icon=false",
        started.elapsed().as_secs_f64(),
        unsafe { IsWindow(Some(original_hwnd)).as_bool() },
    );
    Ok(())
}

unsafe extern "system" fn window_proc(hwnd: HWND, message: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, HWND_BOTTOM, KillTimer, SWP_NOACTIVATE, SWP_SHOWWINDOW,
        SetForegroundWindow, SetTimer, SetWindowPos, WM_LBUTTONUP, WM_TIMER,
    };
    if message == TRAY_MESSAGE && (lp.0 as u32 & 0xffff) == WM_LBUTTONUP {
        if PROBE.get() {
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    Some(HWND_BOTTOM),
                    -30000,
                    -30000,
                    160,
                    110,
                    SWP_SHOWWINDOW | SWP_NOACTIVATE,
                );
                SetTimer(Some(hwnd), 1, 180, None);
            }
        } else {
            unsafe {
                let _ = ShowWindow(hwnd, SW_RESTORE);
                let _ = SetForegroundWindow(hwnd);
            }
        }
        println!(
            "restored visible={} front={}",
            unsafe { IsWindowVisible(hwnd) }.as_bool(),
            unsafe { GetForegroundWindow() } == hwnd
        );
        return LRESULT(0);
    }
    if message == WM_TIMER && wp.0 == 1 && PROBE.get() {
        unsafe {
            let _ = KillTimer(Some(hwnd), 1);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
        return LRESULT(0);
    }
    if message == WM_DESTROY {
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wp, lp) }
}

fn log_state(started: Instant, phase: &str, window: HWND, dock: Option<HWND>, tray_icon: bool) {
    let visible = unsafe { IsWindowVisible(window).as_bool() };
    let timestamp = started.elapsed().as_secs_f64();
    match dock.and_then(dock_region_width) {
        Some(width) => println!(
            "[+{timestamp:.3}s] phase={phase} window_visible={visible} tray_icon={tray_icon} dock_region_width={width}"
        ),
        None => println!(
            "[+{timestamp:.3}s] phase={phase} window_visible={visible} tray_icon={tray_icon} dock_region_width=unavailable"
        ),
    }
}

fn dock_region_width(dock: HWND) -> Option<i32> {
    let mut bounds = RECT::default();
    let region_kind = unsafe { GetWindowRgnBox(dock, &mut bounds) };
    if region_kind.0 == 0 {
        None
    } else if region_kind == NULLREGION {
        Some(0)
    } else {
        Some(bounds.right - bounds.left)
    }
}

fn wait_with_message_pump(duration: Duration) -> Result<(), Box<dyn Error>> {
    let deadline = Instant::now() + duration;
    let mut message = MSG::default();
    while Instant::now() < deadline {
        if STOP.load(std::sync::atomic::Ordering::Acquire) {
            return Ok(());
        }
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT {
                return Err(
                    io::Error::other("test window closed before the sequence finished").into(),
                );
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        thread::sleep(
            Duration::from_millis(20).min(deadline.saturating_duration_since(Instant::now())),
        );
    }
    Ok(())
}
