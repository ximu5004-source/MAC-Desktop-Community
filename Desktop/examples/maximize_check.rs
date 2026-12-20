//! Opt-in check for maximized work-area bounds and a full-monitor popup.
//!
//! Run with `cargo run --example maximize_check -- --run` to show only this
//! process's temporary test windows. The borderless popup remains visible for
//! about one second while this thread pumps native window messages.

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
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTOPRIMARY, MONITORINFO, MonitorFromPoint},
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::{
                CreateWindowExW, DispatchMessageW, FindWindowW, GetForegroundWindow, GetWindowRect,
                IsWindowVisible, IsZoomed, MSG, PM_REMOVE, PeekMessageW, SW_MAXIMIZE, SW_SHOW,
                SWP_NOACTIVATE, SWP_NOZORDER, SetForegroundWindow, SetWindowPos, ShowWindow,
                TranslateMessage, WS_OVERLAPPEDWINDOW, WS_POPUP, WindowFromPoint,
            },
        },
    },
    core::{Error as WindowsError, Result as WindowsResult, w},
};

const POPUP_DURATION: Duration = Duration::from_secs(1);
const SAMPLE_INTERVAL: Duration = Duration::from_millis(20);
const POPUP_ENTRY_LIMIT: Duration = Duration::from_millis(1600);
const RESTORE_WAIT: Duration = Duration::from_millis(500);
const EXTRA_GAP_RECOVERY_LIMIT: Duration = Duration::from_millis(1600);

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
    work: RECT,
}

#[derive(Clone, Copy, Default)]
struct PopupSample {
    top_target: HWND,
    dock_target: HWND,
    foreground: HWND,
    visible: bool,
    covers_monitor: bool,
}

#[derive(Clone, Copy)]
struct SurfaceVisibility {
    menu: HWND,
    menu_visible: bool,
    dock: HWND,
    dock_visible: bool,
}

fn main() {
    match run() {
        Ok(()) => {}
        Err(error) => {
            eprintln!("maximize_check: {error}");
            std::process::exit(1);
        }
    }
}

