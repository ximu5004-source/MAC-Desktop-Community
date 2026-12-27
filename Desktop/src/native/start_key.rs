use super::*;
#[cfg(test)]
pub(super) mod editor_stress;
use std::{
    os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle},
    sync::Arc,
    thread,
};
use windows::Win32::{
    Foundation::{HANDLE, WAIT_FAILED, WAIT_OBJECT_0},
    System::Threading::{CreateEventW, INFINITE, SetEvent},
};

pub(super) const CYCLE_INPUT: u32 = WM_APP + 0x436;
pub(super) const OPEN_PANEL: u32 = WM_APP + 0x437;
const MASK: u16 = 0xe8;
const SEARCH: u16 = b'S' as u16;
const TAG: usize = 0x4d41434b;
use std::sync::atomic::{AtomicBool, Ordering};
static INSTALLED: AtomicBool = AtomicBool::new(false);
pub(super) fn installed() -> bool {
    INSTALLED.load(Ordering::Acquire)
}
pub(super) fn failed() -> bool {
    WORKER.with(|slot| {
        let worker = slot.take();
        let failed = worker.as_ref().is_none_or(|w| w.thread.is_finished());
        slot.set(worker);
        failed
    })
}
thread_local! {
    // WORKER lives on the UI thread. TAP and the hook's copies of OVERLAY and
    // ROUTES live on the message thread, with no locks shared with rendering.
    static WORKER: Cell<Option<Worker>> = const { Cell::new(None) };
    static TAP: Cell<Tap> = Cell::new(Tap::default());
}

#[derive(Clone, Copy, Default)]
struct Tap {
    held: u8,
    solo: bool,
    search_down: bool,
    space_down: bool,
    mask_release: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Decision {
    Pass,
    Launch,
    Search,
    Input,
    Consume,
    Release,
}

impl Tap {
    // With neither Windows key pressed even Space and S go straight through.
    // Only a pending release from a handled chord needs special treatment.
    fn relevant(self, key: u16) -> bool {
        key == VK_LWIN.0
            || key == VK_RWIN.0
            || self.held != 0
            || (self.search_down && key == SEARCH)
            || (self.space_down && key == VK_SPACE.0)
    }

    #[cfg(test)]
    fn shortcut(
        &mut self,
        key: u16,
        down: bool,
        modified: bool,
        routes: (bool, bool, bool),
        win_keys: u8,
    ) -> Decision {
        self.decide(key, down, routes, || win_keys, || modified)
    }

