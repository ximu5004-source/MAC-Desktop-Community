use std::{env, time::Duration};

use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
                Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, GetCursorPos, GetMessageW, HICON, HMENU,
                IDI_APPLICATION, KillTimer, LoadIconW, MF_STRING, MSG, PostMessageW,
                PostQuitMessage, RegisterClassW, SW_SHOWNORMAL, SetForegroundWindow, SetTimer,
                ShowWindow, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage,
                WM_APP, WM_CLOSE, WM_CONTEXTMENU, WM_LBUTTONUP, WM_NULL, WM_QUIT, WM_RBUTTONUP,
                WM_TIMER, WNDCLASSW, WS_OVERLAPPEDWINDOW,
            },
        },
    },
    core::{Error, Result, w},
};

const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const TRAY_ICON_ID: u32 = 1;
const TIMER_ID: usize = 1;
const TIMEOUT_MS: u32 = Duration::from_secs(8 * 60).as_millis() as u32;
const MENU_SHOW_WINDOW: usize = 1;
const MENU_EXIT_APPLICATION: usize = 2;

struct Window(HWND);

impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct TrayIcon {
    data: NOTIFYICONDATAW,
}

impl TrayIcon {
    fn add(hwnd: HWND, icon: HICON) -> Result<Self> {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: hwnd,
            uID: TRAY_ICON_ID,
            uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
            uCallbackMessage: TRAY_CALLBACK_MESSAGE,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, unit) in data.szTip.iter_mut().zip("Dock Quit Check".encode_utf16()) {
            *slot = unit;
        }
        if !unsafe { Shell_NotifyIconW(NIM_ADD, &data) }.as_bool() {
            return Err(Error::from_thread());
        }
        Ok(Self { data })
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        unsafe {
            let _ = Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

struct PopupMenu(HMENU);

impl PopupMenu {
    fn new() -> Result<Self> {
        unsafe { CreatePopupMenu() }.map(Self)
    }
}

impl Drop for PopupMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        TRAY_CALLBACK_MESSAGE => {
            match lparam.0 as u32 {
                WM_LBUTTONUP => show_window(hwnd),
                WM_RBUTTONUP | WM_CONTEXTMENU => show_context_menu(hwnd),
                _ => {}
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            unsafe {
                let _ = ShowWindow(hwnd, windows::Win32::UI::WindowsAndMessaging::SW_HIDE);
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == TIMER_ID => {
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn show_window(hwnd: HWND) {
    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
        let _ = SetForegroundWindow(hwnd);
    }
}

fn show_context_menu(hwnd: HWND) {
    let result = (|| -> Result<()> {
        let menu = PopupMenu::new()?;
        unsafe {
            AppendMenuW(menu.0, MF_STRING, MENU_SHOW_WINDOW, w!("显示窗口"))?;
            AppendMenuW(menu.0, MF_STRING, MENU_EXIT_APPLICATION, w!("退出应用"))?;
            let mut cursor = windows::Win32::Foundation::POINT::default();
            GetCursorPos(&mut cursor)?;
            let _ = SetForegroundWindow(hwnd);
            let selected = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                None,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            match selected.0 as usize {
                MENU_SHOW_WINDOW => show_window(hwnd),
                MENU_EXIT_APPLICATION => PostQuitMessage(0),
                _ => {}
            }
        }
        Ok(())
    })();
    if let Err(error) = result {
        eprintln!("Could not show the tray menu: {error}");
    }
}

fn run() -> Result<()> {
    let instance = unsafe { GetModuleHandleW(None)?.into() };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: w!("DockQuitCheckWindowClass"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(Error::from_thread());
    }

    let hwnd = unsafe {
        CreateWindowExW(
            Default::default(),
            class.lpszClassName,
            w!("Dock Quit Check"),
            WS_OVERLAPPEDWINDOW,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            windows::Win32::UI::WindowsAndMessaging::CW_USEDEFAULT,
            480,
            240,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    let _window = Window(hwnd);
    let icon = unsafe { LoadIconW(None, IDI_APPLICATION)? };
    let _tray_icon = TrayIcon::add(hwnd, icon)?;
    let timer = unsafe { SetTimer(Some(hwnd), TIMER_ID, TIMEOUT_MS, None) };
    if timer == 0 {
        return Err(Error::from_thread());
    }

    unsafe {
        let _ = ShowWindow(hwnd, SW_SHOWNORMAL);
    }
    println!("Dock Quit Check is running for up to 8 minutes.");
    println!("Left-click the tray icon to show the window; right-click for its menu.");

    let mut message = MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == -1 {
            let _ = unsafe { KillTimer(Some(hwnd), timer) };
            return Err(Error::from_thread());
        }
        if result.0 == 0 || message.message == WM_QUIT {
            break;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    unsafe {
        let _ = KillTimer(Some(hwnd), timer);
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    if args.next().as_deref() == Some("--run") && args.next().is_none() {
        run()
    } else {
        println!("Usage: dock_quit_check --run");
        Ok(())
    }
}
