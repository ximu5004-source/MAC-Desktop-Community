use super::*;

// The desktop Dock does not activate. A click inside the windowed preview can
// activate it before GPUI receives the button press.
thread_local! {
    static EXTERNAL: Cell<Option<(isize, Instant)>> = const { Cell::new(None) };
    static PREVIOUS: Cell<Option<(isize, Instant)>> = const { Cell::new(None) };
    static PRESS: Cell<Option<(isize, isize)>> = const { Cell::new(None) };
}

// WM_ACTIVATE can omit the deactivated HWND across input queues. Only the
// windowed preview needs a fallback, sampled on its existing 180 ms tick.
pub(crate) fn preview_focus(owner: isize, now: Instant) {
    let current = shell::foreground_handle();
    if current != owner && current != 0 {
        EXTERNAL.set(Some((current, now)));
    }
}

fn preceding(
    owner: isize,
    from_message: isize,
    sampled: Option<(isize, Instant)>,
    now: Instant,
) -> Option<(isize, Instant)> {
    if from_message != 0 && from_message != owner {
        Some((from_message, now))
    } else {
        sampled
            .filter(|&(raw, at)| {
                raw != 0
                    && raw != owner
                    && now.saturating_duration_since(at) < Duration::from_millis(240)
            })
            .map(|(raw, _)| (raw, now))
    }
}

pub(super) fn watch(h: HWND) {
    unsafe {
        let _ = SetWindowSubclass(h, Some(proc), 4, 0);
    }
}

pub(crate) fn take(w: &Window) -> isize {
    let raw = shell::hwnd(w).map(|h| h.0 as isize);
    let press = PRESS.take().filter(|(owner, _)| Some(*owner) == raw);
    let active = press.map_or_else(shell::foreground_handle, |(_, active)| active);
    if diagnostics::Timing::enabled() {
        diagnostics::info(
            "dock.press",
            format_args!(
                "captured={} self={} unknown={} changed={}",
                press.is_some(),
                raw == Some(active),
                active == 0,
                active != shell::foreground_handle()
            ),
        );
    }
    active
}

unsafe extern "system" fn proc(
    h: HWND,
    msg: u32,
    wp: WPARAM,
    lp: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => {
                if GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 & WS_EX_NOACTIVATE.0 != 0 {
                    return LRESULT(MA_NOACTIVATE as isize);
                }
                preview_focus(h.0 as isize, Instant::now());
            }
            WM_ACTIVATE => {
                let active = (wp.0 & 0xffff) != WA_INACTIVE as usize;
                let hint = EXTERNAL.take();
                PREVIOUS.set(if active {
                    preceding(h.0 as isize, lp.0, hint, Instant::now())
                } else {
                    None
                });
                if diagnostics::Timing::enabled() {
                    diagnostics::info(
                        "preview.activation",
                        format_args!(
                            "active={active} click={} previous={} hint={} resolved={}",
                            (wp.0 & 0xffff) == WA_CLICKACTIVE as usize,
                            lp.0 != 0,
                            hint.is_some(),
                            PREVIOUS.get().is_some()
                        ),
                    );
                }
            }
            WM_LBUTTONDOWN | WM_LBUTTONDBLCLK => {
                let current = shell::foreground_handle();
                let previous = PREVIOUS.take();
                if diagnostics::Timing::enabled()
                    && let Some((_, at)) = previous
                {
                    diagnostics::info(
                        "preview.press",
                        format_args!("activation_ms={}", at.elapsed().as_millis()),
                    );
                }
                let active = if current == h.0 as isize {
                    previous
                        .filter(|(_, at)| at.elapsed() < Duration::from_millis(300))
                        .map_or(current, |(old, _)| old)
                } else {
                    current
                };
                PRESS.set(Some((h.0 as isize, active)));
            }
            WM_NCDESTROY => {
                if PRESS.get().is_some_and(|(owner, _)| owner == h.0 as isize) {
                    PRESS.set(None);
                }
                let _ = RemoveWindowSubclass(h, Some(proc), 4);
            }
            _ => {}
        }
        DefSubclassProc(h, msg, wp, lp)
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, preceding};

    #[test]
    fn preview_uses_a_fresh_hint_only_when_activation_omits_the_old_window() {
        let at = Instant::now();
        let hint = Some((22, at));
        assert_eq!(preceding(11, 33, hint, at), Some((33, at)));
        assert_eq!(preceding(11, 0, None, at), None);
        assert_eq!(preceding(11, 0, Some((11, at)), at), None);
        assert_eq!(preceding(11, 0, Some((0, at)), at), None);
        for ms in 0..1000 {
            let now = at + Duration::from_millis(ms);
            assert_eq!(preceding(11, 0, hint, now), (ms < 240).then_some((22, now)));
        }
    }
}
