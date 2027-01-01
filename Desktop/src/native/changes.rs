//! Out-of-context notifications are delivered on the thread that installed
//! each watch. Queue only top-level changes. Never resize or enumerate in a hook.
use super::*;
use std::cell::RefCell;
use windows::Win32::{
    Foundation::{HANDLE, RECT, WAIT_OBJECT_0},
    System::Threading::WaitForSingleObject,
};

thread_local! {
    static DIRTY: RefCell<HashSet<isize>> = RefCell::new(HashSet::new());
    static WINDOWS_NOTIFIED: Cell<u32> = const { Cell::new(0) };
}
pub(crate) struct Geometry {
    hooks: Vec<HWINEVENTHOOK>,
    bounds: HashMap<isize, (RECT, RECT, u32)>,
    changed_bounds: u32,
}
impl Geometry {
    pub(crate) fn listen() -> Self {
        Self::listen_for(0, WINEVENT_SKIPOWNPROCESS)
    }
    fn listen_for(pid: u32, flags: u32) -> Self {
        let mut hooks = Vec::new();
        for (first, last) in [
            (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
        ] {
            let hook = unsafe {
                SetWinEventHook(
                    first,
                    last,
                    None,
                    Some(changed),
                    pid,
                    0,
                    WINEVENT_OUTOFCONTEXT | flags,
                )
            };
            if !hook.is_invalid() {
                hooks.push(hook);
            }
        }
        diagnostics::state(
            "watch.windows",
            format_args!("hooks={}/3", hooks.len()),
            hooks.len() != 3,
        );
        Self {
            hooks,
            bounds: HashMap::new(),
            changed_bounds: 0,
        }
    }
    pub(crate) fn reliable(&self) -> bool {
        self.hooks.len() == 3
    }
    #[cfg(test)]
    pub(crate) fn take(&mut self, tasks: &[shell::Task]) -> usize {
        self.batch(tasks, &[]).0
    }

    pub(crate) fn batch(
        &mut self,
        tasks: &[shell::Task],
        monitors: &[display::Monitor],
    ) -> (usize, bool) {
        if DIRTY.with_borrow(HashSet::is_empty) {
            return (0, false);
        }
        let foreground = shell::foreground_handle();
        let tracked = |raw| raw == foreground || tasks.iter().any(|t| t.handle == raw);
        let mut edge = false;
        // Use the same candidate set as fullscreen::inspect. IME indicators and
        // caret popups can move on every keystroke without moving the editor.
        // Query each candidate once per batch, never from its event callback.
        let mut dirty = DIRTY.with_borrow_mut(std::mem::take);
        if self.bounds.len() > 256 {
            self.bounds.retain(|raw, _| tracked(*raw));
        }
        let mut changes = 0;
        for raw in dirty.drain().filter(|raw| tracked(*raw)) {
            let h = HWND(raw as _);
            let mut window = WINDOWINFO {
                cbSize: size_of::<WINDOWINFO>() as u32,
                ..Default::default()
            };
            let stamp = unsafe {
                let excluded = (WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE).0;
                if GetWindowInfo(h, &mut window).is_err()
                    || window.dwStyle.0 & (WS_CHILD | WS_VISIBLE).0 != WS_VISIBLE.0
                    || window.dwExStyle.0 & excluded != 0
                {
                    changes += usize::from(self.bounds.remove(&raw).is_some());
                    continue;
                }
                let state = WS_MINIMIZE | WS_MAXIMIZE | WS_CAPTION | WS_THICKFRAME | WS_POPUP;
                // A custom F11 frame can change only its client area.
                (window.rcWindow, window.rcClient, window.dwStyle.0 & state.0)
            };
            let prior = self.bounds.insert(raw, stamp);
            if prior != Some(stamp) {
                changes += 1;
                if let Some((before, _, _)) = prior {
                    edge |= monitors
                        .iter()
                        .any(|m| fullscreen::crossed_menu_edge(before, stamp.0, m.screen));
                }
            }
        }
        // Retain notifications that arrived re-entrantly during a Win32 call.
        DIRTY.with_borrow_mut(|pending| {
            if pending.is_empty() && dirty.capacity() < 4096 {
                *pending = dirty;
            }
        });
        self.changed_bounds = self.changed_bounds.saturating_add(changes as u32);
        (changes, edge)
    }

    pub(crate) fn take_counts(&mut self) -> (u32, u32) {
        (
            WINDOWS_NOTIFIED.replace(0),
            std::mem::take(&mut self.changed_bounds),
        )
    }
}
impl Drop for Geometry {
    fn drop(&mut self) {
        for hook in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
    }
}

#[derive(Default)]
pub(crate) struct ModeCheck(u8);
impl ModeCheck {
    pub(crate) fn due(&mut self, immediate: bool, moved: bool) -> bool {
        let first = self.0 == 0;
        if immediate || moved {
            self.0 = 2;
            return immediate || first;
        }
        if first {
            return false;
        }
        self.0 -= 1;
        self.0 == 0
    }
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    _: u32,
    h: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if h.is_invalid() || object != 0 || child != 0 {
        return;
    }
    WINDOWS_NOTIFIED.set(WINDOWS_NOTIFIED.get().saturating_add(1));
    DIRTY.with_borrow_mut(|dirty| {
        dirty.insert(h.0 as isize);
    });
}

// File notifications are kernel events. No directory reads on idle timer ticks.
// A change notification can be polled and closed from any thread. Keep sole
// ownership with this value as it moves from the reader to the main thread.
pub(crate) struct DirectoryWatch(isize);
impl DirectoryWatch {
    pub(crate) fn open(dir: &std::path::Path) -> Option<Self> {
        let h = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(dir),
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES,
            )
        }
        .ok()?;
        Some(Self(h.0 as isize))
    }
    pub(crate) fn dirty(&self) -> Option<bool> {
        use windows::Win32::Foundation::WAIT_TIMEOUT;
        let h = HANDLE(self.0 as _);
        unsafe {
            match WaitForSingleObject(h, 0) {
                WAIT_TIMEOUT => Some(false),
                WAIT_OBJECT_0 => FindNextChangeNotification(h).ok().map(|_| true),
                _ => None,
            }
        }
    }
}
impl Drop for DirectoryWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(HANDLE(self.0 as _));
        }
    }
}

