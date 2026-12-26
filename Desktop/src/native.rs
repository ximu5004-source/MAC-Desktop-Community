use super::*;
#[cfg(test)]
mod board_tests;
pub(crate) mod changes;
mod dock_focus;
pub(crate) use dock_focus::{preview_focus, take as dock_foreground};
pub fn watch_preview(window: &Window) {
    if let Some(h) = shell::hwnd(window) {
        dock_focus::watch(h);
    }
}
mod fullscreen;
mod fullscreen_notices;
pub(crate) use fullscreen_notices::{IslandMessage, MessageFrame, demo_frame};
mod game;
mod notice_strip;
pub use fullscreen::sync_fullscreen;
pub(crate) use fullscreen::{dock_obstructed, island_allowed, space_released};
pub(crate) use game::GameModeWatch;
mod popover;
pub(crate) use popover::{finish_status, status_backdrop, status_tile};
pub use popover::{frame_ready, popup_ready};
pub(crate) fn overlay_screen() -> Option<display::Screen> {
    popover::current()
}
mod reservation;
use reservation::sync_menu;
mod shell_visibility;
mod start_key;
#[cfg(test)]
pub(crate) mod stress;
mod surfaces;
pub use shell_visibility::{diagnostic_windows, dock_offset, guard, taskbar};
#[cfg(test)]
pub(crate) use surfaces::check_dock_route;
pub use surfaces::{DockWindows, cursor_screen, screen_for};
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM},
        Storage::FileSystem::*,
        System::Com::CoTaskMemFree,
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCSTR, w},
};
thread_local! {
    static TASKS_CHANGED: Cell<bool> = const { Cell::new(false) };
    static REGISTERED: Cell<u8> = const { Cell::new(0) };
    static SHORTCUTS_ENABLED: Cell<bool> = const { Cell::new(false) };
    static OVERLAY:Cell<isize>=const{Cell::new(0)};
    static ROUTES:Cell<(bool,bool,bool)>=const{Cell::new((false,false,false))};
    static BOARD_SELECTION: Cell<Option<(isize, bool)>> = const { Cell::new(None) };
}
const SHELL_TIMER: usize = 0x4d4143;
pub fn take_task_change() -> bool {
    TASKS_CHANGED.replace(false) | game::changed()
}
pub(crate) fn tasks_changed() {
    TASKS_CHANGED.set(true);
}
pub(crate) fn display_changed() -> bool {
    surfaces::DISPLAY_CHANGED.get()
}
fn win_routes(layout: &Layout) -> (bool, bool, bool) {
    if layout.disable_global_shortcuts || layout.registered_hotkeys_only {
        return (false, false, false);
    }
    (
        !layout.keep_start,
        !layout.windows_files && !layout.keep_search,
        !layout.keep_input_switcher,
    )
}
const SHORTCUTS: &[u8] = b"LFCSNQ";
fn sync_shortcuts(enabled: bool) {
    SHORTCUTS_ENABLED.set(enabled);
    let h = HWND(OVERLAY.get() as _);
    if h.is_invalid() {
        return;
    }
    let mut mask = REGISTERED.get();
    for (idx, key) in SHORTCUTS.iter().copied().enumerate() {
        let bit = 1_u8 << idx;
        let id = idx as i32 + 1;
        if (mask & bit != 0) == enabled {
            continue;
        }
        if enabled {
            match unsafe {
                RegisterHotKey(
                    Some(h),
                    id,
                    MOD_ALT | MOD_CONTROL | MOD_NOREPEAT,
                    key as u32,
                )
            } {
                Ok(()) => mask |= bit,
                Err(e) => diagnostics::error(
                    "hotkey.register",
                    format_args!("ctrl_alt_{} hresult=0x{:08X}", key as char, e.code().0),
                ),
            }
        } else {
            match unsafe { UnregisterHotKey(Some(h), id) } {
                Ok(()) => mask &= !bit,
                Err(e) => diagnostics::win_error("hotkey.unregister", &e),
            }
        }
    }
    REGISTERED.set(mask);
    diagnostics::info(
        "hotkey.bindings",
        format_args!(
            "enabled={enabled} registered={} total={}",
            mask.count_ones(),
            SHORTCUTS.len()
        ),
    );
}
fn registered(id: usize) -> bool {
    SHORTCUTS_ENABLED.get()
        && (1..=SHORTCUTS.len()).contains(&id)
        && REGISTERED.get() & (1 << (id - 1)) != 0
}
pub(crate) fn shortcut_state() -> (u32, bool) {
    (REGISTERED.get().count_ones(), start_key::installed())
}
pub(crate) fn shortcut_issue() -> Option<String> {
    if !SHORTCUTS_ENABLED.get() {
        return (REGISTERED.get() != 0).then(|| "部分快捷键尚未释放，退出桌面可解除占用。".into());
    }
    let missing = SHORTCUTS
        .iter()
        .enumerate()
        .filter_map(|(i, &key)| (!registered(i + 1)).then_some(char::from(key).to_string()))
        .collect::<Vec<_>>();
    if !missing.is_empty() {
        return Some(format!(
            "Ctrl + Alt + {} 注册失败，快捷键可能已被占用。",
            missing.join(" / ")
        ));
    }
    (ROUTES.get() != (false, false, false) && start_key::failed())
        .then(|| "Win 键映射未启动，请用顶栏菜单或 Ctrl + Alt 快捷键。".into())
}
pub fn routing(layout: &Layout) {
    sync_shortcuts(!layout.disable_global_shortcuts);
    let routes = win_routes(layout);
    ROUTES.set(routes);
    start_key::configure(OVERLAY.get(), routes);
}
fn stop_routing() {
    sync_shortcuts(false);
    REGISTERED.set(0);
    ROUTES.set((false, false, false));
    OVERLAY.set(0);
    start_key::stop();
}
pub fn route(panel: Panel) -> bool {
    let (start, search, _) = ROUTES.get();
    match panel {
        Panel::Launch => start,
        Panel::Search => search,
        _ => false,
    }
}
pub struct OverlayEvents(HWINEVENTHOOK);
impl Drop for OverlayEvents {
    fn drop(&mut self) {
        stop_routing();
        unsafe {
            let _ = UnhookWinEvent(self.0);
        }
    }
}
unsafe extern "system" fn on_foreground(
    _: HWINEVENTHOOK,
    _: u32,
    window: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    TASKS_CHANGED.set(true);
    let target = HWND(OVERLAY.get() as _);
    if target.is_invalid() || matches!(ROUTES.get(), (false, false, _)) {
        return;
    }
    unsafe {
        let mut class = [0u16; 80];
        let n = GetClassNameW(window, &mut class);
        if n > 0 && String::from_utf16_lossy(&class[..n as usize]) == "Windows.UI.Core.CoreWindow" {
            SetTimer(Some(target), SHELL_TIMER, 48, None);
        }
    }
}
fn watch_foreground(window: HWND) -> Option<OverlayEvents> {
    OVERLAY.set(window.0 as isize);
    let hook = unsafe {
        SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND,
            EVENT_SYSTEM_FOREGROUND,
            None,
            Some(on_foreground),
            0,
            0,
            WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
        )
    };
    if hook.is_invalid() {
        None
    } else {
        Some(OverlayEvents(hook))
    }
}
pub fn replace_system_panel(raw: isize) {
    if matches!(ROUTES.get(), (false, false, _)) {
        return;
    }
    let h = HWND(raw as _);
    unsafe {
        let host = GetForegroundWindow();
        let Some(panel) = shell::system_panel(host).filter(|p| route(*p)) else {
            return;
        };
        if [VK_LWIN, VK_RWIN, VK_CONTROL, VK_MENU]
            .iter()
            .any(|key| GetAsyncKeyState(key.0 as i32) < 0)
        {
            SetTimer(Some(h), SHELL_TIMER, 30, None);
            return;
        }
        // Activating our own panel dismisses the shell flyout on focus loss.
        // Never send Escape to the global input queue. The foreground may have
        // switched to an editor between recognizing the host and dispatch.
        if host.is_invalid() || GetForegroundWindow() != host {
            return;
        }
        let key = if panel == Panel::Launch { 1 } else { 2 };
        let _ = PostMessageW(
            Some(h),
            start_key::OPEN_PANEL,
            WPARAM(key),
            LPARAM(host.0 as _),
        );
    }
}

