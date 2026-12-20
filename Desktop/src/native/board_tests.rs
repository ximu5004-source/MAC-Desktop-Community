use super::board_proc;
use windows::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    UI::{
        Shell::SetWindowSubclass,
        WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, GW_HWNDPREV, GetWindow, HTCLIENT, HWND_BOTTOM,
            HWND_TOP, HWND_TOPMOST, IsWindowVisible, MA_NOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
            SWP_NOSIZE, SWP_SHOWWINDOW, SendMessageW, SetWindowPos, WINDOW_EX_STYLE,
            WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_RBUTTONDOWN, WS_EX_TOPMOST, WS_POPUP,
        },
    },
};
use windows::core::w;

#[derive(Default)]
struct TestWindows(Vec<HWND>);

impl TestWindows {
    fn popup(&mut self, ex_style: WINDOW_EX_STYLE) -> HWND {
        let hwnd = unsafe {
            CreateWindowExW(
                ex_style,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                -32000,
                -32000,
                64,
                48,
                None,
                None,
                None,
                None,
            )
            .expect("create test popup")
        };
        self.0.push(hwnd);
        hwnd
    }
}

impl Drop for TestWindows {
    fn drop(&mut self) {
        while let Some(hwnd) = self.0.pop() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
        }
    }
}

fn is_above(upper: HWND, lower: HWND) -> bool {
    let mut current = lower;
    for _ in 0..4096 {
        let Ok(previous) = (unsafe { GetWindow(current, GW_HWNDPREV) }) else {
            return false;
        };
        if previous == upper {
            return true;
        }
        current = previous;
    }
    false
}

fn mouse_activate(hwnd: HWND, mouse_message: u32) -> LRESULT {
    let lp = LPARAM((((mouse_message as usize) << 16) | HTCLIENT as usize) as isize);
    unsafe {
        SendMessageW(
            hwnd,
            WM_MOUSEACTIVATE,
            Some(WPARAM(hwnd.0 as usize)),
            Some(lp),
        )
    }
}

#[test]
fn board_keeps_the_composited_frame_during_background_erase() {
    use windows::Win32::Graphics::Gdi::{
        CreateBitmap, CreateCompatibleDC, DeleteDC, DeleteObject, GetPixel, PatBlt, SelectObject,
        WHITENESS,
    };
    use windows::Win32::UI::WindowsAndMessaging::WM_ERASEBKGND;
    let mut windows = TestWindows::default();
    let board = windows.popup(WINDOW_EX_STYLE::default());
    unsafe {
        assert!(SetWindowSubclass(board, Some(board_proc), 2, 0).as_bool());
        let dc = CreateCompatibleDC(None);
        assert!(!dc.is_invalid());
        let bitmap = CreateBitmap(8, 8, 1, 1, None);
        let saved = SelectObject(dc, bitmap.into());
        let filled = PatBlt(dc, 0, 0, 8, 8, WHITENESS);
        let before = GetPixel(dc, 3, 3);
        let result = SendMessageW(board, WM_ERASEBKGND, Some(WPARAM(dc.0 as usize)), None);
        let after = GetPixel(dc, 3, 3);
        let _ = SelectObject(dc, saved);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(dc);
        assert!(filled.as_bool());
        assert_eq!(before.0, 0xffffff);
        assert_eq!(result, LRESULT(1));
        assert_eq!(before, after);
    }
}

#[test]
fn board_ignores_mouse_activation_and_stays_below_other_windows() {
    let mut windows = TestWindows::default();
    let board = windows.popup(WINDOW_EX_STYLE::default());
    let ordinary = windows.popup(WINDOW_EX_STYLE::default());
    let floating = windows.popup(WS_EX_TOPMOST);

    assert!(unsafe { SetWindowSubclass(board, Some(board_proc), 2, 0) }.as_bool());
    for (hwnd, insert_after) in [
        (board, HWND_BOTTOM),
        (ordinary, HWND_TOP),
        (floating, HWND_TOPMOST),
    ] {
        assert!(
            unsafe {
                SetWindowPos(
                    hwnd,
                    Some(insert_after),
                    -32000,
                    -32000,
                    64,
                    48,
                    SWP_NOACTIVATE | SWP_SHOWWINDOW,
                )
            }
            .is_ok()
        );
    }

    assert_eq!(
        mouse_activate(board, WM_LBUTTONDOWN),
        LRESULT(MA_NOACTIVATE as isize)
    );
    assert_eq!(
        mouse_activate(board, WM_RBUTTONDOWN),
        LRESULT(MA_NOACTIVATE as isize)
    );

    assert!(
        unsafe {
            SetWindowPos(
                board,
                Some(HWND_TOP),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
        }
        .is_ok()
    );
    assert!(is_above(floating, ordinary));
    assert!(is_above(ordinary, board));
    assert!(unsafe { IsWindowVisible(board).as_bool() });
    assert!(unsafe { IsWindowVisible(ordinary).as_bool() });
    assert!(unsafe { IsWindowVisible(floating).as_bool() });
}

#[test]
fn menu_and_dock_leave_the_active_window_in_place() {
    use windows::Win32::UI::WindowsAndMessaging::WS_EX_NOACTIVATE;
    let mut windows = TestWindows::default();
    let menu = windows.popup(WS_EX_NOACTIVATE);
    let dock = windows.popup(WS_EX_NOACTIVATE);
    assert!(unsafe { SetWindowSubclass(menu, Some(super::menu_proc), 3, 0) }.as_bool());
    super::dock_focus::watch(dock);
    for hwnd in [menu, dock] {
        for message in [WM_LBUTTONDOWN, WM_RBUTTONDOWN] {
            assert_eq!(
                mouse_activate(hwnd, message),
                LRESULT(MA_NOACTIVATE as isize)
            );
        }
    }
}

#[test]
fn status_window_leaves_every_menu_button_outside_its_region() {
    use super::popover;
    use windows::Win32::Graphics::Gdi::{CreateRectRgn, DeleteObject, GetWindowRgn, PtInRegion};
    let mut windows = TestWindows::default();
    let popup = windows.popup(WINDOW_EX_STYLE::default());
    let screen = crate::display::Screen {
        handle: 1,
        device: [0; 32],
        primary: true,
        left: -32000,
        top: -32000,
        width: 1920,
        height: 1080,
        dpi: 96,
    };
    super::OVERLAY.set(popup.0 as isize);
    popover::target(screen);
    popover::prepare(popup, true);
    popover::reveal(popup, None);
    unsafe {
        let region = CreateRectRgn(0, 0, 0, 0);
        assert_ne!(GetWindowRgn(popup, region).0, 0);
        for x in 0..448 {
            assert!(!PtInRegion(region, x, 16).as_bool());
            assert!(!PtInRegion(region, x, 32).as_bool());
            assert!(PtInRegion(region, x, 37).as_bool());
        }
        let _ = DeleteObject(region.into());
    }
    popover::cancel(popup);
    super::OVERLAY.set(0);
}
