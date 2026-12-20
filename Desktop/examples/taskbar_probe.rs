//! Passive taskbar region sampler. With --exercise it starts this build's guard
//! on a temporary hidden host, then checks that both screen and shell state recover.
use std::{
    cell::RefCell,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, HWND, RECT},
        Graphics::Gdi::*,
        UI::{Accessibility::*, HiDpi::*, Shell::*, WindowsAndMessaging::*},
    },
    core::w,
};

thread_local! {
    static EVENTS:RefCell<Vec<(Instant,usize,u32)>>=const{RefCell::new(Vec::new())};
    static BARS:RefCell<Vec<HWND>>=const{RefCell::new(Vec::new())};
}
unsafe extern "system" fn observed(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    object: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if object == 0
        && child == 0
        && let Some(n) = BARS.with_borrow(|bars| bars.iter().position(|v| *v == h))
    {
        EVENTS.with_borrow_mut(|events| events.push((Instant::now(), n, event)));
    }
}
fn bars() -> Vec<HWND> {
    let mut rows = vec![];
    for kind in [w!("Shell_TrayWnd"), w!("Shell_SecondaryTrayWnd")] {
        let mut after = None;
        while let Ok(h) = unsafe { FindWindowExW(None, after, kind, None) } {
            if rows.contains(&h) {
                break;
            }
            rows.push(h);
            after = Some(h);
        }
    }
    rows
}
fn autohide(h: HWND) -> usize {
    let mut bar = APPBARDATA {
        cbSize: size_of::<APPBARDATA>() as u32,
        hWnd: h,
        ..Default::default()
    };
    unsafe { SHAppBarMessage(ABM_GETSTATE, &mut bar) }
}
#[derive(Clone, Copy, Debug, PartialEq)]
struct Snapshot {
    shown: bool,
    region: i32,
    bounds: [i32; 4],
    clip: [i32; 4],
    work: [i32; 4],
}
impl Snapshot {
    fn read(h: HWND) -> Self {
        let mut bounds = RECT::default();
        let mut r = RECT::default();
        let mut m = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let rect = |r: RECT| [r.left, r.top, r.right, r.bottom];
        unsafe {
            let _ = GetWindowRect(h, &mut bounds);
            let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
            let region = GetWindowRgnBox(h, &mut r);
            Self {
                shown: IsWindowVisible(h).as_bool(),
                region: region.0,
                bounds: rect(bounds),
                clip: rect(r),
                work: rect(m.rcWork),
            }
        }
    }
}
fn main() {
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let original = bars();
    assert!(!original.is_empty());
    let snapshot = || {
        original
            .iter()
            .copied()
            .map(Snapshot::read)
            .collect::<Vec<_>>()
    };
    let before = snapshot();
    let flags = autohide(original[0]);
    println!("original state={flags} bars={before:?}");
    if !std::env::args().any(|s| s == "--exercise") {
        return;
    }
    assert!(
        original.len() >= 2 && before.iter().all(|b| !b.shown || b.region != NULLREGION.0),
        "requires unmasked native bars on both monitors"
    );
    let profile = std::path::PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap());
    assert!(
        profile.is_absolute() && !profile.exists(),
        "requires fresh test folder"
    );
    let exe = std::env::current_exe()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .join("mac-desktop.exe");
    assert!(exe.is_file());
    let host = unsafe {
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!("MAC Desktop guard fixture"),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            None,
            None,
        )
    }
    .unwrap();
    BARS.replace(original.clone());
    let mut pid = 0;
    unsafe {
        GetWindowThreadProcessId(original[0], Some(&mut pid));
    }
    assert_ne!(pid, 0);
    let hook = unsafe {
        SetWinEventHook(
            EVENT_OBJECT_CREATE,
            EVENT_OBJECT_LOCATIONCHANGE,
            None,
            Some(observed),
            pid,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    };
    let start = Instant::now();
    let mut child = Command::new(exe)
        .arg("--guard")
        .arg(std::process::id().to_string())
        .arg((host.0 as isize).to_string())
        .spawn()
        .unwrap();
    let mut prev = before.clone();
    let mut sample_count = 0;
    let mut seen = vec![false; original.len()];
    let mut exposed = vec![Duration::ZERO; original.len()];
    let mut hit_samples = vec![0usize; original.len()];
    let mut steady_gaps = vec![0usize; original.len()];
    let mut out = vec![None; original.len()];
    let mut msg = MSG::default();
    let length = if std::env::args().any(|s| s == "--long") {
        15
    } else {
        5
    };
    while start.elapsed() < Duration::from_secs(length) {
        unsafe {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = DispatchMessageW(&msg);
            }
        }
        let now = Instant::now();
        let sample = snapshot();
        sample_count += 1;
        for (i, &s) in sample.iter().enumerate() {
            if s != prev[i] {
                println!(
                    "+{}us bar={i} region={} shown={} y={}..{} work_bottom={}",
                    now.duration_since(start).as_micros(),
                    s.region,
                    s.shown,
                    s.bounds[1],
                    s.bounds[3],
                    s.work[3]
                );
            }
            if s.region == NULLREGION.0 {
                seen[i] = true;
            }
            if s.region == NULLREGION.0 || !s.shown {
                if let Some(since) = out[i].take() {
                    exposed[i] += now.duration_since(since);
                }
            } else if seen[i] {
                out[i].get_or_insert(now);
                if now.duration_since(start) > Duration::from_secs(2) {
                    steady_gaps[i] += 1;
                }
                let p = windows::Win32::Foundation::POINT {
                    x: (s.bounds[0] + s.bounds[2]) / 2,
                    y: s.bounds[1].min(before[i].bounds[3] - 1),
                };
                if unsafe { GetAncestor(WindowFromPoint(p), GA_ROOT) } == original[i] {
                    hit_samples[i] += 1;
                }
            }
        }
        prev = sample;
        thread::sleep(Duration::from_millis(1));
    }
    let taken = autohide(original[0]);
    if std::env::args().any(|s| s == "--show") {
        unsafe {
            SetPropW(
                host,
                w!("MacDesktop.ShowTaskbar"),
                Some(HANDLE(1usize as _)),
            )
            .unwrap()
        };
        let changed = Instant::now();
        while changed.elapsed() < Duration::from_secs(4) && snapshot() != before {
            thread::sleep(Duration::from_millis(50));
        }
        thread::sleep(Duration::from_millis(450));
        let matched = snapshot() == before && autohide(original[0]) == flags;
        println!(
            "restored_while_running={matched} elapsed_ms={}",
            changed.elapsed().as_millis()
        );
        assert!(matched && child.try_wait().unwrap().is_none());
    }
    unsafe {
        if !hook.is_invalid() {
            let _ = UnhookWinEvent(hook);
        }
        DestroyWindow(host).unwrap();
    }
    let exit = child.wait().unwrap();
    thread::sleep(Duration::from_millis(1200));
    let actual = autohide(original[0]);
    let after = snapshot();
    let events = EVENTS.take();
    println!("taskbar_hit_samples={hit_samples:?} gaps_after_2s={steady_gaps:?}");
    println!(
        "events={} samples={sample_count} taken={taken} masked={seen:?} unmasked_after_first_mask={exposed:?}",
        events.len()
    );
    for (ts, i, event) in events.iter().take(96) {
        println!(
            "event_us={} bar={i} id={event:#x}",
            ts.saturating_duration_since(start).as_micros()
        );
    }
    println!("restored state={actual} bars={after:?}");
    assert!(prev.iter().all(|s| !s.shown || s.region == NULLREGION.0));
    assert!(exit.success() && seen.iter().all(|b| *b) && out.iter().all(Option::is_none));
    assert_eq!(actual, flags);
    assert_eq!(bars(), original);
    assert_eq!(before, after);
}