fn run() -> Result<(), Box<dyn Error>> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let extra_gap = match args.as_slice() {
        [] => {
            println!(
                "Opt-in only. Run with: cargo run --example maximize_check -- --run [--extra-gap | --edge | --game-edge | --bottom-edge | --bounds | --work-transition]"
            );
            return Ok(());
        }
        [mode] if mode == "--run" => false,
        [mode, option] if mode == "--run" && option == "--extra-gap" => true,
        [mode, option]
            if mode == "--run"
                && matches!(
                    option.as_str(),
                    "--edge" | "--game-edge" | "--bottom-edge" | "--bounds" | "--work-transition"
                ) =>
        {
            false
        }
        _ => {
            return Err(io::Error::other(
                "expected --run, optionally followed by --extra-gap, --edge, --game-edge, --bottom-edge, --bounds or --work-transition",
            )
            .into());
        }
    };

    let _dpi_context = unsafe { ThreadDpiContext::use_per_monitor_v2()? };
    let display = primary_display()?;

    let (maximized_matches_work_area, maximized_hwnd) = check_maximized_bounds(display)?;
    println!(
        "maximized hwnd={} zoomed={} frame_matches_work={}",
        hwnd_id(maximized_hwnd.0),
        unsafe { IsZoomed(maximized_hwnd.0).as_bool() },
        maximized_matches_work_area
    );
    if args.iter().any(|arg| arg == "--work-transition") {
        return check_work_transition(display, maximized_hwnd.0);
    }
    if args.iter().any(|arg| arg == "--bounds") {
        let gap = display.monitor.bottom - display.work.bottom;
        println!("maximized bottom_gap={gap}");
        if !maximized_matches_work_area || gap != 0 {
            return Err(io::Error::other(
                "Maximized frame must extend to the bottom of the display",
            )
            .into());
        }
        return Ok(());
    }
    unsafe {
        let _ = SetForegroundWindow(maximized_hwnd.0);
        let started = Instant::now();
        while GetForegroundWindow() != maximized_hwnd.0 {
            if started.elapsed() > Duration::from_secs(30) {
                return Err(
                    io::Error::other("Test window did not receive foreground focus").into(),
                );
            }
            wait_with_message_pump(SAMPLE_INTERVAL);
        }
    }
    wait_with_message_pump(Duration::from_millis(280));
    unsafe {
        if !IsZoomed(maximized_hwnd.0).as_bool() {
            let _ = ShowWindow(maximized_hwnd.0, SW_MAXIMIZE);
            wait_with_message_pump(Duration::from_millis(260));
        }
    }
    let extra_gap_restored = if extra_gap {
        Some(check_extra_gap(display, maximized_hwnd.0)?)
    } else {
        None
    };
    let surfaces = capture_surface_visibility()?;
    let mut point = desktop_dock_center(surfaces.dock, display)?;
    point.y = point.y.min(display.work.bottom - 12);
    let mut heights = Vec::new();
    let started = Instant::now();
    let clear = loop {
        wait_with_message_pump(SAMPLE_INTERVAL);
        let height = dock_region_height(surfaces.dock)?;
        if heights.last() != Some(&height) {
            heights.push(height);
        }
        if height == 0
            && unsafe {
                WindowFromPoint(point) == maximized_hwnd.0
                    && IsWindowVisible(surfaces.menu).as_bool()
            }
        {
            break true;
        }
        if started.elapsed() >= POPUP_ENTRY_LIMIT {
            break false;
        }
    };
    println!(
        "maximized dock_released={clear} menu_visible={} wait={}ms dock_heights={heights:?} bottom_target={}",
        unsafe { IsWindowVisible(surfaces.menu).as_bool() },
        started.elapsed().as_millis(),
        hwnd_id(unsafe { WindowFromPoint(point) })
    );
    if args.iter().any(|arg| arg == "--bottom-edge") {
        check_bottom_edge(display, maximized_hwnd.0)?;
    }
    let (popup_clear, popup_hwnd) = check_fullscreen_popup(display)?;
    drop(maximized_hwnd);
    println!("popup hwnd={popup_hwnd} checks_passed={popup_clear}");

    if !maximized_matches_work_area || extra_gap_restored == Some(false) || !popup_clear || !clear {
        return Err(io::Error::other("one or more window checks failed").into());
    }

    println!("All checks passed.");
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
            work: info.rcWork,
        })
    }
}

unsafe extern "system" fn procedure(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe { windows::Win32::UI::WindowsAndMessaging::DefWindowProcW(h, msg, wp, lp) }
}

fn check_maximized_bounds(display: DisplayBounds) -> WindowsResult<(bool, OwnedWindow)> {
    unsafe {
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?.into();
        use windows::Win32::UI::WindowsAndMessaging::{RegisterClassW, WNDCLASSW};
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: w!("MacDesktopWorkAreaTest"),
            lpfnWndProc: Some(procedure),
            hbrBackground: windows::Win32::Graphics::Gdi::GetSysColorBrush(
                windows::Win32::Graphics::Gdi::COLOR_BTNFACE,
            ),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(WindowsError::from_thread());
        }
        let window = CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            w!("maximize_check work-area test"),
            WS_OVERLAPPEDWINDOW,
            display.work.left + 40,
            display.work.top + 40,
            720,
            480,
            None,
            None,
            Some(instance),
            None,
        )?;
        let window = OwnedWindow(window);
        let _ = ShowWindow(window.0, SW_MAXIMIZE);
        pump_messages();
        thread::sleep(Duration::from_millis(150));
        pump_messages();

        let mut frame = RECT::default();
        DwmGetWindowAttribute(
            window.0,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )?;
        let zoomed = IsZoomed(window.0).as_bool();
        println!(
            "maximized bounds zoomed={zoomed} frame={frame:?} work={:?}",
            display.work
        );
        Ok((zoomed && frame == display.work, window))
    }
}

