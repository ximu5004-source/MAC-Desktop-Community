//! Opt-in integration harness. Starts every GUI subprocess on a private
//! Win32 desktop before its input services start. It never switches desktops.
mod worker;
use windows::{
    Win32::System::{StationsAndDesktops::*, Threading::GetCurrentThreadId},
    core::HSTRING,
};
const ENV: &str = "MAC_DESKTOP_TEST_DESKTOP";
// GPUI background workers are not the thread that joined the private
// desktop. Scope all their task snapshots to this process's test HDESK.
// The open handle stays valid until the isolated process exits.
static DESKTOP: std::sync::OnceLock<(String, usize)> = std::sync::OnceLock::new();
pub fn assert_worker_desktop() {
    assert_eq!(worker::current_name().unwrap(), std::env::var(ENV).unwrap());
}
pub fn test_desktop() -> Option<HDESK> {
    DESKTOP.get().map(|(_, raw)| HDESK(*raw as _))
}

pub fn isolated(test: impl FnOnce() + Send + 'static) {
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

/// Inspect the composed surface, not just the parent view's corner radius.
pub fn check_frame(w: &gpui::Window, image: &image::RgbaImage, label: &str) {
    let (width, height) = image.dimensions();
    let flat = w.is_maximized() || w.is_fullscreen();
    let d = (2. * w.scale_factor()).round() as u32;
    let far = |span| span - d - 1;
    for (x, y) in [
        (d, d),
        (far(width), d),
        (d, far(height)),
        (far(width), far(height)),
    ] {
        let a = image[(x, y)][3];
        assert!(
            if flat { a > 40 } else { a < 8 },
            "{label} corner ({x},{y}) alpha={a}, flat={flat}"
        );
    }
    for (x, y) in [
        (width / 2, d),
        (width / 2, far(height)),
        (d, height / 2),
        (far(width), height / 2),
    ] {
        assert!(image[(x, y)][3] > 40, "{label} missing edge ({x},{y})");
    }
}

/// Exercise the same Win32 maximize/restore requests as the green traffic light.
/// Wait for the OS state change and a fresh frame before reading back the surface.
pub async fn zoom_cycle(
    h: gpui::AnyWindowHandle,
    cx: &mut gpui::AsyncApp,
    label: &str,
    readback: impl Fn(&gpui::Window) -> image::RgbaImage,
) {
    use std::time::{Duration, Instant};
    let clock = cx.background_executor().clone();
    let initial = h.update(cx, |_, w, _| w.is_maximized()).unwrap();
    for target in [!initial, initial] {
        h.update(cx, |_, w, _| crate::ui::zoom(w)).unwrap();
        let started = Instant::now();
        while h.update(cx, |_, w, _| w.is_maximized()).unwrap() != target {
            assert!(
                started.elapsed() < Duration::from_secs(4),
                "{label} zoom={target}"
            );
            clock.timer(Duration::from_millis(20)).await;
        }
        clock.timer(Duration::from_millis(260)).await;
        h.update(cx, |_, w, _| {
            assert_eq!(w.is_maximized(), target, "{label}");
            let image = readback(w);
            check_frame(w, &image, label);
            eprintln!(
                "window-corners {label} maximized={target} size={:?} dpi={} ok",
                image.dimensions(),
                w.scale_factor()
            );
        })
        .unwrap();
    }
}
