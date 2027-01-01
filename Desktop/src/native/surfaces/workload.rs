//! Measure cross-window invalidations with a real GPUI board, bar and Dock
//! on each monitor. The child process and all surfaces run on a private
//! Win32 desktop. Do not install the shell, register AppBars or send input
//! to the interactive desktop.
mod file_drop;
mod fullscreen;
mod hover;
mod launch_drag;
mod quick_look;
use super::{Role, Surface};
use crate::native::{
    start_key::editor_stress::{create_editor, editor_message},
    stress,
};
use crate::{
    Assets, Cell, Desktop, Duration, Layout, Panel, PathBuf, config, diagnostics, fs, native,
    text_input,
};
use gpui::{
    AppContext, AsyncApp, EntityInputHandler, Focusable, WindowBackgroundAppearance, WindowBounds,
    WindowHandle, WindowOptions,
};
use std::time::Instant;
use windows::Win32::Graphics::Dwm::{DWMWA_TRANSITIONS_FORCEDISABLED, DwmSetWindowAttribute};
use windows::Win32::System::{
    Performance::{QueryPerformanceCounter, QueryPerformanceFrequency},
    StationsAndDesktops::SetThreadDesktop,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        UI::{
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

thread_local! {
    static DRAWS:Cell<[usize;8]> = const {Cell::new([0;8])};
    static EDITOR:Cell<[usize;7]> = const {Cell::new([0;7])};
    static CLICK:Cell<Option<(isize, u32, usize)>> = const {Cell::new(None)};
    static SAMPLES: [Cell<Batch>; DOCUMENT_BATCHES] =
        const { [const { Cell::new(Batch::EMPTY) }; DOCUMENT_BATCHES] };
    static DOCUMENT: Cell<isize> = const { Cell::new(0) };
}
const BATCHES: usize = 96;
const DOCUMENT_BATCHES: usize = 128;
const COUNTER: u32 = WM_APP + 258;
const BATCH_END: u32 = WM_APP + 259;
const READ_BATCH: u32 = WM_APP + 260;
const BATCH_BEGIN: u32 = WM_APP + 261;
const SET_DOCUMENT: u32 = WM_APP + 262;

#[derive(Clone, Copy)]
struct Batch {
    queued: usize,
    edit: usize,
    delivered: usize,
}

impl Batch {
    const EMPTY: Self = Self {
        queued: 0,
        edit: 0,
        delivered: 0,
    };
}

fn timestamp() -> usize {
    let mut tick = 0i64;
    unsafe { QueryPerformanceCounter(&mut tick) }.unwrap();
    tick as usize
}

unsafe extern "system" fn measure(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    edit: usize,
) -> LRESULT {
    let mut counters = EDITOR.get();
    match msg {
        fullscreen::PLACE if edit == 0 => return fullscreen::place_editor(h, w.0, l.0 != 0),
        COUNTER => return LRESULT(counters.get(w.0).copied().unwrap_or_default() as isize),
        SET_DOCUMENT if edit == 0 => {
            // Keep the original single-line fixture deterministic. Allow system
            // transitions for the document workload on this private frame only.
            let disabled = u32::from(w.0 == 0);
            let document = HWND(DOCUMENT.get() as _);
            unsafe {
                if DwmSetWindowAttribute(
                    h,
                    DWMWA_TRANSITIONS_FORCEDISABLED,
                    (&raw const disabled).cast(),
                    4,
                )
                .is_err()
                {
                    return LRESULT(0);
                }
                let _ = ShowWindow(document, if w.0 == 0 { SW_HIDE } else { SW_SHOWNOACTIVATE });
            }
            return LRESULT(document.0 as _);
        }
        BATCH_BEGIN if w.0 < DOCUMENT_BATCHES => {
            let queued = timestamp().saturating_sub(l.0 as usize);
            SAMPLES.with(|samples| {
                samples[w.0].set(Batch {
                    queued,
                    edit: counters[6],
                    delivered: 0,
                })
            });
            return LRESULT(0);
        }
        BATCH_END if w.0 < DOCUMENT_BATCHES => {
            let delivered = timestamp().saturating_sub(l.0 as usize);
            SAMPLES.with(|samples| {
                let start = samples[w.0].get();
                samples[w.0].set(Batch {
                    queued: start.queued,
                    edit: counters[6].saturating_sub(start.edit),
                    delivered,
                });
            });
            counters[5] += 1;
            EDITOR.set(counters);
            return LRESULT(0);
        }
        READ_BATCH if w.0 < DOCUMENT_BATCHES => {
            let batch = SAMPLES.with(|v| v[w.0].get());
            return LRESULT(match l.0 {
                0 => batch.delivered,
                1 => batch.queued,
                _ => batch.edit,
            } as isize);
        }
        // The fixture hosts an editor in a STATIC frame. Delegate title-bar
        // hit testing to Windows, like an ordinary overlapped application.
        WM_NCHITTEST if edit == 0 => return unsafe { DefWindowProcW(h, msg, w, l) },
        WM_PAINT if edit == 0 => counters[0] += 1,
        WM_SIZE if edit == 0 => counters[1] += 1,
        WM_WINDOWPOSCHANGED if edit == 0 => counters[2] += 1,
        WM_CHAR if edit == 1 => {
            let start = timestamp();
            let result = unsafe { DefSubclassProc(h, msg, w, l) };
            counters = EDITOR.get();
            counters[3] += 1;
            counters[6] += timestamp().saturating_sub(start);
            EDITOR.set(counters);
            return result;
        }
        WM_PAINT if edit == 1 => counters[4] += 1,
        _ => {}
    }
    EDITOR.set(counters);
    unsafe { DefSubclassProc(h, msg, w, l) }
}

fn tracked_editor() -> Vec<HWND> {
    let windows = create_editor();
    let frame = windows[0];
    file_drop::install(frame);
    unsafe {
        let edit = FindWindowExW(Some(frame), None, w!("EDIT"), None).unwrap();
        let document = CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("EDIT"),
            w!(""),
            WS_CHILD
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL | ES_WANTRETURN) as u32),
            10,
            56,
            760,
            340,
            Some(frame),
            None,
            None,
            None,
        )
        .unwrap();
        DOCUMENT.set(document.0 as _);
        assert!(SetWindowSubclass(frame, Some(measure), 42, 0).as_bool());
        assert!(SetWindowSubclass(edit, Some(measure), 42, 1).as_bool());
        assert!(SetWindowSubclass(document, Some(measure), 42, 1).as_bool());
    }
    windows
}
fn counters(frame: isize) -> [usize; 7] {
    std::array::from_fn(|i| editor_message(HWND(frame as _), COUNTER, WPARAM(i), LPARAM(0)))
}
pub(super) fn count(role: Role, primary: bool) {
    let mut n = DRAWS.get();
    n[role as usize + if primary { 0 } else { 4 }] += 1;
    DRAWS.set(n);
}
fn report(label: &str) -> [usize; 3] {
    let [
        board,
        menu,
        dock,
        island,
        other_board,
        other_menu,
        other_dock,
        other_island,
    ] = DRAWS.replace([0; 8]);
    println!(
        "views phase={label} board={board} menu={menu} dock={dock} other_board={other_board} other_menu={other_menu} other_dock={other_dock} island={island} other_island={other_island}"
    );
    [board + other_board, menu + other_menu, dock + other_dock]
}

