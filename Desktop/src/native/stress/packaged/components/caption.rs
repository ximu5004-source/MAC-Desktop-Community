//! Native button hit tests on a separate Argus instance with fresh settings.
//! Never move the pointer or inject input into the active Windows desktop.
use super::*;
use windows::Win32::{
    Foundation::POINT,
    Graphics::Gdi::{ClientToScreen, ScreenToClient},
    UI::HiDpi::GetDpiForWindow,
};

#[track_caller]
fn check_owner(h: HWND, pid: u32) {
    super::super::super::assert_worker_desktop();
    assert!(owned_by(h, pid), "caption target left the test process");
    let start = Instant::now();
    let responded = responsive(h);
    assert!(
        responded,
        "caption probe did not respond after {:?}, still owned: {}",
        start.elapsed(),
        owned_by(h, pid)
    );
    let tid = unsafe { GetWindowThreadProcessId(h, None) };
    let mut gui = GUITHREADINFO {
        cbSize: size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    assert_ne!(tid, 0);
    unsafe { GetGUIThreadInfo(tid, &mut gui) }.unwrap();
    assert!(gui.hwndCapture.is_invalid());
    let mut class = [0u16; 96];
    let mut title = [0u16; 160];
    let n = unsafe { GetClassNameW(h, &mut class) };
    let t = unsafe { GetWindowTextW(h, &mut title) };
    assert_eq!(
        String::from_utf16_lossy(&class[..n as usize]),
        "Zed::Window"
    );
    assert!(String::from_utf16_lossy(&title[..t as usize]).contains("Argus"));
}

fn hit(h: HWND, scale: i32, x: i32, y: i32, area: u32) -> LPARAM {
    let dpi = unsafe { GetDpiForWindow(h) } as i32;
    // Argus applies uiScale in addition to Windows DPI. Round only once.
    let physical = |distance: i32| (distance * dpi * scale + 4800) / 9600;
    let mut r = RECT::default();
    unsafe { GetClientRect(h, &mut r) }.unwrap();
    let mut p = POINT {
        x: if x < 0 {
            r.right - physical(-x)
        } else {
            physical(x)
        },
        y: physical(y),
    };
    assert!(unsafe { ClientToScreen(h, &mut p) }.as_bool());
    let coords = LPARAM(((p.y << 16) | (p.x & 0xffff)) as isize);
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            h,
            WM_NCHITTEST,
            WPARAM(0),
            coords,
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            1000,
            Some(&mut result),
        )
    };
    assert_ne!(sent.0, 0);
    assert_eq!(result, area as usize, "native hit at ({x}, {y}), {scale}%");
    coords
}

fn press(h: HWND, pid: u32, scale: i32, x: i32, area: u32) {
    check_owner(h, pid);
    let coords = hit(h, scale, x, 26, area);
    for msg in [WM_NCLBUTTONDOWN, WM_NCLBUTTONUP] {
        assert!(owned_by(h, pid));
        unsafe { PostMessageW(Some(h), msg, WPARAM(area as usize), coords) }.unwrap();
    }
}

fn toggle_pin(h: HWND, pid: u32, scale: i32) {
    let is_pinned = || unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) & WS_EX_TOPMOST.0 as isize != 0 };
    assert!(!is_pinned());
    for pinned in [true, false] {
        check_owner(h, pid);
        let coords = hit(h, scale, -26, 26, HTCLIENT);
        let mut p = POINT {
            x: coords.0 as i16 as i32,
            y: (coords.0 >> 16) as i16 as i32,
        };
        assert!(unsafe { ScreenToClient(h, &mut p) }.as_bool());
        let client = LPARAM(((p.y << 16) | (p.x & 0xffff)) as isize);
        for (msg, flags) in [(WM_MOUSEMOVE, 0), (WM_LBUTTONDOWN, 1), (WM_LBUTTONUP, 0)] {
            assert!(owned_by(h, pid));
            unsafe { PostMessageW(Some(h), msg, WPARAM(flags), client) }.unwrap();
        }
        assert!(wait(3, || is_pinned() == pinned), "pin toggle {pinned}");
        println!("Argus pin: topmost={pinned}");
        sleep(Duration::from_millis(320));
    }
}

