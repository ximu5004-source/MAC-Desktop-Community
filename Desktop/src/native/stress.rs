//! Opt-in Win32 fixtures. The worker process starts on a private desktop.
//! No desktop switching or shell registration is needed.
mod packaged;
mod worker;
const ENV: &str = "MAC_DESKTOP_TEST_DESKTOP";
use crate::shell;
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::HWND,
    Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute},
    System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
    UI::WindowsAndMessaging::*,
};
use windows::core::{HSTRING, w};

// GPUI background workers are not the thread that joined the private
// desktop. Scope all their task snapshots to this process's test HDESK.
// The open handle stays valid until the isolated process exits.
static DESKTOP: std::sync::OnceLock<(String, usize)> = std::sync::OnceLock::new();
pub(crate) fn assert_worker_desktop() {
    assert_eq!(worker::current_name().unwrap(), std::env::var(ENV).unwrap());
}
pub(crate) fn test_desktop() -> Option<HDESK> {
    DESKTOP.get().map(|(_, raw)| HDESK(*raw as _))
}

pub(crate) fn isolated(test: impl FnOnce() + Send + 'static) {
    const RIGHTS: u32 = DESKTOP_CREATEWINDOW.0
        | DESKTOP_CREATEMENU.0
        | DESKTOP_READOBJECTS.0
        | DESKTOP_WRITEOBJECTS.0
        | DESKTOP_ENUMERATE.0
        | DESKTOP_HOOKCONTROL.0;
    if let Ok(name) = std::env::var(ENV) {
        assert!(
            name.strip_prefix("MACDesktopTest-")
                .is_some_and(|s| s.split('-').all(|p| p.parse::<u32>().is_ok()))
        );
        let result = std::thread::spawn(move || {
            // The shell shortcut fixture also joins from its STA worker.
            // Open one handle per process and verify the name on every join.
            let (opened, raw) = DESKTOP.get_or_init(|| {
                let desk = unsafe {
                    OpenDesktopW(
                        &HSTRING::from(&name),
                        DESKTOP_CONTROL_FLAGS(0),
                        false,
                        RIGHTS,
                    )
                }
                .unwrap();
                (name.clone(), desk.0 as usize)
            });
            assert_eq!(opened, &name, "test desktop changed");
            unsafe { SetThreadDesktop(HDESK(*raw as _)) }.expect("join private test desktop");
            test();
        })
        .join();
        if let Err(err) = result {
            std::panic::resume_unwind(err);
        }
        return;
    }
    // Window services such as TSF can keep their own worker threads on the
    // calling desktop. End the worker process before releasing the last handle.
    let name = format!("MACDesktopTest-{}-{}", std::process::id(), unsafe {
        GetCurrentThreadId()
    });
    let desktop = unsafe {
        CreateDesktopW(
            &HSTRING::from(&name),
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            RIGHTS,
            None,
        )
    }
    .expect("create private test desktop");
    let current = std::thread::current();
    let test_name = current.name().unwrap();
    let _desktop = unsafe { windows::core::Owned::new(desktop) };
    worker::run(&name, test_name);
}

pub(crate) fn disable_animation(h: HWND) {
    let disabled = 1u32;
    let _ = unsafe {
        DwmSetWindowAttribute(
            h,
            DWMWA_TRANSITIONS_FORCEDISABLED,
            (&raw const disabled).cast(),
            4,
        )
    };
}

pub(super) fn pump() {
    let mut msg = MSG::default();
    let start = Instant::now();
    unsafe {
        while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = DispatchMessageW(&msg);
            assert!(
                start.elapsed().as_secs() < 10,
                "unbounded window message queue"
            );
        }
    }
}

pub(crate) fn stats(label: &str, mut micros: Vec<u128>) {
    assert!(!micros.is_empty());
    micros.sort_unstable();
    println!(
        "{label} samples={} p50_us={} p95_us={} p99_us={} max_us={}",
        micros.len(),
        micros[micros.len() / 2],
        micros[micros.len() * 95 / 100],
        micros[micros.len() * 99 / 100],
        micros.last().unwrap()
    );
}