#[test]
#[ignore = "measures native GPUI surfaces in a private desktop with a disposable profile"]
fn live_desktop_event_load() {
    let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").expect("fresh profile"));
    assert!(profile.is_absolute() && !profile.exists());
    stress::external_windows(tracked_editor, |wait_for| {
        let item = wait_for(1).pop().unwrap();
        let frame = HWND(item.handle as _);
        let edit = unsafe { FindWindowExW(Some(frame), None, w!("EDIT"), None) }.unwrap();
        assert_eq!(
            unsafe { GetWindowLongPtrW(edit, GWL_STYLE) } & ES_MULTILINE as isize,
            0
        );
        let mut pid = 0;
        unsafe { GetWindowThreadProcessId(edit, Some(&mut pid)) };
        assert_ne!(pid, 0);
        assert_ne!(pid, std::process::id());
        assert_eq!(pid, item.pid);
        let tray = crate::tray::live_status();
        println!("private_tray {tray}");
        assert!(tray.contains("main_ready=false overflow_ready=false"));
        let editor = edit.0 as isize;
        let quick_look_only = std::env::var_os("MAC_DESKTOP_QUICK_LOOK_ONLY").is_some();
        let typing_only = std::env::var_os("MAC_DESKTOP_TYPING_ONLY").is_some()
            || std::env::var_os("MAC_DESKTOP_UNFOCUSED_ONLY").is_some();
        let hover_only = std::env::var_os("MAC_DESKTOP_HOVER_ONLY").is_some();
        let launch_drag_only = std::env::var_os("MAC_DESKTOP_LAUNCH_DRAG_ONLY").is_some();
        let presentation_only = std::env::var_os("MAC_DESKTOP_PRESENTATION_ONLY").is_some();
        let fullscreen_only = std::env::var_os("MAC_DESKTOP_FULLSCREEN_ONLY").is_some();
        if launch_drag_only && let [screen] = crate::display::screens().as_slice() {
            stress::assert_worker_desktop();
            let mut extra = *screen;
            extra.primary = false;
            extra.width = screen.width.min(1920);
            extra.left = screen.left - extra.width;
            extra.top = screen.top + 64;
            extra.handle = -2;
            extra.device = [0; 32];
            for (slot, ch) in extra
                .device
                .iter_mut()
                .zip("Test adjacent screen".encode_utf16())
            {
                *slot = ch;
            }
            crate::display::EXTRA_SCREEN.set(extra).unwrap();
            println!(
                "display_fixture physical=1 simulated=1 left={} top={}",
                extra.left, extra.top
            );
        }
        let profile = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
        fs::create_dir(&profile).unwrap();
        assert!(config().starts_with(&profile));
        if !quick_look_only
            && !typing_only
            && !hover_only
            && !launch_drag_only
            && !fullscreen_only
            && !presentation_only
        {
            let plain = run_editor("bare_single", item.handle, editor, Input::Single);
            assert_eq!(plain.0, plain.1);
            let baseline = run_editor("bare", item.handle, editor, Input::Burst);
            assert_eq!(baseline.0, baseline.1);
            file_drop::run(frame);
            let bare = profile.join("bare");
            fs::create_dir(&bare).unwrap();
            let document = run_editor("bare_document", item.handle, editor, Input::Document(bare));
            assert_eq!(document.0, document.1);
        }
        let generated = profile.join("generated");
        fs::create_dir(&generated).unwrap();
        crate::shell::DESKTOP_FIXTURE.set(generated).unwrap();
        let layout = Layout {
            disable_global_shortcuts: true,
            keep_taskbar: true,
            mac_mode: true,
            dock_size: 45,
            ..Layout::default()
        };
        fs::write(config(), serde_json::to_vec(&layout).unwrap()).unwrap();
        let _session = diagnostics::start("preview");
        let (tx, rx) = std::sync::mpsc::channel();
        let (app, boot) = crate::startup::Startup::initialize();
        app.with_assets(Assets).run(move |cx| {
            text_input::bind_keys(cx);
            let bounds = cx.primary_display().unwrap().bounds();
            let handle = cx
                .open_window(
                    WindowOptions {
                        window_bounds: Some(WindowBounds::Windowed(bounds)),
                        window_background: WindowBackgroundAppearance::Transparent,
                        titlebar: None,
                        focus: false,
                        show: false,
                        inactive_frame_interval: None,
                        ..Default::default()
                    },
                    |w, cx| cx.new(|cx| Desktop::new(w, cx, false, Panel::Home, boot)),
                )
                .unwrap();
            let model = handle
                .update(cx, |d, _, cx| {
                    if !launch_drag_only {
                        d.events = super::super::watch_foreground(HWND(d.main_handle as _));
                    }
                    cx.entity()
                })
                .unwrap();
            assert!(super::create(&model, cx));
            crate::art::IconCache::verify_shared_requests(&cx.windows());
            let displays = model.read(cx).monitors.len();
            assert_eq!(
                cx.windows()
                    .into_iter()
                    .filter(|w| w.downcast::<Surface>().is_some())
                    .count(),
                displays * 4
            );
            println!("surfaces={} displays={displays}", displays * 4);
            cx.spawn(async move |cx| {
                let timer = cx.background_executor().clone();
                timer.timer(Duration::from_millis(3200)).await;
                assert_eq!(native::shortcut_state(), (0, false));
                report("setup");
                let counts = if quick_look_only {
                    quick_look::run(handle, cx).await;
                    None
                } else if presentation_only {
                    presentation(handle, cx).await;
                    None
                } else if typing_only {
                    if std::env::var_os("MAC_DESKTOP_UNFOCUSED_ONLY").is_some() {
                        hover::run(item.handle, displays, cx).await;
                        hover::transitions(handle, cx).await;
                    }
                    typing_isolation(handle, cx).await;
                    None
                } else if fullscreen_only {
                    fullscreen::run(handle, item.handle, cx).await;
                    None
                } else if launch_drag_only {
                    launch_drag::run(handle, cx).await;
                    None
                } else {
                    hover::run(item.handle, displays, cx).await;
                    hover::transitions(handle, cx).await;
                    if hover_only {
                        exercise_marquee(handle, cx).await;
                        hover::dock_glass(displays, cx).await;
                        None
                    } else {
                        Some(exercise(handle, item.handle, editor, cx).await)
                    }
                };
                let _ = tx.send((displays, counts));
                cx.update(|cx| cx.quit());
            })
            .detach();
        });
        let (screens, result) = rx.try_recv().expect("missing surface measurements");
        if let Some(result) = result {
            assert!(
                result.0 == result.1,
                "editor roundtrip mismatch first_at={:?}",
                result.0.iter().zip(&result.1).position(|(a, b)| a != b)
            );
        }
        assert!(screens >= 1);
    });
}

enum Input {
    Single,
    Burst,
    Document(PathBuf),
}

fn generated_path(dir: &std::path::Path, i: usize) -> PathBuf {
    dir.join(format!("文档生成 {i:03}.txt"))
}

// Post a marker before the first character to measure queueing separately
// from the time spent inside the EDIT window procedure. No synchronous reads
// of the samples run until the last batch has drained.
fn run_editor(
    label: &'static str,
    frame: isize,
    edit: isize,
    input: Input,
) -> (Vec<u16>, Vec<u16>) {
    std::thread::spawn(move || {
        unsafe { SetThreadDesktop(stress::test_desktop().unwrap()) }.unwrap();
        stress::assert_worker_desktop();
        drive_editor(label, frame, edit, input)
    })
    .join()
    .unwrap()
}

