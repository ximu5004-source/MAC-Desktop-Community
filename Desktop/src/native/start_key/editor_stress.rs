//! Combined workload: type mixed text in a second process while a file is
//! published and the editor is repeatedly maximized on a non-input desktop.
//! No SendInput or broadcast messages touch the interactive desktop.
use super::{OVERLAY, ROUTES, TAP, Tap, dispatch_shortcut};
use crate::native::{
    changes::{DirectoryWatch, Geometry},
    stress,
};
use std::{
    fs,
    time::{Duration, Instant, SystemTime},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{Input::KeyboardAndMouse::VK_PROCESSKEY, WindowsAndMessaging::*},
    },
    core::w,
};

pub(in crate::native) fn create_editor() -> Vec<HWND> {
    unsafe {
        let frame = CreateWindowExW(
            WS_EX_APPWINDOW,
            w!("STATIC"),
            w!("Fixture editor"),
            WS_OVERLAPPEDWINDOW,
            60,
            40,
            850,
            480,
            None,
            None,
            None,
            None,
        )
        .unwrap();
        stress::disable_animation(frame);
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(ES_AUTOHSCROLL as u32),
            10,
            10,
            650,
            38,
            Some(frame),
            None,
            None,
            None,
        )
        .unwrap();
        let _ = ShowWindow(frame, SW_SHOWNOACTIVATE);
        vec![frame]
    }
}

// WM_GETTEXT and WM_SETTEXT are marshalled by USER32. Never inspect any
// window except the EDIT child just created by our dedicated fixture process.
pub(in crate::native) fn editor_message(edit: HWND, message: u32, w: WPARAM, l: LPARAM) -> usize {
    let mut n = 0;
    assert_ne!(
        unsafe { SendMessageTimeoutW(edit, message, w, l, SMTO_ABORTIFHUNG, 1000, Some(&mut n)) }.0,
        0
    );
    n
}