// Keep the same maximized window alive across a desktop exit and restart.
fn check_work_transition(initial: DisplayBounds, window: HWND) -> Result<(), Box<dyn Error>> {
    if initial.work.bottom != initial.monitor.bottom
        || extended_frame_bounds(window)? != initial.work
    {
        return Err(io::Error::other("Start with the native taskbar hidden").into());
    }
    let mut valid = true;
    for native in [true, false] {
        let started = Instant::now();
        loop {
            wait_with_message_pump(SAMPLE_INTERVAL);
            let display = primary_display()?;
            let reached = if native {
                display.work.bottom < initial.monitor.bottom
                    && display.work.top == initial.monitor.top
            } else {
                display.work == initial.work
            };
            if reached {
                break;
            }
            if started.elapsed() > Duration::from_secs(20) {
                return Err(
                    io::Error::other("Timed out waiting for the desktop transition").into(),
                );
            }
        }
        wait_with_message_pump(Duration::from_millis(900));
        let display = primary_display()?;
        let frame = extended_frame_bounds(window)?;
        let zoomed = unsafe { IsZoomed(window).as_bool() };
        println!(
            "native_taskbar={native} zoomed={zoomed} frame={frame:?} work={:?}",
            display.work
        );
        valid &= zoomed
            && frame == display.work
            && (display.work.bottom < display.monitor.bottom) == native;
    }
    if !valid {
        return Err(
            io::Error::other("Maximized window did not follow the desktop work area").into(),
        );
    }
    Ok(())
}

fn check_bottom_edge(display: DisplayBounds, window: HWND) -> Result<(), Box<dyn Error>> {
    let frame = extended_frame_bounds(window)?;
    let bottom = display.monitor.bottom;
    let width = display.work.right - display.work.left;
    let hits = [1, 2, 3].map(|quarter| unsafe {
        WindowFromPoint(POINT {
            x: display.work.left + width * quarter / 4,
            y: bottom - 1,
        }) == window
    });
    println!(
        "bottom_edge monitor={bottom} work={} frame={} hits={hits:?}",
        display.work.bottom, frame.bottom
    );
    if display.work.bottom != bottom || frame.bottom != bottom || hits.contains(&false) {
        return Err(
            io::Error::other("Maximized application did not reach the last screen row").into(),
        );
    }
    Ok(())
}

fn check_extra_gap(display: DisplayBounds, window: HWND) -> WindowsResult<bool> {
    let reserved_height = display.work.top - display.monitor.top;
    if reserved_height <= 0 {
        println!("extra_gap skipped: primary monitor has no reserved top height");
        return Ok(false);
    }

    let mut before = RECT::default();
    unsafe { GetWindowRect(window, &mut before)? };
    let shifted_top = before.top + reserved_height;
    let shifted_height = before.bottom - shifted_top;
    let width = before.right - before.left;
    if width <= 0 || shifted_height <= 0 {
        println!("extra_gap failed: requested geometry would be invalid");
        return Ok(false);
    }

    unsafe {
        SetWindowPos(
            window,
            None,
            before.left,
            shifted_top,
            width,
            shifted_height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        )?;
    }

    let mut after_set = RECT::default();
    unsafe { GetWindowRect(window, &mut after_set)? };
    let perturb_applied = after_set.top == shifted_top && after_set.bottom == before.bottom;
    let zoomed_after_set = unsafe { IsZoomed(window).as_bool() };
    let mut stayed_zoomed = zoomed_after_set;

    let recovery_started = Instant::now();
    let (final_frame, final_zoomed, recovered_latency) = loop {
        pump_messages();
        let zoomed = unsafe { IsZoomed(window).as_bool() };
        stayed_zoomed &= zoomed;
        let frame = extended_frame_bounds(window)?;
        if zoomed && frame.top == display.work.top {
            break (frame, zoomed, Some(recovery_started.elapsed()));
        }
        if recovery_started.elapsed() >= EXTRA_GAP_RECOVERY_LIMIT {
            break (frame, zoomed, None);
        }
        thread::sleep(SAMPLE_INTERVAL);
    };

    let restored = perturb_applied && stayed_zoomed && recovered_latency.is_some();
    let latency = recovered_latency
        .map(|duration| format!("{}ms", duration.as_millis()))
        .unwrap_or_else(|| format!(">={}ms", EXTRA_GAP_RECOVERY_LIMIT.as_millis()));
    println!(
        "extra_gap reserved_height={reserved_height} before={before:?} requested_top={shifted_top} requested_height={shifted_height} after_set={after_set:?} perturb_applied={perturb_applied} zoomed_after_set={zoomed_after_set} stayed_zoomed={stayed_zoomed} final_zoomed={final_zoomed} final_frame={final_frame:?} recovery_latency={latency} restored={restored}"
    );
    Ok(restored)
}

