use super::{AppClick, window_action};
use crate::shell::{self, Task};
use std::{
    ffi::OsStr,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND},
        System::LibraryLoader::GetModuleHandleW,
        UI::Input::KeyboardAndMouse::{GetActiveWindow, SetActiveWindow},
        UI::WindowsAndMessaging::{
            CW_USEDEFAULT, CreateWindowExW, DestroyWindow, DispatchMessageW, IsIconic, MSG,
            PM_REMOVE, PeekMessageW, SW_SHOW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE,
            WS_OVERLAPPEDWINDOW,
        },
    },
    core::{PCWSTR, w},
};

struct TestWindow {
    hwnd: HWND,
    task: Task,
}

impl TestWindow {
    fn new(title: &str, path: String) -> Self {
        let window = Self::hidden(title, path);
        unsafe {
            let _ = ShowWindow(window.hwnd, SW_SHOW);
        }
        window
    }
    fn hidden(title: &str, path: String) -> Self {
        let title = format!("MAC_DESKTOP_TEST_TOGGLE_{title}");
        let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
        let instance =
            HINSTANCE::from(unsafe { GetModuleHandleW(None).expect("test process module handle") });
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                PCWSTR(title.as_ptr()),
                WS_OVERLAPPEDWINDOW,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                120,
                80,
                None,
                None,
                Some(instance),
                None,
            )
            .expect("create test STATIC window")
        };
        Self {
            hwnd,
            task: Task {
                handle: hwnd.0 as isize,
                pid: std::process::id(),
                title: String::from_utf16_lossy(&title[..title.len() - 1]),
                path,
                app_id: None,
            },
        }
    }
}

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