    fn decide(
        &mut self,
        key: u16,
        down: bool,
        (launch, search, input): (bool, bool, bool),
        win_keys: impl FnOnce() -> u8,
        modified: impl FnOnce() -> bool,
    ) -> Decision {
        if key == VK_SPACE.0 || key == SEARCH {
            self.solo = false;
            let (pending, enabled, action) = if key == VK_SPACE.0 {
                (&mut self.space_down, input, Decision::Input)
            } else {
                (&mut self.search_down, search, Decision::Search)
            };
            // Only use a Windows key whose press we saw and which is still held.
            // A pending Space/S release alone never requires a system query.
            if self.held != 0 {
                self.held &= win_keys();
            }
            if self.held == 0 {
                self.mask_release = false;
                if down {
                    *pending = false;
                    return Decision::Pass;
                }
            }
            if *pending {
                *pending = down;
                return Decision::Consume;
            }
            if down && enabled && !modified() {
                *pending = true;
                self.mask_release = true;
                return action;
            }
            return Decision::Pass;
        }
        let win = key == VK_LWIN.0 || key == VK_RWIN.0;
        let check_solo = win && launch && if down { self.held == 0 } else { self.solo };
        let toggle = self.update(key, down, check_solo && modified());
        if !down && win && self.held == 0 && self.mask_release {
            self.mask_release = false;
            return Decision::Release;
        }
        if launch && toggle {
            Decision::Launch
        } else {
            Decision::Pass
        }
    }
    fn update(&mut self, key: u16, down: bool, modified: bool) -> bool {
        let bit = if key == VK_LWIN.0 {
            1
        } else if key == VK_RWIN.0 {
            2
        } else {
            self.solo = false;
            return false;
        };
        if down {
            if self.held & bit == 0 {
                if self.held == 0 {
                    self.space_down = false;
                    self.search_down = false;
                }
                self.solo = self.held == 0 && !modified;
                self.held |= bit;
            }
            return false;
        }
        let toggle = self.solo && self.held == bit && !modified;
        self.held &= !bit;
        self.solo = false;
        toggle
    }
}

struct Worker {
    stop: Arc<OwnedHandle>,
    thread: thread::JoinHandle<()>,
}

pub(super) fn stop() {
    if let Some(worker) = WORKER.take() {
        if let Err(e) = unsafe { SetEvent(HANDLE(worker.stop.as_raw_handle())) } {
            diagnostics::win_error("hotkey.stop", &e);
            return;
        }
        // Never have two hooks installed during a settings change.
        let _ = worker.thread.join();
    }
}

pub(super) fn configure(raw: isize, routes: (bool, bool, bool)) {
    stop();
    if raw == 0 || routes == (false, false, false) {
        diagnostics::info(
            "hotkey.mode",
            if !SHORTCUTS_ENABLED.get() {
                "disabled"
            } else {
                "registered_only"
            },
        );
        return;
    }
    let event = match unsafe { CreateEventW(None, true, false, None) } {
        Ok(handle) => Arc::new(unsafe { OwnedHandle::from_raw_handle(handle.0) }),
        Err(e) => return diagnostics::win_error("hotkey.event", &e),
    };
    let signal = event.clone();
    let worker = thread::Builder::new()
        .name("win-shortcuts".into())
        .spawn(move || {
            OVERLAY.set(raw);
            ROUTES.set(routes);
            unsafe {
                let hook = match SetWindowsHookExW(WH_KEYBOARD_LL, Some(shortcut), None, 0) {
                    Ok(hook) => hook,
                    Err(e) => return diagnostics::win_error("hotkey.hook", &e),
                };
                INSTALLED.store(true, Ordering::Release);
                diagnostics::info("hotkey.mode", "dedicated_thread");
                pump(HANDLE(signal.as_raw_handle()));
                if let Err(e) = UnhookWindowsHookEx(hook) {
                    diagnostics::win_error("hotkey.unhook", &e);
                }
                INSTALLED.store(false, Ordering::Release);
            }
        });
    match worker {
        Ok(thread) => WORKER.set(Some(Worker {
            stop: event,
            thread,
        })),
        Err(e) => diagnostics::io_error("hotkey.thread", &e),
    }
}

// WH_KEYBOARD_LL is synchronous. This thread only services its own message
// queue. No application windows, timers, COM or UI calls run here.
fn pump(stop: HANDLE) {
    let mut msg = MSG::default();
    loop {
        let wait = unsafe {
            MsgWaitForMultipleObjectsEx(Some(&[stop]), INFINITE, QS_ALLINPUT, MWMO_INPUTAVAILABLE)
        };
        if wait == WAIT_OBJECT_0 {
            break;
        }
        if wait == WAIT_FAILED {
            diagnostics::win_error("hotkey.wait", &windows::core::Error::from_thread());
            break;
        }
        // A hook invocation is delivered inside PeekMessageW, even if there
        // is no queued message. Recheck the stop event between messages.
        if unsafe { PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE) }.as_bool()
            && msg.message == WM_QUIT
        {
            break;
        }
    }
}

unsafe extern "system" fn shortcut(code: i32, message: WPARAM, data: LPARAM) -> LRESULT {
    unsafe {
        dispatch_shortcut(code, message, data, || {
            u8::from(GetAsyncKeyState(VK_LWIN.0 as i32) < 0)
                | (u8::from(GetAsyncKeyState(VK_RWIN.0 as i32) < 0) << 1)
        })
    }
}

// This check is only on an active shortcut. A destroyed or recycled overlay
// must not receive an application message or consume the user's key.
fn overlay_target() -> Option<HWND> {
    let h = HWND(OVERLAY.get() as _);
    let mut pid = 0;
    if h.is_invalid() {
        return None;
    }
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut pid));
    }
    (pid == std::process::id()).then_some(h)
}

fn deliver_chord(tap: Tap, message: u32, parameter: usize) -> bool {
    let posted = overlay_target().is_some_and(|h| unsafe {
        PostMessageW(Some(h), message, WPARAM(parameter), LPARAM(0)).is_ok()
    });
    TAP.set(if posted { tap } else { Tap::default() });
    posted
}