fn extended_frame_bounds(window: HWND) -> WindowsResult<RECT> {
    let mut frame = RECT::default();
    unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )?;
    }
    Ok(frame)
}

fn check_fullscreen_popup(display: DisplayBounds) -> Result<(bool, String), Box<dyn Error>> {
    unsafe {
        use windows::Win32::UI::WindowsAndMessaging::{RegisterClassW, WNDCLASSW};
        let surfaces_before = capture_surface_visibility()?;
        let game = std::env::args().any(|arg| arg == "--game-edge");
        let mut frame = display.monitor;
        if game {
            frame.left += 7;
            frame.right -= 7;
            frame.top += 1;
            frame.bottom -= 1;
        }
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            hInstance: instance,
            lpszClassName: if game {
                w!("UnityWndClass")
            } else {
                w!("MacDesktopFullscreenTest")
            },
            lpfnWndProc: Some(procedure),
            hbrBackground: windows::Win32::Graphics::Gdi::GetSysColorBrush(
                windows::Win32::Graphics::Gdi::COLOR_BTNFACE,
            ),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(WindowsError::from_thread().into());
        }
        let window = CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            w!("maximize_check borderless monitor test"),
            WS_POPUP,
            frame.left,
            frame.top,
            frame.right - frame.left,
            frame.bottom - frame.top,
            None,
            None,
            Some(instance),
            None,
        )?;
        let mut window = OwnedWindow(window);
        let dock_point = desktop_dock_center(surfaces_before.dock, display)?;
        let top_point = POINT {
            x: display.monitor.left + (display.monitor.right - display.monitor.left) / 2,
            y: display.monitor.top + 1,
        };

        let _ = ShowWindow(window.0, SW_SHOW);
        let _ = SetForegroundWindow(window.0);
        let shown_at = Instant::now();
        let (entered_fullscreen, entry_sample) = loop {
            pump_messages();
            let sample = sample_popup(window.0, top_point, dock_point, frame);
            let elapsed = shown_at.elapsed();
            if elapsed >= POPUP_ENTRY_LIMIT {
                break (false, sample);
            }
            if popup_sample_is_clear(window.0, sample) {
                break (true, sample);
            }
            thread::sleep(SAMPLE_INTERVAL);
        };

        let entry_latency = entered_fullscreen.then(|| shown_at.elapsed());
        let mut steady_clear = entered_fullscreen && popup_sample_is_clear(window.0, entry_sample);
        let mut steady_samples = usize::from(entered_fullscreen);
        let final_sample = if shown_at.elapsed() >= POPUP_DURATION {
            entry_sample
        } else {
            loop {
                pump_messages();
                let sample = sample_popup(window.0, top_point, dock_point, frame);
                if entered_fullscreen {
                    steady_clear &= popup_sample_is_clear(window.0, sample);
                    steady_samples += 1;
                }
                if shown_at.elapsed() >= POPUP_DURATION {
                    break sample;
                }
                thread::sleep(SAMPLE_INTERVAL);
            }
        };
        let steady_duration = entry_latency
            .map(|latency| shown_at.elapsed().saturating_sub(latency))
            .unwrap_or_default();
        let entry_latency_text = entry_latency
            .map(|latency| format!("{}ms", latency.as_millis()))
            .unwrap_or_else(|| format!(">={}ms", POPUP_ENTRY_LIMIT.as_millis()));
        let popup_clear = entered_fullscreen && steady_clear;

        println!(
            "popup entry_latency={entry_latency_text} entered_fullscreen={entered_fullscreen} steady_duration={}ms steady_samples={steady_samples} steady_clear={steady_clear} top_point=({},{}) top_target={} dock_point=({},{}) dock_target={} foreground={} visible={} covers_monitor={}",
            steady_duration.as_millis(),
            top_point.x,
            top_point.y,
            hwnd_id(final_sample.top_target),
            dock_point.x,
            dock_point.y,
            hwnd_id(final_sample.dock_target),
            hwnd_id(final_sample.foreground),
            final_sample.visible,
            final_sample.covers_monitor,
        );

        if game {
            check_game_edge(window.0, surfaces_before.dock, display.monitor)?;
        } else if std::env::args().any(|arg| arg == "--edge") {
            check_edge(surfaces_before.dock)?;
        }
        let popup_id = hwnd_id(window.0);
        window.close()?;
        wait_with_message_pump(RESTORE_WAIT);
        let menu_visible_after = IsWindowVisible(surfaces_before.menu).as_bool();
        let dock_visible_after = IsWindowVisible(surfaces_before.dock).as_bool();
        let display_after = primary_display()?;
        let menu_restored = menu_visible_after == surfaces_before.menu_visible;
        let dock_restored = dock_visible_after == surfaces_before.dock_visible;
        let work_unchanged = same_rect(display_after.work, display.work);
        let surfaces_restored = menu_restored && dock_restored && work_unchanged;
        println!(
            "restored menu_hwnd={} menu_visible_before={} menu_visible_after={} menu_restored={menu_restored} dock_hwnd={} dock_visible_before={} dock_visible_after={} dock_restored={dock_restored} work_before={:?} work_after={:?} work_unchanged={work_unchanged} wait={}ms",
            hwnd_id(surfaces_before.menu),
            surfaces_before.menu_visible,
            menu_visible_after,
            hwnd_id(surfaces_before.dock),
            surfaces_before.dock_visible,
            dock_visible_after,
            display.work,
            display_after.work,
            RESTORE_WAIT.as_millis(),
        );
        Ok((popup_clear && surfaces_restored, popup_id))
    }
}

