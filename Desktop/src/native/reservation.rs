//! Keep AppBar callbacks idempotent even while Explorer is still computing rcWork.
use super::*;
use std::{
    cell::RefCell,
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO},
};

thread_local! {
    static BARS: RefCell<HashMap<isize,Bar>> = RefCell::default();
}

type Owner = (isize, u32);
const RETRY: Duration = Duration::from_millis(750);

#[derive(Default)]
struct Bar {
    owner: Option<Owner>,
    registered: bool,
    registering: bool,
    failures: u8,
    target: Option<RECT>,
    last: Option<Instant>,
    covered_since: Option<Instant>,
    attempts: u8,
}

#[derive(Debug, PartialEq)]
enum Step {
    Register,
    Submit,
    Wait,
    Skip,
}

impl Bar {
    fn plan(&mut self, owner: Option<Owner>, target: RECT, work_top: i32, now: Instant) -> Step {
        if self.registering {
            return Step::Skip;
        }
        if self.owner != owner {
            *self = Self {
                owner,
                ..Default::default()
            };
        }
        if !self.registered {
            if self.failures >= 3 {
                return Step::Skip;
            }
            if self.last.is_some_and(|at| now.duration_since(at) < RETRY) {
                return Step::Wait;
            }
            self.registering = true;
            self.last = Some(now);
            return Step::Register;
        }
        if self.target != Some(target) {
            self.target = Some(target);
            self.attempts = 0;
            self.covered_since = None;
        } else if work_top >= target.bottom {
            self.covered_since.get_or_insert(now);
            return Step::Skip;
        } else {
            // ABM_SETPOS notifies the caller too. A briefly correct work area
            // followed by an old rectangle is not a new loss of the reservation.
            if self
                .covered_since
                .take()
                .is_some_and(|at| now.duration_since(at) >= RETRY)
            {
                self.attempts = 0;
            }
            if self.attempts >= 2 {
                return Step::Skip;
            }
            if self.last.is_some_and(|at| now.duration_since(at) < RETRY) {
                return Step::Wait;
            }
        }
        self.last = Some(now);
        self.attempts += 1;
        Step::Submit
    }
    fn completed(&mut self, ok: bool) {
        self.registering = false;
        self.registered = ok;
        if !ok {
            self.failures += 1;
        }
    }
}

fn explorer() -> Option<Owner> {
    unsafe {
        let h = FindWindowW(w!("Shell_TrayWnd"), None).ok()?;
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        (pid != 0).then_some((h.0 as isize, pid))
    }
}

pub(super) fn remove(h: HWND) {
    let bar = BARS.with_borrow_mut(|bars| bars.remove(&(h.0 as isize)));
    if bar.is_some_and(|bar| bar.registered && bar.owner == explorer()) {
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut menu_bar(h));
        }
    }
}

pub(super) fn sync_menu(h: HWND, screen: display::Screen) {
    // In auto-hide mode the strip is always an overlay. Explorer can send a
    // delayed ABN_POSCHANGED even after removal. Do not reserve space again.
    if !fullscreen::reserves_work_area() {
        unsafe {
            let _ = KillTimer(Some(h), MENU_TIMER);
        }
        remove(h);
        return;
    }
    let raw = h.0 as isize;
    let height = (surfaces::MENU_HEIGHT * screen.scale()).round() as i32;
    let bottom = screen.top + height;
    let target = RECT {
        left: screen.left,
        top: screen.top,
        right: screen.left + screen.width,
        bottom,
    };
    surfaces::position(raw, display::Screen { height, ..screen });
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    if !unsafe { GetMonitorInfoW(HMONITOR(screen.handle as _), &mut info) }.as_bool() {
        return;
    }
    let owner = explorer();
    let mut bar = menu_bar(h);
    loop {
        // Do not hold a RefCell borrow across Win32 calls. They can dispatch window messages.
        let step = BARS.with_borrow_mut(|bars| {
            bars.entry(raw)
                .or_default()
                .plan(owner, target, info.rcWork.top, Instant::now())
        });
        match step {
            Step::Register => {
                let ok = owner.is_some() && unsafe { SHAppBarMessage(ABM_NEW, &mut bar) } != 0;
                let alive =
                    BARS.with_borrow_mut(|bars| bars.get_mut(&raw).map(|b| b.completed(ok)));
                if alive.is_none() {
                    return;
                }
                if !ok {
                    diagnostics::error(
                        "menu.register",
                        format_args!("failed origin={},{}", screen.left, screen.top),
                    );
                }
                continue;
            }
            Step::Wait => unsafe {
                SetTimer(Some(h), MENU_TIMER, RETRY.as_millis() as u32, None);
            },
            Step::Submit => unsafe {
                bar.rc = target;
                let queried = SHAppBarMessage(ABM_QUERYPOS, &mut bar) != 0;
                let top = bar.rc.top;
                let submit = queried && top < bottom;
                if submit {
                    bar.rc.bottom = bottom;
                    SHAppBarMessage(ABM_SETPOS, &mut bar);
                }
                diagnostics::state(
                    "menu.reservation",
                    format_args!(
                        "origin={},{} expected_bottom={bottom} existing_top={top} work_top={} submitted={submit}",
                        screen.left, screen.top, info.rcWork.top
                    ),
                    !queried || top > bottom,
                );
                // Verify once even if Explorer missed a callback.
                if submit || !queried {
                    SetTimer(Some(h), MENU_TIMER, RETRY.as_millis() as u32, None);
                }
            },
            Step::Skip => {}
        }
        break;
    }
}

#[cfg(test)]
mod tests {
    use super::{Bar, Duration, Instant, Owner, RECT, RETRY, Step};
    const EDGE: RECT = RECT {
        left: -1920,
        top: 0,
        right: 0,
        bottom: 33,
    };
    const SHELL: Option<Owner> = Some((7, 10));
    #[test]
    fn feedback_is_bounded_and_stable_loss_can_repair() {
        let mut bar = Bar::default();
        let now = Instant::now();
        assert_eq!(bar.plan(SHELL, EDGE, 0, now), Step::Register);
        assert_eq!(bar.plan(SHELL, EDGE, 0, now), Step::Skip);
        bar.completed(true);
        let mut writes = 0;
        for i in 0..100_000 {
            if bar.plan(
                SHELL,
                EDGE,
                if i % 3 == 1 { 33 } else { 0 },
                now + Duration::from_millis(i),
            ) == Step::Submit
            {
                writes += 1;
            }
        }
        assert_eq!(writes, 2);
        let later = now + Duration::from_secs(101);
        assert_eq!(bar.plan(SHELL, EDGE, 33, later), Step::Skip);
        assert_eq!(bar.plan(SHELL, EDGE, 0, later + RETRY), Step::Submit);
        assert_eq!(
            bar.plan(SHELL, RECT { bottom: 50, ..EDGE }, 33, later + RETRY),
            Step::Submit
        );
        assert_eq!(
            bar.plan(Some((7, 11)), EDGE, 33, later + RETRY),
            Step::Register
        );
    }
    #[test]
    fn failed_registration_never_positions_or_removes() {
        let mut bar = Bar::default();
        let now = Instant::now();
        for i in 0..100_000 {
            let step = bar.plan(SHELL, EDGE, 0, now + Duration::from_secs(i));
            if i < 3 {
                assert_eq!(step, Step::Register);
                bar.completed(false);
            } else {
                assert_eq!(step, Step::Skip);
            }
            assert!(!bar.registered);
        }
        assert_eq!(bar.plan(Some((8, 11)), EDGE, 0, now), Step::Register);
    }
}
