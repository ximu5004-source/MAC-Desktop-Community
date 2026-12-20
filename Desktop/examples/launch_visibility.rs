//! Measure the desktop overlay and the Windows Start and Search surfaces during a shortcut test.
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute},
        UI::WindowsAndMessaging::*,
    },
    core::w,
};

fn main() {
    let mut args = std::env::args().skip(1);
    let duration = Duration::from_millis(args.next().and_then(|s| s.parse().ok()).unwrap_or(10000));
    let hosts: HashSet<u32> = args.filter_map(|s| s.parse().ok()).collect();
    assert!(!hosts.is_empty());
    let start = Instant::now();
    let mut previous = None;
    let mut samples = 0;
    let mut system = 0;
    while start.elapsed() < duration {
        unsafe {
            let launcher = FindWindowW(None, w!("MAC Desktop")).ok();
            let visible = launcher.is_some_and(|h| IsWindowVisible(h).as_bool());
            let fg = GetForegroundWindow();
            let mut pid = 0;
            GetWindowThreadProcessId(fg, Some(&mut pid));
            let mut native = hosts.contains(&pid);
            let mut after = None;
            while let Ok(h) = FindWindowExW(None, after, w!("Windows.UI.Core.CoreWindow"), None) {
                after = Some(h);
                if !IsWindowVisible(h).as_bool() {
                    continue;
                }
                GetWindowThreadProcessId(h, Some(&mut pid));
                if hosts.contains(&pid) {
                    let mut cloaked = 0u32;
                    if DwmGetWindowAttribute(h, DWMWA_CLOAKED, (&raw mut cloaked).cast(), 4).is_ok()
                        && cloaked == 0
                    {
                        native = true;
                    }
                }
            }
            let state = (visible, launcher == Some(fg), native);
            if previous != Some(state) {
                println!(
                    "{}ms desktop={} focused={} native_menu={}",
                    start.elapsed().as_millis(),
                    state.0,
                    state.1,
                    state.2
                );
                previous = Some(state);
            }
            samples += 1;
            if native {
                system += 1;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    println!("samples={samples} native_menu={system}");
}
