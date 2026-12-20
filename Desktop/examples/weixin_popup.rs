//! Check popup hit testing with a running client or an isolated, non-activating test window.
use std::{
    collections::HashSet,
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{HWND, LPARAM, POINT, RECT},
    UI::WindowsAndMessaging::*,
};
use windows::core::BOOL;
struct Sample {
    clients: HashSet<u32>,
    desktops: HashSet<u32>,
    visible: HashSet<(isize, String, bool, bool, [i32; 4])>,
}
unsafe extern "system" fn inspect(hwnd: HWND, data: LPARAM) -> BOOL {
    unsafe {
        let state = &mut *(data.0 as *mut Sample);
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if state.clients.contains(&pid)
            && IsWindowVisible(hwnd).as_bool()
            && !IsIconic(hwnd).as_bool()
        {
            let mut r = RECT::default();
            let mut class = [0; 128];
            let n = GetClassNameW(hwnd, &mut class) as usize;
            let class = String::from_utf16_lossy(&class[..n]);
            let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
            let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
            if GetWindowRect(hwnd, &mut r).is_ok()
                && r.right - r.left > 24
                && r.bottom - r.top > 20
                && (class == "TrayNotifyWnd"
                    || (class == "Chrome_WidgetWin_1" && style & WS_POPUP.0 != 0)
                    || (r.right - r.left < 640 && r.bottom - r.top < 470)
                    || (style & WS_POPUP.0 != 0
                        && ex & (WS_EX_TOOLWINDOW.0 | WS_EX_NOACTIVATE.0 | WS_EX_TOPMOST.0) != 0))
            {
                let hit = WindowFromPoint(POINT {
                    x: (r.left + r.right) / 2,
                    y: (r.top + r.bottom) / 2,
                });
                let mut owner = 0;
                GetWindowThreadProcessId(hit, Some(&mut owner));
                state.visible.insert((
                    hwnd.0 as isize,
                    class,
                    owner == pid,
                    state.desktops.contains(&owner),
                    [r.left, r.top, r.right, r.bottom],
                ));
            }
        }
        true.into()
    }
}
unsafe extern "system" fn banner_proc(
    hwnd: HWND,
    msg: u32,
    wp: windows::Win32::Foundation::WPARAM,
    lp: LPARAM,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::{Foundation::LRESULT, Graphics::Gdi::*};
    unsafe {
        match msg {
            WM_PAINT => {
                let mut paint = PAINTSTRUCT::default();
                let dc = BeginPaint(hwnd, &mut paint);
                let mut rect = RECT::default();
                let _ = GetClientRect(hwnd, &mut rect);
                FillRect(dc, &rect, GetSysColorBrush(COLOR_WINDOW));
                SetTextColor(
                    dc,
                    windows::Win32::Foundation::COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
                );
                SetBkMode(dc, TRANSPARENT);
                let mut label: Vec<u16> = "MAC Desktop · 原生弹窗显示测试".encode_utf16().collect();
                DrawTextW(
                    dc,
                    &mut label,
                    &mut rect,
                    DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                );
                let _ = EndPaint(hwnd, &paint);
                LRESULT(0)
            }
            WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize),
            _ => DefWindowProcW(hwnd, msg, wp, lp),
        }
    }
}
fn sample_banner() -> windows::core::Result<()> {
    use windows::core::w;
    unsafe {
        let origin = GetForegroundWindow();
        let right = GetSystemMetrics(SM_CXSCREEN) - 18;
        let bottom = GetSystemMetrics(SM_CYSCREEN) - 28;
        let instance = windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?.into();
        let class = WNDCLASSW {
            lpfnWndProc: Some(banner_proc),
            hInstance: instance,
            lpszClassName: w!("MACDesktopPopupTest"),
            ..Default::default()
        };
        if RegisterClassW(&class) == 0 {
            return Err(windows::core::Error::from_thread());
        }
        let popup = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW | WS_EX_TOPMOST,
            class.lpszClassName,
            w!("MAC Desktop   ·   原生弹窗显示测试"),
            WS_POPUP | WS_BORDER,
            right - 330,
            bottom - 110,
            330,
            110,
            None,
            None,
            Some(instance),
            None,
        )?;
        let _ = ShowWindow(popup, SW_SHOWNOACTIVATE);
        let mut total = 0;
        let mut hits = 0;
        let mut activated = false;
        let mut msg = MSG::default();
        for _ in 0..25 {
            while PeekMessageW(&mut msg, Some(popup), 0, 0, PM_REMOVE).as_bool() {
                DispatchMessageW(&msg);
            }
            let mut r = RECT::default();
            GetWindowRect(popup, &mut r)?;
            for (x, y) in [
                (r.left + 14, r.top + 14),
                (r.right - 14, r.top + 14),
                ((r.left + r.right) / 2, (r.top + r.bottom) / 2),
                (r.left + 14, r.bottom - 14),
                (r.right - 14, r.bottom - 14),
            ] {
                total += 1;
                let target = WindowFromPoint(POINT { x, y });
                if total == 1 && target != popup {
                    let mut pid = 0;
                    GetWindowThreadProcessId(target, Some(&mut pid));
                    println!("A different process received the first point: {pid}");
                }
                hits += usize::from(target == popup);
            }
            activated |= GetForegroundWindow() == popup;
            std::thread::sleep(Duration::from_millis(60));
        }
        DestroyWindow(popup)?;
        UnregisterClassW(class.lpszClassName, Some(instance))?;
        println!(
            "Sample window hits {hits}/{total}, activated={activated}, original focus preserved={}",
            GetForegroundWindow() == origin
        );
        assert_eq!(hits, total);
        assert!(!activated);
        Ok(())
    }
}
fn main() {
    if std::env::args().nth(1).as_deref() == Some("--sample") {
        return sample_banner().expect("native popup test");
    }
    let mut args = std::env::args().skip(1);
    let pids = |s: String| {
        s.split(',')
            .filter_map(|n| n.parse::<u32>().ok())
            .collect::<HashSet<_>>()
    };
    let mut state = Sample {
        clients: pids(args.next().unwrap()),
        desktops: pids(args.next().unwrap()),
        visible: HashSet::new(),
    };
    assert!(!state.clients.is_empty() && !state.desktops.is_empty());
    let start = Instant::now();
    let mut previous = HashSet::new();
    let mut count = 0;
    let duration = args.next().and_then(|v| v.parse().ok()).unwrap_or(180);
    while start.elapsed() < Duration::from_secs(duration) {
        state.visible.clear();
        unsafe {
            EnumWindows(Some(inspect), LPARAM(&mut state as *mut Sample as isize)).unwrap();
        }
        for (raw, class, hit, covered, [left, top, right, bottom]) in
            state.visible.difference(&previous)
        {
            let mut cursor = POINT::default();
            let mut pid = 0;
            let popup;
            unsafe {
                let hwnd = HWND(*raw as _);
                popup = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32 & WS_POPUP.0 != 0;
                let _ = GetCursorPos(&mut cursor);
                GetWindowThreadProcessId(hwnd, Some(&mut pid));
            }
            println!(
                "{} ms  pid={pid} hwnd={raw} class={class} popup={popup} client_hit={hit} desktop_hit={covered} rect={},{},{},{} cursor={},{}",
                start.elapsed().as_millis(),
                left,
                top,
                right,
                bottom,
                cursor.x,
                cursor.y
            );
            count += 1;
        }
        for (raw, class, ..) in previous.difference(&state.visible) {
            if !state.visible.iter().any(|entry| entry.0 == *raw) {
                println!("{} ms  closed={class}", start.elapsed().as_millis());
            }
        }
        previous.clone_from(&state.visible);
        std::thread::sleep(Duration::from_millis(35));
    }
    println!("Visible popup transitions: {count}");
}