fn accepts_panel(key: usize, host: isize, foreground: isize) -> bool {
    // A physical shortcut has no host. A queued shell fallback must still
    // belong to the exact foreground window that requested it.
    (host == 0 || foreground == host)
        && matches!((key, ROUTES.get()), (1, (true, _, _)) | (2, (_, true, _)))
}
pub fn full_bin() -> Result<bool, String> {
    let mut bin = SHQUERYRBINFO {
        cbSize: size_of::<SHQUERYRBINFO>() as _,
        ..Default::default()
    };
    unsafe {
        SHQueryRecycleBinW(windows::core::PCWSTR::null(), &mut bin)
            .map(|_| bin.i64NumItems > 0)
            .map_err(|err| err.to_string())
    }
}
pub fn empty_bin() -> Result<(), String> {
    if !full_bin()? {
        return Err("回收站是空的".into());
    }
    // Keep the Shell's confirmation and progress windows.
    unsafe { SHEmptyRecycleBinW(None, windows::core::PCWSTR::null(), SHERB_NOSOUND) }
        .map_err(|e| e.to_string())
}
pub fn error(message: &str) {
    unsafe {
        let _ = MessageBoxW(
            None,
            &HSTRING::from(message),
            w!("MAC Desktop"),
            MB_ICONERROR,
        );
    }
}
pub struct DriveSpace {
    pub path: String,
    pub free: u64,
    pub total: u64,
    pub removable: bool,
}
pub fn drives() -> Vec<DriveSpace> {
    let mut list = Vec::new();
    unsafe {
        let mask = GetLogicalDrives();
        for i in 0..26 {
            if mask & (1 << i) == 0 {
                continue;
            }
            let letter = format!("{}:\\", (b'A' + i) as char);
            let path = HSTRING::from(&letter);
            let kind = GetDriveTypeW(&path);
            if !matches!(kind, 2 | 3) {
                continue;
            }
            let (mut free, mut total) = (0, 0);
            if GetDiskFreeSpaceExW(&path, Some(&mut free), Some(&mut total), None).is_ok() {
                list.push(DriveSpace {
                    path: letter,
                    free,
                    total,
                    removable: kind == 2,
                });
            }
        }
    }
    list
}
pub fn context(owner: isize, path: &str) -> windows::core::Result<()> {
    unsafe {
        let h = HWND(owner as _);
        let mut pidl = std::ptr::null_mut();
        SHParseDisplayName(
            &desktop_kit::shell::parsing_name(path),
            None,
            &mut pidl,
            0,
            None,
        )?;
        let mut child = std::ptr::null_mut();
        let result = SHBindToParent::<IShellFolder>(pidl, Some(&mut child))
            .and_then(|parent| parent.GetUIObjectOf::<IContextMenu>(h, &[child], None));
        CoTaskMemFree(Some(pidl.cast()));
        let context = result?;
        let mut p = POINT::default();
        GetCursorPos(&mut p)?;
        let menu = CreatePopupMenu()?;
        let result = context
            .QueryContextMenu(menu, 0, 1, 0x7fff, CMF_NORMAL)
            .ok()
            .and_then(|_| {
                let cmd = TrackPopupMenu(
                    menu,
                    TPM_RETURNCMD | TPM_RIGHTBUTTON,
                    p.x,
                    p.y,
                    None,
                    h,
                    None,
                )
                .0;
                if cmd > 0 {
                    let info = CMINVOKECOMMANDINFO {
                        cbSize: size_of::<CMINVOKECOMMANDINFO>() as _,
                        hwnd: h,
                        lpVerb: PCSTR((cmd - 1) as usize as _),
                        nShow: SW_SHOWNORMAL.0,
                        ..Default::default()
                    };
                    context.InvokeCommand(&info)?;
                }
                Ok(())
            });
        let _ = DestroyMenu(menu);
        result
    }
}
pub fn open_notifications() {
    unsafe {
        for (key, flags) in [
            (VK_LWIN.0 as u8, 0),
            (b'N', 0),
            (b'N', KEYEVENTF_KEYUP.0),
            (VK_LWIN.0 as u8, KEYEVENTF_KEYUP.0),
        ] {
            keybd_event(key, 0, KEYBD_EVENT_FLAGS(flags), 0)
        }
    }
}