unsafe fn dispatch_shortcut(
    code: i32,
    message: WPARAM,
    data: LPARAM,
    win_keys: impl FnOnce() -> u8,
) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 && data.0 != 0 && OVERLAY.get() != 0 {
            let event = &*(data.0 as *const KBDLLHOOKSTRUCT);
            let key = event.vkCode as u16;
            let mut state = TAP.get();
            if event.dwExtraInfo != TAG && state.relevant(key) {
                // Input from dictation, keyboard remappers and automation is a
                // separate stream. It must neither complete a physical chord nor
                // leave a virtual Windows key latched for the next human key.
                if event.flags.0 & (LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED).0 != 0 {
                    if state.solo {
                        state.solo = false;
                        TAP.set(state);
                    }
                    return CallNextHookEx(None, code, message, data);
                }
                let down = matches!(message.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let action = state.decide(key, down, ROUTES.get(), win_keys, || {
                    [
                        VK_MENU, VK_CONTROL, VK_SHIFT, VK_LBUTTON, VK_RBUTTON, VK_MBUTTON,
                    ]
                    .iter()
                    .any(|k| {
                        !(key == VK_SPACE.0 && *k == VK_SHIFT) && GetAsyncKeyState(k.0 as i32) < 0
                    })
                });
                if matches!(action, Decision::Input | Decision::Search) {
                    let (id, param) = if action == Decision::Input {
                        (
                            CYCLE_INPUT,
                            usize::from(GetAsyncKeyState(VK_SHIFT.0 as i32) < 0),
                        )
                    } else {
                        (OPEN_PANEL, 2)
                    };
                    if deliver_chord(state, id, param) {
                        return LRESULT(1);
                    }
                    // The overlay may already have closed. Fail open for the
                    // entire chord, including the following key releases.
                    return CallNextHookEx(None, code, message, data);
                }
                TAP.set(state);
                if action == Decision::Consume {
                    return LRESULT(1);
                }
                if matches!(action, Decision::Launch | Decision::Release) {
                    if action == Decision::Launch && overlay_target().is_none() {
                        return CallNextHookEx(None, code, message, data);
                    }
                    // Release the Windows key with a neutral chord after a handled shortcut.
                    let sequence = [
                        (MASK, KEYBD_EVENT_FLAGS(0)),
                        (MASK, KEYEVENTF_KEYUP),
                        (key, KEYEVENTF_EXTENDEDKEY | KEYEVENTF_KEYUP),
                    ]
                    .map(|(vk, flags)| INPUT {
                        r#type: INPUT_KEYBOARD,
                        Anonymous: INPUT_0 {
                            ki: KEYBDINPUT {
                                wVk: VIRTUAL_KEY(vk),
                                dwFlags: flags,
                                dwExtraInfo: TAG,
                                ..Default::default()
                            },
                        },
                    });
                    if SendInput(&sequence, size_of::<INPUT>() as i32) == sequence.len() as u32 {
                        if action == Decision::Release {
                            return LRESULT(1);
                        }
                        let _ = PostMessageW(
                            Some(HWND(OVERLAY.get() as _)),
                            OPEN_PANEL,
                            WPARAM(1),
                            LPARAM(0),
                        );
                        return LRESULT(1);
                    }
                }
            }
        }
        CallNextHookEx(None, code, message, data)
    }
}

#[cfg(test)]
mod tests {
    use super::{Decision, SEARCH, Tap, VK_LEFT, VK_LWIN, VK_RWIN, VK_SHIFT};

    #[test]
    fn plain_typing_bypasses_modifier_reads_and_actions() {
        let tap = Tap::default();
        for key in 0..=255 {
            assert_eq!(tap.relevant(key), key == VK_LWIN.0 || key == VK_RWIN.0);
        }
        let pending = Tap {
            space_down: true,
            ..tap
        };
        assert!(pending.relevant(super::VK_SPACE.0));
        assert!(!pending.relevant(SEARCH));
    }

