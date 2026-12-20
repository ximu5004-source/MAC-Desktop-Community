//! Opt-in check for the MAC Desktop Dock around windowed and fullscreen states.
//!
//! Run with `cargo run --example dock_windowed_check -- --run`. Only this
//! process's temporary windows are shown; they are closed automatically.

use std::{
    error::Error,
    io,
    mem::size_of,
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::{
            GetMonitorInfoW, GetWindowRgnBox, MONITOR_DEFAULTTOPRIMARY, MONITORINFO,
            MonitorFromPoint, NULLREGION,
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, FindWindowW, GetForegroundWindow, GetWindowRect,
                IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, RegisterClassW, SW_HIDE,
                SW_MAXIMIZE, SW_RESTORE, SW_SHOW, SWP_NOACTIVATE, SWP_NOZORDER,
                SetForegroundWindow, SetWindowPos, ShowWindow, TranslateMessage, WNDCLASSW,
                WS_OVERLAPPEDWINDOW, WS_POPUP, WindowFromPoint,
            },
        },
    },
    core::{Error as WindowsError, Result as WindowsResult, w},
};

const SETTLE_TIME: Duration = Duration::from_millis(1800);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(160);
const SAMPLE_COUNT: usize = 5;

struct OwnedWindow(HWND);

impl Drop for OwnedWindow {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0);
            }
        }
    }
}

impl OwnedWindow {
    fn close(&mut self) -> WindowsResult<()> {
        if self.0.0.is_null() {
            return Ok(());
        }
        unsafe { windows::Win32::UI::WindowsAndMessaging::DestroyWindow(self.0)? };
        self.0 = HWND::default();
        Ok(())
    }
}

struct ThreadDpiContext(DPI_AWARENESS_CONTEXT);