/// Exercise the actual window inventory across processes. Only the extra
/// process creates test windows and receives window commands.
pub(crate) fn external_windows(
    make: fn() -> Vec<HWND>,
    check: fn(&dyn Fn(usize) -> Vec<shell::Task>),
) {
    use std::{
        io::Read,
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    use windows::Win32::System::Threading::CREATE_NO_WINDOW;
    const CHILD: &str = "MAC_DESKTOP_FIXTURE_MULTIPLE_WINDOWS";
    let name = std::thread::current().name().unwrap().to_owned();
    isolated(move || {
        use windows::Win32::UI::HiDpi::{
            DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
        };
        unsafe {
            let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        }
        if std::env::var_os(CHILD).is_some() {
            let handles = make();
            let closed = std::thread::spawn(|| {
                let _ = std::io::stdin().read(&mut [0u8; 1]);
            });
            let start = Instant::now();
            // The combined editor workload dispatches tens of thousands of
            // WM_CHAR messages. Stay below the outer watchdog's 125 s budget.
            while !closed.is_finished() && start.elapsed().as_secs() < 110 {
                pump();
                std::thread::sleep(Duration::from_millis(2));
            }
            for h in handles {
                unsafe {
                    if IsWindow(Some(h)).as_bool() {
                        DestroyWindow(h).unwrap();
                    }
                }
            }
            assert!(closed.is_finished(), "external window fixture timed out");
            return;
        }
        let mut child = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                &name,
                "--ignored",
                "--nocapture",
                "--test-threads=1",
            ])
            .creation_flags(CREATE_NO_WINDOW.0)
            .env(CHILD, "1")
            .stdin(Stdio::piped())
            .spawn()
            .unwrap();
        let id = child.id();
        let windows = || {
            let mut tasks = shell::tasks_in_worker();
            tasks.retain(|t| t.pid == id);
            tasks
        };
        let wait_for = |wanted| {
            let start = Instant::now();
            loop {
                pump();
                let tasks = windows();
                if tasks.len() == wanted {
                    return tasks;
                }
                assert!(
                    start.elapsed().as_secs() < 6,
                    "wanted {wanted} windows, found {}",
                    tasks.len()
                );
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        check(&wait_for);
        drop(child.stdin.take());
        assert!(child.wait().unwrap().success());
        assert!(windows().is_empty());
    });
}

#[test]
#[ignore = "creates a multi-window helper on a private Win32 desktop"]
fn isolated_stress_task_inventory() {
    const N: usize = 72;
    external_windows(
        || {
            (0..N)
                .map(|idx| unsafe {
                    let h = CreateWindowExW(
                        WS_EX_APPWINDOW,
                        w!("STATIC"),
                        &HSTRING::from(format!("Fixture {idx}")),
                        WS_OVERLAPPEDWINDOW,
                        40 + idx as i32,
                        30,
                        240,
                        160,
                        None,
                        None,
                        None,
                        None,
                    )
                    .unwrap();
                    disable_animation(h);
                    let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                    h
                })
                .collect()
        },
        |wait_for| {
            let tasks = wait_for(N);
            let mut timings = vec![];
            for _ in 0..200 {
                let start = Instant::now();
                let mut seen = shell::tasks_in_worker();
                seen.retain(|t| t.pid == tasks[0].pid);
                timings.push(start.elapsed().as_micros());
                assert_eq!(seen.len(), N);
                assert_eq!(
                    seen.iter().map(|t| t.handle).collect::<HashSet<_>>().len(),
                    N
                );
            }
            stats("task_scan_72_windows", timings);
            for task in tasks.iter().step_by(2) {
                shell::close_window(task).unwrap();
            }
            let remaining = wait_for(N / 2);
            assert!(remaining.iter().all(|t| {
                tasks
                    .iter()
                    .skip(1)
                    .step_by(2)
                    .any(|app| app.handle == t.handle)
            }));
        },
    );
}