fn drive_editor(label: &str, frame: isize, edit: isize, input: Input) -> (Vec<u16>, Vec<u16>) {
    let frame_hwnd = HWND(frame as _);
    let document = matches!(input, Input::Document(_));
    let edit = if document {
        let raw = editor_message(frame_hwnd, SET_DOCUMENT, WPARAM(1), LPARAM(0));
        assert_ne!(raw, 0, "could not enable document fixture");
        let child = HWND(raw as _);
        assert_eq!(unsafe { GetParent(child) }.unwrap(), frame_hwnd);
        assert_ne!(
            unsafe { GetWindowLongPtrW(child, GWL_STYLE) } & ES_MULTILINE as isize,
            0
        );
        child
    } else {
        HWND(edit as _)
    };
    let mut pid = 0;
    let mut owner = 0;
    unsafe {
        GetWindowThreadProcessId(frame_hwnd, Some(&mut owner));
        GetWindowThreadProcessId(edit, Some(&mut pid));
    }
    assert_eq!(owner, pid);
    assert_ne!(pid, 0);
    assert_ne!(pid, std::process::id());
    assert_eq!(
        editor_message(
            edit,
            WM_SETTEXT,
            WPARAM(0),
            LPARAM(w!("").as_ptr() as isize)
        ),
        1
    );

    let batches = if document { DOCUMENT_BATCHES } else { BATCHES };
    let (tx, rx) = std::sync::mpsc::channel::<usize>();
    let writer = if let Input::Document(dir) = &input {
        let dir = dir.clone();
        assert!(dir.is_dir());
        Some(std::thread::spawn(move || {
            let mut completed = Vec::with_capacity(batches);
            for i in 0..batches {
                assert_eq!(rx.recv().unwrap(), i);
                let path = generated_path(&dir, i);
                let contents = format!("生成文件 {i}  project  S  中文输入\r\n").repeat(64);
                fs::write(&path, &contents).unwrap();
                assert_eq!(fs::read_to_string(&path).unwrap(), contents);
                completed.push(Instant::now());
            }
            completed
        }))
    } else {
        None
    };

    let mut hz = 0i64;
    unsafe { QueryPerformanceFrequency(&mut hz) }.unwrap();
    let micros = |v: usize| v as u128 * 1_000_000 / hz as u128;
    let mut transitions = Vec::new();
    let mut text = Vec::new();
    let mut posted = 0;
    let base = counters(frame);
    let start = Instant::now();
    for i in 0..batches {
        let batch = Instant::now();
        let line = match input {
            Input::Single => ["中", "S", " ", "文"][i % 4].to_owned(),
            Input::Burst => format!("保存  S {i} 文档 "),
            Input::Document(_) => format!("生成  project  S {i:03} 中文文档\r"),
        };
        if document {
            tx.send(i).unwrap();
        }
        let tick = LPARAM(timestamp() as isize);
        unsafe { PostMessageW(Some(edit), BATCH_BEGIN, WPARAM(i), tick) }.unwrap();
        for ch in line.encode_utf16() {
            text.push(ch);
            if ch == b'\r' as u16 {
                text.push(b'\n' as u16); // A multiline EDIT stores Return as CRLF.
            }
            posted += 1;
            unsafe { PostMessageW(Some(edit), WM_CHAR, WPARAM(ch as usize), LPARAM(1)) }.unwrap();
        }
        unsafe { PostMessageW(Some(edit), BATCH_END, WPARAM(i), tick) }.unwrap();
        if i % 8 == 0 {
            let maximize = i % 16 == 0;
            let action = if maximize { SW_MAXIMIZE } else { SW_RESTORE };
            unsafe {
                let _ = ShowWindowAsync(frame_hwnd, action);
            }
            while unsafe { IsZoomed(frame_hwnd) }.as_bool() != maximize
                || editor_message(frame_hwnd, COUNTER, WPARAM(1), LPARAM(0)) < base[1] + i / 8 + 1
            {
                assert!(
                    batch.elapsed() < Duration::from_secs(4),
                    "stalled {label} window"
                );
                std::thread::sleep(Duration::from_millis(1));
            }
            transitions.push(batch.elapsed().as_micros());
        }
        std::thread::sleep(Duration::from_millis(27).saturating_sub(batch.elapsed()));
    }
    let sent = start.elapsed();
    while editor_message(frame_hwnd, COUNTER, WPARAM(5), LPARAM(0)) - base[5] < batches {
        assert!(
            start.elapsed() - sent < Duration::from_secs(8),
            "editor queue stalled"
        );
        std::thread::sleep(Duration::from_millis(5));
    }
    let elapsed = start.elapsed();
    let done = counters(frame);
    let delta: [usize; 7] = std::array::from_fn(|i| done[i] - base[i]);
    let mut wire = Vec::new();
    let mut queue = Vec::new();
    let mut edit_time = Vec::new();
    let mut total_edit = 0;
    for i in 0..batches {
        let read = |field| editor_message(frame_hwnd, READ_BATCH, WPARAM(i), LPARAM(field));
        let delivered = read(0);
        let queued = read(1);
        let native = read(2);
        assert_ne!(delivered, 0);
        assert!(queued + native <= delivered);
        total_edit += native;
        wire.push(micros(delivered));
        queue.push(micros(queued));
        edit_time.push(micros(native));
    }
    assert_eq!(total_edit, delta[6]);
    stress::stats(&format!("{label}_batch_delivered"), wire);
    stress::stats(&format!("{label}_batch_queue"), queue);
    stress::stats(&format!("{label}_batch_native_edit"), edit_time);
    stress::stats(&format!("{label}_maximize_restore"), transitions);
    let mut stored = vec![0u16; text.len() + 1];
    let size = editor_message(
        edit,
        WM_GETTEXT,
        WPARAM(stored.len()),
        LPARAM(stored.as_mut_ptr() as isize),
    );
    stored.truncate(size);
    println!(
        "{label}_editor elapsed_ms={} drain_ms={} frame_paints={} sizes={} positions={} wm_char={} edit_paints={} native_edit_us={} expected={} received={}",
        elapsed.as_millis(),
        (elapsed - sent).as_millis(),
        delta[0],
        delta[1],
        delta[2],
        delta[3],
        delta[4],
        micros(delta[6]),
        text.len(),
        stored.len()
    );
    assert_eq!(delta[1], batches / 8);
    assert_eq!(delta[2], batches / 8);
    assert_eq!(delta[3], posted);
    assert_eq!(delta[5], batches);
    if let Some(writer) = writer {
        let completed = writer.join().unwrap();
        let concurrent = completed.iter().filter(|t| **t <= start + sent).count();
        assert!(concurrent > 0, "file writer missed the input run");
        assert_eq!(
            editor_message(frame_hwnd, SET_DOCUMENT, WPARAM(0), LPARAM(0)),
            edit.0 as usize
        );
        println!(
            "{label}_files_verified={batches} during_input={concurrent} system_transitions_allowed=true"
        );
    } else {
        assert_eq!(delta[3], text.len());
    }
    (text, stored)
}