impl ThreadDpiContext {
    unsafe fn use_per_monitor_v2() -> WindowsResult<Self> {
        let previous =
            unsafe { SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
        if previous.0.is_null() {
            return Err(WindowsError::from_thread());
        }
        Ok(Self(previous))
    }
}

impl Drop for ThreadDpiContext {
    fn drop(&mut self) {
        unsafe {
            let _ = SetThreadDpiAwarenessContext(self.0);
        }
    }
}

#[derive(Clone, Copy)]
struct DisplayBounds {
    monitor: RECT,
}

#[derive(Clone, Copy)]
struct DockSample {
    region_height: i32,
    native_visible: bool,
    bottom_target: HWND,
}

fn main() {
    match run() {
        Ok(()) => {}
        Err(error) => {
            eprintln!("dock_windowed_check: {error}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    match std::env::args().skip(1).collect::<Vec<_>>().as_slice() {
        [] => {
            println!("Opt-in only. Run with: cargo run --example dock_windowed_check -- --run");
            return Ok(());
        }
        [arg] if arg == "--run" => {}
        _ => return Err(io::Error::other("expected --run").into()),
    }

    let _dpi_context = unsafe { ThreadDpiContext::use_per_monitor_v2()? };
    let display = primary_display()?;
    let dock = unsafe { FindWindowW(None, w!("MAC Desktop Dock"))? };
    let dock_point = dock_center(dock, display)?;
    let instance = unsafe { windows::Win32::System::LibraryLoader::GetModuleHandleW(None)? }.into();
    let class = WNDCLASSW {
        hInstance: instance,
        lpszClassName: w!("MacDesktopDockWindowedCheck"),
        lpfnWndProc: Some(procedure),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(WindowsError::from_thread().into());
    }

    let normal_rect = RECT {
        left: display.monitor.left + 80,
        top: display.monitor.top + 80,
        right: display.monitor.right - 80,
        bottom: display.monitor.bottom,
    };
    let half_rect = RECT {
        left: display.monitor.left,
        top: display.monitor.top,
        right: display.monitor.left + (display.monitor.right - display.monitor.left) / 2,
        bottom: display.monitor.bottom,
    };
    let mut normal = create_window(instance, WS_OVERLAPPEDWINDOW, normal_rect)?;
    unsafe {
        let _ = ShowWindow(normal.0, SW_SHOW);
    }
    focus_window(normal.0)?;

    let mut passed = true;
    passed &= check_stage("ordinary_bottom", normal.0, dock, dock_point, true)?;

    let mut small = create_window(
        instance,
        WS_OVERLAPPEDWINDOW,
        RECT {
            left: normal_rect.left,
            top: normal_rect.top,
            right: normal_rect.left + 480,
            bottom: normal_rect.top + 320,
        },
    )?;
    unsafe {
        let _ = ShowWindow(small.0, SW_SHOW);
    }
    focus_window(small.0)?;
    passed &= check_stage("background_overlap", small.0, dock, dock_point, true)?;
    small.close()?;

    set_rect(normal.0, half_rect)?;
    focus_window(normal.0)?;
    passed &= check_stage("split_screen", normal.0, dock, dock_point, true)?;

    unsafe {
        let _ = ShowWindow(normal.0, SW_MAXIMIZE);
    }
    focus_window(normal.0)?;
    passed &= check_stage(
        "maximized_default_visible",
        normal.0,
        dock,
        dock_point,
        true,
    )?;

    unsafe {
        let _ = ShowWindow(normal.0, SW_HIDE);
    }
    let mut fullscreen = create_window(instance, WS_POPUP, display.monitor)?;
    unsafe {
        let _ = ShowWindow(fullscreen.0, SW_SHOW);
    }
    focus_window(fullscreen.0)?;
    passed &= check_stage(
        "borderless_fullscreen_hidden",
        fullscreen.0,
        dock,
        dock_point,
        false,
    )?;
    fullscreen.close()?;

    unsafe {
        let _ = ShowWindow(normal.0, SW_RESTORE);
    }
    set_rect(normal.0, normal_rect)?;
    unsafe {
        let _ = ShowWindow(normal.0, SW_SHOW);
    }
    focus_window(normal.0)?;
    passed &= check_stage(
        "returned_to_normal_visible",
        normal.0,
        dock,
        dock_point,
        true,
    )?;

    normal.close()?;
    wait_with_message_pump(Duration::from_millis(700));
    if !passed {
        return Err(io::Error::other("one or more Dock visibility checks failed").into());
    }
    println!("All Dock visibility checks passed.");
    Ok(())
}

fn primary_display() -> WindowsResult<DisplayBounds> {
    unsafe {
        let monitor = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        if monitor.0.is_null() {
            return Err(WindowsError::from_thread());
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return Err(WindowsError::from_thread());
        }
        Ok(DisplayBounds {
            monitor: info.rcMonitor,
        })
    }
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, msg, wp, lp) }
}

fn create_window(
    instance: windows::Win32::Foundation::HINSTANCE,
    style: windows::Win32::UI::WindowsAndMessaging::WINDOW_STYLE,
    bounds: RECT,
) -> WindowsResult<OwnedWindow> {
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("MacDesktopDockWindowedCheck"),
            w!("MAC Desktop Dock visibility check"),
            style,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    Ok(OwnedWindow(window))
}

fn focus_window(window: HWND) -> Result<(), Box<dyn Error>> {
    unsafe {
        let _ = SetForegroundWindow(window);
    }
    let started = Instant::now();
    while unsafe { GetForegroundWindow() } != window {
        if started.elapsed() >= Duration::from_secs(5) {
            return Err(io::Error::other("test window did not receive foreground focus").into());
        }
        wait_with_message_pump(SAMPLE_INTERVAL);
    }
    wait_with_message_pump(Duration::from_millis(250));
    Ok(())
}

fn set_rect(window: HWND, bounds: RECT) -> WindowsResult<()> {
    unsafe {
        SetWindowPos(
            window,
            None,
            bounds.left,
            bounds.top,
            bounds.right - bounds.left,
            bounds.bottom - bounds.top,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
    }
    Ok(())
}

fn check_stage(
    name: &str,
    foreground: HWND,
    dock: HWND,
    point: POINT,
    expected_visible: bool,
) -> Result<bool, Box<dyn Error>> {
    wait_with_message_pump(SETTLE_TIME);
    let mut samples = Vec::with_capacity(SAMPLE_COUNT);
    for index in 0..SAMPLE_COUNT {
        if unsafe { GetForegroundWindow() } != foreground {
            return Err(io::Error::other(format!("{name} lost foreground focus")).into());
        }
        samples.push(dock_sample(dock, point)?);
        if index + 1 < SAMPLE_COUNT {
            wait_with_message_pump(SAMPLE_INTERVAL);
        }
    }
    let stable = samples.iter().all(|sample| {
        (sample.native_visible && sample.region_height > 0) == expected_visible
            && (sample.bottom_target == dock) == expected_visible
    });
    let last = samples[SAMPLE_COUNT - 1];
    println!(
        "{name} expected_visible={expected_visible} stable={stable} region_height={} native_visible={} bottom_target={} point=({},{})",
        last.region_height,
        last.native_visible,
        hwnd_id(last.bottom_target),
        point.x,
        point.y,
    );
    Ok(stable)
}

fn dock_sample(dock: HWND, point: POINT) -> WindowsResult<DockSample> {
    let mut bounds = RECT::default();
    let kind = unsafe { GetWindowRgnBox(dock, &mut bounds) };
    if kind.0 == 0 {
        return Err(WindowsError::from_thread());
    }
    Ok(DockSample {
        region_height: if kind == NULLREGION {
            0
        } else {
            bounds.bottom - bounds.top
        },
        native_visible: unsafe { IsWindowVisible(dock).as_bool() },
        bottom_target: unsafe { WindowFromPoint(point) },
    })
}

fn dock_center(dock: HWND, display: DisplayBounds) -> Result<POINT, Box<dyn Error>> {
    unsafe {
        let mut bounds = RECT::default();
        GetWindowRect(dock, &mut bounds)?;
        let left = bounds.left.max(display.monitor.left);
        let top = bounds.top.max(display.monitor.top);
        let right = bounds.right.min(display.monitor.right);
        let bottom = bounds.bottom.min(display.monitor.bottom);
        if left < right && top < bottom {
            return Ok(POINT {
                x: left + (right - left) / 2,
                y: (bottom - 24).max(top),
            });
        }
        Err(io::Error::other("MAC Desktop Dock does not intersect the primary monitor").into())
    }
}

fn wait_with_message_pump(duration: Duration) {
    let started = Instant::now();
    while started.elapsed() < duration {
        pump_messages();
        thread::sleep(SAMPLE_INTERVAL.min(duration.saturating_sub(started.elapsed())));
    }
}

fn pump_messages() {
    unsafe {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn hwnd_id(hwnd: HWND) -> String {
    format!("0x{:X}", hwnd.0 as usize)
}
