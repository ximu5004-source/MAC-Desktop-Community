use super::*;
mod secondary;
mod watch;
mod work_area;
use watch::{Wake, Watch};
use windows::{
    Win32::{
        Foundation::{CloseHandle, HANDLE, RECT, WAIT_OBJECT_0},
        Graphics::Gdi::*,
        System::Threading::*,
    },
    core::PCWSTR,
};
use work_area::TaskbarSpace;

fn matching(parent: Option<HWND>, class: PCWSTR) -> Vec<HWND> {
    let mut result = Vec::new();
    while let Ok(h) = unsafe { FindWindowExW(parent, result.last().copied(), class, None) } {
        if result.contains(&h) {
            break;
        }
        result.push(h);
    }
    result
}
fn bars() -> Vec<HWND> {
    let mut result = matching(None, w!("Shell_TrayWnd"));
    result.extend(matching(None, w!("Shell_SecondaryTrayWnd")));
    result
}
// Query only fixed desktop surfaces. A standalone exporter has a different PID.
pub fn diagnostic_windows() -> Vec<String> {
    let mut rows = Vec::new();
    for (kind, windows) in [
        ("taskbar", bars()),
        ("menu", by_title(w!("MAC Desktop Menu"))),
        ("dock", by_title(w!("MAC Desktop Dock"))),
    ] {
        rows.push(format!("{kind}.count={}", windows.len()));
        for h in windows {
            unsafe {
                let mut bounds = RECT::default();
                if GetWindowRect(h, &mut bounds).is_err() {
                    rows.push(format!("{kind} bounds_unavailable"));
                    continue;
                }
                let mut clip = RECT::default();
                let region = GetWindowRgnBox(h, &mut clip);
                let mask = if region == NULLREGION {
                    "empty".into()
                } else if region == RGN_ERROR {
                    "none_or_unknown".into()
                } else {
                    format!("{},{},{},{}", clip.left, clip.top, clip.right, clip.bottom)
                };
                rows.push(format!(
                    "{kind} visible={} bounds_ltrb={},{},{},{} region={mask}",
                    IsWindowVisible(h).as_bool(),
                    bounds.left,
                    bounds.top,
                    bounds.right,
                    bounds.bottom
                ));
            }
        }
    }
    rows
}
fn native_icons() -> Vec<HWND> {
    let mut icons = Vec::new();
    for class in [w!("Progman"), w!("WorkerW")] {
        for host in matching(None, class) {
            for view in matching(Some(host), w!("SHELLDLL_DefView")) {
                icons.extend(matching(Some(view), w!("SysListView32")));
            }
        }
    }
    icons
}
fn owner(h: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    pid
}
struct Mask {
    window: HWND,
    pid: u32,
    saved: Option<HRGN>,
    failed_at: Option<Instant>,
    secondary: bool,
    transparent: bool,
    hidden_at: Option<Instant>,
}
fn clear_region(window: HWND) -> bool {
    unsafe {
        let blank = CreateRectRgn(0, 0, 0, 0);
        if blank.is_invalid() {
            diagnostics::error("mask.create", "invalid_region");
            return false;
        }
        if SetWindowRgn(window, Some(blank), true) == 0 {
            diagnostics::error("mask.apply", "set_region_failed");
            let _ = DeleteObject(blank.into());
            return false;
        }
        true
    }
}
impl Mask {
    fn hide(window: HWND, taskbar: bool) -> Option<Self> {
        unsafe {
            // Explorer briefly removes WS_VISIBLE during an auto-hide animation.
            // Protect that bar before it is shown, without showing it ourselves.
            if !taskbar && !IsWindowVisible(window).as_bool() {
                return None;
            }
            let pid = owner(window);
            if pid == 0 {
                return None;
            }
            let old = CreateRectRgn(0, 0, 0, 0);
            if old.is_invalid() {
                return None;
            }
            let saved = if GetWindowRgn(window, old) == RGN_ERROR {
                let _ = DeleteObject(old.into());
                None
            } else {
                Some(old)
            };
            if taskbar && let Some(bar) = watch::kind(window) {
                diagnostics::info(
                    "taskbar.capture",
                    format_args!("bar={bar} region_saved={}", saved.is_some()),
                );
            }
            if !clear_region(window) {
                if let Some(region) = saved {
                    let _ = DeleteObject(region.into());
                }
                return None;
            }
            let secondary = taskbar && watch::kind(window) == Some("secondary");
            let transparent = secondary
                && FindWindowW(w!("Shell_TrayWnd"), None).is_ok_and(|h| owner(h) == pid)
                && secondary::protect(window);
            Some(Self {
                window,
                pid,
                saved,
                failed_at: None,
                secondary,
                transparent,
                hidden_at: None,
            })
        }
    }
    fn valid(&self) -> bool {
        unsafe { IsWindow(Some(self.window)).as_bool() && owner(self.window) == self.pid }
    }
    // Synchronous on the guard thread. A queued show can otherwise clear
    // the region after the original one has already been restored.
    fn set_visible(&self, show: bool) -> windows::core::Result<()> {
        let change = if show { SWP_SHOWWINDOW } else { SWP_HIDEWINDOW };
        unsafe {
            SetWindowPos(
                self.window,
                None,
                0,
                0,
                0,
                0,
                change
                    | SWP_NOACTIVATE
                    | SWP_NOSIZE
                    | SWP_NOMOVE
                    | SWP_NOZORDER
                    | SWP_NOOWNERZORDER,
            )
        }
    }
    // A region change can block on the primary Explorer thread. Hide the
    // secondary bar before repairing regions on either monitor.
    // Keep the primary tray visible to UI Automation.
    fn protect_secondary(&mut self) {
        if !self.secondary
            || self
                .hidden_at
                .is_some_and(|t| t.elapsed() < Duration::from_millis(32))
        {
            return;
        }
        unsafe {
            if IsWindowVisible(self.window).as_bool()
                && watch::kind(self.window) == Some("secondary")
                && self.set_visible(false).is_ok()
            {
                self.hidden_at = Some(Instant::now());
            }
        }
    }
    fn sync_taskbar(&mut self, wake: Wake) -> bool {
        // Explorer can recreate the secondary bar's region without changing its HWND.
        // Keep the original region for exit, even after several such resets.
        unsafe {
            if GetWindowRgnBox(self.window, &mut RECT::default()) != NULLREGION {
                if self
                    .failed_at
                    .is_some_and(|at| at.elapsed() < Duration::from_millis(480))
                {
                    return false;
                }
                let start = Instant::now();
                let applied = clear_region(self.window);
                self.failed_at = (!applied).then(Instant::now);
                let mut r = RECT::default();
                let _ = GetWindowRect(self.window, &mut r);
                let kind = watch::kind(self.window).unwrap_or("unknown");
                diagnostics::state(
                    "taskbar.remask",
                    format_args!(
                        "bar={kind} left={} wake={wake:?} applied={applied} apply_us={}",
                        r.left,
                        start.elapsed().as_micros()
                    ),
                    !applied,
                );
                if !applied {
                    return false;
                }
            }
        }
        true
    }
    fn restore(&mut self) -> bool {
        if !self.valid() {
            return true;
        }
        unsafe {
            if self.transparent && watch::kind(self.window) == Some("secondary") {
                if !secondary::release(self.window) {
                    diagnostics::error("taskbar.opacity", "secondary_restore_failed");
                    return false;
                }
                self.transparent = false;
            }
            if self.hidden_at.is_some() && watch::kind(self.window) == Some("secondary") {
                if let Err(error) = self.set_visible(true) {
                    diagnostics::win_error("taskbar.show", &error);
                    let _ = ShowWindow(self.window, SW_SHOWNOACTIVATE);
                }
                self.hidden_at = None;
            }
            if SetWindowRgn(self.window, self.saved, true) == 0 {
                diagnostics::error("mask.restore", "set_region_failed");
                return false;
            }
        }
        self.saved = None;
        self.pid = 0;
        true
    }
}
impl Drop for Mask {
    fn drop(&mut self) {
        if self.pid != 0 {
            self.restore();
        }
        if let Some(region) = self.saved.take() {
            unsafe {
                let _ = DeleteObject(region.into());
            }
        }
    }
}