fn check_game_edge(window: HWND, dock: HWND, screen: RECT) -> Result<(), Box<dyn Error>> {
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let start = Instant::now();
    let mut contact = None;
    let mut samples = 0;
    while start.elapsed() < Duration::from_secs(45) {
        wait_with_message_pump(Duration::from_millis(10));
        let mut pos = POINT::default();
        unsafe { GetCursorPos(&mut pos)? };
        if dock_region_height(dock)? != 0 || unsafe { GetForegroundWindow() != window } {
            return Err(
                io::Error::other("The game lost focus or the Dock became interactive").into(),
            );
        }
        if pos.y >= screen.bottom - 3
            && pos.y < screen.bottom
            && unsafe { WindowFromPoint(pos) == window }
        {
            samples += 1;
            let held = contact.get_or_insert_with(Instant::now).elapsed();
            if held >= Duration::from_millis(1200) {
                println!(
                    "game_edge samples={samples} held_ms={} dock_height=0 foreground_preserved=true",
                    held.as_millis()
                );
                return Ok(());
            }
        } else {
            samples = 0;
            contact = None;
        }
    }
    Err(io::Error::other("No sustained bottom-edge input in the game test window").into())
}

fn check_edge(dock: HWND) -> Result<(), Box<dyn Error>> {
    use windows::Win32::UI::WindowsAndMessaging::GetCursorPos;
    let mut rect = RECT::default();
    unsafe { GetWindowRect(dock, &mut rect)? };
    if dock_region_height(dock)? != 0 {
        return Err(io::Error::other("Dock must first clear the fullscreen window").into());
    }
    println!("Move to the bottom edge of the test window, then back to the middle.");
    let started = Instant::now();
    let mut entered = None;
    let mut left = None;
    let mut heights = vec![0];
    while started.elapsed() < Duration::from_secs(45) {
        wait_with_message_pump(Duration::from_millis(10));
        let mut pos = POINT::default();
        unsafe { GetCursorPos(&mut pos)? };
        if pos.y >= rect.bottom - 3 && pos.y < rect.bottom {
            entered.get_or_insert_with(Instant::now);
        } else if entered.is_some() && pos.y < rect.top {
            left.get_or_insert_with(Instant::now);
        }
        let h = dock_region_height(dock)?;
        if heights.last() == Some(&h) {
            continue;
        }
        if heights.len() == 1 {
            println!(
                "first_visible_ms={:?}",
                entered.map(|t| t.elapsed().as_millis())
            );
        }
        heights.push(h);
        if h == 0
            && let Some(left) = left
        {
            println!(
                "hidden_after_exit_ms={} heights={heights:?}",
                left.elapsed().as_millis()
            );
            if heights.len() > 4 && heights.iter().copied().max().unwrap_or_default() >= 50 {
                return Ok(());
            }
        }
    }
    Err(io::Error::other(format!("Edge interaction incomplete. Heights {heights:?}")).into())
}

