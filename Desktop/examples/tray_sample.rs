use std::{
    env,
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
    thread,
    time::{Duration, Instant},
};

use windows::{
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, WPARAM},
        System::LibraryLoader::GetModuleHandleW,
        UI::{
            Shell::{
                NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NIN_BALLOONHIDE,
                NIN_BALLOONSHOW, NIN_BALLOONTIMEOUT, NIN_BALLOONUSERCLICK, NIN_POPUPCLOSE,
                NIN_POPUPOPEN, NIN_SELECT, NOTIFYICONDATAW, Shell_NotifyIconW,
            },
            WindowsAndMessaging::{
                AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu,
                DestroyWindow, DispatchMessageW, EndMenu, GetCursorPos, HICON, IDI_APPLICATION,
                IDI_INFORMATION, IDI_WARNING, KillTimer, LoadIconW, MF_STRING, MSG, PM_REMOVE,
                PeekMessageW, PostMessageW, RegisterClassW, SetForegroundWindow, SetTimer,
                TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
                WM_CONTEXTMENU, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MBUTTONDBLCLK,
                WM_MBUTTONDOWN, WM_MBUTTONUP, WM_MOUSEMOVE, WM_NULL, WM_QUIT, WM_RBUTTONDBLCLK,
                WM_RBUTTONDOWN, WM_RBUTTONUP, WM_TIMER, WM_XBUTTONDBLCLK, WM_XBUTTONDOWN,
                WM_XBUTTONUP, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
            },
        },
    },
    core::{Error, Result, w},
};

const TRAY_CALLBACK_MESSAGE: u32 = WM_APP + 1;
const RUN_DEFAULT_SECONDS: u64 = 15;
const RUN_MAX_SECONDS: u64 = 90;
const NIN_KEYSELECT: u32 = NIN_SELECT + 1;
const ICON_A_ID: u32 = 0x4d41_0001;
const ICON_B_ID: u32 = 0x4d41_0002;
const ICON_C_ID: u32 = 0x4d41_0003;
const MENU_TIMER_ID: usize = 0x4d41_0001;
const MENU_TEST_A_ID: usize = 1;
const MENU_TEST_B_ID: usize = 2;
static MENU_MODE: AtomicBool = AtomicBool::new(false);

struct TestWindow(HWND);

impl Drop for TestWindow {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}

struct ExpirationTimer {
    window: HWND,
    id: usize,
}

impl ExpirationTimer {
    fn new(window: HWND, duration: Duration) -> Result<Self> {
        let timeout_ms = duration.as_millis() as u32;
        let id = unsafe { SetTimer(Some(window), MENU_TIMER_ID, timeout_ms, None) };
        if id == 0 {
            return Err(Error::from_thread());
        }
        Ok(Self { window, id })
    }
}

impl Drop for ExpirationTimer {
    fn drop(&mut self) {
        unsafe {
            let _ = KillTimer(Some(self.window), self.id);
        }
    }
}

struct TestMenu(windows::Win32::UI::WindowsAndMessaging::HMENU);

impl TestMenu {
    fn new() -> Result<Self> {
        unsafe { CreatePopupMenu() }.map(Self)
    }
}

impl Drop for TestMenu {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

struct TrayIcons {
    window: HWND,
    registered: Vec<NOTIFYICONDATAW>,
}

impl TrayIcons {
    fn new(window: HWND) -> Self {
        Self {
            window,
            registered: Vec::new(),
        }
    }