// After an AppBar is removed, Explorer can asynchronously discard the
// secondary clip again. Only repair a missing, previously full-size rectangle.
// Never overwrite a new clip, a resized bar or another owner's window.
struct SecondaryClip {
    window: HWND,
    pid: u32,
    rect: RECT,
    since: Instant,
}
impl SecondaryClip {
    const SETTLE: Duration = Duration::from_millis(900);
    fn capture(mask: &Mask) -> Option<Self> {
        if !mask.secondary || !mask.valid() {
            return None;
        }
        let mut rect = RECT::default();
        let kind = unsafe { GetRgnBox(mask.saved?, &mut rect) };
        (kind == SIMPLEREGION && rect.left == 0 && rect.top == 0).then(|| Self {
            window: mask.window,
            pid: mask.pid,
            rect,
            since: Instant::now(),
        })
    }
    fn verify(&self) {
        let h = self.window;
        unsafe {
            let mut r = RECT::default();
            if owner(h) != self.pid
                || watch::kind(h) != Some("secondary")
                || !IsWindowVisible(h).as_bool()
                || GetWindowRect(h, &mut r).is_err()
                || (r.right - r.left, r.bottom - r.top) != (self.rect.right, self.rect.bottom)
                || GetWindowRgnBox(h, &mut r) != RGN_ERROR
            {
                return;
            }
            let clip = CreateRectRgnIndirect(&self.rect);
            if clip.is_invalid() {
                return;
            }
            let applied = SetWindowRgn(h, Some(clip), true) != 0;
            if !applied {
                let _ = DeleteObject(clip.into());
            }
            diagnostics::state(
                "taskbar.restore_clip",
                format_args!("bar=secondary applied={applied}"),
                !applied,
            );
        }
    }
}
pub fn guard(pid: u32, raw: isize) {
    let host = HWND(raw as _);
    if owner(host) != pid {
        diagnostics::error("guard.attach", "host_already_gone");
        return;
    }
    let parent = match unsafe {
        OpenProcess(
            PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION,
            false,
            pid,
        )
        .or_else(|_| OpenProcess(PROCESS_SYNCHRONIZE, false, pid))
    } {
        Ok(parent) => parent,
        Err(e) => {
            diagnostics::win_error("guard.attach", &e);
            return;
        }
    };
    diagnostics::info("guard.attach", format_args!("desktop_pid={pid}"));
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    // The guard runs in its own process, before GPUI sets up DPI awareness.
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut masks = Vec::<Mask>::new();
    let mut released = Vec::<SecondaryClip>::new();
    let mut space = TaskbarSpace::default();
    let mut watch = Watch::default();
    let mut wake = Wake::Discover;
    let mut taskbars = Vec::new();
    let mut icons = Vec::new();
    let mut discover = Instant::now();
    let mut transition = Instant::now();
    let mut previous: Option<(bool, usize, usize, usize)> = None;
    let mut hung = false;
    let mut heartbeat = Instant::now();
    loop {
        if owner(host) != pid || unsafe { WaitForSingleObject(parent, 0) } == WAIT_OBJECT_0 {
            break;
        }
        let hide = unsafe { GetPropW(host, w!("MacDesktop.ShowTaskbar")) }
            .0
            .is_null();
        let refresh = wake == Wake::Discover
            || previous.is_none_or(|(old, _, _, _)| old != hide)
            || discover.elapsed() >= Duration::from_secs(3)
            || masks.iter().any(|m| !m.valid())
            || (hide && taskbars.is_empty());
        if refresh {
            let mut found = if hide { bars() } else { Vec::new() };
            if hide {
                // A partial enumeration is not a request to unmask a live bar.
                for &h in &taskbars {
                    if !found.contains(&h)
                        && masks.iter().any(|m| m.window == h && m.valid())
                        && watch::kind(h).is_some()
                    {
                        found.push(h);
                    }
                }
            }
            if taskbars != found {
                transition = Instant::now();
            }
            taskbars = found;
            watch.sync(&taskbars);
            icons = native_icons();
            discover = Instant::now();
        }
        if hide {
            released.clear();
        } else if previous.is_some_and(|(was_hidden, ..)| was_hidden) {
            released.extend(masks.iter().filter_map(SecondaryClip::capture));
        } else {
            released.retain(|clip| {
                if clip.since.elapsed() < SecondaryClip::SETTLE {
                    return true;
                }
                clip.verify();
                false
            });
        }
        if refresh && !hide {
            space.sync(false);
        }
        masks.retain_mut(|mask| {
            mask.valid()
                && (taskbars.contains(&mask.window)
                    || icons.contains(&mask.window)
                    || !mask.restore())
        });
        for &h in taskbars.iter().chain(&icons) {
            if !masks.iter().any(|mask| mask.window == h)
                && let Some(mask) = Mask::hide(h, taskbars.contains(&h))
            {
                masks.push(mask);
            }
        }
        for mask in &mut masks {
            if taskbars.contains(&mask.window) {
                mask.protect_secondary();
            }
        }
        // The session-wide flag triggers a shell animation. Install the masks
        // before requesting it and recheck both displays before waiting.
        if refresh && hide {
            space.sync(true);
        }
        let mut masked = 0;
        for mask in &mut masks {
            if taskbars.contains(&mask.window) && mask.sync_taskbar(wake) {
                masked += 1;
            }
        }
        let stalled = unsafe { IsHungAppWindow(host).as_bool() };
        if stalled != hung {
            hung = stalled;
            diagnostics::state(
                "guard.desktop",
                format_args!("windows_reports_hung={hung}"),
                hung,
            );
        }
        let status = (hide, taskbars.len(), masked, masks.len());
        if previous != Some(status) || heartbeat.elapsed() >= Duration::from_secs(60) {
            diagnostics::state(
                "guard.taskbar",
                format_args!(
                    "hide={hide} targeted={} masked={masked} total_masks={}",
                    taskbars.len(),
                    masks.len()
                ),
                hide && (taskbars.is_empty() || masked < taskbars.len()),
            );
            previous = Some(status);
            heartbeat = Instant::now();
        }
        wake = watch.wait(
            parent,
            if hide
                && !taskbars.is_empty()
                && (transition.elapsed() < Duration::from_secs(2) || !watch.reliable())
            {
                32
            } else {
                480
            },
        );
        if wake == Wake::Stop {
            break;
        }
    }
    drop(watch);
    released.extend(masks.iter().filter_map(SecondaryClip::capture));
    drop(space);
    drop(masks);
    for clip in released {
        std::thread::sleep(SecondaryClip::SETTLE.saturating_sub(clip.since.elapsed()));
        clip.verify();
    }
    unsafe {
        // Never delay restoration to wait for an exit code.
        let mut exit = 0;
        if WaitForSingleObject(parent, 1500) == WAIT_OBJECT_0
            && GetExitCodeProcess(parent, &mut exit).is_ok()
        {
            if exit == 0 {
                diagnostics::info("guard.detach", "desktop_exit=0");
            } else {
                diagnostics::error("guard.detach", format_args!("desktop_exit=0x{exit:08X}"));
            }
        } else {
            diagnostics::info("guard.detach", "desktop_exit=unknown");
        }
        let _ = CloseHandle(parent);
    }
}
fn bar_height(screen: display::Screen) -> i32 {
    let host = HWND(OVERLAY.get() as _);
    if host.is_invalid()
        || unsafe { GetPropW(host, w!("MacDesktop.ShowTaskbar")) }
            .0
            .is_null()
    {
        return 0;
    }
    bars()
        .into_iter()
        .filter_map(|bar| unsafe {
            let mut r = RECT::default();
            GetWindowRect(bar, &mut r).ok()?;
            let bottom = screen.top + screen.height;
            (IsWindowVisible(bar).as_bool()
                && r.right - r.left >= screen.width / 2
                && screen.contains((r.left + r.right) / 2, r.top)
                && r.top >= screen.top + screen.height / 2
                && r.bottom >= bottom)
                .then_some(bottom - r.top)
        })
        .max()
        .unwrap_or(0)
}
pub fn dock_offset(w: &Window) -> f32 {
    screen_for(w).map_or(0., |s| bar_height(s) as f32 / s.scale())
}
pub(super) fn position_dock(h: HWND, screen: display::Screen) {
    unsafe {
        let mut r = RECT::default();
        if GetWindowRect(h, &mut r).is_ok() {
            let y = screen.top + screen.height - (r.bottom - r.top) - bar_height(screen);
            if r.top != y {
                let _ = SetWindowPos(
                    h,
                    None,
                    r.left,
                    y,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOZORDER,
                );
            }
        }
    }
}
pub fn taskbar(visible: bool) {
    unsafe {
        let host = HWND(OVERLAY.get() as _);
        if host.is_invalid() {
            return;
        }
        if visible {
            let _ = SetPropW(
                host,
                w!("MacDesktop.ShowTaskbar"),
                Some(HANDLE(1usize as _)),
            );
        } else {
            let _ = RemovePropW(host, w!("MacDesktop.ShowTaskbar"));
        }
        let screens = display::screens();
        for dock in matching_by_title(w!("MAC Desktop Dock")) {
            if owner(dock) != std::process::id() {
                continue;
            }
            let monitor = MonitorFromWindow(dock, MONITOR_DEFAULTTONEAREST);
            if let Some(&screen) = screens.iter().find(|s| s.handle == monitor.0 as isize) {
                position_dock(dock, screen);
            }
        }
    }
}
pub(super) fn matching_by_title(title: PCWSTR) -> Vec<HWND> {
    matching_by_title_for(title, std::process::id())
}
fn matching_by_title_for(title: PCWSTR, pid: u32) -> Vec<HWND> {
    by_title(title)
        .into_iter()
        .filter(|h| owner(*h) == pid)
        .collect()
}
fn by_title(title: PCWSTR) -> Vec<HWND> {
    let mut result = Vec::new();
    while let Ok(h) = unsafe { FindWindowExW(None, result.last().copied(), None, title) } {
        if result.contains(&h) {
            break;
        }
        result.push(h);
    }
    result
}
