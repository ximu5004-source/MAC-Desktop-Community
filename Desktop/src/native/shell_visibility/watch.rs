//! The Explorer taskbars can replace their regions without changing handles.
//! WinEvents are delivered on this guard thread, never on the desktop renderer.
use super::*;
use std::cell::RefCell;
use windows::Win32::Foundation::{WAIT_FAILED, WAIT_TIMEOUT};
#[cfg(test)]
mod tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Wake {
    Discover,
    Changed,
    Timer,
    Stop,
}

thread_local! {
    static TRACKED: RefCell<Vec<HWND>> = const {RefCell::new(Vec::new())};
    static PENDING: Cell<Option<Wake>> = const {Cell::new(None)};
}

pub(super) fn kind(window: HWND) -> Option<&'static str> {
    let mut name = [0u16; 48];
    let n = unsafe { GetClassNameW(window, &mut name) } as usize;
    let name = &name[..n];
    if name.iter().copied().eq("Shell_TrayWnd".encode_utf16()) {
        Some("primary")
    } else if name
        .iter()
        .copied()
        .eq("Shell_SecondaryTrayWnd".encode_utf16())
    {
        Some("secondary")
    } else {
        None
    }
}

unsafe extern "system" fn changed(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object != 0 || child != 0 || h.is_invalid() || PENDING.get() == Some(Wake::Discover) {
        return;
    }
    let tracked = TRACKED.with_borrow(|bars| bars.contains(&h));
    if tracked {
        PENDING.set(Some(if event == EVENT_OBJECT_DESTROY {
            Wake::Discover
        } else {
            Wake::Changed
        }));
    } else if matches!(event, EVENT_OBJECT_SHOW | EVENT_OBJECT_CREATE) && kind(h).is_some() {
        PENDING.set(Some(Wake::Discover));
    }
}

#[derive(Default)]
pub(super) struct Watch {
    hooks: Vec<HWINEVENTHOOK>,
    pids: Vec<u32>,
}
impl Watch {
    pub(super) fn reliable(&self) -> bool {
        !self.pids.is_empty() && self.hooks.len() == self.pids.len() * 2
    }
    fn clear(&mut self) {
        for hook in self.hooks.drain(..) {
            unsafe {
                let _ = UnhookWinEvent(hook);
            }
        }
        TRACKED.with_borrow_mut(Vec::clear);
        PENDING.set(None);
    }
    pub(super) fn sync(&mut self, bars: &[HWND]) {
        let mut pids: Vec<_> = bars
            .iter()
            .copied()
            .map(owner)
            .filter(|p| *p != 0)
            .collect();
        pids.sort_unstable();
        pids.dedup();
        let expected = pids.len() * 2;
        if self.pids != pids || self.hooks.len() != expected {
            self.clear();
            for &pid in &pids {
                for (first, last) in [
                    (EVENT_OBJECT_CREATE, EVENT_OBJECT_SHOW),
                    (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE),
                ] {
                    let hook = unsafe {
                        SetWinEventHook(
                            first,
                            last,
                            None,
                            Some(changed),
                            pid,
                            0,
                            WINEVENT_OUTOFCONTEXT,
                        )
                    };
                    if !hook.is_invalid() {
                        self.hooks.push(hook);
                    }
                }
            }
            self.pids = pids;
            diagnostics::state(
                "taskbar.watch",
                format_args!("hooks={}/{expected}", self.hooks.len()),
                self.hooks.len() != expected,
            );
        }
        TRACKED.with_borrow_mut(|tracked| {
            tracked.clear();
            tracked.extend_from_slice(bars);
        });
    }
    pub(super) fn wait(&self, parent: HANDLE, timeout: u32) -> Wake {
        let start = Instant::now();
        let mut msg = MSG::default();
        loop {
            if unsafe { WaitForSingleObject(parent, 0) } == WAIT_OBJECT_0 {
                return Wake::Stop;
            }
            if let Some(wake) = PENDING.take() {
                return wake;
            }
            let left = Duration::from_millis(timeout.into()).saturating_sub(start.elapsed());
            if left.is_zero() {
                return Wake::Timer;
            }
            let wait = unsafe {
                MsgWaitForMultipleObjectsEx(
                    Some(&[parent]),
                    (left.as_millis() as u32).max(1),
                    QS_ALLINPUT,
                    MWMO_INPUTAVAILABLE,
                )
            };
            match wait {
                WAIT_OBJECT_0 => return Wake::Stop,
                WAIT_TIMEOUT => return Wake::Timer,
                WAIT_FAILED => {
                    diagnostics::win_error("taskbar.wait", &windows::core::Error::from_thread());
                    return if unsafe { WaitForSingleObject(parent, timeout) } == WAIT_OBJECT_0 {
                        Wake::Stop
                    } else {
                        Wake::Timer
                    };
                }
                _ => unsafe {
                    // PeekMessage also delivers out-of-context events when it
                    // returns false. Bound each drain to preserve exit handling.
                    for _ in 0..32 {
                        if !PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                            break;
                        }
                        if msg.message == WM_QUIT {
                            return Wake::Stop;
                        }
                        let _ = DispatchMessageW(&msg);
                    }
                },
            }
        }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        self.clear();
    }
}