    fn add(&mut self, id: u32, icon: HICON, label: &str) -> Result<()> {
        let mut data = NOTIFYICONDATAW {
            cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: id,
            uFlags: NIF_MESSAGE | NIF_TIP | NIF_ICON,
            uCallbackMessage: TRAY_CALLBACK_MESSAGE,
            hIcon: icon,
            ..Default::default()
        };
        for (slot, unit) in data.szTip.iter_mut().zip(label.encode_utf16()) {
            *slot = unit;
        }

        let added = unsafe { Shell_NotifyIconW(NIM_ADD, &data) };
        if !added.as_bool() {
            return Err(Error::from_thread());
        }
        self.registered.push(data);
        Ok(())
    }
}

impl Drop for TrayIcons {
    fn drop(&mut self) {
        for data in self.registered.iter().rev() {
            unsafe {
                let _ = Shell_NotifyIconW(NIM_DELETE, data);
            }
        }
    }
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_TIMER && wparam.0 == MENU_TIMER_ID {
        unsafe {
            let _ = KillTimer(Some(hwnd), MENU_TIMER_ID);
            let _ = EndMenu();
        }
        return LRESULT(0);
    }
    if message == TRAY_CALLBACK_MESSAGE {
        let id = wparam.0 as u32;
        let label = tray_icon_label(id).unwrap_or("unknown");
        let event = lparam.0 as u32;
        if MENU_MODE.load(Ordering::Relaxed)
            && matches!(event, WM_RBUTTONUP | WM_CONTEXTMENU)
            && tray_icon_label(id).is_some()
        {
            show_test_menu(hwnd, id, label);
            return LRESULT(0);
        }
        let event_name = tray_event_name(event);
        let mut stdout = io::stdout().lock();
        let _ = writeln!(
            stdout,
            "tray_callback uID={id} label={label} lParam={} event={event_name}",
            lparam.0
        );
        return LRESULT(0);
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn show_test_menu(hwnd: HWND, icon_id: u32, label: &str) {
    let result = (|| -> Result<()> {
        let menu = TestMenu::new()?;
        unsafe {
            AppendMenuW(menu.0, MF_STRING, MENU_TEST_A_ID, w!("Test &A"))?;
            AppendMenuW(menu.0, MF_STRING, MENU_TEST_B_ID, w!("Test &B"))?;
            let mut cursor = windows::Win32::Foundation::POINT::default();
            GetCursorPos(&mut cursor)?;
            if !SetForegroundWindow(hwnd).as_bool() {
                return Err(Error::from_thread());
            }
            let mut stdout = io::stdout().lock();
            let _ = writeln!(stdout, "menu_open uID={icon_id} label={label}");
            let _ = stdout.flush();
            drop(stdout);

            let selected = TrackPopupMenu(
                menu.0,
                TPM_RETURNCMD | TPM_RIGHTBUTTON,
                cursor.x,
                cursor.y,
                None,
                hwnd,
                None,
            )
            .0;
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let mut stdout = io::stdout().lock();
            match selected as usize {
                MENU_TEST_A_ID => {
                    let _ = writeln!(stdout, "menu_choice id={selected} label=Test A");
                }
                MENU_TEST_B_ID => {
                    let _ = writeln!(stdout, "menu_choice id={selected} label=Test B");
                }
                _ => {
                    let _ = writeln!(stdout, "menu_cancelled uID={icon_id} label={label}");
                }
            }
            let _ = stdout.flush();
        }
        Ok(())
    })();
    if let Err(error) = result {
        let mut stdout = io::stdout().lock();
        let _ = writeln!(stdout, "menu_error uID={icon_id} error={error}");
        let _ = stdout.flush();
    }
}

fn tray_icon_label(id: u32) -> Option<&'static str> {
    match id {
        ICON_A_ID => Some("MAC-Tray-Check-A"),
        ICON_B_ID => Some("MAC-Tray-Check-B"),
        ICON_C_ID => Some("MAC-Tray-Check-C"),
        _ => None,
    }
}

fn tray_event_name(event: u32) -> &'static str {
    match event {
        WM_MOUSEMOVE => "WM_MOUSEMOVE",
        WM_LBUTTONDOWN => "WM_LBUTTONDOWN",
        WM_LBUTTONUP => "WM_LBUTTONUP",
        WM_LBUTTONDBLCLK => "WM_LBUTTONDBLCLK",
        WM_RBUTTONDOWN => "WM_RBUTTONDOWN",
        WM_RBUTTONUP => "WM_RBUTTONUP",
        WM_RBUTTONDBLCLK => "WM_RBUTTONDBLCLK",
        WM_MBUTTONDOWN => "WM_MBUTTONDOWN",
        WM_MBUTTONUP => "WM_MBUTTONUP",
        WM_MBUTTONDBLCLK => "WM_MBUTTONDBLCLK",
        WM_XBUTTONDOWN => "WM_XBUTTONDOWN",
        WM_XBUTTONUP => "WM_XBUTTONUP",
        WM_XBUTTONDBLCLK => "WM_XBUTTONDBLCLK",
        WM_CONTEXTMENU => "WM_CONTEXTMENU",
        NIN_SELECT => "NIN_SELECT",
        NIN_KEYSELECT => "NIN_KEYSELECT",
        NIN_BALLOONSHOW => "NIN_BALLOONSHOW",
        NIN_BALLOONHIDE => "NIN_BALLOONHIDE",
        NIN_BALLOONTIMEOUT => "NIN_BALLOONTIMEOUT",
        NIN_BALLOONUSERCLICK => "NIN_BALLOONUSERCLICK",
        NIN_POPUPOPEN => "NIN_POPUPOPEN",
        NIN_POPUPCLOSE => "NIN_POPUPCLOSE",
        _ => "UNKNOWN",
    }
}

fn main() -> std::result::Result<(), Box<dyn std::error::Error>> {
    let Some((menu_mode, seconds)) = requested_mode()? else {
        println!("Usage:");
        println!("  cargo run --example tray_sample -- --run [seconds]  (default 15, maximum 90)");
        println!("  cargo run --example tray_sample -- --menu [seconds] (default 15, maximum 90)");
        return Ok(());
    };

    run(Duration::from_secs(seconds), menu_mode)?;
    Ok(())
}

fn requested_mode() -> io::Result<Option<(bool, u64)>> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        None => Ok(None),
        Some("--run") => {
            parse_mode_duration(&mut args, false).map(|seconds| Some((false, seconds)))
        }
        Some("--menu") => parse_mode_duration(&mut args, true).map(|seconds| Some((true, seconds))),
        Some("--help") | Some("-h") => Ok(None),
        Some(_) => Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "usage: tray_sample --run [seconds] or --menu [seconds], where seconds is from 1 to 90",
        )),
    }
}

