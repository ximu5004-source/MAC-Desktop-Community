//! Request space from Explorer instead of writing SPI_SETWORKAREA and moving
//! other processes' windows. The primary taskbar owns the session-wide flag.
//! Region masks still cover each monitor independently, including the hot edge.
use super::*;

/// Keep only the state that this guard actually changed. Never force a user
/// who already had auto-hide enabled back to a permanently visible taskbar.
#[derive(Default)]
pub(super) struct TaskbarSpace {
    owner: Option<(HWND, u32)>,
    saved: Option<u32>,
}

fn requested_state(current: u32, hide: bool, saved: Option<u32>) -> Option<u32> {
    if hide {
        (current & ABS_AUTOHIDE == 0).then_some(current | ABS_AUTOHIDE)
    } else {
        saved.filter(|old| current == (*old | ABS_AUTOHIDE) && current != *old)
    }
}

impl TaskbarSpace {
    pub(super) fn sync(&mut self, hide: bool) {
        if !hide && self.owner.is_none() && self.saved.is_none() {
            return;
        }
        let Ok(window) = (unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }) else {
            return;
        };
        let identity = (window, owner(window));
        if identity.1 == 0 || (hide && self.owner == Some(identity)) {
            return;
        }
        let mut data = APPBARDATA {
            cbSize: size_of::<APPBARDATA>() as u32,
            hWnd: window,
            ..Default::default()
        };
        let current = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
        if let Some(next) = requested_state(current, hide, self.saved) {
            if hide {
                self.saved.get_or_insert(current);
            }
            data.lParam = LPARAM(next as isize);
            unsafe { SHAppBarMessage(ABM_SETSTATE, &mut data) };
            let actual = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
            let applied = actual & ABS_AUTOHIDE == next & ABS_AUTOHIDE;
            diagnostics::state(
                "taskbar.autohide",
                format_args!("takeover={hide} previous={current} requested={next} actual={actual}"),
                !applied,
            );
            if !applied && !hide {
                return;
            }
        }
        self.owner = hide.then_some(identity);
        if !hide {
            self.saved = None;
        }
    }
}

impl Drop for TaskbarSpace {
    fn drop(&mut self) {
        self.sync(false);
    }
}

#[cfg(test)]
mod tests {
    use super::{ABS_ALWAYSONTOP, ABS_AUTOHIDE, requested_state};

    #[test]
    fn only_restore_auto_hide_when_we_turned_it_on() {
        for original in [0, ABS_ALWAYSONTOP] {
            let hidden = original | ABS_AUTOHIDE;
            assert_eq!(requested_state(original, true, None), Some(hidden));
            assert_eq!(requested_state(hidden, true, Some(original)), None);
            assert_eq!(
                requested_state(hidden, false, Some(original)),
                Some(original)
            );
            assert_eq!(requested_state(hidden, true, None), None);
            assert_eq!(requested_state(hidden, false, None), None);
        }
    }

    #[test]
    fn leave_subsequent_user_changes_alone() {
        assert_eq!(requested_state(0, false, Some(0)), None);
        assert_eq!(
            requested_state(ABS_AUTOHIDE | ABS_ALWAYSONTOP, false, Some(0)),
            None
        );
    }
}