async fn exercise(
    handle: WindowHandle<Desktop>,
    frame: isize,
    edit: isize,
    cx: &mut AsyncApp,
) -> (Vec<u16>, Vec<u16>) {
    let timer = cx.background_executor().clone();
    let delay = |ms| timer.timer(Duration::from_millis(ms));
    file_drop::run(HWND(frame as _));
    let owns = |d: &Desktop| d.tasks.iter().any(|t| t.handle == frame);
    let editor_in_inventory = handle.update(cx, |d, _, _| owns(d)).unwrap();
    println!("external_editor_tracked={editor_in_inventory}");
    assert!(
        editor_in_inventory,
        "activity must be observed on the correct desktop"
    );
    let (text, stored) = cx
        .background_spawn(async move {
            let single = run_editor("with_surfaces_single", frame, edit, Input::Single);
            assert_eq!(single.0, single.1);
            run_editor("with_surfaces", frame, edit, Input::Burst)
        })
        .await;
    delay(500).await;
    report("external_editor");
    // Repeat with Dock visibility fixed. None of these transitions changes
    // the task's identity or the contents of the Dock.
    handle
        .update(cx, |d, _, _| {
            assert!(!d.layout.auto_hide);
            d.layout.hide_when_maximized = Some(false);
        })
        .unwrap();
    delay(500).await;
    report("steady_setup");
    let plain = cx
        .background_spawn(async move { run_editor("fixed_visibility", frame, edit, Input::Single) })
        .await;
    assert_eq!(plain.0, plain.1);
    delay(480).await;
    let [boards, _, docks] = report("fixed_visibility");
    assert!(
        boards <= 5 && docks <= 5,
        "maximizing must not animate a fixed Dock"
    );
    exercise_titles(handle, frame, edit, cx).await;
    handle
        .update(cx, |d, _, _| {
            d.layout.hide_when_maximized = None;
        })
        .unwrap();
    let settled = counters(frame);
    handle
        .update(cx, |d, _, cx| {
            d.panel = Panel::Launch;
            unsafe {
                let _ = ShowWindow(HWND(d.main_handle as _), SW_SHOWNOACTIVATE);
            }
            cx.notify();
        })
        .unwrap();
    delay(650).await;
    let [boards, _, docks] = report("open");
    let screen_count = handle.update(cx, |d, _, _| d.monitors.len()).unwrap();
    assert!(
        boards <= 4 * screen_count && docks <= 4 * screen_count,
        "launch animation leaked"
    );
    let mut delays = Vec::new();
    for i in 0..90 {
        let begin = Instant::now();
        handle
            .update(cx, |d, w, cx| {
                d.input.update(cx, |input, cx| {
                    if i % 10 == 0 {
                        input.set_text("", cx);
                    }
                    input.replace_text_in_range(None, ["中", "S", " ", "文", "名"][i % 5], w, cx);
                });
            })
            .unwrap();
        delays.push(begin.elapsed().as_micros());
        delay(18).await;
    }
    stress::stats("launch_ime_edit", delays);
    delay(250).await;
    let [board, _, dock] = report("launch_typing");
    assert!(
        board <= 12 && dock <= 12,
        "typing should not repaint other windows"
    );
    let now = counters(frame);
    println!(
        "unchanged_editor_during_search frame_paints={} sizes={} positions={} chars={}",
        now[0] - settled[0],
        now[1] - settled[1],
        now[2] - settled[2],
        now[3] - settled[3]
    );
    handle
        .update(cx, |d, _, cx| {
            assert_eq!(d.query(cx), "中S 文名中S 文名");
            println!("launch_rendered_frames={}", d.launch.renders.len());
            assert!(d.launch_covers_desktop());
        })
        .unwrap();
    for panel in [
        Panel::Quick,
        Panel::Bluetooth,
        Panel::Audio,
        Panel::Network,
        Panel::PowerMenu,
        Panel::Widgets,
        Panel::Folder,
        Panel::Task,
        Panel::Island,
    ] {
        crate::workspace::OVERLAY_FRAMES.set(0);
        handle
            .update(cx, |d, window, cx| {
                d.panel = panel;
                if panel == Panel::Island {
                    d.original.island_duration = 210;
                    d.island.set_speed(210);
                    d.island.open();
                }
                d.clear(cx);
                window.refresh();
            })
            .unwrap();
        delay(430).await;
        let count = crate::workspace::OVERLAY_FRAMES.get();
        let reduced = cx.update(|cx| cx.reduce_motion());
        println!("overlay={panel:?} frames={count} reduced={reduced}");
        assert!(
            count >= 1 && (reduced || count >= 2),
            "missing animation {panel:?}"
        );
        let [board, _, dock] = report(&format!("enter_{panel:?}"));
        assert!(board <= 4 && dock <= 4, "{panel:?} animated other windows");
        if matches!(panel, Panel::Task | Panel::Folder) {
            for ch in "一二三 新文件 Test S 123 测试".chars() {
                handle
                    .update(cx, |d, w, cx| {
                        d.input.update(cx, |t, cx| {
                            t.replace_text_in_range(None, &ch.to_string(), w, cx)
                        });
                    })
                    .unwrap();
                delay(24).await;
            }
            let [board, _, dock] = report(&format!("edit_{panel:?}"));
            assert!(board <= 4 && dock <= 4, "{panel:?} typing leaked");
        }
    }
    crate::island::behavior_tests::check_file_transit(handle, cx);
    handle
        .update(cx, |d, _, cx| {
            d.panel = Panel::Home;
            d.island.dismiss();
            unsafe {
                let _ = ShowWindow(HWND(d.main_handle as _), SW_HIDE);
            }
            cx.notify();
        })
        .unwrap();
    delay(500).await;
    report("close");
    assert_eq!(now[1..4], settled[1..4]);
    use crate::settings_window;
    let input = handle
        .update(cx, |d, _, cx| {
            d.present_settings(cx);
            d.settings_input.clone()
        })
        .unwrap();
    delay(1200).await;
    let settings = cx
        .update(|cx| settings_window::handle(cx))
        .expect("settings window");
    report("open_settings");
    exercise_login_switch(settings, cx).await;
    settings_window::FRAMES.set(0);
    let mut edits = Vec::new();
    let terms = [
        "显示器",
        "鼠标",
        "键盘",
        "网络",
        "声音",
        "通知",
        "存储",
        "输入法",
    ];
    let mut n = 0;
    for term in terms.into_iter().cycle().take(40) {
        settings
            .update(cx, |_, _, cx| input.update(cx, |t, cx| t.set_text("", cx)))
            .unwrap();
        for ch in term.chars() {
            let begin = Instant::now();
            settings
                .update(cx, |_, w, cx| {
                    input.update(cx, |t, cx| {
                        t.replace_text_in_range(None, &ch.to_string(), w, cx)
                    })
                })
                .unwrap();
            edits.push(begin.elapsed().as_micros());
            n += 1;
            delay(18).await;
        }
        assert!(cx.update(|cx| input.read(cx).text() == term));
    }
    stress::stats("settings_field_edit", edits);
    delay(500).await;
    println!(
        "settings_field_edits={n} frames={}",
        settings_window::FRAMES.get()
    );
    let [board, _, dock] = report("settings_typing");
    assert!(settings_window::FRAMES.get() >= 20);
    assert!(board <= 12 && dock <= 12);
    use crate::Page;
    settings_window::FRAMES.set(0);
    let mut times = Vec::new();
    for page in [
        Page::Display,
        Page::Input,
        Page::Sound,
        Page::Desktop,
        Page::Appearance,
        Page::Power,
        Page::Apps,
        Page::General,
    ]
    .into_iter()
    .cycle()
    .take(32)
    {
        let start = Instant::now();
        handle
            .update(cx, |d, _, cx| {
                d.select_page(page, cx);
                assert_eq!(d.visible_settings_page(cx), Some(page));
                assert!(d.settings_input.read(cx).text().is_empty());
            })
            .unwrap();
        times.push(start.elapsed().as_micros());
        delay(90).await;
    }
    stress::stats("settings_page_select", times);
    delay(600).await;
    println!("settings_page_frames={}", settings_window::FRAMES.get());
    let [board, _, dock] = report("settings_pages");
    assert!(board <= 12 && dock <= 12);
    assert!(settings_window::FRAMES.get() >= 24);
    handle
        .update(cx, |d, _, cx| {
            d.restore_search(Page::General, "显示器".into(), cx);
            let result = d.visible_settings_page(cx);
            assert_eq!(result, Page::search_page("显示器"));
            assert_ne!(result, Some(Page::General));
            d.select_page(Page::Input, cx);
            d.navigate_settings(false, cx);
            assert_eq!(d.visible_settings_page(cx), result);
            assert!(d.settings_input.read(cx).text() == "显示器");
            d.navigate_settings(true, cx);
            assert_eq!(d.visible_settings_page(cx), Some(Page::Input));
            d.navigate_settings(false, cx);
            d.clear_settings_search(cx);
            assert_eq!(d.visible_settings_page(cx), Some(Page::General));
            assert!(d.settings_input.read(cx).text().is_empty());
            d.restore_search(Page::General, "显示器".into(), cx);
            d.settings_input
                .update(cx, |_, cx| cx.emit(crate::InputEvent::Cancel));
        })
        .unwrap();
    let devices = handle
        .update(cx, |d, _, cx| {
            assert_eq!(d.visible_settings_page(cx), Some(Page::General));
            assert!(d.settings_input.read(cx).text().is_empty());
            d.select_page(Page::Display, cx);
            d.monitors
                .iter()
                .filter_map(|m| crate::display::Mode::active(m.screen.device))
                .collect::<Vec<_>>()
        })
        .unwrap();
    assert!(!devices.is_empty());
    let mut switches = Vec::new();
    for mode in devices.iter().cycle().take(16) {
        let begin = Instant::now();
        handle
            .update(cx, |d, _, cx| {
                d.select_monitor(mode.device, cx);
                assert_eq!(d.chosen, Some(*mode));
                assert!(d.modes.iter().all(|m| m.device == mode.device));
            })
            .unwrap();
        switches.push(begin.elapsed().as_micros());
        delay(12).await;
    }
    stress::stats("settings_choose_screen", switches);
    // Only select a proposed orientation in memory. No display changes.
    let selected = devices[15 % devices.len()];
    let rotated = selected.rotated((selected.orientation + 1) % 4);
    handle
        .update(cx, |d, _, cx| {
            d.choose_mode(rotated);
            cx.emit(crate::Redraw::Settings);
        })
        .unwrap();
    let expected = cx.background_spawn(async move { rotated.options() }).await;
    let wait = Instant::now();
    loop {
        delay(100).await;
        if handle
            .update(cx, |d, _, _| {
                assert_eq!(d.chosen, Some(rotated));
                d.modes == expected || (expected.is_empty() && d.modes == [rotated])
            })
            .unwrap()
        {
            break;
        }
        assert!(wait.elapsed() < Duration::from_secs(4), "late monitor list");
    }
    assert_eq!(
        crate::display::Mode::active(selected.device),
        Some(selected)
    );
    handle
        .update(cx, |d, _, cx| {
            d.choose_mode(selected);
            d.verify_display_targets();
            assert!(
                d.modes
                    .iter()
                    .all(|m| m.device == selected.device && m.orientation == selected.orientation)
            );
            d.select_page(Page::General, cx);
        })
        .unwrap();
    println!(
        "settings_navigation=passed switches=16 display_list={} actual_mode_unchanged=true",
        expected.len()
    );
    report("settings_screens");
    settings.update(cx, |_, w, _| w.remove_window()).unwrap();
    exercise_files(handle, cx).await;
    exercise_marquee(handle, cx).await;
    let final_editor = counters(frame);
    crate::controls::exercise_sliders(cx).await;
    assert_eq!(counters(frame)[1..4], final_editor[1..4]);
    assert_eq!(final_editor[1..4], settled[1..4]);
    exercise_dock(handle, frame, cx).await;
    handle
        .update(cx, |d, _, _| d.layout.hide_when_maximized = None)
        .unwrap();
    let dir = crate::shell::DESKTOP_FIXTURE.get().unwrap().clone();
    assert_eq!(dir, crate::shell::desktop_path());
    assert_eq!(dir.parent(), config().parent());
    let target = dir.clone();
    report("document_setup");
    let document = cx
        .background_spawn(async move {
            run_editor(
                "with_surfaces_document",
                frame,
                edit,
                Input::Document(target),
            )
        })
        .await;
    assert_eq!(document.0, document.1);
    let wait = Instant::now();
    loop {
        let seen = handle
            .update(cx, |d, _, _| {
                let paths: std::collections::HashSet<_> = d
                    .files
                    .items
                    .iter()
                    .map(|e| std::path::Path::new(&e.path))
                    .collect();
                (0..DOCUMENT_BATCHES)
                    .filter(|&i| paths.contains(generated_path(&dir, i).as_path()))
                    .count()
            })
            .unwrap();
        if seen == DOCUMENT_BATCHES {
            break;
        }
        assert!(
            wait.elapsed() < Duration::from_secs(5),
            "document files seen={seen}"
        );
        delay(50).await;
    }
    println!("document_files_seen={DOCUMENT_BATCHES}");
    report("document");
    (text, stored)
}

