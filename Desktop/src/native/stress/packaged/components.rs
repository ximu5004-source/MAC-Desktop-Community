//! Real reopen, selection, navigation and cold API requests. All clients belong
//! to a throwaway copy of the package on the test host's private desktop.
mod caption;
mod capture;
use super::*;
use crate::shell::{SearchControl, request_at};
use serde_json::{Value, json};
use std::{
    fs,
    io::{BufRead, BufReader, Write},
    path::Path,
    process::{Child, Stdio},
    sync::mpsc,
};

fn wait(timeout: u64, mut test: impl FnMut() -> bool) -> bool {
    let started = Instant::now();
    while started.elapsed() < Duration::from_secs(timeout) {
        if test() {
            return true;
        }
        sleep(Duration::from_millis(40));
    }
    false
}

struct OwnedClient(Child);
impl Drop for OwnedClient {
    fn drop(&mut self) {
        if self.0.try_wait().ok().flatten().is_none() {
            let _ = self.0.kill();
        }
        let _ = self.0.wait();
    }
}

fn finished(child: &mut Child, timeout: u64) -> bool {
    wait(timeout, || child.try_wait().unwrap().is_some()) && child.wait().unwrap().success()
}

fn session(bin: &Path) -> Command {
    let mut cmd = Command::new(bin);
    cmd.current_dir(bin.parent().unwrap());
    cmd
}

fn client(cmd: &mut Command) {
    let mut process = OwnedClient(cmd.spawn().unwrap());
    assert!(finished(&mut process.0, 12), "request failed");
}

fn owned_by(h: HWND, pid: u32) -> bool {
    let mut id = 0;
    unsafe {
        GetWindowThreadProcessId(h, Some(&mut id));
    }
    id == pid
}

fn window_of(pid: u32, hidden: bool) -> HWND {
    let desktop = test_desktop().expect("worker desktop");
    let mut preview = Preview {
        pid,
        window: HWND::default(),
        allow_hidden: hidden,
    };
    let shown = wait(20, || {
        let _ = unsafe {
            EnumDesktopWindows(
                Some(desktop),
                Some(find),
                LPARAM((&raw mut preview) as isize),
            )
        };
        responsive(preview.window)
    });
    assert!(shown, "no responsive window for {pid}");
    let h = preview.window;
    assert!(owned_by(h, pid));
    if hidden {
        unsafe {
            SetWindowPos(
                h,
                Some(HWND_BOTTOM),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW | SWP_NOACTIVATE,
            )
            .unwrap();
        }
    }
    assert!(wait(4, || unsafe {
        IsWindowVisible(h).as_bool() && responsive(h)
    }));
    sleep(Duration::from_millis(650));
    h
}

fn reopen(pid: u32, h: HWND, cmd: &mut Command) {
    assert!(owned_by(h, pid));
    unsafe {
        let _ = ShowWindowAsync(h, SW_MINIMIZE);
    }
    assert!(wait(4, || unsafe { IsIconic(h).as_bool() }));
    let at = Instant::now();
    client(cmd);
    assert!(
        wait(6, || unsafe {
            owned_by(h, pid)
                && !IsIconic(h).as_bool()
                && IsWindowVisible(h).as_bool()
                && responsive(h)
        }),
        "reopen must restore the original window"
    );
    println!(
        "reopen original pid and hwnd restored in {} ms",
        at.elapsed().as_millis()
    );
}

// These folders are made on the test volume. Neither Explorer preferences
// nor the attributes of any existing files are touched.
fn hidden_fixtures(case: &Path) {
    use windows::{
        Win32::Storage::FileSystem::{
            FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_SYSTEM, SetFileAttributesW,
        },
        core::HSTRING,
    };
    for (name, flags) in [
        ("普通隐藏样本", FILE_ATTRIBUTE_HIDDEN),
        (
            "系统隐藏样本",
            FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_SYSTEM,
        ),
    ] {
        let path = case.join(name);
        fs::create_dir(&path).unwrap();
        unsafe { SetFileAttributesW(&HSTRING::from(path.as_os_str()), flags) }.unwrap();
    }
}