    #[test]
    fn stale_space_and_search_release_tracking_never_polls_modifiers() {
        let routes = (true, true, true);
        for key in [super::VK_SPACE.0, SEARCH] {
            for win_released in [true, false] {
                for key_released in [true, false] {
                    let mut tap = Tap::default();
                    tap.shortcut(VK_LWIN.0, true, false, routes, 0);
                    assert!(matches!(
                        tap.shortcut(key, true, false, routes, 1),
                        Decision::Input | Decision::Search
                    ));
                    if win_released {
                        assert_eq!(
                            tap.decide(
                                VK_LWIN.0,
                                false,
                                routes,
                                || unreachable!(),
                                || unreachable!()
                            ),
                            Decision::Release
                        );
                    }
                    let mut reads = 0;
                    let mut dispatch = |down| {
                        tap.decide(
                            key,
                            down,
                            routes,
                            || {
                                reads += 1;
                                0
                            },
                            || panic!("ordinary typing polled modifiers"),
                        )
                    };
                    if key_released {
                        assert_eq!(dispatch(false), Decision::Consume);
                    }
                    for down in [true, true, false, true, false] {
                        assert_eq!(dispatch(down), Decision::Pass);
                    }
                    assert_eq!(reads, usize::from(!win_released));
                    assert!(!tap.relevant(key));
                }
            }
        }
    }

