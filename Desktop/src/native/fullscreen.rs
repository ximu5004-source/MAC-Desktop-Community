use super::*;
use std::{
    cell::RefCell,
    collections::{BTreeMap, BTreeSet},
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::{
        Dwm::{DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
        Gdi::{GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow},
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mode {
    Maximized,
    Fullscreen,
    Game,
}

type Screens = BTreeMap<isize, Mode>;

// Keep the detected window mode even with the preference off. A player
// may no longer be foreground when the user switches the bars back on.
#[derive(Default, PartialEq)]
struct Visibility {
    detected: Screens,
    keep_bars: bool,
    // AppBar ownership depends only on the menu preference. Unlike an AppBar,
    // the overlay never changes the work area on a native maximize or restore.
    overlay: bool,
    // Which monitors currently retract the overlaid menu.
    released: BTreeSet<isize>,
    maximized: BTreeSet<isize>,
    // Ordinary windows can start at the screen edge even without maximizing.
    // Never charge a title-bar collision to the Dock or the work area.
    captions: BTreeSet<isize>,
}

impl Visibility {
    fn mode(&self, id: isize) -> Option<&Mode> {
        self.detected
            .get(&id)
            .filter(|&&mode| !self.keep_bars || mode == Mode::Maximized)
    }

    fn accepts_messages(&self, id: isize) -> bool {
        self.maximized.contains(&id) && !is_fullscreen(self.detected.get(&id))
    }

    fn menu(&self, id: isize) -> MenuMode {
        if is_fullscreen(self.mode(id)) {
            MenuMode::Fullscreen
        } else if self.released.contains(&id) {
            MenuMode::Maximized
        } else if self.captions.contains(&id) && !is_fullscreen(self.detected.get(&id)) {
            MenuMode::CaptionOverlap
        } else {
            MenuMode::Visible
        }
    }

    #[cfg(test)]
    fn menu_hidden(&self, id: isize) -> bool {
        self.menu(id) != MenuMode::Visible
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum MenuMode {
    Visible,
    Maximized,
    CaptionOverlap,
    Fullscreen,
}

impl MenuMode {
    pub(super) fn shows_island(self, hide_with_menu: bool) -> bool {
        self == Self::Visible || (self == Self::Maximized && !hide_with_menu)
    }

    // Both HWNDs must relinquish input immediately, including during a fade.
    pub(super) fn clears_strip(self) -> bool {
        matches!(self, Self::CaptionOverlap | Self::Fullscreen)
    }
}

thread_local! {
    static SCREENS: RefCell<Visibility> = const { RefCell::new(Visibility { detected: BTreeMap::new(), keep_bars: false, overlay: false, released: BTreeSet::new(), maximized: BTreeSet::new(), captions: BTreeSet::new() }) };
}

fn covers_work(frame: RECT, work: RECT, scale: f32) -> bool {
    let inset = (8. * scale).ceil() as i32;
    frame.left <= work.left + inset
        && frame.right >= work.right - inset
        && frame.top <= work.top + inset
        && frame.bottom >= work.bottom - inset
}

fn is_fullscreen(mode: Option<&Mode>) -> bool {
    matches!(mode, Some(Mode::Fullscreen | Mode::Game))
}
pub(super) fn hot_corner_allowed(monitor: isize) -> bool {
    // Keep game corners inert even when a user elects to leave both bars visible.
    SCREENS.with_borrow(|s| !is_fullscreen(s.detected.get(&monitor)))
}
pub(super) fn edge_allowed(monitor: isize) -> bool {
    SCREENS.with_borrow(|screens| !is_fullscreen(screens.mode(monitor)))
}
pub(super) fn accepts_messages(monitor: isize) -> bool {
    SCREENS.with_borrow(|state| state.accepts_messages(monitor))
}
pub(super) fn menu_mode(monitor: isize) -> MenuMode {
    SCREENS.with_borrow(|screens| screens.menu(monitor))
}
#[cfg(test)]
fn menu_hidden(monitor: isize) -> bool {
    menu_mode(monitor) != MenuMode::Visible
}
pub(crate) fn island_allowed(monitor: isize, hide_with_menu: bool) -> bool {
    menu_mode(monitor).shows_island(hide_with_menu)
}
// A covered board needn't submit a 4K frame for the seconds hand. Explicit
// refreshes and updates to a visible gallery still go through.
pub(crate) fn board_covered(monitor: isize) -> bool {
    SCREENS.with_borrow(|s| s.detected.contains_key(&monitor))
}
pub(super) fn reserves_work_area() -> bool {
    SCREENS.with_borrow(|screens| !screens.overlay)
}
pub(crate) fn space_released(monitor: isize) -> bool {
    SCREENS.with_borrow(|screens| screens.released.contains(&monitor))
}
pub(crate) fn dock_obstructed(monitor: isize, hide_maximized: bool) -> bool {
    SCREENS.with_borrow(|screens| obstructed(screens.mode(monitor), hide_maximized))
}
fn obstructed(mode: Option<&Mode>, hide_maximized: bool) -> bool {
    match mode {
        Some(Mode::Maximized) => hide_maximized,
        Some(Mode::Fullscreen | Mode::Game) => true,
        None => false,
    }
}

#[derive(Clone, Copy)]
struct Frame {
    bounds: RECT,
    client: RECT,
    screen: RECT,
    work: RECT,
    scale: f32,
    zoomed: bool,
    borderless: bool,
    resizable: bool,
}

impl Frame {
    // During a maximize transition DWM can still report the last animated
    // frame while the resizable window has already reached its final bounds.
    fn settled(mut self, outer: RECT) -> Self {
        if self.zoomed
            && self.resizable
            && covers_work(outer, self.work, self.scale)
            && !covers_work(self.bounds, self.work, self.scale)
        {
            self.bounds = self.work;
        }
        self
    }

    fn classify(self, is_game: impl FnOnce() -> bool) -> Option<Mode> {
        let fills_work = covers_work(self.bounds, self.work, self.scale);
        // F11 and media players can retain both WS_CAPTION and WS_THICKFRAME.
        // Compare the client in screen coordinates, even while DWM is animating.
        let full_client = matches_screen(self.client, self.screen);
        let fullscreen = full_client
            || (!self.resizable && self.borderless && matches_screen(self.bounds, self.screen));
        if (self.borderless || full_client)
            && game::covers_display(self.bounds, self.screen, self.scale)
            && is_game()
        {
            Some(Mode::Game)
        } else if fullscreen && !(self.zoomed && self.resizable && covers(self.work, self.screen)) {
            // When no work area is reserved, a maximized custom frame can fill the display.
            Some(Mode::Fullscreen)
        } else if (self.zoomed && fills_work) || (self.borderless && covers(self.bounds, self.work))
        {
            // Custom application frames can occupy the whole work area without WS_MAXIMIZE.
            Some(Mode::Maximized)
        } else {
            None
        }
    }
}

#[derive(Default)]
struct Observed {
    screens: Screens,
    top: HashSet<isize>,
    // A restored window may straddle two displays. This affects the sampled
    // background, never the other display's maximize or auto-hide policy.
    overlaps: Vec<isize>,
    windowed: HashSet<isize>,
    maximized: BTreeSet<isize>,
    captions: BTreeSet<isize>,
}

fn intersects_strip(frame: RECT, screen: display::Screen) -> bool {
    let height = (surfaces::MENU_HEIGHT * screen.scale()).round() as i32;
    frame.top < screen.top + height
        && frame.bottom > screen.top
        && frame.left < screen.left + screen.width
        && frame.right > screen.left
}

// The event watcher already has rcWindow. Watch both band boundaries so
// crossing an invisible resize margin during a long drag gets a fresh DWM
// measurement, without resampling all windows for each location change.
pub(super) fn crossed_menu_edge(before: RECT, after: RECT, screen: display::Screen) -> bool {
    let height = (surfaces::MENU_HEIGHT * screen.scale()).round() as i32;
    let band = |rect: RECT| {
        if !intersects_strip(rect, screen) || rect.top <= screen.top - height {
            return 0;
        }
        if rect.top < screen.top + height - (8. * screen.scale()).ceil() as i32 {
            1
        } else {
            2
        }
    };
    band(before) != band(after)
}

impl Observed {
    fn check_caption(
        &mut self,
        monitors: &[display::Monitor],
        outer: RECT,
        visible_frame: impl FnOnce() -> RECT,
    ) {
        // Only ask DWM about windows near a top edge. In particular, don't
        // let the invisible resize border hide a menu on the next monitor.
        if !monitors.iter().any(|m| intersects_strip(outer, m.screen)) {
            return;
        }
        let frame = visible_frame();
        for m in monitors {
            let screen = m.screen;
            let height = (surfaces::MENU_HEIGHT * screen.scale()).round() as i32;
            // On stacked displays the body can cover the other screen's top
            // without its caption ever entering that strip.
            if !self.screens.contains_key(&screen.handle)
                && frame.top > screen.top - height
                && intersects_strip(frame, screen)
            {
                self.captions.insert(screen.handle);
            }
        }
    }

    fn overlaps_display(&mut self, frame: RECT, screen: display::Screen) {
        let width = frame.right.min(screen.left + screen.width) - frame.left.max(screen.left);
        let height = frame.bottom.min(screen.top + screen.height) - frame.top.max(screen.top);
        let margin = (8. * screen.scale()).ceil() as i32;
        if width > margin && height > margin {
            self.overlaps.push(screen.handle);
        }
    }

    fn covered_displays(&mut self) -> HashSet<isize> {
        let mut occupied = std::mem::take(&mut self.top);
        occupied.extend(self.overlaps.drain(..));
        occupied
    }

    // A normal restored window resolves this monitor too. Otherwise a
    // maximized editor far down the Z order would keep both bars hidden.
    fn resolved(&self, id: isize) -> bool {
        self.windowed.contains(&id) || self.screens.contains_key(&id)
    }

    fn restored(&mut self, id: isize, ordinary: bool) {
        self.top.insert(id);
        if ordinary {
            self.windowed.insert(id);
        }
    }

    fn record(&mut self, id: isize, mode: Option<Mode>) {
        let first = self.top.insert(id);
        // Only the top fullscreen app suppresses the edge gesture. Keep
        // the work area stable while dialogs float over a maximized app.
        if let Some(mode) = mode {
            self.screens
                .entry(id)
                .or_insert(if first { mode } else { Mode::Maximized });
        }
    }

    fn visibility(self, settings: &crate::layout::Layout) -> Visibility {
        Visibility {
            detected: self.screens,
            keep_bars: settings.keep_bars_in_fullscreen,
            overlay: !settings.keep_menu_when_maximized,
            maximized: self.maximized.clone(),
            captions: self.captions,
            released: if settings.keep_menu_when_maximized {
                BTreeSet::new()
            } else {
                self.maximized
            },
        }
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn straddling_suppresses_wallpaper_sampling_without_hiding_the_other_dock() {
    let s = display::Screen {
        handle: 2,
        device: [0; 32],
        primary: false,
        dpi: 144,
        left: -3840,
        top: 0,
        width: 3840,
        height: 2160,
    };
    let mut seen = Observed::default();
    seen.restored(1, true);
    let frame = RECT {
        left: -8,
        top: -8,
        right: 3848,
        bottom: 2168,
    };
    seen.overlaps_display(frame, s);
    assert!(seen.overlaps.is_empty());
    seen.overlaps_display(
        RECT {
            left: -120,
            ..frame
        },
        s,
    );
    assert!(!seen.resolved(s.handle));
    assert_eq!(seen.covered_displays(), HashSet::from([1, 2]));
    assert!(seen.screens.is_empty());
}

// Explorer may publish the larger work area before the maximized window
// receives WM_SIZE. Accept its previous top edge for that transition only.
fn work_for_window(outer: RECT, info: &MONITORINFO, scale: f32, released_zoomed: bool) -> RECT {
    let mut work = info.rcWork;
    if released_zoomed && !covers_work(outer, work, scale) {
        work.top = work
            .top
            .max(info.rcMonitor.top + (surfaces::MENU_HEIGHT * scale).round() as i32);
    }
    work
}

fn capture_overlay(path: &str, style: u32, extended: u32, zoomed: bool) -> bool {
    path.rsplit(['\\', '/']).next().is_some_and(|name| {
        [
            "PixPin.exe",
            "Snipaste.exe",
            "ScreenClippingHost.exe",
            "SnippingTool.exe",
            "PowerToys.ColorPickerUI.exe",
            "PowerToys.ColorPicker.exe",
            "ScreenColorPicker.exe",
            "JustColorPicker.exe",
            "jcpicker.exe",
            "PicPick.exe",
            "Pixie.exe",
            "ColorPix.exe",
            "ShareX.ScreenCapture.exe",
            "ColorPickerUI.exe",
            "ShareX.exe",
            "ScreenX.exe",
            "FaststoneCapture.exe",
            "FSCapture.exe",
            "ScreenToGif.exe",
            "Flameshot.exe",
            "QQScreenCapture.exe",
        ]
        .iter()
        .any(|exe| name.eq_ignore_ascii_case(exe))
    }) && (extended & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0
        || (!zoomed && (style & WS_CAPTION.0 == 0 || extended & WS_EX_TOPMOST.0 != 0)))
}

// Called on entry into an edge or once after a corner dwell, never on every
// mouse move. Don't raise a Shell window while another app owns a drag or a
// picker is deciding where the next click goes.
pub(super) fn pointer_reserved(cursor: POINT) -> bool {
    pointer_reserved_for(cursor, std::process::id())
}

fn pointer_reserved_for(cursor: POINT, owner: u32) -> bool {
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        if GetGUIThreadInfo(0, &mut gui).is_ok() {
            for h in [gui.hwndCapture, gui.hwndMoveSize, gui.hwndMenuOwner] {
                if foreign_window(h, owner) {
                    return true;
                }
            }
        }
        let top = GetAncestor(WindowFromPoint(cursor), GA_ROOT);
        let active = GetForegroundWindow();
        reserved_tool(top, owner, true) || (active != top && reserved_tool(active, owner, false))
    }
}

fn foreign_window(h: HWND, owner: u32) -> bool {
    let mut pid = 0;
    !h.is_invalid() && unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) } != 0 && pid != owner
}

fn reserved_tool(h: HWND, owner: u32, under_pointer: bool) -> bool {
    if !foreign_window(h, owner) {
        return false;
    }
    let mut info = WINDOWINFO {
        cbSize: size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    if unsafe { GetWindowInfo(h, &mut info) }.is_err() {
        return false;
    }
    let style = info.dwStyle.0;
    let extended = info.dwExStyle.0;
    if under_pointer
        && extended & WS_EX_TOPMOST.0 != 0
        && extended & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TRANSPARENT.0) != 0
    {
        return true;
    }
    if style & WS_CAPTION.0 != 0
        && extended & (WS_EX_TOPMOST.0 | WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0) == 0
    {
        return false;
    }
    shell::window_executable(h).is_some_and(|p| {
        capture_overlay(
            &p.to_string_lossy(),
            style,
            extended,
            style & WS_MAXIMIZE.0 != 0,
        )
    })
}

#[cfg(test)]
pub(super) fn check_capture_tool(tool: HWND, point: POINT) {
    let here = unsafe { GetAncestor(WindowFromPoint(point), GA_ROOT) };
    assert_eq!(here, tool, "test overlay must cover the edge");
    assert!(!reserved_tool(tool, std::process::id(), true));
    // The test tool shares this process. Supply a different owner to exercise
    // the same path as a picker in another process on this private desktop.
    assert!(reserved_tool(tool, u32::MAX, true));
    assert!(pointer_reserved_for(point, u32::MAX));
}

fn covers(frame: RECT, monitor: RECT) -> bool {
    frame.left <= monitor.left + 1
        && frame.top <= monitor.top + 1
        && frame.right >= monitor.right - 1
        && frame.bottom >= monitor.bottom - 1
}

fn matches_screen(frame: RECT, screen: RECT) -> bool {
    covers(frame, screen) && covers(screen, frame)
}

fn regular_window(style: u32, extended: u32, class: &str, owned: bool) -> bool {
    // A tool window, floating palette or owned dialog should not suddenly
    // expose the bars over the main window it belongs to.
    !owned
        && class != "#32770"
        && style & (WS_POPUP.0 | WS_CHILD.0 | WS_MAXIMIZE.0 | WS_MINIMIZE.0) == 0
        && extended
            & (WS_EX_TOPMOST.0 | WS_EX_DLGMODALFRAME.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOOLWINDOW.0)
            == 0
        && (style & (WS_MAXIMIZEBOX.0 | WS_MINIMIZEBOX.0) != 0
            || (style & WS_THICKFRAME.0 != 0
                && (style & WS_CAPTION.0 != 0 || extended & WS_EX_APPWINDOW.0 != 0)))
}

// A dialog, pinned window or a custom frame can own caption buttons
// without participating in the normal maximized-window / Dock policy.
fn has_caption_controls(style: u32, extended: u32, tracked: bool, foreground: bool) -> bool {
    if style & (WS_CHILD | WS_MAXIMIZE | WS_MINIMIZE).0 != 0
        || extended & (WS_EX_NOACTIVATE | WS_EX_TRANSPARENT).0 != 0
    {
        return false;
    }
    let buttons = style & (WS_SYSMENU | WS_MINIMIZEBOX | WS_MAXIMIZEBOX).0 != 0;
    let caption = style & WS_CAPTION.0 == WS_CAPTION.0;
    (buttons && (caption || extended & WS_EX_TOOLWINDOW.0 == 0))
        || (extended & WS_EX_TOOLWINDOW.0 == 0
            && (tracked || (foreground && style & WS_THICKFRAME.0 != 0)))
}

fn visible_bounds(h: HWND, outer: RECT) -> RECT {
    let mut frame = RECT::default();
    let measured = unsafe {
        DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        )
    };
    if measured.is_ok() && frame.right > frame.left && frame.bottom > frame.top {
        frame
    } else {
        outer
    }
}

fn inspect(
    h: HWND,
    tracked: Option<&shell::Task>,
    monitors: &[display::Monitor],
    settings: &crate::layout::Layout,
    observed: &mut Observed,
    foreground: bool,
) {
    unsafe {
        let mut pid = 0;
        if h.is_invalid()
            || GetWindowThreadProcessId(h, Some(&mut pid)) == 0
            || tracked.is_some_and(|task| task.pid != pid)
            || (pid == std::process::id()
                && !crate::settings_window::is_settings_window(h.0 as isize)
                && !IsZoomed(h).as_bool())
            || !IsWindowVisible(h).as_bool()
            || IsIconic(h).as_bool()
            || h == GetShellWindow()
        {
            return;
        }
        let monitor = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let id = monitor.0 as isize;
        // A smaller foreground app doesn't occlude all title bars behind it.
        let caption_only = observed.resolved(id);
        let Some(display) = monitors.iter().find(|m| m.screen.handle == id) else {
            return;
        };
        let scale = display.screen.scale();
        let mut window = WINDOWINFO {
            cbSize: size_of::<WINDOWINFO>() as u32,
            ..Default::default()
        };
        if GetWindowInfo(h, &mut window).is_err() {
            return;
        }
        let style = window.dwStyle.0;
        let extended = window.dwExStyle.0;
        if style & WS_CHILD.0 != 0 || extended & WS_EX_NOACTIVATE.0 != 0 {
            return;
        }
        let caption_only = caption_only || extended & WS_EX_TOOLWINDOW.0 != 0;
        let needs_caption = has_caption_controls(style, extended, tracked.is_some(), foreground)
            && monitors.iter().any(|m| {
                let key = m.screen.handle;
                !observed.screens.contains_key(&key)
                    && !observed.captions.contains(&key)
                    && intersects_strip(window.rcWindow, m.screen)
            });
        if caption_only && !needs_caption {
            return;
        }
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let outer = window.rcWindow;
        if !GetMonitorInfoW(monitor, &mut info).as_bool() {
            return;
        }
        let zoomed = style & WS_MAXIMIZE.0 != 0;
        let work = work_for_window(outer, &info, scale, zoomed && space_released(id));
        let fills_work = covers_work(outer, work, scale);
        if !fills_work && tracked.is_none() && !foreground {
            return;
        }
        let mut class = [0; 80];
        let n = GetClassNameW(h, &mut class);
        let class = String::from_utf16_lossy(&class[..n as usize]);
        if matches!(
            class.as_str(),
            "WorkerW" | "Progman" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd" | "#32768"
        ) {
            return;
        }
        let mut cloaked = 0u32;
        if DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).is_ok()
            && cloaked != 0
        {
            return;
        }
        let cached = tracked.map(|t| t.path.as_str()).filter(|p| !p.is_empty());
        let executable = if cached.is_none() && pid != std::process::id() {
            shell::window_executable(h)
        } else {
            None
        };
        let path = cached
            .or_else(|| executable.as_deref().and_then(std::path::Path::to_str))
            .unwrap_or_default();
        if capture_overlay(path, style, extended, zoomed) {
            return;
        }
        if caption_only {
            observed.check_caption(monitors, outer, || visible_bounds(h, outer));
            return;
        }
        for other in monitors.iter().filter(|m| m.screen.handle != id) {
            observed.overlaps_display(outer, other.screen);
        }
        let ordinary = || {
            crate::settings_window::is_settings_window(h.0 as isize)
                || regular_window(style, extended, &class, GetWindow(h, GW_OWNER).is_ok())
        };
        if !fills_work {
            let ordinary = ordinary();
            if !zoomed && (ordinary || needs_caption) {
                observed.check_caption(monitors, outer, || visible_bounds(h, outer));
            }
            if ordinary || tracked.is_some() {
                observed.restored(id, ordinary);
            }
            return;
        }
        let frame = Frame {
            bounds: visible_bounds(h, outer),
            client: window.rcClient,
            screen: info.rcMonitor,
            work,
            scale,
            zoomed,
            borderless: style & WS_CAPTION.0 == 0,
            resizable: style & WS_THICKFRAME.0 != 0,
        };
        let mode = frame
            .settled(outer)
            .classify(|| game::is_game(&class, path, settings, foreground));
        if foreground || tracked.is_some() || is_fullscreen(mode.as_ref()) {
            if !zoomed && !is_fullscreen(mode.as_ref()) && (ordinary() || needs_caption) {
                observed.check_caption(monitors, outer, || frame.bounds);
            }
            if zoomed && mode == Some(Mode::Maximized) {
                observed.maximized.insert(id);
            }
            observed.record(id, mode);
        }
    }
}

fn dock_changed(before: Option<&Mode>, after: Option<&Mode>, hide_maximized: bool) -> bool {
    obstructed(before, hide_maximized) != obstructed(after, hide_maximized)
        || is_fullscreen(before) != is_fullscreen(after)
}

#[cfg(test)]
thread_local! {
    static WORK_AREA_CHANGES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
pub(super) fn work_area_changes() -> usize {
    WORK_AREA_CHANGES.get()
}

fn update_reservations(changed: &[display::Screen]) {
    // A private test desktop must never register AppBars in Explorer. Count
    // proposed reservations at the same boundary as the real shell instead.
    #[cfg(test)]
    WORK_AREA_CHANGES.set(work_area_changes() + changed.len());
    if changed.is_empty() || cfg!(test) {
        return;
    }
    for strip in shell_visibility::matching_by_title(w!("MAC Desktop Menu")) {
        unsafe {
            let id = MonitorFromWindow(strip, MONITOR_DEFAULTTONEAREST).0 as isize;
            let Some(&screen) = changed.iter().find(|screen| screen.handle == id) else {
                continue;
            };
            // Update the work area once. The surface animates its contents
            // without repeatedly moving windows or reserving the top edge.
            sync_menu(strip, screen);
        }
    }
}

pub(super) fn reset() {
    SCREENS.replace(Visibility::default());
}

// An untitled or owned player popup can be absent from the task list when
// focus moves to another monitor. Recheck only a previously fullscreen
// monitor with no foreground app. The window still has to pass inspect.
fn recheck_popup(
    monitor: &display::Monitor,
    active: HWND,
    tasks: &[shell::Task],
    settings: &crate::layout::Layout,
    observed: &mut Observed,
) {
    let screen = monitor.screen;
    if observed.top.contains(&screen.handle)
        || !SCREENS.with_borrow(|s| is_fullscreen(s.detected.get(&screen.handle)))
    {
        return;
    }
    let center = POINT {
        x: screen.left + screen.width / 2,
        y: screen.top + screen.height / 2,
    };
    let h = unsafe { GetAncestor(WindowFromPoint(center), GA_ROOT) };
    if h.is_invalid() || h == active || tasks.iter().any(|t| t.handle == h.0 as isize) {
        return;
    }
    inspect(
        h,
        None,
        std::slice::from_ref(monitor),
        settings,
        observed,
        false,
    );
}

pub fn sync_fullscreen(desktop: &mut Desktop, cx: &mut Context<Desktop>) {
    let monitors = &desktop.monitors;
    let tasks = &desktop.tasks;
    let settings = &desktop.layout;
    // Foreground includes untitled fullscreen popups. The remaining tasks are in
    // z-order and can still cover another display after focus has moved away.
    let mut observed = Observed::default();
    let active = unsafe { GetForegroundWindow() };
    let tracked = tasks.iter().find(|t| t.handle == active.0 as isize);
    inspect(active, tracked, monitors, settings, &mut observed, true);
    for monitor in monitors {
        recheck_popup(monitor, active, tasks, settings, &mut observed);
    }
    for task in tasks {
        if monitors.iter().all(|m| {
            let id = m.screen.handle;
            observed.screens.contains_key(&id)
                || (observed.windowed.contains(&id) && observed.captions.contains(&id))
        }) {
            break;
        }
        if task.handle != active.0 as isize {
            inspect(
                HWND(task.handle as _),
                Some(task),
                monitors,
                settings,
                &mut observed,
                false,
            );
        }
    }
    // Reuse this scan. A restored app can cover the glass even if it does
    // not change the work area, the menu mode or the Dock visibility.
    if !desktop.preview {
        let occupied = observed.covered_displays();
        let overlay = desktop
            .status_open()
            .then(super::overlay_screen)
            .flatten()
            .map(|s| s.handle);
        desktop
            .wallpaper_load
            .glass
            .coverage(occupied, desktop.wallpaper_load.custom, overlay, cx);
    }
    let screens = observed.visibility(settings);
    if SCREENS.with_borrow(|previous| *previous == screens) {
        return;
    }
    let mut menu_changed = false;
    let change_reservation = SCREENS.with_borrow(|before| before.overlay != screens.overlay);
    let mut reservations = Vec::new();
    let mut affected = Vec::new();
    for monitor in monitors {
        let s = monitor.screen;
        let mode = screens.mode(s.handle);
        let previous = SCREENS.with_borrow(|screens| screens.mode(s.handle).copied());
        let menu = screens.menu(s.handle);
        let hide_menu = menu != MenuMode::Visible;
        let release = screens.released.contains(&s.handle);
        if change_reservation {
            reservations.push(s);
        }
        let previous_menu = menu_mode(s.handle);
        if previous_menu != menu {
            menu_changed = true;
            // Keep an independent, unchanged island on its previous frame.
            // Entering/leaving exclusive content or withdrawing a live notice
            // still has to update both windows.
            let refresh_island = settings.hide_island_with_menu
                || previous_menu.clears_strip()
                || menu.clears_strip()
                || desktop.island_messages.contains_key(&s.handle)
                || desktop.panel == Panel::Island;
            affected.push(if refresh_island {
                Redraw::Chrome(s.handle)
            } else {
                Redraw::Strip(s.handle)
            });
        } else if previous.as_ref() == mode {
            continue;
        }
        if dock_changed(previous.as_ref(), mode, settings.hide_dock_on_maximize()) {
            cx.emit(Redraw::Dock(Some(s.handle)));
        }
        let hide = obstructed(mode, settings.hide_dock_on_maximize());
        diagnostics::info(
            "display.mode",
            format_args!(
                "origin={},{} mode={:?} hide_menu={hide_menu} release_top={release} hide_dock={hide} auto_hide={} menu={menu:?}",
                s.left,
                s.top,
                screens.detected.get(&s.handle),
                settings.auto_hide
            ),
        );
    }
    SCREENS.replace(screens);
    let previous = desktop.island_messages.len();
    desktop
        .island_messages
        .retain(|id, _| accepts_messages(*id));
    if desktop.island_messages.len() != previous {
        desktop.refresh_island_messages(cx);
    }
    update_reservations(&reservations);
    if menu_changed {
        desktop
            .maximized_notices
            .retain(|&id, _| menu_mode(id) == MenuMode::Maximized);
        if popover::current().is_some_and(|s| {
            let mode = menu_mode(s.handle);
            (mode.clears_strip() && (desktop.panel == Panel::Island || desktop.status_open()))
                || (mode == MenuMode::Fullscreen
                    && (desktop.panel == Panel::Folder
                        || (desktop.menu.is_some() && desktop.panel == Panel::Home)))
        }) {
            if desktop.island.passive() {
                release_hover_clip(desktop.main_handle);
            }
            desktop.island.dismiss();
            desktop.island.reset_open_mode();
            desktop.clear_status();
            desktop.sync_layer();
            cx.notify();
        }
        for change in affected {
            cx.emit(change);
        }
    }
}

#[cfg(test)]
mod tests {
    fn set_modes(detected: super::Screens) {
        SCREENS.replace(super::Visibility {
            detected,
            keep_bars: false,
            ..Default::default()
        });
    }
    #[test]
    fn fullscreen_takes_precedence_even_with_an_old_maximize_reservation() {
        for mode in [Mode::Game, Mode::Fullscreen] {
            set_modes([(1, mode), (2, Mode::Maximized)].into());
            SCREENS.with_borrow_mut(|s| s.released.extend([1, 2]));
            assert!(!super::island_allowed(1, false));
            assert!(!super::island_allowed(1, true));
            assert!(!edge_allowed(1));
            assert!(super::island_allowed(2, false));
            assert!(!super::island_allowed(2, true));
            assert!(edge_allowed(2));
            assert!(super::island_allowed(3, true));
        }
        super::reset();
    }

    #[test]
    fn maximize_restore_cycles_never_request_another_work_area() {
        for keep in [true, false] {
            let settings = crate::layout::Layout {
                keep_menu_when_maximized: keep,
                ..Default::default()
            };
            SCREENS.replace(super::Observed::default().visibility(&settings));
            for n in 0..10000 {
                let mut observation = super::Observed::default();
                let active = (n % 2) + 1;
                if n % 3 != 0 {
                    observation.maximized.insert(active);
                    observation.record(active, Some(Mode::Maximized));
                }
                let next = observation.visibility(&settings);
                assert_eq!(SCREENS.with_borrow(|s| s.overlay), next.overlay);
                SCREENS.replace(next);
                assert_eq!(super::reserves_work_area(), keep);
                assert_eq!(super::menu_hidden(active), !keep && n % 3 != 0);
                assert!(super::island_allowed(active, false));
                assert!(!super::menu_hidden(3 - active));
            }
        }
        super::reset();
    }

    #[test]
    fn native_maximize_releases_only_its_menu_and_never_changes_dock_preferences() {
        for keep_menu in [false, true] {
            for keep_full in [false, true] {
                let mut seen = super::Observed::default();
                seen.record(1, None);
                seen.record(1, Some(Mode::Maximized));
                seen.maximized.insert(1);
                seen.record(2, Some(Mode::Fullscreen));
                seen.record(3, None);
                seen.record(3, Some(Mode::Fullscreen));
                let settings = crate::layout::Layout {
                    keep_menu_when_maximized: keep_menu,
                    keep_bars_in_fullscreen: keep_full,
                    ..Default::default()
                };
                let vis = seen.visibility(&settings);
                assert!(vis.accepts_messages(1));
                assert!(!vis.accepts_messages(2));
                assert!(!vis.accepts_messages(3));
                assert_eq!(vis.menu_hidden(1), !keep_menu);
                assert_eq!(vis.menu_hidden(2), !keep_full);
                assert!(!vis.menu_hidden(3));
                assert!(!vis.released.contains(&2) && !vis.released.contains(&3));
                assert!(!super::is_fullscreen(vis.mode(1)));
                for hide in [false, true] {
                    assert_eq!(super::obstructed(vis.mode(1), hide), hide);
                }
            }
        }
    }

    #[test]
    fn a_late_window_resize_cannot_repeatedly_reclaim_the_menu_space() {
        let screen = RECT {
            left: -1920,
            top: -1080,
            right: 0,
            bottom: 0,
        };
        let info = super::MONITORINFO {
            rcWork: screen,
            rcMonitor: screen,
            ..Default::default()
        };
        for scale in [1., 1.25, 1.5, 2.] {
            let old = RECT {
                top: screen.top + (33_f32 * scale).round() as i32,
                ..screen
            };
            assert_eq!(super::work_for_window(old, &info, scale, false), screen);
            for frame in [old, screen, old, screen] {
                let work = super::work_for_window(frame, &info, scale, true);
                assert!(covers_work(frame, work, scale));
                assert_eq!(
                    Frame {
                        bounds: frame,
                        client: old,
                        screen,
                        work,
                        scale,
                        zoomed: true,
                        borderless: false,
                        resizable: true
                    }
                    .classify(|| false),
                    Some(Mode::Maximized)
                );
            }
            let split = RECT { right: -960, ..old };
            assert!(!covers_work(
                split,
                super::work_for_window(split, &info, scale, true),
                scale
            ));
        }
    }

    #[test]
    fn toggling_without_a_window_move_releases_only_fullscreen_displays() {
        for mode in [Mode::Fullscreen, Mode::Game] {
            set_modes([(1, mode), (2, Mode::Maximized)].into());
            for keep in [true, false, true] {
                SCREENS.with_borrow_mut(|s| s.keep_bars = keep);
                assert_eq!(edge_allowed(1), keep);
                assert!(edge_allowed(2));
                for hide_max in [false, true] {
                    assert_eq!(dock_obstructed(1, hide_max), !keep);
                    assert_eq!(dock_obstructed(2, hide_max), hide_max);
                }
                assert_eq!(SCREENS.with_borrow(|s| s.detected[&1]), mode);
            }
        }
        super::reset();
    }
    #[test]
    fn maximized_windows_only_invalidate_docks_that_follow_maximize() {
        use super::{Mode::*, dock_changed, is_fullscreen};
        assert!(!is_fullscreen(Some(&Maximized)));
        assert!(!dock_changed(None, Some(&Maximized), false));
        assert!(dock_changed(None, Some(&Maximized), true));
        for hide_maximized in [false, true] {
            for mode in [Fullscreen, Game] {
                assert!(is_fullscreen(Some(&mode)));
                for previous in [None, Some(&Maximized)] {
                    assert!(dock_changed(previous, Some(&mode), hide_maximized));
                    assert!(dock_changed(Some(&mode), previous, hide_maximized));
                }
            }
            assert!(!dock_changed(
                Some(&Game),
                Some(&Fullscreen),
                hide_maximized
            ));
        }
    }

    use super::{Frame, Mode, RECT, SCREENS, covers, covers_work, dock_obstructed, edge_allowed};

    fn monitor(id: isize, left: i32, top: i32, dpi: u32) -> super::display::Monitor {
        super::display::Monitor {
            screen: super::display::Screen {
                handle: id,
                device: [0; 32],
                primary: id == 1,
                left,
                top,
                width: 3840,
                height: 2160,
                dpi,
            },
            label: String::new(),
            key: String::new(),
            copies: 1,
        }
    }

    #[test]
    fn caption_interaction_is_independent_of_ownership_and_dock_state() {
        use super::*;
        let dialog = (WS_POPUP | WS_CAPTION | WS_SYSMENU).0;
        assert!(has_caption_controls(dialog, WS_EX_TOPMOST.0, false, true));
        assert!(has_caption_controls(WS_POPUP.0, 0, true, false));
        assert!(has_caption_controls(
            (WS_POPUP | WS_THICKFRAME).0,
            0,
            false,
            true
        ));
        assert!(!has_caption_controls(
            WS_POPUP.0,
            WS_EX_TOOLWINDOW.0,
            false,
            true
        ));
        assert!(!has_caption_controls(
            dialog,
            WS_EX_NOACTIVATE.0,
            true,
            false
        ));
        assert!(!has_caption_controls(dialog | WS_MAXIMIZE.0, 0, true, true));
        let mut scan = Observed::default();
        scan.restored(1, true);
        let r = RECT {
            left: 200,
            top: 0,
            right: 800,
            bottom: 450,
        };
        scan.check_caption(&[monitor(1, 0, 0, 96)], r, || r);
        let visibility = scan.visibility(&Default::default());
        assert_eq!(visibility.menu(1), MenuMode::CaptionOverlap);
        assert!(visibility.detected.is_empty());
    }

    #[test]
    fn explorer_touching_the_strip_only_releases_the_two_top_windows() {
        use super::{MenuMode, Observed, WS_OVERLAPPEDWINDOW, regular_window};
        let screens = [monitor(1, 0, 0, 96), monitor(2, -3840, 0, 144)];
        let ordinary = regular_window(WS_OVERLAPPEDWINDOW.0, 0, "CabinetWClass", false);
        assert!(ordinary);
        for keep in [false, true] {
            let settings = crate::layout::Layout {
                keep_menu_when_maximized: keep,
                ..Default::default()
            };
            for top in [0, 1, 32, 33, 49, 0, 100] {
                let mut seen = Observed::default();
                let frame = RECT {
                    left: 8,
                    top,
                    right: 1944,
                    bottom: top + 950,
                };
                seen.check_caption(&screens, frame, || {
                    assert!(top < 33, "unnecessary DWM query");
                    frame
                });
                seen.restored(1, ordinary);
                SCREENS.replace(seen.visibility(&settings));
                assert_eq!(super::menu_hidden(1), top < 33);
                assert_eq!(super::island_allowed(1, false), top >= 33);
                assert_eq!(super::menu_mode(2), MenuMode::Visible);
                assert!(super::island_allowed(2, true));
                assert_eq!(super::reserves_work_area(), keep);
                assert!(!super::space_released(1));
                assert!(!super::accepts_messages(1));
                assert!(!super::board_covered(1));
                assert!(!dock_obstructed(1, true));
                assert!(edge_allowed(1) && super::hot_corner_allowed(1));
            }
        }
        super::reset();
    }

    #[test]
    fn a_drag_only_interrupts_coalescing_when_crossing_the_top_band() {
        let m = monitor(1, -1920, 0, 96).screen;
        let frame = |x, top| RECT {
            left: x,
            top,
            right: x + 800,
            bottom: 780,
        };
        let crossed = |a, b| super::crossed_menu_edge(a, b, m);
        assert!(crossed(frame(-1100, 100), frame(-1100, 26)));
        assert!(crossed(frame(-1100, 26), frame(-1100, 0)));
        assert!(!crossed(frame(-1100, 0), frame(-950, 0)));
        assert!(crossed(frame(-1100, 0), frame(m.left + m.width + 24, 0)));
        assert!(!crossed(frame(-1100, 55), frame(-920, 120)));
    }

    #[test]
    fn caption_respects_dwm_edges_and_the_dpi_of_each_display() {
        use super::{MenuMode, Observed};
        let screens = [
            monitor(1, 0, 0, 96),
            monitor(2, -3840, 0, 144),
            monitor(3, -3840, -2160, 120),
        ];
        let visible = RECT {
            left: -980,
            top: 0,
            right: 0,
            bottom: 950,
        };
        let check = |bounds: RECT| {
            let mut seen = Observed::default();
            let outer = RECT {
                left: bounds.left - 8,
                top: bounds.top - 8,
                right: bounds.right + 8,
                bottom: bounds.bottom + 8,
            };
            seen.check_caption(&screens, outer, || bounds);
            seen.captions
        };
        assert_eq!(check(visible), [2].into());
        assert_eq!(
            check(RECT {
                right: 800,
                ..visible
            }),
            [1, 2].into()
        );
        assert_eq!(check(RECT { top: 49, ..visible }), [2].into());
        assert!(check(RECT { top: 50, ..visible }).is_empty());
        assert_eq!(
            check(RECT {
                top: -2160,
                ..visible
            }),
            [3].into()
        );
        assert!(
            check(RECT {
                top: -2119,
                ..visible
            })
            .is_empty()
        );
        let mut seen = Observed::default();
        seen.check_caption(&screens, visible, || visible);
        seen.record(2, Some(Mode::Maximized));
        seen.maximized.insert(2);
        let view = seen.visibility(&crate::layout::Layout::default());
        assert_eq!(view.menu(2), MenuMode::Maximized);
        assert!(view.accepts_messages(2));
    }

    #[test]
    fn capture_overlay_does_not_hide_dock_or_disable_game_detection() {
        use super::{WS_CAPTION, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP, capture_overlay};
        let path = r"C:\Apps\PixPin.exe";
        for name in [
            "SNIPASTE.EXE",
            "ShareX.exe",
            "PowerToys.ColorPickerUI.exe",
            "PowerToys.ColorPicker.exe",
            "ScreenColorPicker.exe",
            "JustColorPicker.exe",
            "jcpicker.exe",
            "PicPick.exe",
            "Pixie.exe",
            "ColorPix.exe",
            "ShareX.ScreenCapture.exe",
            "SnippingTool.exe",
        ] {
            assert!(capture_overlay(name, WS_POPUP.0, WS_EX_TOPMOST.0, false));
            assert!(!capture_overlay(name, WS_CAPTION.0, 0, true));
        }
        assert!(capture_overlay(path, WS_POPUP.0, 0, false));
        assert!(capture_overlay(
            path,
            WS_CAPTION.0,
            WS_EX_TOOLWINDOW.0,
            true
        ));
        assert!(capture_overlay(path, WS_CAPTION.0, WS_EX_TOPMOST.0, false));
        assert!(!capture_overlay(path, WS_CAPTION.0, 0, true));
        assert!(!capture_overlay(r"C:\Apps\Game.exe", WS_POPUP.0, 0, false));
    }
    #[test]
    fn identify_native_and_custom_maximized_windows_without_matching_split_windows() {
        let screen = RECT {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 960,
        };
        let work = RECT {
            top: -79,
            bottom: 900,
            ..screen
        };
        assert!(!covers(work, screen));
        assert!(covers_work(work, work, 1.25));
        assert!(covers_work(
            RECT {
                left: -1910,
                right: -10,
                bottom: 890,
                ..work
            },
            work,
            1.25
        ));
        assert!(!covers_work(
            RECT {
                right: -900,
                ..work
            },
            work,
            1.25
        ));
        let normal = Frame {
            bounds: work,
            client: work,
            screen,
            work,
            scale: 1.25,
            zoomed: false,
            borderless: false,
            resizable: true,
        };
        for bounds in [
            work,
            screen,
            RECT {
                top: 610,
                left: -1300,
                right: -560,
                bottom: 1010,
            },
            RECT {
                right: -960,
                ..work
            },
        ] {
            assert_eq!(Frame { bounds, ..normal }.classify(|| false), None);
        }
        assert_eq!(
            Frame {
                zoomed: true,
                ..normal
            }
            .classify(|| false),
            Some(Mode::Maximized)
        );
        let popup = Frame {
            borderless: true,
            resizable: false,
            ..normal
        };
        assert_eq!(popup.classify(|| false), Some(Mode::Maximized));
        let maximized_popup = Frame {
            work: screen,
            client: screen,
            bounds: screen,
            zoomed: true,
            ..popup
        };
        assert_eq!(maximized_popup.classify(|| false), Some(Mode::Fullscreen));
        assert_eq!(
            Frame {
                bounds: screen,
                ..popup
            }
            .classify(|| false),
            Some(Mode::Fullscreen)
        );
        assert_eq!(popup.classify(|| true), Some(Mode::Maximized));
        let editor = Frame {
            bounds: screen,
            zoomed: true,
            resizable: true,
            ..popup
        };
        assert_eq!(editor.classify(|| false), Some(Mode::Maximized));
        let animating = Frame {
            bounds: RECT {
                right: -960,
                ..work
            },
            ..editor
        };
        assert_eq!(
            animating.settled(work).classify(|| false),
            Some(Mode::Maximized)
        );
        assert_eq!(animating.settled(animating.bounds).classify(|| false), None);
        assert_eq!(
            Frame {
                zoomed: false,
                ..animating
            }
            .settled(work)
            .classify(|| false),
            None
        );
        let full = Frame {
            bounds: screen,
            ..popup
        };
        assert_eq!(full.classify(|| true), Some(Mode::Game));
        let split = Frame {
            bounds: RECT {
                right: -960,
                ..work
            },
            ..popup
        };
        assert_eq!(split.classify(|| true), None);
        assert_eq!(split.classify(|| false), None);
    }

    #[test]
    fn resizable_fullscreen_uses_client_edges_even_when_dwm_lags() {
        let screen = RECT {
            left: -1920,
            top: -120,
            right: 0,
            bottom: 960,
        };
        let work = RECT { top: -79, ..screen };
        let f11 = Frame {
            bounds: work,
            client: screen,
            screen,
            work,
            scale: 1.25,
            zoomed: false,
            borderless: false,
            resizable: true,
        };
        for zoomed in [true, false] {
            for borderless in [true, false] {
                let frame = Frame {
                    zoomed,
                    borderless,
                    ..f11
                };
                assert_eq!(frame.classify(|| false), Some(Mode::Fullscreen));
            }
        }
        let restored = Frame {
            bounds: screen,
            zoomed: true,
            ..f11
        };
        for client in [
            work,
            RECT {
                left: -1910,
                right: 10,
                ..screen
            },
            RECT {
                right: 1920,
                ..screen
            },
        ] {
            assert_eq!(
                Frame { client, ..restored }.classify(|| false),
                Some(Mode::Maximized)
            );
        }
        assert_eq!(
            Frame {
                work: screen,
                ..restored
            }
            .classify(|| false),
            Some(Mode::Maximized)
        );
    }

    #[test]
    fn a_restored_main_window_wins_over_older_maximized_apps_only_on_its_own_monitor() {
        use windows::Win32::UI::WindowsAndMessaging::*;
        let normal = WS_OVERLAPPEDWINDOW.0;
        assert!(super::regular_window(normal, 0, "Editor", false));
        for (style, extended, cls, owned) in [
            (normal, 0, "#32770", false),
            (normal, 0, "Dialog", true),
            (normal, WS_EX_TOPMOST.0, "Pinned", false),
            ((WS_OVERLAPPEDWINDOW | WS_POPUP).0, 0, "Tool", false),
            (normal, WS_EX_TOOLWINDOW.0, "Recorder", false),
            (normal, WS_EX_NOACTIVATE.0, "Picker", false),
        ] {
            assert!(!super::regular_window(style, extended, cls, owned));
        }
        for foreground_dialog in [true, false] {
            let mut seen = super::Observed::default();
            if foreground_dialog {
                seen.restored(1, false);
                assert!(!seen.resolved(1));
            }
            seen.restored(1, true);
            assert!(seen.resolved(1));
            assert!(!seen.resolved(2));
            seen.record(2, Some(Mode::Maximized));
            seen.maximized.insert(2);
            let view = seen.visibility(&crate::layout::Layout {
                keep_menu_when_maximized: false,
                ..Default::default()
            });
            assert!(!view.menu_hidden(1));
            assert!(!super::obstructed(view.mode(1), true));
            assert!(view.menu_hidden(2));
            assert!(super::obstructed(view.mode(2), true));
        }
    }

    #[test]
    fn covered_fullscreen_on_one_monitor_does_not_hide_its_menu_or_affect_the_other() {
        let mut seen = super::Observed::default();
        seen.record(1, None);
        seen.record(2, Some(Mode::Fullscreen));
        seen.record(1, Some(Mode::Fullscreen));
        assert_eq!(seen.screens[&1], Mode::Maximized);
        assert_eq!(seen.screens[&2], Mode::Fullscreen);
    }

    #[test]
    fn each_display_keeps_its_own_dock_and_edge_state() {
        set_modes([(1, Mode::Fullscreen), (2, Mode::Maximized)].into());
        assert!(dock_obstructed(1, false));
        assert!(dock_obstructed(2, true));
        assert!(!dock_obstructed(2, false));
        assert!(!dock_obstructed(3, true));
        assert!(!edge_allowed(1) && edge_allowed(2));
        set_modes([(1, Mode::Maximized), (2, Mode::Fullscreen)].into());
        assert!(edge_allowed(1) && !edge_allowed(2));
        set_modes([(2, Mode::Game)].into());
        assert!(!dock_obstructed(1, true));
        assert!(dock_obstructed(2, false));
        assert!(edge_allowed(1) && !edge_allowed(2));
        super::reset();
        assert!(!dock_obstructed(2, true));
        assert!(edge_allowed(1) && edge_allowed(2));
    }

    #[test]
    fn dock_retracts_again_after_leaving_the_edge_with_focus_elsewhere() {
        use crate::dock_slide::Slide;
        use std::time::{Duration, Instant};

        let mut slide = Slide::default();
        let now = Instant::now();
        set_modes([(1, Mode::Maximized), (2, Mode::Fullscreen)].into());
        let mut tick = |ms, at_edge: bool| {
            let blocked = dock_obstructed(1, true);
            slide.step(
                blocked && !at_edge,
                !blocked,
                if at_edge { 100 } else { 800 },
                now + Duration::from_millis(ms),
            );
            slide.offset
        };
        assert_eq!(tick(0, false), 0.);
        assert_eq!(tick(1100, false), 1.);
        assert_eq!(tick(1200, true), 1.);
        assert_eq!(tick(1600, true), 0.);
        set_modes([(1, Mode::Maximized)].into());
        assert_eq!(tick(1700, false), 0.);
        assert_eq!(tick(2800, false), 1.);
        super::reset();
        tick(2900, false);
        assert_eq!(tick(3200, false), 0.);
    }

    #[test]
    #[ignore = "requires a private Win32 desktop"]
    fn isolated_recheck_of_fullscreen_popup_after_focus_moves_away() {
        use super::{HWND, Observed, display, recheck_popup, shell};
        use crate::native::stress;
        use windows::{Win32::UI::WindowsAndMessaging::*, core::w};
        stress::external_windows(
            || unsafe {
                let s = display::screens()[0];
                let h = CreateWindowExW(
                    WS_EX_APPWINDOW,
                    w!("BUTTON"),
                    w!("Player"),
                    WS_POPUP,
                    s.left,
                    s.top,
                    s.width,
                    s.height,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                stress::disable_animation(h);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                vec![h]
            },
            |wait_for| {
                let tasks = wait_for(1);
                let monitor = &display::monitors(&display::screens())[0];
                let id = monitor.screen.handle;
                let settings = crate::layout::Layout::default();
                let check = |tasks: &[shell::Task]| {
                    let mut seen = Observed::default();
                    recheck_popup(monitor, HWND::default(), tasks, &settings, &mut seen);
                    seen.screens.get(&id).copied()
                };
                set_modes([(id, Mode::Fullscreen)].into());
                assert_eq!(check(&tasks), None);
                assert_eq!(check(&[]), Some(Mode::Fullscreen));
                shell::close_window(&tasks[0]).unwrap();
                wait_for(0);
                assert_eq!(check(&[]), None);
                super::reset();
            },
        );
    }

    #[test]
    #[ignore = "requires two or more displays and a private Win32 desktop"]
    fn isolated_stress_covered_monitors_hide_their_own_docks() {
        use super::{HWND, display, shell};
        use crate::native::stress;
        use std::time::{Duration, Instant};
        use windows::{Win32::UI::WindowsAndMessaging::*, core::w};
        stress::external_windows(
            || {
                let screens = display::screens();
                assert!(screens.len() >= 2, "requires an extended desktop");
                screens
                    .into_iter()
                    .map(|s| unsafe {
                        let h = CreateWindowExW(
                            WS_EX_APPWINDOW,
                            w!("STATIC"),
                            w!("Display test"),
                            WS_OVERLAPPEDWINDOW,
                            s.left + 35,
                            s.top + 50,
                            s.width / 2,
                            s.height / 2,
                            None,
                            None,
                            None,
                            None,
                        )
                        .unwrap();
                        stress::disable_animation(h);
                        let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                        h
                    })
                    .collect()
            },
            |wait_for| {
                let monitors = display::monitors(&display::screens());
                assert!(monitors.len() >= 2);
                let count = monitors.len();
                let tasks = wait_for(count);
                let settings = crate::layout::Layout::default();
                let mut expected = std::collections::BTreeSet::new();
                let mut timings = vec![];
                let inspect = |expected: &std::collections::BTreeSet<isize>| {
                    let mut observed = super::Observed::default();
                    for task in &tasks {
                        super::inspect(
                            HWND(task.handle as _),
                            Some(task),
                            &monitors,
                            &settings,
                            &mut observed,
                            false,
                        );
                    }
                    SCREENS.replace(observed.visibility(&settings));
                    for m in &monitors {
                        let id = m.screen.handle;
                        assert_eq!(super::menu_hidden(id), expected.contains(&id));
                        assert_eq!(super::space_released(id), expected.contains(&id));
                        assert_eq!(
                            dock_obstructed(id, settings.hide_dock_on_maximize()),
                            expected.contains(&id)
                        );
                        assert!(!dock_obstructed(id, false));
                        assert!(edge_allowed(id));
                    }
                };
                inspect(&expected);
                for cycle in 0..96 {
                    let maximize = cycle % 2 == 0;
                    for task in &tasks {
                        let h = HWND(task.handle as _);
                        let id =
                            unsafe { super::MonitorFromWindow(h, super::MONITOR_DEFAULTTONEAREST) }
                                .0 as isize;
                        let mut pid = 0;
                        unsafe {
                            GetWindowThreadProcessId(h, Some(&mut pid));
                        }
                        assert_eq!(task.pid, pid);
                        assert_ne!(pid, std::process::id());
                        let started = Instant::now();
                        unsafe {
                            let _ =
                                ShowWindowAsync(h, if maximize { SW_MAXIMIZE } else { SW_RESTORE });
                        }
                        while unsafe { IsZoomed(h).as_bool() } != maximize {
                            assert!(started.elapsed() < Duration::from_secs(2));
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        // A synchronous query on this private process finishes after
                        // the asynchronous state transition and its WM_SIZE handler.
                        unsafe {
                            SendMessageW(h, WM_NULL, None, None);
                        }
                        if maximize {
                            assert!(expected.insert(id))
                        } else {
                            assert!(expected.remove(&id))
                        }
                        inspect(&expected);
                        timings.push(started.elapsed().as_micros());
                    }
                    assert_eq!(expected.len(), if maximize { count } else { 0 });
                }
                stress::stats("multi_monitor_maximize_restore", timings);
                assert!(tasks.iter().all(shell::can_minimize));
                super::reset();
            },
        );
    }

    #[test]
    fn fullscreen_requires_monitor_edges_on_every_side() {
        let monitor = RECT {
            left: -1920,
            top: -180,
            right: 0,
            bottom: 900,
        };
        assert!(covers(monitor, monitor));
        for partial in [
            RECT {
                top: -139,
                ..monitor
            },
            RECT {
                left: -960,
                ..monitor
            },
            RECT {
                bottom: 852,
                ..monitor
            },
            RECT {
                right: -12,
                ..monitor
            },
        ] {
            assert!(!covers(partial, monitor));
        }
    }
}