#[test]
#[ignore = "cross-process geometry delivery latency on a non-input desktop"]
fn isolated_stress_external_geometry() {
    stress::external_windows(create_editor, |wait_for| unsafe {
        let tasks = wait_for(1);
        let frame = HWND(tasks[0].handle as _);
        let mut geometry = Geometry::listen();
        assert!(geometry.reliable());
        let mut times = Vec::new();
        let mut lost = 0;
        let mut repeats = 0;
        for round in 0..512 {
            let zoom = round % 2 == 0;
            let start = Instant::now();
            let _ = ShowWindowAsync(frame, if zoom { SW_MAXIMIZE } else { SW_RESTORE });
            while IsZoomed(frame).as_bool() != zoom {
                assert!(start.elapsed() < Duration::from_secs(2), "window stalled");
                std::thread::sleep(Duration::from_millis(1));
            }
            editor_message(frame, WM_NULL, WPARAM(0), LPARAM(0));
            loop {
                stress::pump();
                if geometry.take(&tasks) != 0 {
                    times.push(start.elapsed().as_micros());
                    break;
                }
                if start.elapsed() >= Duration::from_millis(360) {
                    let (events, changes) = geometry.take_counts();
                    println!("round={round} zoomed={zoom} events={events} changes={changes}");
                    lost += 1;
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            stress::pump();
            repeats += geometry.take(&tasks);
            geometry.take_counts();
            assert!(lost < 10, "missing too many window transitions");
        }
        stress::stats("external_event_delivery", times);
        assert_eq!((lost, repeats), (0, 0));
    });
}

#[test]
#[ignore = "combined cross-process editing, file notifications, and maximize stress on a private desktop"]
fn isolated_stress_editor_during_file_generation() {
    stress::external_windows(create_editor, |wait_for| unsafe {
        let tasks = wait_for(1);
        let frame = HWND(tasks[0].handle as _);
        let edit = FindWindowExW(Some(frame), None, w!("EDIT"), None).unwrap();
        let mut pid = 0;
        GetWindowThreadProcessId(edit, Some(&mut pid));
        assert_ne!(pid, 0);
        assert_eq!(pid, tasks[0].pid);
        assert_ne!(pid, std::process::id());
        let mut geometry = Geometry::listen();
        assert!(geometry.reliable());
        let stamp = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir =
            std::env::temp_dir().join(format!("mac-desktop-editor-{}-{stamp}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let watch = DirectoryWatch::open(&dir).expect("watch private output directory");
        let staging = dir.join("output.tmp");
        let output = dir.join("output.txt");
        let mut latency = Vec::new();
        let mut batches = 0;
        let mut frames = 0;
        let mut duplicate_frames = 0;
        let mut keys = 0;
        let mut dispatch_time = Vec::new();
        let mut event_times = Vec::new();
        OVERLAY.set(frame.0 as isize);
        TAP.set(Tap::default());
        ROUTES.set((true, true, true));
        for round in 0..128 {
            let before = frames;
            let mut first_change = None;
            let zoom = round % 2 == 0;
            let line = format!("保存  project  S {round} 生成文件，保留空格。  ").repeat(8);
            let text: Vec<_> = line.encode_utf16().collect();
            let mut readback = vec![0; text.len() + 1];
            assert_eq!(
                editor_message(
                    edit,
                    WM_SETTEXT,
                    WPARAM(0),
                    LPARAM(w!("").as_ptr() as isize)
                ),
                1
            );
            let _ = ShowWindowAsync(frame, if zoom { SW_MAXIMIZE } else { SW_RESTORE });
            let begin = Instant::now();
            for (i, &ch) in text.iter().enumerate() {
                if i == text.len() / 2 {
                    fs::write(&staging, line.as_bytes()).unwrap();
                    fs::rename(&staging, &output).unwrap();
                }
                let event = KBDLLHOOKSTRUCT {
                    vkCode: if ch > 127 {
                        VK_PROCESSKEY.0 as u32
                    } else {
                        (ch as u8).to_ascii_uppercase() as u32
                    },
                    ..Default::default()
                };
                let sent = Instant::now();
                for phase in [WM_KEYDOWN, WM_KEYUP] {
                    assert_eq!(
                        dispatch_shortcut(
                            HC_ACTION as i32,
                            WPARAM(phase as _),
                            LPARAM((&event as *const KBDLLHOOKSTRUCT) as isize),
                            || panic!("plain typing queried a modifier")
                        ),
                        LRESULT(0)
                    );
                    keys += 1;
                }
                dispatch_time.push(sent.elapsed().as_nanos());
                PostMessageW(Some(edit), WM_CHAR, WPARAM(ch as usize), LPARAM(1)).unwrap();
            }
            loop {
                stress::pump();
                frames += geometry.take(&tasks);
                if frames > before && first_change.is_none() {
                    first_change = Some(begin.elapsed());
                }
                let n = editor_message(
                    edit,
                    WM_GETTEXT,
                    WPARAM(readback.len()),
                    LPARAM(readback.as_mut_ptr() as isize),
                );
                if n == text.len() && IsZoomed(frame).as_bool() == zoom {
                    break;
                }
                assert!(
                    begin.elapsed() < Duration::from_secs(2),
                    "timeout at round {round} ({n}/{})",
                    text.len()
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            latency.push(begin.elapsed().as_micros());
            assert_eq!(&readback[..text.len()], &text);
            assert_eq!(fs::read_to_string(&output).unwrap(), line);
            fs::remove_file(&output).unwrap();
            batches += usize::from(watch.dirty().unwrap());
            let settled = Instant::now();
            loop {
                stress::pump();
                frames += geometry.take(&tasks);
                if frames != before || settled.elapsed() > Duration::from_millis(360) {
                    break;
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            let (notifications, actual) = geometry.take_counts();
            let micros = first_change.unwrap_or_else(|| begin.elapsed()).as_micros();
            event_times.push(micros);
            if actual != 1 || first_change.is_none() {
                println!(
                    "round={round} target_maximized={zoom} zoomed={} notifications={notifications} changes={actual} wait_us={micros}",
                    IsZoomed(frame).as_bool()
                );
            }
            duplicate_frames += geometry.take(&tasks);
        }
        drop(watch);
        fs::remove_dir(dir).unwrap();
        println!(
            "keyboard_events={keys} saved_files={batches} changes={frames} duplicate_frames={duplicate_frames}"
        );
        stress::stats("edit_and_save_roundtrip", latency);
        stress::stats("first_frame_change", event_times);
        dispatch_time.sort_unstable();
        println!(
            "key_pair p95_ns={} p99_ns={}",
            dispatch_time[dispatch_time.len() * 95 / 100],
            dispatch_time[dispatch_time.len() * 99 / 100]
        );
        assert_eq!(batches, 128);
        assert_eq!(frames, 128);
        assert_eq!(duplicate_frames, 0);
    });
}
