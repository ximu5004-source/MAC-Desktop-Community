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
