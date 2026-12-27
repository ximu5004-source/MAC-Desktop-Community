//! Exercise the unmodified packaged binary on the worker's non-input desktop.
mod components;
use super::{Duration, Instant, isolated, test_desktop};
use std::{path::PathBuf, process::Command, thread::sleep};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, RECT, WPARAM},
        System::StationsAndDesktops::EnumDesktopWindows,
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

struct Preview {
    pid: u32,
    window: HWND,
    allow_hidden: bool,
}

unsafe extern "system" fn find(h: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let child = &mut *(data.0 as *mut Preview);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut rect = RECT::default();
        if pid == child.pid
            && (child.allow_hidden || IsWindowVisible(h).as_bool())
            && GetClientRect(h, &mut rect).is_ok()
            && rect.right >= 600
            && rect.bottom >= 360
        {
            child.window = h;
        }
    }
    BOOL(1)
}

fn responsive(h: HWND) -> bool {
    !h.is_invalid()
        && unsafe {
            SendMessageTimeoutW(
                h,
                WM_NULL,
                WPARAM(0),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                300,
                None,
            )
        }
        .0 != 0
}

#[test]
#[ignore = "requires a packaged MAC_DESKTOP_PREVIEW_BIN and a fresh MAC_DESKTOP_PROFILE"]
fn packaged_preview_windows() {
    let exe = PathBuf::from(std::env::var_os("MAC_DESKTOP_PREVIEW_BIN").unwrap());
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
    assert!(exe.is_absolute() && exe.is_file() && exe.ends_with("mac-desktop.exe"));
    assert!(profile.is_absolute() && !profile.exists());
    isolated(move || {
        super::assert_worker_desktop();
        let desktop = test_desktop().unwrap();
        for panel in ["--launchpad", "--quick", "--settings"] {
            let dir = profile.join(&panel[2..]);
            let started = Instant::now();
            let mut command = Command::new(&exe);
            command
                .current_dir(exe.parent().unwrap())
                .env("MAC_DESKTOP_PROFILE", &dir)
                .args(["--preview", "--preserve-explorer", "--keep-taskbar", panel]);
            let mut child = command.spawn().unwrap();
            let mut preview = Preview {
                pid: child.id(),
                window: HWND::default(),
                allow_hidden: false,
            };
            let mut ready = None;
            while started.elapsed() < Duration::from_secs(12) {
                assert!(
                    child.try_wait().unwrap().is_none(),
                    "premature exit {panel}"
                );
                let _ = unsafe {
                    EnumDesktopWindows(
                        Some(desktop),
                        Some(find),
                        LPARAM((&raw mut preview) as isize),
                    )
                };
                if responsive(preview.window) {
                    ready = Some(started.elapsed());
                    break;
                }
                sleep(Duration::from_millis(20));
            }
            sleep(Duration::from_millis(1750));
            let live = ready.is_some() && responsive(preview.window);
            let mut pid = 0;
            if !preview.window.is_invalid() {
                unsafe {
                    GetWindowThreadProcessId(preview.window, Some(&mut pid));
                }
            }
            if pid == child.id() {
                let _ =
                    unsafe { PostMessageW(Some(preview.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
            }
            let close = Instant::now();
            while child.try_wait().unwrap().is_none() {
                if close.elapsed() > Duration::from_secs(8) {
                    let _ = child.kill();
                    let _ = child.wait();
                    panic!("preview did not close normally {panel}");
                }
                sleep(Duration::from_millis(25));
            }
            assert!(
                live && child.wait().unwrap().success() && dir.join("logs").is_dir(),
                "{panel}"
            );
            println!(
                "packaged_preview panel={panel} responsive_ms={} close_ms={}",
                ready.unwrap().as_millis(),
                close.elapsed().as_millis()
            );
        }
        components::verify(&exe, &profile);
    });
}