fn dock_region_height(dock: HWND) -> WindowsResult<i32> {
    use windows::Win32::Graphics::Gdi::{GetWindowRgnBox, NULLREGION};
    let mut bounds = RECT::default();
    let kind = unsafe { GetWindowRgnBox(dock, &mut bounds) };
    if kind.0 == 0 {
        return Err(WindowsError::from_thread());
    }
    Ok(if kind == NULLREGION {
        0
    } else {
        bounds.bottom - bounds.top
    })
}

fn capture_surface_visibility() -> WindowsResult<SurfaceVisibility> {
    unsafe {
        let menu = FindWindowW(None, w!("MAC Desktop Menu"))?;
        let dock = FindWindowW(None, w!("MAC Desktop Dock"))?;
        Ok(SurfaceVisibility {
            menu,
            menu_visible: IsWindowVisible(menu).as_bool(),
            dock,
            dock_visible: IsWindowVisible(dock).as_bool(),
        })
    }
}

fn popup_sample_is_clear(window: HWND, sample: PopupSample) -> bool {
    sample.visible
        && sample.covers_monitor
        && sample.foreground == window
        && sample.top_target == window
        && sample.dock_target == window
}

fn desktop_dock_center(dock: HWND, display: DisplayBounds) -> Result<POINT, Box<dyn Error>> {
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

fn sample_popup(window: HWND, top: POINT, dock: POINT, monitor: RECT) -> PopupSample {
    unsafe {
        let mut bounds = RECT::default();
        let covers_monitor =
            GetWindowRect(window, &mut bounds).is_ok_and(|()| same_rect(bounds, monitor));
        PopupSample {
            top_target: WindowFromPoint(top),
            dock_target: WindowFromPoint(dock),
            foreground: GetForegroundWindow(),
            visible: IsWindowVisible(window).as_bool(),
            covers_monitor,
        }
    }
}

fn same_rect(left: RECT, right: RECT) -> bool {
    left.left == right.left
        && left.top == right.top
        && left.right == right.right
        && left.bottom == right.bottom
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