// Simulate a document generator publishing progress and shell events while the
// user types. Target only the editor owned by this private desktop.
async fn exercise_titles(
    handle: WindowHandle<Desktop>,
    frame: isize,
    edit: isize,
    cx: &mut AsyncApp,
) {
    use windows::core::HSTRING;
    let timer = cx.background_executor().clone();
    let before = counters(frame);
    let mut observed = std::collections::HashSet::new();
    for i in 0..120 {
        let title = HSTRING::from(format!("Document build {i}"));
        editor_message(
            HWND(frame as _),
            WM_SETTEXT,
            WPARAM(0),
            LPARAM(title.as_ptr() as isize),
        );
        let ch = [' ', 'S', '新', '文'][i % 4];
        unsafe {
            PostMessageW(
                Some(HWND(edit as _)),
                WM_CHAR,
                WPARAM(ch as usize),
                LPARAM(1),
            )
        }
        .unwrap();
        handle
            .update(cx, |d, _, _| {
                native::tasks_changed();
                if let Some(t) = d.tasks.iter().find(|t| t.handle == frame) {
                    observed.insert(t.title.clone());
                }
            })
            .unwrap();
        timer.timer(Duration::from_millis(16)).await;
    }
    timer.timer(Duration::from_millis(420)).await;
    let last = handle
        .update(cx, |d, _, _| {
            d.tasks
                .iter()
                .find(|t| t.handle == frame)
                .unwrap()
                .title
                .clone()
        })
        .unwrap();
    let after = counters(frame);
    let [boards, _, docks] = report("title_changes");
    println!(
        "editor_titles=120 distinct_reads={} chars={} position_changes={} sizes={} last_seen={}",
        observed.len(),
        after[3] - before[3],
        after[2] - before[2],
        after[1] - before[1],
        last == "Document build 119"
    );
    assert!(observed.len() > 5);
    assert_eq!(last, "Document build 119");
    assert_eq!(after[3] - before[3], 120);
    assert_eq!(before[1..3], after[1..3]);
    assert!(
        boards <= 5 && docks <= 5,
        "title changes invalidated unrelated surfaces"
    );
}
async fn exercise_login_switch(
    settings: WindowHandle<crate::settings_window::SettingsWindow>,
    cx: &mut AsyncApp,
) {
    use crate::settings_data::login::{self, State};
    use gpui::MouseButton;
    let timer = cx.background_executor().clone();
    assert_eq!(login::read().unwrap(), State::Off);
    for expected in [State::On, State::Off] {
        let position = crate::controls::LOGIN_BUTTON
            .get()
            .expect("General page login switch");
        settings
            .update(cx, |_, w, cx| {
                crate::test_input::press(w, cx, position, MouseButton::Left, true)
            })
            .unwrap();
        timer.timer(Duration::from_millis(260)).await;
        assert_eq!(login::read().unwrap(), expected);
    }
    println!("login_switch actual_clicks=2 isolated_registry=true");
}

async fn exercise_files(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    const FILES: usize = 128;
    let timer = cx.background_executor().clone();
    let dir = crate::shell::DESKTOP_FIXTURE.get().unwrap().clone();
    assert_eq!(dir, crate::shell::desktop_path());
    assert_eq!(dir.parent(), config().parent());
    handle
        .update(cx, |d, _, cx| {
            d.layout.stacked = false;
            cx.notify();
        })
        .unwrap();
    timer.timer(Duration::from_millis(700)).await;
    report("files_setup");
    let target = dir.clone();
    cx.background_spawn(async move {
        for n in 0..FILES {
            let path = target.join(format!("项目输出 {n:03} 含空格的文件名.txt"));
            fs::write(path, format!("fixture {n}")).unwrap();
            if (n + 1) % 8 == 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
        }
    })
    .await;
    let start = Instant::now();
    loop {
        let found = handle
            .update(cx, |d, _, _| {
                d.files
                    .items
                    .iter()
                    .filter(|e| std::path::Path::new(&e.path).parent() == Some(dir.as_path()))
                    .count()
            })
            .unwrap();
        if found == FILES {
            break;
        }
        assert!(
            start.elapsed() < Duration::from_secs(4),
            "missing desktop entries found={found}"
        );
        timer.timer(Duration::from_millis(50)).await;
    }
    timer.timer(Duration::from_millis(850)).await;
    println!("generated_files={FILES}");
    let [board, _, dock, _, others, _, other_dock, _] = DRAWS.get();
    report("file_watch");
    assert!(
        board >= 2 && dock <= 4 && others <= 4 && other_dock <= 4,
        "file updates redrew unrelated windows"
    );
}

// A missed hit must never turn into ShellExecute, a tray callback or an
// activation of some other application during a stress run.
pub(crate) fn check_dock_route(action: &crate::Action) {
    if let Some((hwnd, pid, n)) = CLICK.get() {
        assert!(
            matches!(action, crate::Action::Task(t, false)
            if t.handle == hwnd && t.pid == pid),
            "unexpected dock route at press {n}"
        );
        CLICK.set(Some((hwnd, pid, n + 1)));
    }
}

// Dispatch only to the GPUI window in the private desktop. In particular, the
// real pointer need not be on the monitor whose Dock receives the press.
fn dock_press(
    dock: gpui::AnyWindowHandle,
    [x, y]: [f32; 2],
    button: gpui::MouseButton,
    cx: &mut AsyncApp,
) {
    let position = gpui::point(gpui::px(x), gpui::px(y));
    dock.update(cx, |_, w, cx| {
        crate::test_input::press(w, cx, position, button, true)
    })
    .unwrap();
}