// Query what the actual Arke view can select rather than inspecting its settings alone.
fn verify_visibility(bin: &Path, case: &Path, hidden: bool, protected: bool) {
    let mut names = vec!["初稿.txt", "正式稿 02.txt", "图片"];
    if case.join("归档.zip").is_file() {
        names.push("归档.zip");
    }
    if hidden {
        names.push("普通隐藏样本");
    }
    if protected {
        names.push("系统隐藏样本");
    }
    let mut wanted: Vec<_> = names.into_iter().map(|n| case.join(n)).collect();
    wanted.sort();
    let request = |body: Value| {
        request_at(
            bin,
            &body,
            &SearchControl::default(),
            Duration::from_secs(10),
        )
    };
    let mut selection = Vec::new();
    let ok = wait(7, || {
        let Ok(r) = request(json!({"v":1,"cmd":"run","id":"select_all"})) else {
            return false;
        };
        assert!(r.get("error").is_none(), "select_all: {r}");
        let Ok(r) = request(json!({"v":1,"cmd":"state"})) else {
            return false;
        };
        let Some(pane) = r["windows"][0]["tabs"]
            .as_array()
            .and_then(|tabs| tabs.iter().find(|t| t["active"] == true))
            .and_then(|tab| tab["panes"].as_array())
            .and_then(|panes| panes.iter().find(|p| p["active"] == true))
        else {
            return false;
        };
        selection =
            serde_json::from_value::<Vec<std::path::PathBuf>>(pane["selection"].clone()).unwrap();
        selection.sort();
        selection == wanted
    });
    assert!(ok, "expected {wanted:?}, got {selection:?}");
    println!(
        "Arke visible={} hidden={hidden} protected={protected}",
        selection.len()
    );
}

fn files(dir: &Path, bin: &Path) {
    let data = dir.join("data");
    let case = dir.join("case");
    let targets = ["正式稿 02.txt", "初稿.txt"];
    fs::create_dir(&data).unwrap();
    fs::create_dir(&case).unwrap();
    fs::write(dir.join("portable.txt"), "").unwrap();
    fs::write(
        data.join("settings.json"),
        json!({
            "single_window":true, "tray_icon":false, "update_auto":false, "onboarding_done":true,
            "onboarding_offered":true, "language":"zh-CN", "show_hidden":false, "show_protected":true
        })
        .to_string(),
    )
    .unwrap();
    for name in targets {
        fs::write(case.join(name), "test").unwrap();
    }
    fs::create_dir(case.join("图片")).unwrap();
    hidden_fixtures(&case);
    let handle = |payload: Value| {
        request_at(
            bin,
            &payload,
            &SearchControl::default(),
            Duration::from_secs(12),
        )
    };
    let mut first = OwnedClient(session(bin).arg(&case).spawn().unwrap());
    let pid = first.0.id();
    let h = window_of(pid, false);
    let mut class = [0_u16; 96];
    let n = unsafe { GetClassNameW(h, &mut class) };
    assert_eq!(
        String::from_utf16_lossy(&class[..n as usize]),
        "MACDesktopFilesWindow",
        "expected the bundled file manager"
    );
    capture::save(h, &dir.join("arke.png"));
    for n in 0..4 {
        let target = case.join(targets[n % 2]);
        reopen(pid, h, session(bin).arg("--select").arg(&target));
        let expected = json!([&target]);
        let applied = wait(6, || {
            let Ok(reply) = handle(json!({"v":1,"cmd":"state"})) else {
                return false;
            };
            let Some(windows) = reply["windows"].as_array() else {
                return false;
            };
            if windows.len() != 1 {
                return false;
            }
            let hwnd = windows[0]["hwnd"]
                .as_str()
                .and_then(|v| usize::from_str_radix(v.trim_start_matches("0x"), 16).ok());
            let Some(active) = windows[0]["tabs"]
                .as_array()
                .and_then(|a| a.iter().find(|t| t["active"] == true))
            else {
                return false;
            };
            hwnd == Some(h.0 as usize)
                && active["panes"].as_array().is_some_and(|a| {
                    a.iter()
                        .any(|p| p["active"] == true && p["selection"] == expected)
                })
        });
        assert!(
            applied,
            "reopen round {n}: matching Arke selection was not applied"
        );
    }
    verify_visibility(bin, &case, false, false);
    let toggle_hidden = || {
        let r = handle(json!({"v":1,"cmd":"run","id":"toggle_hidden"})).unwrap();
        assert!(r.get("error").is_none(), "toggle_hidden: {r}");
    };
    toggle_hidden();
    verify_visibility(bin, &case, true, false);
    toggle_hidden();
    verify_visibility(bin, &case, false, false);
    let reply = handle(json!({"v":1,"cmd":"run","id":"open_settings"})).unwrap();
    assert!(reply.get("error").is_none());
    sleep(Duration::from_millis(750));
    capture::save(h, &dir.join("arke-settings.png"));
    client(session(bin).arg("--quit"));
    assert!(finished(&mut first.0, 10));
    println!("packaged_preview panel=--files restored=4 settings=true");

    let config = data.join("settings.json");
    let mut prefs: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    prefs["show_hidden"] = true.into();
    prefs["show_protected"] = true.into();
    fs::write(&config, prefs.to_string()).unwrap();
    let mut again = OwnedClient(session(bin).arg(&case).spawn().unwrap());
    let h = window_of(again.0.id(), false);
    verify_visibility(bin, &case, true, true);
    capture::save(h, &dir.join("arke-protected.png"));
    toggle_hidden();
    verify_visibility(bin, &case, false, false);
    toggle_hidden();
    verify_visibility(bin, &case, true, false);
    // Exercise real photo-wall fallbacks at two sizes. This process is a
    // portable copy on the worker desktop, and owns all of these sample files.
    let mut empty_zip = [0u8; 22];
    empty_zip[..4].copy_from_slice(b"PK\x05\x06");
    fs::write(case.join("归档.zip"), empty_zip).unwrap();
    toggle_hidden();
    verify_visibility(bin, &case, false, false);
    let reply = handle(json!({"v":1,"cmd":"run","id":"invert_selection"})).unwrap();
    assert!(reply.get("error").is_none(), "invert_selection: {reply}");
    for (size, filename) in [
        ("view_icons", "arke-wall.png"),
        ("view_icons_extra_large", "arke-wall-large.png"),
    ] {
        for id in [size, "view_photos"] {
            let reply = handle(json!({"v":1,"cmd":"run","id":id})).unwrap();
            assert!(reply.get("error").is_none(), "{id}: {reply}");
        }
        sleep(Duration::from_millis(1000));
        assert!(owned_by(h, again.0.id()) && responsive(h));
        capture::save(h, &dir.join(filename));
    }
    toggle_hidden();
    verify_visibility(bin, &case, true, false);
    // The integration channel queues commands. Wait for the coalesced
    // preference write before sending the test copy its quit command.
    assert!(wait(5, || {
        fs::read(&config)
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
            .is_some_and(|v| v["show_hidden"] == true && v["show_protected"] == false)
    }));
    client(session(bin).arg("--quit"));
    assert!(finished(&mut again.0, 10));
    let saved: Value = serde_json::from_slice(&fs::read(&config).unwrap()).unwrap();
    assert_eq!(saved["show_hidden"], true);
    assert_eq!(saved["show_protected"], false);
    println!("Arke protected folders actual attributes and restart verified");

    // Check a cold request in one known folder, not the user's search history.
    let result = handle(json!({
        "v":1,"cmd":"search","scope":"folder","path":case,"query":"初稿","limit":7
    }));
    client(session(bin).arg("--quit"));
    let reply = result.unwrap();
    assert_eq!(reply["hits"][0]["path"], json!(case.join(targets[1])));
    println!("cold search from stdin with UTF-8 returned the expected file");
}