fn parse_mode_duration(
    args: &mut impl Iterator<Item = String>,
    menu_mode: bool,
) -> io::Result<u64> {
    let seconds = match args.next() {
        Some(value) => value.parse::<u64>().map_err(|_| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "seconds must be an integer from 1 to 90",
            )
        })?,
        None => RUN_DEFAULT_SECONDS,
    };
    if args.next().is_some() || !(1..=RUN_MAX_SECONDS).contains(&seconds) {
        let mode = if menu_mode { "--menu" } else { "--run" };
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!("usage: tray_sample {mode} [seconds], where seconds is from 1 to 90"),
        ));
    }
    Ok(seconds)
}

fn run(duration: Duration, menu_mode: bool) -> Result<()> {
    MENU_MODE.store(menu_mode, Ordering::Relaxed);
    let instance: HINSTANCE = unsafe { GetModuleHandleW(None)?.into() };
    let class = WNDCLASSW {
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: w!("MACDesktopTraySampleWindow"),
        ..Default::default()
    };
    if unsafe { RegisterClassW(&class) } == 0 {
        return Err(Error::from_thread());
    }

    let hwnd = unsafe {
        CreateWindowExW(
            if menu_mode {
                Default::default()
            } else {
                WS_EX_TOOLWINDOW
            },
            class.lpszClassName,
            w!("MAC Desktop tray sample"),
            if menu_mode {
                windows::Win32::UI::WindowsAndMessaging::WS_OVERLAPPEDWINDOW
            } else {
                WS_POPUP
            },
            50,
            320,
            340,
            120,
            None,
            None,
            Some(instance),
            None,
        )?
    };
    let _window = TestWindow(hwnd);
    if menu_mode {
        use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindow};
        unsafe {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        }
    }
    let mut tray = TrayIcons::new(hwnd);

    let entries = [
        (ICON_A_ID, IDI_APPLICATION, "MAC-Tray-Check-A"),
        (ICON_B_ID, IDI_WARNING, "MAC-Tray-Check-B"),
        (ICON_C_ID, IDI_INFORMATION, "MAC-Tray-Check-C"),
    ];
    for (id, resource, label) in entries {
        let icon = unsafe { LoadIconW(None, resource)? };
        tray.add(id, icon, label)?;
    }

    let _expiration_timer = if menu_mode {
        Some(ExpirationTimer::new(hwnd, duration)?)
    } else {
        None
    };
    println!(
        "Added three test tray icons for {} seconds.",
        duration.as_secs()
    );
    if menu_mode {
        println!("Right-click a test icon to open the Win32 test menu (Test A or Test B).");
    } else {
        println!("Click an icon or right-click it to check the notification callback.");
    }

    let deadline = Instant::now() + duration;
    let mut message = MSG::default();
    'pump: loop {
        if Instant::now() >= deadline {
            break;
        }
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            if message.message == WM_QUIT || Instant::now() >= deadline {
                break 'pump;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        thread::sleep(Duration::from_millis(20));
    }

    println!("Tray sample finished.");
    Ok(())
}