fn pump_messages() {
    unsafe {
        let mut message = MSG::default();
        while PeekMessageW(&mut message, None, 0, 0, PM_REMOVE).as_bool() {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

fn wait_until(mut condition: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + Duration::from_secs(2);
    loop {
        pump_messages();
        if condition() {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        thread::sleep(Duration::from_millis(10));
    }
}

fn iconic(task: &Task) -> bool {
    unsafe { IsIconic(HWND(task.handle as _)).as_bool() }
}

fn active_window() -> isize {
    unsafe { GetActiveWindow().0 as isize }
}

fn activate_on_test_thread(task: &Task) {
    unsafe {
        let _ = SetActiveWindow(HWND(task.handle as _));
    }
    assert!(wait_until(
        || active_window() == task.handle && !iconic(task)
    ));
}

#[test]
#[ignore = "cross-process app starts and Dock actions on a private desktop"]
fn isolated_stress_cold_apps() {
    use crate::native::stress;
    use std::{
        os::windows::process::CommandExt,
        process::{Command, Stdio},
    };
    use windows::Win32::{System::Threading::CREATE_NO_WINDOW, UI::WindowsAndMessaging::IsWindow};
    const CHILD: &str = "MAC_DESKTOP_COLD_WINDOW_FIXTURE";
    let test_name = thread::current().name().unwrap().to_owned();
    stress::isolated(move || {
        let executable = std::env::current_exe().unwrap();
        let path = executable.to_str().unwrap();
        if std::env::var_os(CHILD).is_some() {
            let target = TestWindow::new("external", path.to_owned());
            stress::disable_animation(target.hwnd);
            let start = Instant::now();
            while unsafe { IsWindow(Some(target.hwnd)) }.as_bool() {
                pump_messages();
                assert!(
                    start.elapsed() < Duration::from_secs(10),
                    "worker timed out"
                );
                thread::sleep(Duration::from_millis(1));
            }
            return;
        }
        let mut cold = Vec::new();
        let mut restore = Vec::new();
        let mut previous: Option<Task> = None;
        for _ in 0..48 {
            assert_eq!(super::route(&[], path, 0, || false), super::Route::Launch);
            let started = Instant::now();
            let mut proc = Command::new(&executable)
                .args(["--exact", &test_name, "--ignored", "--test-threads=1"])
                .env(CHILD, "1")
                .creation_flags(CREATE_NO_WINDOW.0)
                .stdout(Stdio::null())
                .spawn()
                .unwrap();
            let pid = proc.id();
            let group = || {
                let mut group = super::windows(&shell::tasks_in_worker(), path);
                group.retain(|t| t.pid == pid);
                group
            };
            assert!(
                wait_until(|| !group().is_empty()),
                "no matching main window"
            );
            cold.push(started.elapsed().as_micros());
            let tasks = group();
            assert_eq!(tasks.len(), 1);
            let super::Route::Activate(target) = super::route(&tasks, path, 1, || panic!()) else {
                panic!("a visible app with a tray icon should be activated");
            };
            assert_eq!(target.pid, pid);
            if let Some(old) = previous.take() {
                assert!(shell::activate(&old, false).is_err());
                assert!(shell::close_window(&old).is_err());
            }
            // The input desktop retains the real foreground. Supply the foreground
            // at button down, then verify ShowWindowAsync on another process.
            for _ in 0..8 {
                let begin = Instant::now();
                let (selected, minimize) =
                    window_action(&tasks, &target, AppClick::Primary(target.handle));
                assert!(minimize && selected == target);
                shell::activate(&selected, minimize).unwrap();
                assert!(wait_until(|| iconic(&target)));
                let next = group();
                assert_eq!(next, tasks, "minimized app dropped from Dock");
                let (selected, minimize) = window_action(&next, &target, AppClick::Primary(0));
                assert!(!minimize && selected == target);
                let _ = shell::activate(&selected, minimize);
                assert!(wait_until(
                    || !iconic(&target) && shell::can_minimize(&target)
                ));
                restore.push(begin.elapsed().as_micros());
            }
            shell::close_window(&target).unwrap();
            assert!(wait_until(|| proc.try_wait().unwrap().is_some()));
            assert!(proc.wait().unwrap().success());
            assert!(group().is_empty());
            previous = Some(target);
        }
        stress::stats("external_start_detect", cold);
        stress::stats("external_minimize_restore", restore);
    });
}

#[test]
#[ignore = "child process for isolated_stress_shell_shortcuts"]
fn shortcut_activation_fixture() {
    // The parent has to supply an isolated desktop. A shell broker might
    // discard the environment; in that case never create a session window.
    if std::env::var_os("MAC_DESKTOP_TEST_DESKTOP").is_none() {
        return;
    }
    crate::native::stress::isolated(|| {
        use windows::Win32::{
            Foundation::HANDLE,
            UI::WindowsAndMessaging::{IsWindow, IsWindowVisible, SW_SHOWNOACTIVATE, SetPropW},
        };
        let target = TestWindow::hidden(
            "shortcut",
            std::env::current_exe().unwrap().display().to_string(),
        );
        crate::native::stress::disable_animation(target.hwnd);
        unsafe {
            // The first ShowWindow can inherit SW_HIDE from the test shortcut.
            // Do not try to acquire focus on the non-input test desktop.
            let _ = ShowWindow(target.hwnd, SW_SHOWNOACTIVATE);
            if !IsWindowVisible(target.hwnd).as_bool() {
                let _ = ShowWindow(target.hwnd, SW_SHOWNOACTIVATE);
            }
            pump_messages();
            SetPropW(
                target.hwnd,
                w!("MACDesktopTestReady"),
                Some(HANDLE(target.hwnd.0)),
            )
            .unwrap();
        }
        let start = Instant::now();
        while unsafe { IsWindow(Some(target.hwnd)) }.as_bool() {
            pump_messages();
            assert!(start.elapsed() < Duration::from_secs(8));
            thread::sleep(Duration::from_millis(2));
        }
    });
}

#[test]
#[ignore = "opens local test shortcuts on a private desktop using the production ShellExecuteEx path"]
fn isolated_stress_shell_shortcuts() {
    use crate::native::stress;
    use std::{
        fs,
        path::{Path, PathBuf},
        sync::mpsc,
        time::SystemTime,
    };
    use windows::{
        Win32::{
            System::Com::*,
            UI::{
                Shell::{IShellLinkW, ShellLink},
                WindowsAndMessaging::SW_HIDE,
            },
        },
        core::{HSTRING, Interface},
    };

    struct TempLinks(PathBuf);
    impl Drop for TempLinks {
        fn drop(&mut self) {
            for name in ["程序 唤起.lnk", "目录 打开.lnk", "特殊 参数.lnk"] {
                let _ = fs::remove_file(self.0.join(name));
            }
            let _ = fs::remove_dir(&self.0);
        }
    }
    fn save(path: &Path, target: &Path, args: &str) {
        unsafe {
            let link: IShellLinkW =
                CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER).unwrap();
            link.SetPath(&HSTRING::from(target.as_os_str())).unwrap();
            link.SetArguments(&HSTRING::from(args)).unwrap();
            link.SetShowCmd(SW_HIDE).unwrap();
            let file: IPersistFile = link.cast().unwrap();
            file.Save(&HSTRING::from(path.as_os_str()), true).unwrap();
        }
    }
    stress::isolated(|| {
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("MAC Desktop 目录 {}-{stamp}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let dir = TempLinks(root);
        let path = dir.0.join("程序 唤起.lnk");
        let folder = dir.0.join("目录 打开.lnk");
        let select = dir.0.join("特殊 参数.lnk");
        let explorer = PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("explorer.exe");
        let exe = std::env::current_exe().unwrap();
        let file = exe.to_str().unwrap();
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        save(
            &path,
            &exe,
            "--exact dock_apps::toggle_tests::shortcut_activation_fixture --ignored --test-threads=1",
        );
        save(&folder, &explorer, &format!("\"{}\"", dir.0.display()));
        save(
            &select,
            &explorer,
            &format!("/select,\"{}\"", path.display()),
        );
        assert_eq!(
            shell::link_target(folder.to_str().unwrap()).as_deref(),
            dir.0.to_str()
        );
        assert!(
            shell::link_details(select.to_str().unwrap())
                .is_some_and(|(p, a)| a && p.eq_ignore_ascii_case(explorer.to_str().unwrap()))
        );
        assert!(
            shell::link_target(path.to_str().unwrap())
                .is_some_and(|p| p.eq_ignore_ascii_case(file))
        );
        unsafe {
            CoUninitialize();
        }
        let probe = TestWindow::new("still_responsive", file.into());
        let group = || {
            shell::tasks_in_worker().into_iter().find(|t| {
                t.pid != std::process::id()
                    && t.title == "MAC_DESKTOP_TEST_TOGGLE_shortcut"
                    && t.path.eq_ignore_ascii_case(file)
            })
        };
        let mut samples = Vec::new();
        let mut pumped = 0;
        let (commands, rx) = mpsc::channel::<String>();
        let (tx, completed) = mpsc::channel();
        let worker = thread::spawn(move || {
            stress::isolated(move || {
                for item in rx {
                    tx.send(shell::open_on_worker(&item)).unwrap();
                }
            })
        });
        const ROUNDS: usize = 32;
        let mut accepts = Vec::new();
        let mut input_delays = Vec::new();
        let mut text = String::new();
        // This edit control belongs exclusively to this test desktop.
        let edit = unsafe {
            use windows::Win32::UI::WindowsAndMessaging::{
                ES_AUTOHSCROLL, WINDOW_STYLE, WS_CHILD, WS_VISIBLE,
            };
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("EDIT"),
                w!(""),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
                0,
                0,
                100,
                25,
                Some(probe.hwnd),
                None,
                None,
                None,
            )
            .unwrap()
        };
        let mut readback = vec![0u16; 1024];
        for turn in 0..ROUNDS {
            let start = Instant::now();
            commands.send(path.display().to_string()).unwrap();
            let mut accepted = false;
            let mut sent = 0;
            loop {
                use windows::Win32::{
                    Foundation::{LPARAM, WPARAM},
                    UI::WindowsAndMessaging::{GetPropW, GetWindowTextW, PostMessageW, WM_CHAR},
                };
                let now = Instant::now();
                let writing = sent < 16;
                if writing {
                    let ch = ['中', '文', ' ', 's', 'S', ' ', '笔', '记'][(turn + sent) % 8];
                    unsafe {
                        PostMessageW(Some(edit), WM_CHAR, WPARAM(ch as usize), LPARAM(1)).unwrap();
                    }
                    text.push(ch);
                    sent += 1;
                }
                pump_messages();
                pumped += 1;
                let count = unsafe { GetWindowTextW(edit, &mut readback) } as usize;
                assert!(
                    readback[..count].iter().copied().eq(text.encode_utf16()),
                    "edit control lost input during shell activation, turn={turn} expected={} read={count}",
                    text.chars().count()
                );
                if writing {
                    input_delays.push(now.elapsed().as_micros());
                }
                if !accepted && let Ok(result) = completed.try_recv() {
                    result.unwrap();
                    accepts.push(start.elapsed().as_micros());
                    accepted = true;
                }
                if sent == 16
                    && accepted
                    && let Some(target) = group()
                    && unsafe {
                        GetPropW(HWND(target.handle as _), w!("MACDesktopTestReady")).0 as isize
                    } == target.handle
                {
                    samples.push(start.elapsed().as_micros());
                    shell::close_window(&target).unwrap();
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(6),
                    "test window not ready on attempt {turn}, accepted={accepted}"
                );
                thread::sleep(Duration::from_millis(4));
            }
            assert!(
                wait_until(|| group().is_none()),
                "test window did not close on attempt {turn}"
            );
        }
        drop(commands);
        worker.join().unwrap();
        assert!(pumped >= ROUNDS);
        assert_eq!(input_delays.len(), ROUNDS * 16);
        eprintln!(
            "shell_open_message_pumps={pumped} verified_chars={}",
            text.chars().count()
        );
        stress::stats("shortcut_submission", accepts);
        stress::stats("edit_during_shortcut", input_delays);
        stress::stats("shortcut_to_window", samples);
    });
}

#[test]
#[ignore = "real SC_MINIMIZE/SC_RESTORE fallback on a non-interactive Win32 desktop"]
fn isolated_stress_system_command_fallback() {
    use crate::native::stress;
    stress::isolated(|| {
        let target = TestWindow::new("custom_frame", r"C:\test\custom.exe".into());
        stress::disable_animation(target.hwnd);
        let mut stale = target.task.clone();
        stale.pid = stale.pid.wrapping_add(1);
        let mut times = Vec::new();
        for _ in 0..256 {
            let start = Instant::now();
            assert!(shell::window_state_command(&stale, true).is_err());
            shell::window_state_command(&target.task, true).unwrap();
            assert!(wait_until(|| iconic(&target.task)));
            assert!(!shell::can_minimize(&target.task));
            assert!(shell::window_state_command(&stale, false).is_err());
            shell::window_state_command(&target.task, false).unwrap();
            assert!(wait_until(|| shell::can_minimize(&target.task)));
            times.push(start.elapsed().as_micros());
        }
        println!("command_minimize_restore=256 stale_pid_rejected=512");
        stress::stats("system_command", times);
    });
}

#[test]
#[ignore = "Win32 Dock actions on their own non-interactive desktop"]
fn isolated_stress_dock_clicks() {
    use crate::native::stress;
    stress::isolated(|| {
        let target = TestWindow::new("first", r"C:\test\fixture.exe".into());
        let other = TestWindow::new("second", r"C:\test\second.exe".into());
        for window in [&target, &other] {
            stress::disable_animation(window.hwnd);
        }
        let group = std::slice::from_ref(&target.task);
        let mut times = Vec::new();
        let mut granted = 0;
        for _ in 0..300 {
            activate_on_test_thread(&target.task);
            let (selected, minimize) =
                window_action(group, &target.task, AppClick::Primary(active_window()));
            assert!(minimize);
            assert_eq!(selected, target.task);
            let start = Instant::now();
            shell::activate(&selected, minimize).unwrap();
            assert!(wait_until(|| iconic(&target.task)));
            let (selected, minimize) =
                window_action(group, &target.task, AppClick::Primary(active_window()));
            assert_eq!(selected, target.task);
            assert!(!minimize);
            // A non-input desktop may not acquire the user's foreground.
            granted += usize::from(shell::activate(&selected, minimize).is_ok());
            assert!(wait_until(|| !iconic(&target.task)));
            times.push(start.elapsed().as_micros());
            activate_on_test_thread(&other.task);
            let (selected, minimize) =
                window_action(group, &target.task, AppClick::Primary(active_window()));
            assert_eq!(selected, target.task);
            assert!(!minimize);
            granted += usize::from(shell::activate(&selected, minimize).is_ok());
            pump_messages();
            assert!(!iconic(&target.task) && !iconic(&other.task));
        }
        println!("dock_actions=900 restored=300 allowed_foreground={granted}/600");
        stress::stats("minimize_restore", times);
    });
}

#[test]
#[ignore = "real Win32 test; set MAC_DESKTOP_TEST_TOGGLE=1 and run with --ignored"]
fn primary_click_minimizes_and_restores_the_selected_native_window() {
    if std::env::var_os("MAC_DESKTOP_TEST_TOGGLE").as_deref() != Some(OsStr::new("1")) {
        return;
    }
    crate::native::stress::isolated(primary_click_roundtrip);
}
fn primary_click_roundtrip() {
    let target = TestWindow::new(
        "target",
        std::env::current_exe()
            .expect("test executable path")
            .to_string_lossy()
            .into_owned(),
    );
    let group = [target.task.clone()];
    let other = TestWindow::new("other", r"C:\MAC_DESKTOP_TEST_TOGGLE_OTHER.exe".into());
    activate_on_test_thread(&other.task);
    activate_on_test_thread(&target.task);

    let foreground_at_press = active_window();
    assert_eq!(foreground_at_press, target.task.handle);
    let (selected, minimize) =
        window_action(&group, &target.task, AppClick::Primary(foreground_at_press));
    assert_eq!(selected, target.task);
    assert!(minimize);
    shell::activate(&selected, true).expect("minimize test window");
    assert!(
        wait_until(|| iconic(&target.task)),
        "window should minimize"
    );

    let foreground_at_press = active_window();
    let (selected, minimize) =
        window_action(&group, &target.task, AppClick::Primary(foreground_at_press));
    assert_eq!(selected, target.task);
    assert!(!minimize);
    // Windows can reserve global foreground activation for the user's active process.
    let _ = shell::activate(&selected, false);
    assert!(
        wait_until(|| !iconic(&target.task)),
        "window should restore"
    );

    let (_, minimize) = window_action(&group, &target.task, AppClick::Open);
    assert!(!minimize, "Open must not minimize");
    let (_, minimize) = window_action(&group, &target.task, AppClick::Middle);
    assert!(!minimize, "Middle must not minimize");

    activate_on_test_thread(&other.task);
    let foreground_at_press = active_window();
    assert_eq!(foreground_at_press, other.task.handle);
    let (selected, minimize) =
        window_action(&group, &target.task, AppClick::Primary(foreground_at_press));
    assert_eq!(selected, target.task);
    assert!(!minimize, "a background app must not minimize");
    let _ = shell::activate(&selected, false);
    assert!(
        wait_until(|| !iconic(&target.task)),
        "window should remain restored"
    );
}