    #[test]
    fn destroyed_overlay_does_not_consume_the_chord_or_following_typing() {
        use super::*;
        unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_POPUP,
                0,
                0,
                100,
                25,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let old_overlay = OVERLAY.replace(h.0 as isize);
            let old_tap = TAP.take();
            DestroyWindow(h).unwrap();
            for (key, command) in [(VK_SPACE.0, CYCLE_INPUT), (SEARCH, OPEN_PANEL)] {
                let mut tap = Tap {
                    held: 1,
                    solo: true,
                    ..Default::default()
                };
                let routes = (true, true, true);
                let decision = tap.shortcut(key, true, false, routes, 1);
                assert!(matches!(decision, Decision::Input | Decision::Search));
                assert!(!deliver_chord(tap, command, 0));
                let mut next = TAP.get();
                assert_eq!(next.shortcut(key, false, false, routes, 0), Decision::Pass);
                assert_eq!(
                    next.shortcut(VK_LWIN.0, false, false, routes, 0),
                    Decision::Pass
                );
                for key in [VK_SPACE.0, SEARCH] {
                    assert!(!next.relevant(key));
                    for down in [true, false] {
                        assert_eq!(next.shortcut(key, down, false, routes, 0), Decision::Pass);
                    }
                }
            }
            OVERLAY.set(old_overlay);
            TAP.set(old_tap);
        }
    }

    #[test]
    fn queued_system_panels_cannot_replace_a_new_foreground() {
        use crate::native::{ROUTES, accepts_panel};
        let old = ROUTES.replace((true, true, false));
        for host in 1..=16_384 {
            for key in [1, 2] {
                assert!(accepts_panel(key, host, host));
                assert!(!accepts_panel(key, host, host + 1));
                assert!(!accepts_panel(key, host, 0));
                assert!(accepts_panel(key, 0, host));
            }
        }
        assert!(!accepts_panel(6, 0, 1));
        ROUTES.set((false, false, false));
        assert!(!accepts_panel(1, 0, 1));
        assert!(!accepts_panel(2, 1, 1));
        ROUTES.set(old);
    }

    #[test]
    fn released_or_unregistered_hotkey_messages_are_ignored() {
        use super::super::{REGISTERED, SHORTCUTS_ENABLED, registered, shortcut_issue};
        SHORTCUTS_ENABLED.set(true);
        REGISTERED.set(0b100101);
        assert!(shortcut_issue().unwrap().contains("F / S / N"));
        for id in [0, 2, 4, 5, 7, usize::MAX] {
            assert!(!registered(id));
        }
        for id in [1, 3, 6] {
            assert!(registered(id));
        }
        SHORTCUTS_ENABLED.set(false);
        assert!(shortcut_issue().is_some());
        for id in 1..=6 {
            assert!(!registered(id));
        }
        REGISTERED.set(0);
        assert!(shortcut_issue().is_none());
    }

    #[test]
    fn tool_preferences_survive_restart_and_restore_search_choices() {
        use super::{Layout, win_routes};
        let mut l: Layout = serde_json::from_str(r#"{"close_explorer_on_start":true}"#).unwrap();
        assert_eq!(l.manager_name(), "文件管理器");
        assert_eq!(l.monitor_target(), crate::shell::ACTIVITY);
        for native_files in [true, false] {
            for native_tasks in [true, false] {
                l.windows_files = native_files;
                l.windows_task_manager = native_tasks;
                let saved: Layout =
                    serde_json::from_slice(&serde_json::to_vec(&l).unwrap()).unwrap();
                assert_eq!(win_routes(&saved), (true, !native_files, true));
                assert_eq!(saved.close_explorer_at_login(), !native_files);
                assert_eq!(saved.monitor_target() == "taskmgr.exe", native_tasks);
                assert_eq!(saved.manager_name() == "文件管理器", !native_files);
            }
        }
        l.keep_search = true;
        assert!(!win_routes(&l).1);
    }
    #[test]
    fn registered_only_disables_all_win_routes_without_losing_the_choices() {
        use super::{Layout, win_routes};
        let mut layout: Layout = serde_json::from_str(r#"{"keep_search":true}"#).unwrap();
        assert_eq!(win_routes(&layout), (true, false, true));
        layout.registered_hotkeys_only = true;
        let mut restored: Layout =
            serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
        assert_eq!(win_routes(&restored), (false, false, false));
        restored.registered_hotkeys_only = false;
        assert_eq!(win_routes(&restored), (true, false, true));
        restored.disable_global_shortcuts = true;
        assert_eq!(win_routes(&restored), (false, false, false));
        restored.disable_global_shortcuts = false;
        assert_eq!(win_routes(&restored), (true, false, true));
        restored.keep_start = true;
        restored.keep_input_switcher = true;
        assert_eq!(win_routes(&restored), (false, false, false));
    }

    #[test]
    fn shortcut_pump_accepts_shutdown_without_a_ui_or_global_hook() {
        use super::*;
        use std::sync::mpsc;
        let stop = unsafe { CreateEventW(None, true, false, None) }.unwrap();
        let event = Arc::new(unsafe { OwnedHandle::from_raw_handle(stop.0) });
        let signal = event.clone();
        let (ready_tx, ready_rx) = mpsc::channel();
        let (done_tx, done_rx) = mpsc::channel();
        let thread = thread::spawn(move || {
            ready_tx.send(()).unwrap();
            pump(HANDLE(signal.as_raw_handle()));
            done_tx.send(()).unwrap();
        });
        ready_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        assert!(matches!(
            done_rx.recv_timeout(Duration::from_millis(20)),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        unsafe { SetEvent(HANDLE(event.as_raw_handle())) }.unwrap();
        done_rx.recv_timeout(Duration::from_secs(5)).unwrap();
        thread.join().unwrap();
    }
    #[test]
    fn plain_space_and_s_survive_missed_releases_and_win_side_changes() {
        use super::VK_SPACE;
        let routes = (true, true, true);
        for (win, mask) in [(VK_LWIN.0, 1), (VK_RWIN.0, 2)] {
            for key in [VK_SPACE.0, SEARCH] {
                for sampled in [0, 3 ^ mask] {
                    for stale in [false, true] {
                        let mut state = Tap::default();
                        assert_eq!(state.shortcut(win, true, false, routes, 0), Decision::Pass);
                        if stale {
                            let prev = state.shortcut(key, true, false, routes, mask);
                            assert!(matches!(prev, Decision::Input | Decision::Search));
                        }
                        for down in [true, true, false, true, false] {
                            assert_eq!(
                                state.shortcut(key, down, false, routes, sampled),
                                Decision::Pass
                            );
                        }
                        assert_eq!(state.held, 0);
                        assert!(
                            !state.solo
                                && !state.mask_release
                                && !state.space_down
                                && !state.search_down
                        );
                        assert_eq!(state.shortcut(win, false, false, routes, 0), Decision::Pass);
                    }
                }
            }
        }
    }

    #[test]
    fn missing_space_up_never_swallows_the_next_plain_press() {
        let routes = (true, true, true);
        let mut state = Tap::default();
        let space = super::VK_SPACE.0;
        assert_eq!(
            state.shortcut(VK_LWIN.0, true, false, routes, 0),
            Decision::Pass
        );
        assert_eq!(
            state.shortcut(space, true, false, routes, 1),
            Decision::Input
        );
        assert_eq!(
            state.shortcut(VK_LWIN.0, false, false, routes, 1),
            Decision::Release
        );
        for _ in 0..24 {
            assert_eq!(
                state.shortcut(space, true, false, routes, 0),
                Decision::Pass
            );
            assert_eq!(
                state.shortcut(space, false, false, routes, 0),
                Decision::Pass
            );
        }
        assert_eq!(
            state.shortcut(VK_RWIN.0, true, false, routes, 0),
            Decision::Pass
        );
        assert_eq!(
            state.shortcut(space, true, false, routes, 2),
            Decision::Input
        );
    }

    #[test]
    #[ignore = "Win32 edit control on its own non-interactive desktop"]
    fn isolated_stress_typing_after_missed_shortcut_releases() {
        use super::*;
        use crate::native::stress;
        use std::time::Instant;
        stress::isolated(|| unsafe {
            let editor = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_POPUP | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                900,
                25,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            OVERLAY.set(editor.0 as isize);
            ROUTES.set((true, true, true));
            let line = "AI  s S 中 文  ".repeat(16);
            let text: Vec<_> = line.encode_utf16().collect();
            let mut readback = vec![0; text.len() + 1];
            let mut timings = Vec::new();
            let mut passes = 0;
            let mut lookups = 0;
            for round in 0..512 {
                SetWindowTextW(editor, w!("")).unwrap();
                // Alternate a missing Windows key-up, a missing Space/S key-up,
                // and a complete chord. No hardware input is synthesized.
                let mut tap = Tap::default();
                let (win, mask) = if round % 2 == 0 {
                    (VK_LWIN.0, 1)
                } else {
                    (VK_RWIN.0, 2)
                };
                let key = if round % 4 < 2 { VK_SPACE.0 } else { SEARCH };
                let route = ROUTES.get();
                assert_eq!(tap.shortcut(win, true, false, route, 0), Decision::Pass);
                assert!(matches!(
                    tap.shortcut(key, true, false, route, mask),
                    Decision::Input | Decision::Search
                ));
                if round % 3 != 0 {
                    assert_eq!(
                        tap.shortcut(win, false, false, route, mask),
                        Decision::Release
                    );
                }
                if round % 3 == 2 {
                    assert_eq!(tap.shortcut(key, false, false, route, 0), Decision::Consume);
                }
                TAP.set(tap);
                let mut elapsed = std::time::Duration::ZERO;
                for ch in &text {
                    let event = KBDLLHOOKSTRUCT {
                        vkCode: if *ch > 127 {
                            VK_PROCESSKEY.0 as u32
                        } else {
                            (*ch as u8).to_ascii_uppercase() as u32
                        },
                        ..Default::default()
                    };
                    let begin = Instant::now();
                    for phase in [WM_KEYDOWN, WM_KEYUP] {
                        let outcome = dispatch_shortcut(
                            HC_ACTION as i32,
                            WPARAM(phase as _),
                            LPARAM((&event as *const KBDLLHOOKSTRUCT) as isize),
                            || {
                                lookups += 1;
                                0
                            },
                        );
                        assert_eq!(outcome, LRESULT(0));
                        passes += 1;
                    }
                    elapsed += begin.elapsed();
                    let _ =
                        SendMessageW(editor, WM_CHAR, Some(WPARAM(*ch as usize)), Some(LPARAM(1)));
                }
                timings.push(elapsed.as_micros());
                assert_eq!(GetWindowTextW(editor, &mut readback) as usize, text.len());
                assert_eq!(&readback[..text.len()], &text);
                let mut msg = MSG::default();
                assert!(
                    !PeekMessageW(&mut msg, Some(editor), CYCLE_INPUT, OPEN_PANEL, PM_REMOVE)
                        .as_bool()
                );
            }
            println!(
                "plain_key_events={passes} chars={} windows_key_lookups={lookups}",
                passes / 2
            );
            assert!(lookups <= 1024);
            stress::stats("shortcut_dispatch_per_line", timings);
            TAP.set(Tap::default());
            OVERLAY.set(0);
            DestroyWindow(editor).unwrap();
        });
    }

    #[test]
    fn automated_typing_never_consumes_physical_shortcuts_or_opens_a_panel() {
        use super::*;
        unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_POPUP,
                0,
                0,
                160,
                24,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let old_overlay = OVERLAY.replace(h.0 as isize);
            let old_routes = ROUTES.replace((true, true, true));
            let old_tap = TAP.replace(Tap::default());
            let mut consumed = 0;
            let mut lookups = 0;
            for held in [0, 1, 2] {
                TAP.set(Tap {
                    held,
                    solo: held != 0,
                    ..Default::default()
                });
                for flags in [LLKHF_INJECTED, LLKHF_INJECTED | LLKHF_LOWER_IL_INJECTED] {
                    for _ in 0..1024 {
                        for key in [
                            VK_LWIN.0,
                            VK_SPACE.0,
                            SEARCH,
                            VK_PROCESSKEY.0,
                            VK_PACKET.0,
                            VK_RWIN.0,
                        ] {
                            for phase in [WM_KEYDOWN, WM_KEYUP] {
                                let event = KBDLLHOOKSTRUCT {
                                    vkCode: key as u32,
                                    flags: if phase == WM_KEYUP {
                                        flags | LLKHF_UP
                                    } else {
                                        flags
                                    },
                                    ..Default::default()
                                };
                                let result = dispatch_shortcut(
                                    HC_ACTION as i32,
                                    WPARAM(phase as _),
                                    LPARAM((&event as *const KBDLLHOOKSTRUCT) as isize),
                                    || {
                                        lookups += 1;
                                        3
                                    },
                                );
                                consumed += usize::from(result != LRESULT(0));
                            }
                        }
                    }
                    let state = TAP.get();
                    assert_eq!(state.held, held);
                    assert!(
                        !state.solo
                            && !state.space_down
                            && !state.search_down
                            && !state.mask_release
                    );
                }
            }
            let mut msg = MSG::default();
            let command = [CYCLE_INPUT, OPEN_PANEL]
                .iter()
                .any(|code| PeekMessageW(&mut msg, Some(h), *code, *code, PM_REMOVE).as_bool());
            TAP.set(old_tap);
            ROUTES.set(old_routes);
            OVERLAY.set(old_overlay);
            DestroyWindow(h).unwrap();
            assert_eq!((consumed, lookups, command), (0, 0, false));
        }
    }

    #[test]
    fn win_space_posts_one_command_then_plain_spaces_reach_an_edit_control() {
        use super::*;
        unsafe {
            let h = CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_POPUP,
                0,
                0,
                160,
                24,
                None,
                None,
                None,
                None,
            )
            .unwrap();
            let old_overlay = OVERLAY.replace(h.0 as isize);
            let old_routes = ROUTES.replace((true, true, true));
            let old_tap = TAP.replace(Tap {
                held: 1,
                solo: true,
                ..Default::default()
            });
            let event = KBDLLHOOKSTRUCT {
                vkCode: VK_SPACE.0 as u32,
                ..Default::default()
            };
            let mut result = Vec::new();
            for msg in [WM_KEYDOWN, WM_KEYDOWN, WM_KEYUP] {
                result.push(dispatch_shortcut(
                    HC_ACTION as i32,
                    WPARAM(msg as _),
                    LPARAM((&event as *const KBDLLHOOKSTRUCT) as isize),
                    || 1,
                ));
            }
            let mut msg = MSG::default();
            let mut commands = 0;
            while PeekMessageW(&mut msg, Some(h), CYCLE_INPUT, CYCLE_INPUT, PM_REMOVE).as_bool() {
                commands += 1;
            }
            let mut plain = Vec::new();
            let mut pressed = false;
            for phase in [WM_KEYDOWN, WM_KEYDOWN, WM_KEYUP, WM_KEYDOWN, WM_KEYUP] {
                let outcome = dispatch_shortcut(
                    HC_ACTION as i32,
                    WPARAM(phase as _),
                    LPARAM((&event as *const KBDLLHOOKSTRUCT) as isize),
                    || 0,
                );
                plain.push(outcome);
                if outcome == LRESULT(0) {
                    let scan = MapVirtualKeyW(VK_SPACE.0 as u32, MAPVK_VK_TO_VSC);
                    let flags = 1
                        | (scan << 16)
                        | (u32::from(pressed) << 30)
                        | (u32::from(phase == WM_KEYUP) << 31);
                    pressed = phase == WM_KEYDOWN;
                    let input = MSG {
                        hwnd: h,
                        message: phase,
                        wParam: WPARAM(VK_SPACE.0 as usize),
                        lParam: LPARAM(flags as isize),
                        ..Default::default()
                    };
                    let _ = TranslateMessage(&input);
                    DispatchMessageW(&input);
                    while PeekMessageW(&mut msg, Some(h), WM_CHAR, WM_CHAR, PM_REMOVE).as_bool() {
                        DispatchMessageW(&msg);
                    }
                }
            }
            let mut content = [0u16; 16];
            let length = GetWindowTextW(h, &mut content);
            let unexpected =
                PeekMessageW(&mut msg, Some(h), CYCLE_INPUT, CYCLE_INPUT, PM_REMOVE).as_bool();
            TAP.set(old_tap);
            ROUTES.set(old_routes);
            OVERLAY.set(old_overlay);
            DestroyWindow(h).unwrap();
            assert_eq!(result, [LRESULT(1); 3]);
            assert_eq!(commands, 1);
            assert_eq!(plain, [LRESULT(0); 5]);
            assert_eq!(&content[..length as usize], &[32; 3]);
            assert!(!unexpected);
        }
    }
    #[test]
    fn space_cycles_once_per_press_and_never_opens_start() {
        use Decision::*;
        let space = super::VK_SPACE.0;
        for win in [VK_LWIN.0, VK_RWIN.0] {
            for launch in [false, true] {
                let mut tap = Tap::default();
                let mut key =
                    |key, down| tap.shortcut(key, down, false, (launch, false, true), tap.held);
                assert_eq!(key(win, true), Pass);
                for _ in 0..3 {
                    assert_eq!(key(space, true), Input);
                    assert_eq!(key(space, true), Consume);
                    assert_eq!(key(space, false), Consume);
                }
                assert_eq!(key(space, true), Input);
                assert_eq!(key(win, false), Release);
                assert_eq!(key(space, false), Consume);
                assert_eq!(key(space, true), Pass);
                assert_eq!(key(space, false), Pass);
            }
        }
    }
    #[test]
    fn modified_or_disabled_space_is_not_intercepted() {
        for (enabled, modified) in [(false, false), (true, true)] {
            let mut tap = Tap::default();
            for (key, down) in [
                (VK_LWIN.0, true),
                (super::VK_SPACE.0, true),
                (super::VK_SPACE.0, false),
                (VK_LWIN.0, false),
            ] {
                assert_eq!(
                    tap.shortcut(key, down, modified, (true, true, enabled), tap.held),
                    Decision::Pass
                );
            }
        }
    }
    #[test]
    fn search_routes_once_in_both_release_orders() {
        use Decision::*;
        for launch in [false, true] {
            for win in [VK_LWIN.0, VK_RWIN.0] {
                for win_first in [false, true] {
                    let mut tap = Tap::default();
                    let mut key =
                        |vk, down| tap.shortcut(vk, down, false, (launch, true, true), tap.held);
                    assert_eq!(key(win, true), Pass);
                    assert_eq!(key(SEARCH, true), Search);
                    assert_eq!(key(SEARCH, true), Consume);
                    if win_first {
                        assert_eq!(key(win, false), Release);
                        assert_eq!(key(SEARCH, false), Consume);
                    } else {
                        assert_eq!(key(SEARCH, false), Consume);
                        assert_eq!(key(win, false), Release);
                    }
                    assert_eq!(key(SEARCH, true), Pass);
                    assert_eq!(key(SEARCH, false), Pass);
                }
            }
        }
    }
    #[test]
    fn screenshot_and_native_search_are_left_to_windows() {
        for (modified, search) in [(true, true), (false, false)] {
            let mut t = Tap::default();
            let mut send = |k, down, m| {
                assert_eq!(
                    t.shortcut(k, down, m, (true, search, true), t.held),
                    Decision::Pass
                )
            };
            send(VK_LWIN.0, true, false);
            if modified {
                send(VK_SHIFT.0, true, false);
            }
            send(SEARCH, true, modified);
            send(SEARCH, false, modified);
            if modified {
                send(VK_SHIFT.0, false, true);
            }
            send(VK_LWIN.0, false, false);
        }
    }
    #[test]
    fn standalone_windows_toggles_once_per_release() {
        let mut tap = Tap::default();
        for win in [VK_LWIN.0, VK_RWIN.0, VK_LWIN.0] {
            assert!(!tap.update(win, true, false));
            assert!(!tap.update(win, true, false));
            assert!(tap.update(win, false, false));
            assert!(!tap.update(win, false, false));
        }
    }
    #[test]
    fn windows_combinations_and_modifiers_pass_through() {
        for chord in [
            VK_RWIN.0,
            VK_SHIFT.0,
            b'D' as u16,
            b'S' as u16,
            b'E' as u16,
            VK_LEFT.0,
        ] {
            let mut tap = Tap::default();
            for (key, down) in [
                (VK_LWIN.0, true),
                (chord, true),
                (chord, false),
                (VK_LWIN.0, false),
            ] {
                assert!(!tap.update(key, down, false));
            }
            assert!(!tap.update(VK_LWIN.0, true, true));
            assert!(!tap.update(VK_LWIN.0, false, false));
        }
    }
}