pub(crate) struct DesktopFiles(Vec<DirectoryWatch>);
impl DesktopFiles {
    pub(crate) fn listen() -> Self {
        let handles: Vec<_> = [
            Some(shell::desktop_path()),
            shell::known(&FOLDERID_PublicDesktop),
        ]
        .into_iter()
        .flatten()
        .filter_map(|p| DirectoryWatch::open(&p))
        .collect();
        diagnostics::info("watch.folders", format_args!("count={}", handles.len()));
        Self(handles)
    }
    pub(crate) fn changed(&mut self, fallback: bool) -> bool {
        let mut dirty = false;
        self.0.retain(|h| {
            let state = h.dirty();
            dirty |= state.unwrap_or(true);
            state.is_some()
        });
        dirty || (fallback && self.0.len() < 2)
    }
}

#[cfg(test)]
mod tests {
    use super::{DesktopFiles, Geometry, ModeCheck};
    use std::time::{Duration, Instant};
    use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, MSG, PM_REMOVE, PeekMessageW};

    #[test]
    #[ignore = "Win32 stress test on its own non-interactive desktop"]
    fn isolated_stress_maximize_and_repeated_editor_events() {
        use super::*;
        use crate::native::stress;
        use windows::Win32::UI::Accessibility::NotifyWinEvent;
        thread_local! {
            static PAINT: Cell<usize> = const { Cell::new(0) };
            static RESIZE: Cell<usize> = const { Cell::new(0) };
        }
        unsafe extern "system" fn monitor(
            h: HWND,
            msg: u32,
            wp: WPARAM,
            lp: LPARAM,
            _: usize,
            _: usize,
        ) -> LRESULT {
            match msg {
                WM_PAINT => PAINT.set(PAINT.get() + 1),
                WM_SIZE => RESIZE.set(RESIZE.get() + 1),
                _ => (),
            }
            unsafe { DefSubclassProc(h, msg, wp, lp) }
        }
        stress::isolated(|| unsafe {
            let mut watch = Geometry::listen_for(std::process::id(), 0);
            assert!(watch.reliable());
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                w!("Test editor"),
                WS_OVERLAPPEDWINDOW,
                10,
                15,
                560,
                360,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            stress::disable_animation(h);
            assert!(SetWindowSubclass(h, Some(monitor), 42, 0).as_bool());
            let _ = ShowWindow(h, SW_SHOWNORMAL);
            stress::pump();
            let tracked = [shell::Task {
                handle: h.0 as isize,
                pid: std::process::id(),
                path: String::new(),
                title: String::new(),
                app_id: None,
            }];
            let _ = watch.take(&tracked);
            let mut timings = Vec::new();
            let mut batches = 0;
            let mut changes = 0;
            let mut redundant = 0;
            let mut surprise_paints = 0;
            let mut surprise_resizes = 0;
            let mut caught = 0;
            for cycle in 0..240 {
                let zoom = cycle % 2 == 0;
                let _ = ShowWindow(h, if zoom { SW_MAXIMIZE } else { SW_RESTORE });
                stress::pump();
                assert_eq!(IsZoomed(h).as_bool(), zoom);
                changes += watch.take(&tracked);
                let (paints, resizes) = (PAINT.get(), RESIZE.get());
                for _ in 0..4 {
                    for _ in 0..64 {
                        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, h, 0, 0);
                        NotifyWinEvent(EVENT_OBJECT_LOCATIONCHANGE, h, OBJID_CARET.0, 0);
                    }
                    stress::pump();
                    caught += usize::from(DIRTY.with_borrow(|d| d.contains(&(h.0 as isize))));
                    let begin = Instant::now();
                    redundant += watch.take(&tracked);
                    timings.push(begin.elapsed().as_micros());
                    batches += 1;
                }
                surprise_paints += PAINT.get() - paints;
                surprise_resizes += RESIZE.get() - resizes;
            }
            println!(
                "changes={changes} repeated_events={} batches={batches} caught={caught} redundant={redundant} extra_paints={surprise_paints} extra_sizes={surprise_resizes}",
                batches * 128
            );
            stress::stats("window_filter", timings);
            assert!(RemoveWindowSubclass(h, Some(monitor), 42).as_bool());
            DestroyWindow(h).unwrap();
            assert_eq!(changes, 240);
            assert_eq!(caught, batches);
            assert_eq!((redundant, surprise_paints, surprise_resizes), (0, 0, 0));
        });
    }
    #[test]
    fn idle_and_continuous_drag_do_not_scan_every_tick() {
        let mut schedule = ModeCheck::default();
        assert!(!schedule.due(false, false));
        assert!((0..333).all(|_| !schedule.due(false, false)));
        let checks = (0..120).filter(|_| schedule.due(false, true)).count();
        assert_eq!(checks, 1);
        assert!(!schedule.due(false, false));
        assert!(schedule.due(false, false));
        assert!(!schedule.due(false, false));
        assert!(schedule.due(true, false));
        assert!(schedule.due(true, true));
    }
    #[test]
    #[ignore = "read-only event sampling on an interactive Windows desktop"]
    fn live_event_counts() {
        let mut watch = Geometry::listen();
        let mut files = DesktopFiles::listen();
        let tasks = crate::shell::tasks();
        assert!(watch.reliable());
        let mut modes = ModeCheck::default();
        let (mut changes, mut checks, mut folders) = (0, 0, 0);
        let start = Instant::now();
        for _ in 0..60 {
            std::thread::sleep(Duration::from_millis(180));
            unsafe {
                let mut msg = MSG::default();
                for _ in 0..64 {
                    if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        break;
                    }
                    let _ = DispatchMessageW(&msg);
                }
            }
            let dirty = watch.take(&tasks);
            changes += dirty;
            checks += usize::from(modes.due(false, dirty != 0));
            folders += usize::from(files.changed(false));
        }
        println!(
            "elapsed={:?} changed_frames={changes} geometry_checks={checks} file_changes={folders} old_timer_checks=60",
            start.elapsed()
        );
    }
}
