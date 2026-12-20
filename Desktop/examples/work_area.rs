//! Report the desktop's physical menu bounds and Windows work area on each display.
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::{
            Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute},
            Gdi::{
                ClientToScreen, GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO,
                MonitorFromWindow,
            },
        },
        UI::{
            HiDpi::{
                DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, GetDpiForWindow,
                SetThreadDpiAwarenessContext,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, Result, w},
};

#[derive(Default)]
struct Checks {
    menus: usize,
    gaps: usize,
    watch: Option<u32>,
}
unsafe extern "system" fn inspect(h: HWND, param: LPARAM) -> BOOL {
    unsafe {
        let menu = FindWindowW(None, w!("MAC Desktop Menu")).ok();
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut desktop_pid = 0;
        if let Some(m) = menu {
            GetWindowThreadProcessId(m, Some(&mut desktop_pid));
        }
        let mut class = [0u16; 96];
        let n = GetClassNameW(h, &mut class);
        let class = String::from_utf16_lossy(&class[..n as usize]);
        let mut kind = String::new();
        if pid == desktop_pid {
            let mut text = [0; 96];
            let len = GetWindowTextW(h, &mut text);
            let title = String::from_utf16_lossy(&text[..len as usize]);
            if title.starts_with("MAC Desktop") {
                kind = title;
            }
        }
        if matches!(class.as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
            kind = class.clone();
        }
        if kind.is_empty()
            && IsWindowVisible(h).as_bool()
            && IsZoomed(h).as_bool()
            && !IsIconic(h).as_bool()
        {
            kind = format!("Maximized {class} pid={pid}");
        }
        if kind.is_empty() && h == GetForegroundWindow() {
            kind = format!("Foreground pid={pid}");
        }
        let watched = (*(param.0 as *const Checks)).watch == Some(pid);
        if watched && !kind.starts_with("MAC Desktop") {
            kind = format!("Observed {class} pid={pid}");
        }
        if kind.is_empty() {
            return true.into();
        }
        let m = MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST);
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let mut r = RECT::default();
        let mut b = RECT::default();
        let mut p = POINT::default();
        if GetWindowRect(h, &mut r).is_err() || !GetMonitorInfoW(m, &mut info).as_bool() {
            return true.into();
        }
        let mut frame = RECT::default();
        let _ = DwmGetWindowAttribute(
            h,
            DWMWA_EXTENDED_FRAME_BOUNDS,
            (&raw mut frame).cast(),
            size_of::<RECT>() as u32,
        );
        let _ = GetClientRect(h, &mut b);
        let _ = ClientToScreen(h, &mut p);
        let screen = info.rcMonitor;
        let work = info.rcWork;
        let dpi = GetDpiForWindow(h);
        println!(
            "{kind} visible={} dpi={dpi} rect=({},{}) {}x{} client=({},{}) {}x{} frame-top={} top-inset={} bottom-inset={}",
            IsWindowVisible(h).as_bool(),
            r.left,
            r.top,
            r.right - r.left,
            r.bottom - r.top,
            p.x,
            p.y,
            b.right,
            b.bottom,
            frame.top,
            work.top - screen.top,
            screen.bottom - work.bottom
        );
        if IsWindowVisible(h).as_bool() && GetForegroundWindow() == h {
            let pt = POINT {
                x: screen.right - (208 * dpi / 96) as i32,
                y: screen.top + (134 * dpi / 96) as i32,
            };
            let hit = WindowFromPoint(pt);
            println!(
                "  status_hit={} active_pid={pid}",
                hit == h || GetAncestor(hit, GA_ROOT) == h
            );
        }
        if kind == "MAC Desktop" || watched {
            use windows::Win32::Graphics::{
                Dwm::DWMWA_CLOAKED,
                Gdi::{CreateRectRgn, DeleteObject, GetRgnBox, GetWindowRgn},
            };
            let mut cloak = 0u32;
            let _ = DwmGetWindowAttribute(
                h,
                DWMWA_CLOAKED,
                (&raw mut cloak).cast(),
                size_of::<u32>() as u32,
            );
            let region = CreateRectRgn(0, 0, 0, 0);
            let has_region = GetWindowRgn(h, region);
            let mut clip = RECT::default();
            let _ = GetRgnBox(region, &mut clip);
            let _ = DeleteObject(region.into());
            println!(
                "  foreground={} cloak={cloak} region={has_region:?} clip={clip:?}",
                GetForegroundWindow() == h
            );
        }
        if kind == "MAC Desktop Menu" {
            let summary = &mut *(param.0 as *mut Checks);
            summary.menus += 1;
            let height = (33 * dpi as i32 + 48) / 96;
            let gap = work.top - screen.top - height;
            let under = WindowFromPoint(POINT {
                x: screen.left + screen.right.saturating_sub(screen.left) / 2,
                y: screen.top + height,
            });
            println!(
                "screen={screen:?} work={work:?} expected={height} gap={gap} menu_captures_below={}",
                under == h
            );
            if gap != 0 || under == h {
                summary.gaps += 1;
            }
        }
        true.into()
    }
}
fn main() -> Result<()> {
    let mut checks = Checks {
        watch: std::env::args().find_map(|s| s.strip_prefix("--watch-pid=")?.parse().ok()),
        ..Default::default()
    };
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        EnumWindows(Some(inspect), LPARAM((&raw mut checks) as isize))?;
    }
    if std::env::args().any(|arg| arg == "--check") {
        assert!(checks.menus > 0);
        assert_eq!(checks.gaps, 0);
    }
    Ok(())
}
