use super::{State, close_ms};
use crate::Desktop;
use crate::legacy;
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};

pub(crate) fn check_file_transit(handle: gpui::WindowHandle<Desktop>, cx: &mut gpui::AsyncApp) {
    use gpui::{ExternalPaths, FileDropEvent, PlatformInput, point, px};
    use windows::Win32::{
        Foundation::{HWND, RECT},
        Graphics::Gdi::{GetWindowRgnBox, SIMPLEREGION},
        UI::WindowsAndMessaging::GetForegroundWindow,
    };
    crate::native::stress::assert_worker_desktop();
    let (hwnd, position) = handle
        .update(cx, |d, w, _| {
            assert!(d.panel == crate::Panel::Island);
            d.island.passive = true;
            d.sync_layer();
            (
                HWND(d.main_handle as _),
                point(w.viewport_size().width * 0.5, px(60.)),
            )
        })
        .unwrap();
    let path = crate::config();
    let foreground = unsafe { GetForegroundWindow() };
    let event = |event, cx: &mut gpui::AsyncApp| {
        gpui::AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                w.dispatch_event(PlatformInput::FileDrop(event), cx);
            })
            .unwrap();
    };
    for _ in 0..8 {
        event(
            FileDropEvent::Entered {
                position,
                paths: ExternalPaths([path.clone()].into_iter().collect()),
            },
            cx,
        );
        event(FileDropEvent::Pending { position }, cx);
        event(FileDropEvent::Exited, cx);
        handle
            .update(cx, |d, _, _| {
                assert!(d.island.passive && d.island.files.is_empty());
                assert_eq!(unsafe { GetForegroundWindow() }, foreground);
                let mut r = RECT::default();
                assert_eq!(unsafe { GetWindowRgnBox(hwnd, &mut r) }, SIMPLEREGION);
                assert!(r.left > 0);
            })
            .unwrap();
    }
    event(
        FileDropEvent::Entered {
            position,
            paths: ExternalPaths([path.clone()].into_iter().collect()),
        },
        cx,
    );
    event(FileDropEvent::Pending { position }, cx);
    event(FileDropEvent::Submit { position }, cx);
    handle
        .update(cx, |d, _, _| {
            assert!(!d.island.passive);
            assert_eq!(d.island.files, [path]);
            d.island.files.clear();
        })
        .unwrap();
    println!("island_file_drops pass_through=8 foreground_unchanged=true submitted=1");
}

#[test]
fn selected_page_is_remembered_after_repeated_close_and_open() {
    let mut state = State::default();
    state.select(4);

    for _ in 0..3 {
        state.dismiss();
        state.open();
        assert_eq!(state.tab, 4);

        state.closing = Some((Instant::now(), 0.5));
        state.open();
        assert!(state.closing.is_none());
        assert!(state.opening.is_some());
    }
}

#[test]
fn timer_phase_duration_pause_resume_and_completion_are_preserved() {
    let mut state = State::default();

    for (preset, expected_minutes) in [(0, 25), (1, 5), (2, 15)] {
        state.preset = preset;
        assert_eq!(state.duration(), expected_minutes);
    }

    state.preset = 1;
    state.minutes[1] = Some(7);
    assert_eq!(state.duration(), 7);
    state.toggle();
    state.deadline = Some(Instant::now() + Duration::from_secs(42));
    state.toggle();

    let paused = state.paused.expect("timer should be paused");
    assert!(paused > Duration::from_secs(41));
    assert!(paused <= Duration::from_secs(42));
    assert_eq!(state.remaining(), paused);

    state.toggle();
    assert!(state.paused.is_none());
    assert!(state.deadline.is_some());

    state.deadline = None;
    state.paused = None;
    state.completed = true;
    assert!(state.has_timer());
    assert_eq!(state.remaining(), Duration::ZERO);
    assert_eq!(state.time(), "0:00");

    state.reset();
    assert_eq!(state.time(), "7:00");
}

#[test]
fn file_paths_are_absolute_and_deduplicated() {
    let mut state = State::default();
    let path = std::env::temp_dir().join("island-behavior-test.txt");

    state.add([
        path.clone(),
        path.clone(),
        PathBuf::from("relative-file.txt"),
    ]);

    assert_eq!(state.files, vec![path]);
}

#[test]
fn opening_and_closing_follow_fast_normal_and_slow_durations() {
    for (duration_ms, open_still_moving, close_still_moving, expected_close_ms) in [
        (190, false, false, 95),
        (320, true, true, 160),
        (470, true, true, 185),
    ] {
        let original = legacy::Original {
            island_duration: duration_ms,
            ..legacy::Original::default()
        };
        assert_eq!(close_ms(&original), expected_close_ms);

        let mut state = State {
            opening: Some(Instant::now() - Duration::from_millis(230)),
            ..State::default()
        };
        assert_eq!(state.progress(&original).2, open_still_moving);

        state.closing = Some((Instant::now() - Duration::from_millis(120), 1.));
        assert_eq!(state.progress(&original).2, close_still_moving);
    }
}

#[test]
fn motion_off_returns_static_fully_open_progress() {
    let original = legacy::Original::default();
    let state = State {
        no_motion: true,
        opening: Some(Instant::now()),
        closing: Some((Instant::now(), 0.4)),
        ..State::default()
    };

    assert_eq!(state.progress(&original), (1., 1., false));
}
#[test]
fn timer_reopens_with_paused_or_expired_state() {
    let mut timer = State {
        preset: 2,
        paused: Some(Duration::from_secs(135)),
        ..State::default()
    };
    let saved = timer.snapshot(5000);
    timer.reset();
    timer.restore_timer(saved.as_ref(), 300_000);
    assert_eq!(timer.time(), "2:15");
    assert_eq!(timer.preset, 2);
    timer.toggle();
    let saved = timer.snapshot(300_000);
    timer.restore_timer(saved.as_ref(), 600_000);
    assert!(timer.completed);
    assert_eq!(timer.time(), "0:00");
    timer.reset();
    assert!(timer.snapshot(600_000).is_none());
}
#[test]
fn shelf_groups_the_same_windows_path_once() {
    let mut s = State::default();
    s.add([
        PathBuf::from(r"C:\Files\Note.TXT"),
        PathBuf::from("c:/files/note.txt"),
        PathBuf::from("C:/files/invalid\0name"),
    ]);
    assert_eq!(s.files.len(), 1);
}
