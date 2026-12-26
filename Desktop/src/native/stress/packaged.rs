//! Exercise the unmodified packaged binary on the worker's non-input desktop.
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
}

unsafe extern "system" fn find(h: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let child = &mut *(data.0 as *mut Preview);
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        let mut rect = RECT::default();
        if pid == child.pid
            && IsWindowVisible(h).as_bool()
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
        for panel in [
            "--launchpad",
            "--quick",
            "--settings",
            "--files",
            "--activity",
        ] {
            let dir = profile.join(&panel[2..]);
            let started = Instant::now();
            let program = match panel {
                "--files" => exe.with_file_name("desktop-files.exe"),
                "--activity" => exe.with_file_name("desktop-activity.exe"),
                _ => exe.clone(),
            };
            let preview_mode = program == exe;
            let mut command = Command::new(&program);
            command
                .current_dir(exe.parent().unwrap())
                .env("MAC_DESKTOP_PROFILE", &dir);
            if preview_mode {
                command.args(["--preview", "--keep-taskbar", panel]);
            } else if panel == "--files" {
                let fixture = dir.join("case");
                std::fs::create_dir_all(&fixture).unwrap();
                for n in ["初稿.txt", "发布稿 02.txt"] {
                    std::fs::write(fixture.join(n), "test").unwrap();
                }
                command.arg(fixture);
            }
            let mut child = command.spawn().unwrap();
            let mut preview = Preview {
                pid: child.id(),
                window: HWND::default(),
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
            let request = if live && !preview_mode {
                reconnect(&program, &dir, &preview, panel == "--files")
            } else {
                Ok(())
            };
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
            request.unwrap();
            assert!(
                live && child.wait().unwrap().success()
                    && (!preview_mode || dir.join("logs").is_dir()),
                "{panel}"
            );
            println!(
                "packaged_preview panel={panel} responsive_ms={} close_ms={}",
                ready.unwrap().as_millis(),
                close.elapsed().as_millis()
            );
        }
    });
}

fn reconnect(
    program: &std::path::Path,
    dir: &std::path::Path,
    preview: &Preview,
    files: bool,
) -> Result<(), String> {
    let h = preview.window;
    let session = || {
        let mut cmd = Command::new(program);
        cmd.current_dir(program.parent().unwrap())
            .env("MAC_DESKTOP_PROFILE", dir);
        cmd
    };
    let wait_for = |f: &dyn Fn() -> bool| {
        let begin = Instant::now();
        while begin.elapsed() < Duration::from_secs(5) {
            if f() {
                return true;
            }
            sleep(Duration::from_millis(40));
        }
        false
    };
    for index in 0..4 {
        unsafe {
            let _ = ShowWindowAsync(h, SW_MINIMIZE);
        }
        if !wait_for(&|| unsafe { IsIconic(h).as_bool() }) {
            return Err("minimize failed".into());
        }
        let target = dir.join("case").join(if index % 2 == 0 {
            "发布稿 02.txt"
        } else {
            "初稿.txt"
        });
        let mut cmd = session();
        if files {
            cmd.arg("--select").arg(&target);
        } else {
            cmd.args(["--page", if index % 2 == 0 { "2" } else { "1" }]);
        }
        let start = Instant::now();
        let mut second = cmd.spawn().map_err(|e| e.to_string())?;
        let exited = loop {
            match second.try_wait() {
                Ok(Some(s)) => break s.success(),
                Ok(None) if start.elapsed() < Duration::from_secs(8) => {
                    sleep(Duration::from_millis(25))
                }
                _ => {
                    let _ = second.kill();
                    let _ = second.wait();
                    break false;
                }
            }
        };
        if !exited
            || !wait_for(&|| unsafe {
                let mut pid = 0;
                GetWindowThreadProcessId(h, Some(&mut pid));
                pid == preview.pid
                    && !IsIconic(h).as_bool()
                    && IsWindowVisible(h).as_bool()
                    && responsive(h)
            })
        {
            return Err(format!("{program:?}: reopen failed on round {index}"));
        }
        let resumed = start.elapsed();
        if files
            && !wait_for(&|| {
                let Ok(out) = session()
                    .args(["--api", r#"{"v":1,"cmd":"state"}"#])
                    .output()
                else {
                    return false;
                };
                let Ok(res) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else {
                    return false;
                };
                let windows = &res["windows"];
                let current = &windows[0];
                let Some(i) = current["active_tab"].as_u64() else {
                    return false;
                };
                let pane = &current["tabs"][i as usize]["panes"][0];
                res["ok"] == true
                    && windows.as_array().is_some_and(|v| v.len() == 1)
                    && current["hwnd"].as_u64() == Some(h.0 as u64)
                    && pane["loading"] == false
                    && pane["selection"] == serde_json::json!([&target])
            })
        {
            return Err(format!("selection not applied on round {index}"));
        }
        println!(
            "reopen {index}: original PID/HWND restored in {}ms",
            resumed.as_millis()
        );
    }
    Ok(())
}