pub fn forward(action: Action, cx: &mut Context<Desktop>) {
    if let Some(h) = cx
        .windows()
        .into_iter()
        .find_map(|w| w.downcast::<Desktop>())
    {
        cx.defer(move |cx| {
            let _ = h.update(cx, |d, w, cx| d.dispatch(action, w, cx));
        });
    }
}
pub fn running() -> bool {
    unsafe { FindWindowW(None, w!("MAC Desktop Board")).is_ok() }
}
pub fn dock_pointer(w: &Window) -> Option<(f32, f32)> {
    use windows::Win32::Graphics::Gdi::ScreenToClient;
    let dock = shell::hwnd(w)?;
    let mut p = POINT::default();
    unsafe {
        GetCursorPos(&mut p).ok()?;
        let target = WindowFromPoint(p);
        if (target != dock && GetAncestor(target, GA_ROOT) != dock)
            || !ScreenToClient(dock, &mut p).as_bool()
        {
            return None;
        }
    }
    Some((p.x as f32 / w.scale_factor(), p.y as f32 / w.scale_factor()))
}
const MENU_CHANGED: u32 = WM_APP + 0x432;
const MENU_TIMER: usize = SHELL_TIMER + 2;

fn menu_bar(h: HWND) -> APPBARDATA {
    APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: h,
        uEdge: ABE_TOP,
        uCallbackMessage: MENU_CHANGED,
        ..Default::default()
    }
}