async fn exercise_dock(handle: WindowHandle<Desktop>, frame: isize, cx: &mut AsyncApp) {
    use gpui::MouseButton;
    let timer = cx.background_executor().clone();
    let delay = |ms| timer.timer(Duration::from_millis(ms));
    let docks = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|h| {
                let s = h.downcast::<Surface>()?.read(cx).ok()?;
                (s.role == Role::Dock).then_some((h, s.raw, s.screen))
            })
            .collect::<Vec<_>>()
    });
    assert!(!docks.is_empty());
    let (path, pid) = handle
        .update(cx, |d, _, _| {
            let t = d
                .tasks
                .iter()
                .find(|t| t.handle == frame)
                .expect("tracked editor");
            (t.path.clone(), t.pid)
        })
        .unwrap();
    let hwnd = HWND(frame as _);
    let identity = || {
        let mut current = 0;
        unsafe { GetWindowThreadProcessId(hwnd, Some(&mut current)) };
        assert_eq!(current, pid);
        assert_ne!(current, std::process::id());
    };
    identity();
    CLICK.set(Some((frame, pid, 0)));
    const PRESSES: usize = 24;
    for pinned in [true, false] {
        handle
            .update(cx, |d, _, cx| {
                d.layout.pinned = if pinned { vec![path.clone()] } else { vec![] };
                if !pinned {
                    // Also exercise an unrelated, still visible status message.
                    d.status = Some(("测试提示".into(), Instant::now()));
                }
                d.layout.magnify = false;
                d.layout.auto_hide = false;
                d.layout.hide_when_maximized = Some(false);
                cx.emit(crate::Redraw::Dock(None));
            })
            .unwrap();
        delay(560).await;
        let mut elapsed = Vec::new();
        report("dock_setup");
        for n in 0..PRESSES {
            let (dock, raw, _) = docks[n % docks.len()];
            identity();
            assert!(!unsafe { IsIconic(hwnd).as_bool() });
            assert!(unsafe { ShowWindowAsync(hwnd, SW_MINIMIZE) }.as_bool());
            let start = Instant::now();
            while !unsafe { IsIconic(hwnd).as_bool() } {
                assert!(
                    start.elapsed() < Duration::from_secs(2),
                    "fixture did not minimize"
                );
                delay(2).await;
            }
            let [x, y] = loop {
                if let Some(point) = handle
                    .update(cx, |d, _, _| {
                        d.use_dock(raw);
                        assert!(d.motion.launch.is_none(), "warm app bounced");
                        d.dock_test_point(frame, &path)
                    })
                    .unwrap()
                {
                    break point;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(3),
                    "missing icon pinned={pinned} press={n}"
                );
                delay(10).await;
            };
            let before = CLICK.get().unwrap().2;
            let click = Instant::now();
            dock_press(dock, [x, y], MouseButton::Left, cx);
            while CLICK.get().unwrap().2 == before
                || unsafe { IsIconic(hwnd).as_bool() || !IsWindowVisible(hwnd).as_bool() }
            {
                assert!(
                    click.elapsed() < Duration::from_secs(2),
                    "restore timed out pinned={pinned} press={n} routed={}",
                    CLICK.get().unwrap().2 - before
                );
                delay(2).await;
            }
            elapsed.push(click.elapsed().as_micros());
            identity();
            assert_eq!(CLICK.get().unwrap().2, before + 1);
            delay(48).await;
        }
        stress::stats(
            if pinned {
                "dock_pinned_restore"
            } else {
                "dock_running_restore"
            },
            elapsed,
        );
        let [boards, _, _] = report("dock_restore");
        assert!(boards <= 6, "restoring the editor invalidated the desktop");
    }
    delay(250).await;
    identity();
    exercise_dock_menus(handle, frame, &path, &docks, cx).await;
    assert_eq!(CLICK.take(), Some((frame, pid, PRESSES * 2)));
    println!(
        "dock_restore={} displays={} same_hwnd=true same_pid=true",
        PRESSES * 2,
        docks.len()
    );
}

async fn exercise_dock_menus(
    handle: WindowHandle<Desktop>,
    frame: isize,
    path: &str,
    docks: &[(gpui::AnyWindowHandle, isize, crate::display::Screen)],
    cx: &mut AsyncApp,
) {
    use crate::{Action, native::popover};
    use windows::Win32::Foundation::RECT;

    #[derive(Clone, Copy, Debug)]
    enum Target {
        Plate,
        App,
        Trash,
    }
    let timer = cx.background_executor().clone();
    let mut presses = 0;
    // Alternate monitors for each target, retaining the previous popup target
    // until the next real GPUI mouse listener selects its own monitor.
    for target in [Target::Plate, Target::App, Target::Trash] {
        for &(dock, raw, screen) in docks {
            let point = handle
                .update(cx, |d, _, _| {
                    assert!(d.menu.is_none());
                    d.use_dock(raw);
                    let areas = &d.motion.hit_areas;
                    match target {
                        Target::Plate => {
                            let [l, t, r, _] = areas[0];
                            let point = [(l + r) * 0.5, t + 3.];
                            assert!(d.motion.menu_anchor(point[0], point[1]).is_none());
                            point
                        }
                        Target::App => d.dock_test_point(frame, path).expect("editor icon"),
                        Target::Trash => {
                            let &[l, t, r, b] = areas.last().expect("trash icon");
                            [(l + r) * 0.5, (t + b) * 0.5]
                        }
                    }
                })
                .unwrap();
            dock_press(dock, point, gpui::MouseButton::Right, cx);
            timer.timer(Duration::from_millis(48)).await;
            handle
                .update(cx, |d, w, cx| {
                    let menu = d.menu.as_ref().expect("right-click must open a menu");
                    assert_eq!(popover::current(), Some(screen), "target={target:?}");
                    let matched = menu.items.iter().any(|(_, a)| match target {
                        Target::Plate => matches!(a, Action::Panel(Panel::Settings)),
                        Target::App => matches!(a, Action::DockApp(_, p) if p == path),
                        Target::Trash => matches!(a, Action::EmptyBin),
                    });
                    assert!(matched, "wrong menu for {target:?} on {screen:?}");
                    let h = HWND(d.main_handle as _);
                    // The fixture skips the shell subclass that handles REVEAL.
                    popover::reveal(h, None);
                    let mut r = RECT::default();
                    unsafe { GetWindowRect(h, &mut r) }.unwrap();
                    assert!(unsafe { IsWindowVisible(h) }.as_bool());
                    assert_eq!(
                        (r.left, r.top, r.right - r.left, r.bottom - r.top),
                        (screen.left, screen.top, screen.width, screen.height),
                        "overlay for {target:?}"
                    );
                    assert!((menu.pos[0] + 121. - point[0]).abs() < 2.);
                    d.back(w, cx);
                    assert!(d.menu.is_none());
                })
                .unwrap();
            presses += 1;
            timer.timer(Duration::from_millis(48)).await;
        }
    }
    println!(
        "dock_context_menus={presses} displays={} plate=true app=true trash=true",
        docks.len()
    );
}

