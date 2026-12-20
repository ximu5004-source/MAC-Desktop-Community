//! Explicit recovery for Explorer sessions that have not created all hidden
//! buttons. Passive scans, diagnostics and tray actions never open the flyout.
use super::{Item, Snapshot, discovery, scan_icons, with_com};
use crate::diagnostics;
use std::{thread, time::Duration};
use windows::{
    Win32::{
        Foundation::HWND,
        UI::{Accessibility::*, WindowsAndMessaging::*},
    },
    core::w,
};

fn owner(window: HWND) -> u32 {
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut pid));
    }
    pid
}

fn visible(explorer: u32) -> Option<HWND> {
    for class in [
        w!("TopLevelWindowForOverflowXamlIsland"),
        w!("NotifyIconOverflowWindow"),
    ] {
        let mut after = None;
        while let Ok(host) = unsafe { FindWindowExW(None, after, class, None) } {
            after = Some(host);
            if owner(host) == explorer && unsafe { IsWindowVisible(host) }.as_bool() {
                return Some(host);
            }
        }
    }
    None
}

enum Toggle {
    Expand(IUIAutomationExpandCollapsePattern),
    Invoke(IUIAutomationInvokePattern),
}
impl Toggle {
    fn open(button: &IUIAutomationElement) -> Option<Self> {
        unsafe {
            if let Ok(pattern) = button.GetCurrentPatternAs::<IUIAutomationExpandCollapsePattern>(
                UIA_ExpandCollapsePatternId,
            ) {
                if pattern.CurrentExpandCollapseState().ok()? != ExpandCollapseState_Collapsed {
                    return None;
                }
                pattern.Expand().ok()?;
                return Some(Self::Expand(pattern));
            }
            let pattern = button
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .ok()?;
            pattern.Invoke().ok()?;
            Some(Self::Invoke(pattern))
        }
    }
    fn close(self) -> windows::core::Result<()> {
        unsafe {
            match self {
                Self::Expand(pattern) => pattern.Collapse(),
                Self::Invoke(pattern) => pattern.Invoke(),
            }
        }
    }
}

fn expand() -> Option<(u32, HWND, Toggle)> {
    let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.ok()?;
    let explorer = owner(taskbar);
    let button = discovery::chevron()?;
    if explorer == 0
        || visible(explorer).is_some()
        || unsafe { button.CurrentProcessId() }.ok()? as u32 != explorer
    {
        return None;
    }
    let toggle = Toggle::open(&button)?;
    for _ in 0..15 {
        thread::sleep(Duration::from_millis(24));
        if let Some(host) = visible(explorer) {
            return Some((explorer, host, toggle));
        }
    }
    None
}

pub(super) fn read(previous: &[Item]) -> Snapshot {
    refresh(previous).0
}

fn refresh(previous: &[Item]) -> (Snapshot, bool) {
    with_com(|| {
        let Some((explorer, host, toggle)) = expand() else {
            diagnostics::info("tray.reload", "mode=passive");
            return (scan_icons(previous), false);
        };
        // Let XAML lay out the peers before matching shell rectangles.
        thread::sleep(Duration::from_millis(95));
        let scan = scan_icons(previous);
        let same = visible(explorer) == Some(host);
        if same && let Err(e) = toggle.close() {
            diagnostics::win_error("tray.collapse", &e);
        }
        diagnostics::info(
            "tray.reload",
            format_args!("mode=expanded same_host={same} items={}", scan.items.len()),
        );
        (scan, true)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "requires a live Explorer taskbar and the temporary tray_sample fixture"]
    fn live_user_reload_returns_overflow_to_collapsed_state() {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        let taskbar = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) }.unwrap();
        let explorer = owner(taskbar);
        assert_ne!(explorer, 0);
        assert!(visible(explorer).is_none());
        let sample = |i: &Item| i.name.starts_with("MAC-Tray-Check-");
        let original = scan_icons(&[]);
        assert!(!original.items.iter().any(sample));
        let mut child = Command::new(r"target\dist\examples\tray_sample.exe")
            .args(["--run", "5"])
            .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
            .stdout(Stdio::null())
            .spawn()
            .unwrap();
        thread::sleep(Duration::from_millis(520));
        let before = scan_icons(&original.items);
        let hidden = before
            .items
            .iter()
            .filter(|i| sample(i) && i.hidden)
            .count();
        assert!(hidden > 0 && visible(explorer).is_none());
        let (scan, expanded) = refresh(&before.items);
        assert!(expanded, "hidden tray did not open");
        thread::sleep(Duration::from_millis(400));
        assert!(visible(explorer).is_none());
        assert_eq!(scan.items.iter().filter(|i| sample(i)).count(), 3);
        assert!(child.wait().unwrap().success());
        println!(
            "reload: hidden={hidden} count={} restored=true",
            scan.items.len()
        );
    }
}