fn activity(dir: &Path, bin: &Path) {
    let id = format!("dev.argus.taskmanager.test.desktop-{}", std::process::id());
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../Argus/tools/window-probe/fixtures/desktop.json");
    assert!(fixture.is_file());
    let make = || {
        let mut cmd = session(bin);
        cmd.args(["--test", "--identifier", &id, "--fixture"])
            .arg(&fixture)
            .args(["--stop-after", "80"])
            .env("ARGUS_TEST_DATA_ROOT", dir)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        cmd
    };
    let mut first = OwnedClient(
        make()
            .args(["--hidden", "--page", "processes"])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap(),
    );
    let (tx, rx) = mpsc::channel();
    let out = first.0.stdout.take().unwrap();
    std::thread::spawn(move || {
        for line in BufReader::new(out).lines().map_while(Result::ok) {
            if let Ok(result) = serde_json::from_str::<Value>(&line)
                && result["event"] == "ui-layout"
                && tx.send(result).is_err()
            {
                break;
            }
        }
    });
    let pid = first.0.id();
    let h = window_of(pid, true);
    let mut pipe = first.0.stdin.take().unwrap();
    let pages = [
        "performance",
        "settings",
        "startup",
        "components",
        "services",
        "network",
        "history",
        "processes",
    ];
    for page in pages {
        reopen(pid, h, make().args(["--page", page]));
        assert!(
            wait(6, || {
                writeln!(pipe, "{}", json!({"inspectLayout":page})).unwrap();
                rx.recv_timeout(Duration::from_millis(650))
                    .is_ok_and(|v| v["label"] == page && v["page"] == page)
            }),
            "Argus did not switch to {page}"
        );
        println!("argus --page {page} verified");
    }
    writeln!(pipe, "{}", json!({"exit":true})).unwrap();
    assert!(finished(&mut first.0, 8));
    println!("packaged_preview panel=--activity restored=8");
    caption::exercise(dir, bin);
}

pub(super) fn verify(exe: &Path, profile: &Path) {
    super::super::assert_worker_desktop();
    for (name, verify) in [
        ("arke.exe", files as fn(&Path, &Path)),
        ("argus.exe", activity),
    ] {
        let dir = profile.join(name.trim_end_matches(".exe"));
        fs::create_dir(&dir).expect("test folders must be fresh");
        let program = dir.join(name);
        fs::copy(exe.with_file_name(name), &program).unwrap();
        verify(&dir, &program);
    }
}