// Exercise the registered GPUI mouse listeners, without changing the system
// pointer or posting any input to the foreground desktop.
async fn exercise_marquee(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    use gpui::{
        MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, PlatformInput, point, px,
    };
    let timer = cx.background_executor().clone();
    let board = cx
        .update(|cx| {
            cx.windows().into_iter().find(|h| {
                h.downcast::<Surface>().is_some()
                    && h.read::<Surface, _, _>(cx, |s, cx| {
                        let s = s.read(cx);
                        s.screen.primary && s.role == Role::Board
                    })
                    .unwrap_or(false)
            })
        })
        .expect("primary board");
    handle
        .update(cx, |d, _, cx| {
            d.layout.stacked = false;
            d.files.items = (0..4)
                .map(|i| crate::Entry {
                    name: format!("测试文件夹 {i}"),
                    path: format!("::marquee-{i}"),
                })
                .collect();
            d.files.directories = d.files.items.iter().map(|e| e.path.clone()).collect();
            cx.notify();
        })
        .unwrap();
    timer.timer(Duration::from_millis(600)).await;
    report("marquee_setup");
    hover::icon(board, handle, cx).await;
    let width = board
        .update(cx, |_, w, _| f32::from(w.viewport_size().width))
        .unwrap();
    let start = point(px(width - 188.), px(55.));
    let end = point(px(width - 28.), px(270.));
    let dispatch = |event, cx: &mut AsyncApp| {
        board
            .update(cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap()
    };
    dispatch(
        PlatformInput::MouseMove(MouseMoveEvent {
            position: start,
            ..Default::default()
        }),
        cx,
    );
    dispatch(
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    let mut moves = Vec::new();
    for i in 1..=768 {
        let begin = Instant::now();
        let position = start + (end - start) * (i as f32 / 768.);
        dispatch(
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        moves.push(begin.elapsed().as_micros());
        if i % 8 == 0 {
            timer.timer(Duration::from_millis(9)).await;
        }
    }
    stress::stats("marquee_dispatch", moves);
    dispatch(
        PlatformInput::MouseUp(MouseUpEvent {
            position: end,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    timer.timer(Duration::from_millis(350)).await;
    let selected = handle
        .update(cx, |d, _, _| d.selection.selected.clone())
        .unwrap();
    println!("marquee_selected={} width={width}", selected.len());
    let [draws, _, dock, _, others, _, other_dock, _] = DRAWS.get();
    report("marquee");
    assert!(
        draws > 24 && dock <= 6 && others <= 6 && other_dock <= 6,
        "marquee invalidated unrelated windows"
    );
    assert_eq!(selected.len(), 3);
    assert!((0..3).all(|i| selected.contains(&format!("::marquee-{i}"))));
}

/// Probe each part of an edit separately, so a regression identifies whether
/// the fan-out came from native refresh, a field, a listener or the search.
async fn typing_isolation(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    let clock = cx.background_executor().clone();
    let wait = |ms| clock.timer(Duration::from_millis(ms));
    handle
        .update(cx, |d, w, cx| {
            if std::env::var_os("MAC_DESKTOP_UNFOCUSED_ONLY").is_some() {
                d.panel = Panel::Launch;
                unsafe {
                    let _ = ShowWindow(HWND(d.main_handle as _), SW_SHOWNOACTIVATE);
                }
                cx.notify();
            } else {
                d.show(Panel::Launch, w, cx);
            }
            println!(
                "focus overlay={} input={} preview={}",
                d.main_handle,
                d.input.focus_handle(cx).is_focused(w),
                d.preview
            );
        })
        .unwrap();
    wait(850).await;
    report("typing_setup");
    let mut total = [0; 3];
    for mode in ["noop", "window", "field", "change", "edit", "compose"] {
        // Paint another surface last. This catches callbacks that accidentally
        // follow the most recent reader of the shared Desktop model.
        if matches!(mode, "change" | "edit" | "compose") {
            handle.update(cx, |d, _, cx| d.refresh_board(cx)).unwrap();
            wait(130).await;
            report("force_board_last");
        }
        crate::workspace::OVERLAY_FRAMES.set(0);
        for i in 0..14 {
            handle
                .update(cx, |d, w, cx| match mode {
                    "window" => w.refresh(),
                    "field" => d.input.update(cx, |_, cx| cx.notify()),
                    "change" => d
                        .input
                        .update(cx, |_, cx| cx.emit(crate::InputEvent::Changed)),
                    "edit" => d.input.update(cx, |field, cx| {
                        field.replace_text_in_range(None, ["测", " ", "S", "试"][i % 4], w, cx)
                    }),
                    "compose" => d.input.update(cx, |field, cx| {
                        if i % 2 == 0 {
                            field.replace_and_mark_text_in_range(None, "cheng", Some(5..5), w, cx);
                        } else {
                            field.replace_text_in_range(None, "程", w, cx);
                        }
                    }),
                    _ => {}
                })
                .unwrap();
            wait(32).await;
        }
        wait(140).await;
        let views = report(mode);
        if mode == "change" {
            assert!(
                crate::workspace::OVERLAY_FRAMES.get() > 0,
                "overlay never received its own redraw"
            );
        }
        println!(
            "mode={mode} overlay_frames={}",
            crate::workspace::OVERLAY_FRAMES.get()
        );
        for i in 0..3 {
            total[i] += views[i];
        }
    }
    handle
        .update(cx, |d, _, cx| {
            assert_eq!(d.query(cx), "测 S试测 S试测 S试测 程程程程程程程")
        })
        .unwrap();
    assert!(
        total[0] <= 6 && total[2] <= 6,
        "typing leaked into unrelated windows: {total:?}"
    );
}

/// Trigger the actual switches and read the file back, including reversing
/// each choice. Neither user settings nor the real pointer are changed.
async fn presentation(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    use crate::controls::{
        FOCUS_SETTINGS, MESSAGE_SETTINGS, MOTION_SETTINGS, Page, SECONDS_SETTINGS, WIDGETS_SETTINGS,
    };
    use gpui::MouseButton;
    let timer = cx.background_executor().clone();
    let wait = |ms| timer.timer(Duration::from_millis(ms));
    handle
        .update(cx, |d, _, cx| d.present_settings(cx))
        .unwrap();
    wait(950).await;
    let settings = cx.update(|cx| crate::settings_window::handle(cx)).unwrap();
    #[cfg(feature = "visual-tests")]
    {
        desktop_kit::test_host::zoom_cycle(settings.into(), cx, "Settings", |w| {
            w.render_to_image().unwrap()
        })
        .await;
        if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
            handle.update(cx, |d, _, _| d.check_system_tiles()).unwrap();
            let dock = cx
                .update(|cx| {
                    cx.windows()
                        .into_iter()
                        .filter_map(|h| h.downcast::<Surface>())
                        .find(|h| h.read(cx).is_ok_and(|s| s.role == Role::Dock))
                })
                .unwrap();
            dock.update(cx, |_, w, _| {
                let pixels = w.render_to_image().unwrap();
                let mut visible = (pixels.width(), pixels.height(), 0, 0);
                for (x, y, _) in pixels
                    .enumerate_pixels()
                    .filter(|(_, _, pixel)| pixel[3] >= 90)
                {
                    visible.0 = visible.0.min(x);
                    visible.1 = visible.1.min(y);
                    visible.2 = visible.2.max(x + 1);
                    visible.3 = visible.3.max(y + 1);
                }
                let (l, t, r, b) = visible;
                assert!(r > l && b > t, "Dock has no visible icons");
                image::imageops::crop_imm(&pixels, l, t, r - l, b - t)
                    .to_image()
                    .save(config().parent().unwrap().join("dock-icons.png"))
                    .unwrap();
            })
            .unwrap();
        }
    }
    #[cfg(feature = "visual-tests")]
    if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
        use crate::controls::detail::{ENTRIES, Pane};
        // Exercise the real worker + settings window without invoking the
        // mutating controls or handing any paths to other applications.
        for &(pane, _, _) in ENTRIES {
            handle
                .update(cx, |d, _, cx| d.open_detail(pane, cx))
                .unwrap();
            let started = Instant::now();
            loop {
                wait(30).await;
                if handle
                    .update(cx, |d, _, cx| {
                        let ready = d.details.verify_local_sheet(pane);
                        if ready {
                            cx.emit(crate::Redraw::Settings);
                        }
                        ready
                    })
                    .unwrap()
                {
                    break;
                }
                assert!(
                    started.elapsed() < Duration::from_secs(12),
                    "{pane:?} did not finish loading"
                );
            }
            wait(290).await;
            settings
                .update(cx, |_, w, _| {
                    let frame = w.render_to_image().unwrap();
                    desktop_kit::test_host::check_frame(w, &frame, "local settings");
                    // Exercise the render path, but never save sensitive panes.
                    if matches!(
                        pane,
                        Pane::Environment
                            | Pane::Privacy
                            | Pane::Processes
                            | Pane::Printers
                            | Pane::Wireless
                            | Pane::Pair
                            | Pane::Adapters
                            | Pane::Proxy
                            | Pane::Vpn
                            | Pane::SignIn
                            | Pane::Account
                            | Pane::Hardware
                            | Pane::Startup
                            | Pane::Notifications
                            | Pane::Graphics
                    ) {
                        return;
                    }
                    frame
                        .save(
                            config()
                                .parent()
                                .unwrap()
                                .join(format!("detail-{pane:?}.png")),
                        )
                        .unwrap();
                })
                .unwrap();
        }
        // Exercise just the editor. This is never a request to apply a layout
        // on the host display, even on multi-monitor development machines.
        let draft = handle
            .update(cx, |d, _, cx| {
                if d.monitors.len() != 2 || d.monitors.iter().any(|m| m.copies != 1) {
                    return false;
                }
                d.select_page(Page::Display, cx);
                let screens = d.monitors.iter().map(|m| m.screen).collect::<Vec<_>>();
                let main = screens.iter().find(|s| s.primary).unwrap().device;
                let other = screens.iter().find(|s| !s.primary).unwrap().device;
                d.select_monitor(other, cx);
                let mut draft = crate::display::Arrangement::new(&screens);
                draft
                    .beside(
                        other,
                        main,
                        crate::display::Side::Right,
                        crate::display::Align::Center,
                    )
                    .unwrap();
                draft.set_primary(other).unwrap();
                d.hardware.screen_plan = Some(draft);
                cx.emit(crate::Redraw::Settings);
                true
            })
            .unwrap();
        if draft {
            wait(480).await;
            settings
                .update(cx, |_, w, _| {
                    let frame = w.render_to_image().unwrap();
                    desktop_kit::test_host::check_frame(w, &frame, "screen arrangement");
                    frame
                        .save(config().parent().unwrap().join("arrange-draft.png"))
                        .unwrap();
                })
                .unwrap();
            handle
                .update(cx, |d, _, _| {
                    assert!(d.trial.is_none());
                    assert!(d.hardware.screen_plan.is_some());
                })
                .unwrap();
        }
        handle
            .update(cx, |d, _, cx| {
                d.select_page(Page::General, cx);
                assert!(d.hardware.screen_plan.is_none());
            })
            .unwrap();
    }
    for (page, id) in [
        (Page::General, "arrange"),
        (Page::Input, "speedup"),
        (Page::Accessibility, "motion"),
    ] {
        use crate::controls::index::SYSTEM_POINT;
        SYSTEM_POINT.set(None);
        handle
            .update(cx, |d, _, cx| d.select_page(page, cx))
            .unwrap();
        wait(500).await;
        let original = crate::preferences::access(id, None).unwrap();
        #[cfg(feature = "visual-tests")]
        if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
            settings
                .update(cx, |_, w, _| {
                    let frame = w.render_to_image().unwrap();
                    desktop_kit::test_host::check_frame(w, &frame, id);
                    frame
                        .save(
                            config()
                                .parent()
                                .unwrap()
                                .join(format!("settings-{id}.png")),
                        )
                        .unwrap()
                })
                .unwrap();
        }
        for expected in [!original, original] {
            let (label, point) = SYSTEM_POINT.get().expect("system switch");
            assert_eq!(label, id);
            settings
                .update(cx, |_, w, cx| {
                    crate::test_input::press(w, cx, point, MouseButton::Left, true)
                })
                .unwrap();
            let deadline = std::time::Instant::now();
            loop {
                wait(65).await;
                let shown = handle
                    .update(cx, |d, _, _| d.browser.displayed_flag(id))
                    .unwrap();
                if shown == Some(expected) {
                    break;
                }
                assert!(
                    deadline.elapsed() < Duration::from_secs(3),
                    "{id} stale value {shown:?}"
                );
            }
            assert_eq!(crate::preferences::access(id, None).unwrap(), expected);
            wait(180).await;
        }
        println!("system switch {id} staged toggle and readback verified");
    }
    for (page, button, file) in [
        (
            Page::Appearance,
            &crate::controls::FOLDER_COLOR,
            "appearance",
        ),
        (Page::MenuBar, &SECONDS_SETTINGS, "menu"),
        (Page::Backdrop, &WIDGETS_SETTINGS, "backdrop"),
        (Page::Notifications, &MESSAGE_SETTINGS, "notifications"),
        (Page::Focus, &FOCUS_SETTINGS, "focus"),
        (Page::Accessibility, &MOTION_SETTINGS, "accessibility"),
    ] {
        handle
            .update(cx, |d, _, cx| d.select_page(page, cx))
            .unwrap();
        wait(450).await;
        #[cfg(feature = "visual-tests")]
        if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
            settings
                .update(cx, |_, w, _| {
                    let image = w.render_to_image().unwrap();
                    desktop_kit::test_host::check_frame(w, &image, file);
                    image
                        .save(
                            config()
                                .parent()
                                .unwrap()
                                .join(format!("settings-{file}.png")),
                        )
                        .unwrap();
                })
                .unwrap();
        }
        for expected in [true, false] {
            let position = button.get().expect("presentation switch");
            settings
                .update(cx, |_, w, cx| {
                    crate::test_input::press(w, cx, position, MouseButton::Left, true)
                })
                .unwrap();
            wait(340).await;
            let restored: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
            let value = &restored.experience;
            handle
                .update(cx, |d, _, _| {
                    assert_eq!(&d.layout.experience, value);
                    match page {
                        Page::MenuBar => {
                            assert_eq!(value.seconds, expected);
                            assert_eq!(d.clock.matches(':').count(), if expected { 2 } else { 1 });
                        }
                        Page::Notifications => {
                            assert_eq!(value.no_wechat, expected);
                            assert_eq!(value.island_clients([true; 3]), [!expected, true, true]);
                        }
                        Page::Appearance => {
                            assert_eq!(d.layout.folder_tone, if expected { 6 } else { 0 });
                            assert_eq!(restored.folder_tone, d.layout.folder_tone);
                        }
                        Page::Backdrop => assert_eq!(value.hide_widgets, expected),
                        Page::Focus => {
                            assert_eq!(d.layout.focus.enabled, expected);
                            assert_eq!(restored.focus.enabled, expected);
                        }
                        Page::Accessibility => {
                            assert_eq!(value.reduce_motion, expected);
                            assert_eq!(!desktop_kit::theme::motion_enabled(), expected);
                        }
                        _ => unreachable!(),
                    }
                })
                .unwrap();
            println!("presentation page={file} changed={expected} persisted=true");
        }
    }

    // Drive the production decoder and latest-wins queue from a private profile,
    // then rotate while a file is missing. No OS wallpaper APIs are called.
    let paths = ["画面一.png", "unavailable.png", "画面二.png"]
        .map(|name| config().parent().unwrap().join(name).display().to_string());
    for (i, c) in [(0, [45, 78, 143]), (2, [131, 71, 46])] {
        image::RgbImage::from_pixel(72, 40, image::Rgb(c))
            .save(&paths[i])
            .unwrap();
    }
    handle
        .update(cx, |d, _, cx| {
            d.select_page(Page::Backdrop, cx);
            d.load_wallpaper(Some(crate::backgrounds::color_path(0x254866)), cx);
            d.select_background(crate::backgrounds::Selection::New(paths.to_vec()), cx);
        })
        .unwrap();
    wait(675).await;
    handle
        .update(cx, |d, _, cx| {
            assert!(d.wallpaper_load.custom);
            assert_eq!(d.layout.wallpaper.as_ref(), Some(&paths[0]));
            assert_eq!(d.layout.album.photos.len(), 3);
            d.rotate_background(Instant::now() + Duration::from_secs(1802), cx);
        })
        .unwrap();
    wait(590).await;
    handle
        .update(cx, |d, _, _| {
            assert_eq!(d.layout.wallpaper.as_ref(), Some(&paths[2]))
        })
        .unwrap();
    println!("wallpaper queue: two images, skipped unavailable entry, rotated");
    #[cfg(feature = "visual-tests")]
    if std::env::var_os("MAC_DESKTOP_CAPTURE_CAP").is_some() {
        settings
            .update(cx, |_, w, _| {
                w.resize(gpui::size(gpui::px(740.), gpui::px(520.)))
            })
            .unwrap();
        wait(380).await;
        settings
            .update(cx, |_, w, _| {
                w.render_to_image()
                    .unwrap()
                    .save(config().parent().unwrap().join("settings-album.png"))
                    .unwrap()
            })
            .unwrap();
        handle
            .update(cx, |d, _, cx| {
                d.restore_search(Page::Index, "自动隐藏任务栏".into(), cx);
                assert_eq!(d.visible_settings_page(cx), Some(Page::Index));
            })
            .unwrap();
        wait(530).await;
        handle
            .update(cx, |d, _, _| {
                assert!(d.browser.loaded_flags().is_some_and(|n| n > 20))
            })
            .unwrap();
        settings
            .update(cx, |_, w, _| {
                w.render_to_image()
                    .unwrap()
                    .save(config().parent().unwrap().join("settings-catalog.png"))
                    .unwrap()
            })
            .unwrap();
        handle
            .update(cx, |d, _, cx| {
                d.restore_search(Page::Desktop, "触发角".into(), cx);
            })
            .unwrap();
        wait(435).await;
        let where_to = crate::controls::PICK_NOTICE
            .get()
            .expect("notification action");
        settings
            .update(cx, |_, w, cx| {
                crate::test_input::press_using(
                    w,
                    cx,
                    where_to,
                    MouseButton::Left,
                    true,
                    gpui::Modifiers {
                        control: true,
                        shift: true,
                        ..Default::default()
                    },
                )
            })
            .unwrap();
        wait(440).await;
        let stored: Layout = serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
        assert_eq!(stored.corners[0].keys, 5);
        assert_eq!(
            stored.corners[0].target,
            crate::corners::Target::Notifications
        );
        settings
            .update(cx, |_, w, _| {
                w.render_to_image()
                    .unwrap()
                    .save(config().parent().unwrap().join("settings-corners.png"))
                    .unwrap()
            })
            .unwrap();
        handle
            .update(cx, |d, _, cx| {
                d.select_page(Page::Notifications, cx);
                d.layout.dark = Some(false);
                crate::controls::sync_appearance(Some(false));
                cx.refresh_windows();
            })
            .unwrap();
        wait(680).await;
        settings
            .update(cx, |_, w, _| {
                let image = w.render_to_image().unwrap();
                image
                    .save(config().parent().unwrap().join("settings-narrow.png"))
                    .unwrap();
            })
            .unwrap();
    }
}