unsafe extern "system" fn menu_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    monitor: usize,
) -> LRESULT {
    static TASKBAR_CREATED: std::sync::OnceLock<u32> = std::sync::OnceLock::new();
    unsafe {
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        // A strip stays on its own monitor. The overlay follows the cursor,
        // so its per-window DPI notifications are not topology changes.
        if msg == WM_DPICHANGED {
            surfaces::DISPLAY_CHANGED.set(true);
        }
        if msg == MENU_CHANGED && wp.0 == ABN_FULLSCREENAPP as usize {
            // This shell hint carries no monitor identity. Coalesce callbacks
            // from multiple AppBars, then inspect the actual window geometry.
            tasks_changed();
            return LRESULT(0);
        }
        if (msg == MENU_CHANGED && wp.0 == ABN_POSCHANGED as usize) || msg == WM_DPICHANGED {
            // Defer until the shell and GPUI have finished applying the change.
            SetTimer(Some(h), MENU_TIMER, 100, None);
        }
        let restarted = msg >= 0xc000
            && msg == *TASKBAR_CREATED.get_or_init(|| RegisterWindowMessageW(w!("TaskbarCreated")));
        if restarted || (msg == WM_TIMER && wp.0 == MENU_TIMER) {
            let _ = KillTimer(Some(h), MENU_TIMER);
            if !cfg!(test)
                && let Some(screen) = display::screens()
                    .into_iter()
                    .find(|s| s.handle as usize == monitor)
            {
                sync_menu(h, screen);
            }
            return LRESULT(0);
        }
        if msg == WM_DESTROY {
            let _ = KillTimer(Some(h), MENU_TIMER);
            reservation::remove(h);
            let _ = RemoveWindowSubclass(h, Some(menu_proc), 3);
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}
pub fn button_pressed() -> bool {
    [VK_LBUTTON, VK_RBUTTON, VK_MBUTTON]
        .iter()
        .any(|key| unsafe { GetAsyncKeyState(key.0 as i32) < 0 })
}
pub fn inside_island(raw: isize, height: f32) -> Option<bool> {
    use windows::Win32::{
        Foundation::RECT, Graphics::Gdi::ScreenToClient, UI::HiDpi::GetDpiForWindow,
    };
    unsafe {
        let h = HWND(raw as _);
        let mut point = POINT::default();
        let mut bounds = RECT::default();
        GetCursorPos(&mut point).ok()?;
        ScreenToClient(h, &mut point).ok().ok()?;
        GetClientRect(h, &mut bounds).ok()?;
        let scale = GetDpiForWindow(h).max(96) as f32 / 96.;
        Some(
            (point.x - bounds.right / 2).unsigned_abs() as f32 <= 260. * scale
                && point.y >= 0
                && point.y as f32 <= (height + 4.) * scale,
        )
    }
}
pub fn release_hover_clip(raw: isize) {
    unsafe {
        let _ = windows::Win32::Graphics::Gdi::SetWindowRgn(HWND(raw as _), None, true);
    }
}
pub fn passive_popup(raw: isize, height: f32) {
    use windows::Win32::{
        Foundation::RECT,
        Graphics::Gdi::{CreateRectRgn, DeleteObject, SetWindowRgn},
        UI::HiDpi::GetDpiForWindow,
    };
    unsafe {
        let hwnd = HWND(raw as _);
        popover::cancel(hwnd);
        if let Some(screen) = popover::current() {
            surfaces::position(raw, screen);
        }
        let mut client = RECT::default();
        if GetClientRect(hwnd, &mut client).is_ok() {
            let scale = GetDpiForWindow(hwnd).max(96) as f32 / 96.;
            let mid = client.right / 2;
            let half = (260. * scale).ceil() as i32;
            let area = CreateRectRgn(
                mid - half,
                0,
                mid + half,
                ((height + 4.) * scale).ceil() as i32,
            );
            if SetWindowRgn(hwnd, Some(area), true) == 0 {
                let _ = DeleteObject(area.into());
            }
        }
        let _ = SetWindowPos(
            HWND(raw as _),
            Some(HWND_TOPMOST),
            0,
            0,
            0,
            0,
            SWP_NOSIZE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW | SWP_NOACTIVATE,
        );
    }
}
pub fn popup(raw: isize, menu: bool) {
    popover::prepare(HWND(raw as _), false);
    raise(raw, menu);
}
pub fn status_popup(raw: isize) -> f32 {
    let offset = popover::prepare(HWND(raw as _), true);
    raise(raw, false);
    offset
}
fn raise(raw: isize, menu: bool) {
    unsafe {
        let h = HWND(raw as _);
        let flags = SWP_NOSIZE | SWP_NOMOVE | SWP_NOOWNERZORDER;
        let _ = SetWindowPos(h, Some(HWND_TOPMOST), 0, 0, 0, 0, flags | SWP_SHOWWINDOW);
        if !menu {
            for name in [w!("MAC Desktop Dock"), w!("MAC Desktop Menu")] {
                for strip in shell_visibility::matching_by_title(name) {
                    let _ = SetWindowPos(
                        strip,
                        Some(HWND_TOPMOST),
                        0,
                        0,
                        0,
                        0,
                        flags | SWP_NOACTIVATE,
                    );
                }
            }
        }
        let _ = SetForegroundWindow(h);
    }
}
pub fn layer(raw: isize, behind: bool) {
    unsafe {
        let h = HWND(raw as _);
        if behind {
            // Keep the last composition and clip intact until the overlay is
            // hidden. Demoting a visible, unmasked overlay exposes a stale frame.
            if IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_HIDE);
            }
            popover::cancel(h);
            glass::clear(raw);
        }
        if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_TOPMOST.0 != 0 {
            let _ = SetWindowPos(
                h,
                Some(HWND_NOTOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOOWNERZORDER | SWP_NOACTIVATE,
            );
        }
        if !behind {
            popover::prepare(h, false);
            let _ = SetWindowPos(
                h,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_SHOWWINDOW | SWP_NOOWNERZORDER,
            );
            if !SetForegroundWindow(h).as_bool() && GetForegroundWindow() != h {
                SwitchToThisWindow(h, true)
            }
        }
    }
}
unsafe extern "system" fn desktop_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCHITTEST && popover::decoration_only(h, lp) {
            return LRESULT(HTTRANSPARENT as isize);
        }
        if msg == start_key::CYCLE_INPUT {
            if ROUTES.get().2
                && let Err(e) = input::cycle(wp.0 != 0)
            {
                diagnostics::win_error("input.cycle", &e);
            }
            return LRESULT(0);
        }
        if msg == popover::REVEAL {
            popover::reveal(h, Some(wp.0));
            return LRESULT(0);
        }
        if msg == WM_TIMER && wp.0 == popover::TIMEOUT {
            popover::reveal(h, None);
            return LRESULT(0);
        }
        tray::attention::shell_event(h, msg, wp.0, lp.0);
        if msg == WM_NCDESTROY {
            stop_routing();
            let _ = RemoveWindowSubclass(h, Some(desktop_proc), 1);
        }
        if msg == WM_DISPLAYCHANGE {
            surfaces::DISPLAY_CHANGED.set(true);
            tasks_changed();
        }
        if msg == WM_TIMER && wp.0 == SHELL_TIMER {
            let _ = KillTimer(Some(h), SHELL_TIMER);
            replace_system_panel(h.0 as isize);
            return LRESULT(0);
        }
        if msg == start_key::OPEN_PANEL
            && !accepts_panel(wp.0, lp.0, GetForegroundWindow().0 as isize)
        {
            return LRESULT(0);
        }
        // Ignore messages still in the queue after the user released these shortcuts.
        if msg == WM_HOTKEY && !registered(wp.0) {
            return LRESULT(0);
        }
        if msg == WM_HOTKEY || msg == start_key::OPEN_PANEL {
            if wp.0 == 6 {
                let _ = PostMessageW(Some(h), WM_CLOSE, WPARAM(0), LPARAM(0));
                return LRESULT(0);
            }
            let key = match wp.0 {
                1 => VK_F1,
                2 => VK_F2,
                3 => VK_F3,
                4 => VK_F4,
                _ => VK_F6,
            };
            surfaces::aim_at_pointer();
            if matches!(key, VK_F3 | VK_F6) {
                status_popup(h.0 as isize);
            } else if key != VK_F4 {
                layer(h.0 as isize, false);
            }
            let _ = PostMessageW(Some(h), WM_KEYDOWN, WPARAM(key.0 as usize), LPARAM(1));
            let _ = PostMessageW(
                Some(h),
                WM_KEYUP,
                WPARAM(key.0 as usize),
                LPARAM(0xc0000001),
            );
            return LRESULT(0);
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}
// A desktop click selects the widgets without transferring foreground ownership.
fn select_board() {
    BOARD_SELECTION.set(Some((shell::foreground_handle(), true)));
}
fn track_board_selection(cursor: POINT) -> bool {
    let Some((owner, held)) = BOARD_SELECTION.get() else {
        return false;
    };
    let pressed = button_pressed();
    if pressed && !held {
        let root = unsafe { GetAncestor(WindowFromPoint(cursor), GA_ROOT) };
        if !is_board(root) {
            BOARD_SELECTION.set(None);
            return true;
        }
    }
    BOARD_SELECTION.set(Some((owner, pressed)));
    false
}
pub fn board_selected(foreground: HWND) -> bool {
    let Some((owner, _)) = BOARD_SELECTION.get() else {
        return false;
    };
    if foreground.0 as isize == owner {
        return true;
    }
    BOARD_SELECTION.set(None);
    false
}
pub fn is_board(h: HWND) -> bool {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        pid == std::process::id() && GetWindowSubclass(h, Some(board_proc), 2, None).as_bool()
    }
}
unsafe extern "system" fn board_proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        if msg == WM_NCDESTROY {
            let _ = RemoveWindowSubclass(h, Some(board_proc), 2);
        }
        // The transparent composition surface owns every pixel. Keep its
        // previous frame instead of letting the class brush erase it black.
        if msg == WM_ERASEBKGND {
            return LRESULT(1);
        }
        if msg == WM_MOUSEACTIVATE {
            return LRESULT(MA_NOACTIVATE as isize);
        }
        if msg == WM_SYSCOMMAND && wp.0 & 0xfff0 == SC_CLOSE as usize {
            return LRESULT(0);
        }
        if msg == WM_WINDOWPOSCHANGING && lp.0 != 0 {
            let pos = &mut *(lp.0 as *mut WINDOWPOS);
            pos.flags |= SWP_NOACTIVATE;
            if !pos.flags.contains(SWP_NOZORDER) {
                pos.hwndInsertAfter = HWND_BOTTOM;
            }
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}
pub fn install(
    handle: WindowHandle<Desktop>,
    area: Bounds<Pixels>,
    keep_taskbar: bool,
    cx: &mut App,
) {
    let Ok(model) = handle.update(cx, |d, w, cx| {
        let raw = d.main_handle;
        unsafe {
            let h = HWND(raw as _);
            let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
            SetWindowLongPtrW(
                h,
                GWL_EXSTYLE,
                ((ex & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0) as _,
            );
            place(h, HWND_BOTTOM, area, w.scale_factor());
            OVERLAY.set(raw);
            if SetWindowSubclass(h, Some(desktop_proc), 1, 0).as_bool() {
                routing(&d.layout);
                d.events = watch_foreground(h);
                tray::attention::register(h);
            } else {
                diagnostics::error("desktop.subclass", "install_failed");
            }
        }
        cx.entity()
    }) else {
        diagnostics::error("desktop.install", "window_update_failed");
        return;
    };
    if !surfaces::create(&model, cx) {
        cx.quit();
        return;
    }
    let d = model.read(cx);
    layer(d.main_handle, d.panel == Panel::Home);
    taskbar(keep_taskbar || d.layout.keep_taskbar);
    if d.layout.close_explorer_at_login() && !std::env::args().any(|a| a == "--preserve-explorer") {
        for task in shell::explorer_windows() {
            let _ = shell::close_window(&task);
        }
    }
    match std::env::current_exe().and_then(|exe| {
        std::process::Command::new(exe)
            .arg("--guard")
            .arg(std::process::id().to_string())
            .arg(d.main_handle.to_string())
            .spawn()
    }) {
        Ok(child) => diagnostics::info("guard.spawn", format_args!("pid={}", child.id())),
        Err(e) => diagnostics::io_error("guard.spawn", &e),
    }
}
fn place(h: HWND, z: HWND, area: Bounds<Pixels>, scale: f32) {
    use windows::Win32::Graphics::Dwm::{
        DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
        DwmSetWindowAttribute,
    };
    unsafe {
        // Windows adds a caption to top-level overlapped windows even without a title.
        let style = GetWindowLongPtrW(h, GWL_STYLE) as u32;
        let frame = WS_CAPTION | WS_THICKFRAME | WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX;
        SetWindowLongPtrW(h, GWL_STYLE, ((style & !frame.0) | WS_POPUP.0) as _);
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        let edges = WS_EX_DLGMODALFRAME | WS_EX_STATICEDGE | WS_EX_CLIENTEDGE | WS_EX_WINDOWEDGE;
        SetWindowLongPtrW(h, GWL_EXSTYLE, (ex & !edges.0) as _);
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_BORDER_COLOR,
            (&DWMWA_COLOR_NONE as *const u32).cast(),
            size_of::<u32>() as u32,
        );
        let corners = DWMWCP_DONOTROUND.0;
        let _ = DwmSetWindowAttribute(
            h,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            (&raw const corners).cast(),
            size_of::<i32>() as u32,
        );
        let physical = |value: Pixels| (f32::from(value) * scale).round() as i32;
        let positioned = SetWindowPos(
            h,
            Some(z),
            physical(area.origin.x),
            physical(area.origin.y),
            physical(area.size.width),
            physical(area.size.height),
            SWP_FRAMECHANGED | SWP_NOACTIVATE,
        );
        if positioned.is_ok() {
            post_client_size(h);
        }
    }
}
// Deliver the final size after the current GPUI window update releases its borrow.
fn post_client_size(h: HWND) {
    unsafe {
        let mut client = windows::Win32::Foundation::RECT::default();
        if GetClientRect(h, &mut client).is_ok() {
            let size = (client.right as u16 as usize) | ((client.bottom as u16 as usize) << 16);
            let _ = PostMessageW(
                Some(h),
                WM_SIZE,
                WPARAM(SIZE_RESTORED as _),
                LPARAM(size as _),
            );
        }
    }
}
pub fn choose_folder(owner: isize) -> Option<String> {
    use windows::Win32::System::Com::*;
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER).ok()?;
        dialog
            .SetOptions(FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST)
            .ok()?;
        dialog.Show(Some(HWND(owner as _))).ok()?;
        let file = dialog
            .GetResult()
            .ok()?
            .GetDisplayName(SIGDN_FILESYSPATH)
            .ok()?;
        let name = file.to_string().ok();
        CoTaskMemFree(Some(file.0.cast()));
        name
    }
}