pub(super) fn exercise(dir: &Path, bin: &Path) {
    // --test and --fixture intentionally return HTNOWHERE for *all* pointer
    // messages. Only exercise the real window procedure on a worker desktop.
    super::super::super::assert_worker_desktop();
    for scale in [100, 125, 150] {
        check_caption(dir, bin, scale);
    }
}

fn check_caption(dir: &Path, bin: &Path, scale: i32) {
    let id = format!(
        "dev.argus.taskmanager.test.lights-{scale}-{}",
        std::process::id()
    );
    let root = dir.join(format!("lights-{scale}"));
    fs::create_dir(&root).unwrap();
    // At larger scales, also verify the onboarding backdrop cannot steal
    // the caption. Search and page controls are intentionally blocked by it.
    let onboarded = scale == 100;
    let settings = root.join("APPDATA").join(&id);
    fs::create_dir_all(&settings).unwrap();
    fs::write(
        settings.join("preferences.json"),
        json!({"values":{"uiScale":scale}}).to_string(),
    )
    .unwrap();
    fs::write(
        settings.join("settings.json"),
        json!({
            "onboarding":u32::from(onboarded), "whatsNew":false, "kernelSensors":false,
            "updateCheck":false, "trayVisible":false, "closeToTray":false
        })
        .to_string(),
    )
    .unwrap();
    let mut instance = OwnedClient(
        session(bin)
            .args(["--hidden", "--identifier", &id, "--stop-after", "18"])
            .args(["--width", "1000", "--height", "680", "--page", "processes"])
            .env("ARGUS_TEST_DATA_ROOT", &root)
            .env("APPDATA", &root)
            .env("LOCALAPPDATA", &root)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap(),
    );
    let pid = instance.0.id();
    let h = window_of(pid, true);
    check_owner(h, pid);
    for (x, area) in [
        (26, HTCLOSE),
        (46, HTMINBUTTON),
        (66, HTMAXBUTTON),
        (-26, HTCLIENT),
    ] {
        for dx in [-8, -5, 0, 5, 8] {
            for dy in [-8, -5, 0, 5, 8] {
                hit(h, scale, x + dx, 26 + dy, area);
            }
        }
    }
    hit(h, scale, 26, 47, HTCAPTION);
    hit(h, scale, -26, 47, HTCAPTION);
    println!("Argus {scale}%: 100 control hits and two drag areas verified");
    if onboarded {
        for x in [385, 415, 455, 500, 525, 570] {
            for y in [18, 26, 34] {
                hit(h, scale, x, y, HTCLIENT);
            }
        }
        println!("Argus search: 18 client points verified");
    }
    toggle_pin(h, pid, scale);
    for zoomed in [true, false] {
        press(h, pid, scale, 66, HTMAXBUTTON);
        assert!(wait(5, || unsafe {
            IsZoomed(h).as_bool() == zoomed && responsive(h)
        }));
        sleep(Duration::from_millis(350));
        println!("Argus green: maximized={zoomed}");
    }
    press(h, pid, scale, 46, HTMINBUTTON);
    assert!(wait(5, || unsafe { IsIconic(h).as_bool() }));
    unsafe {
        let _ = ShowWindowAsync(h, SW_RESTORE);
    }
    assert!(wait(5, || unsafe {
        !IsIconic(h).as_bool() && responsive(h)
    }));
    sleep(Duration::from_millis(350));
    println!("Argus yellow: minimized and restored");
    press(h, pid, scale, 26, HTCLOSE);
    assert!(wait(5, || !owned_by(h, pid)
        || unsafe { !IsWindowVisible(h).as_bool() }));
    println!("Argus red: window closed");
    assert!(finished(&mut instance.0, 8));
}
