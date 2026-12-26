//! A private message window for our own tray icon and the single optional
//! system shortcut. No input hooks or polling of the keyboard/mouse.
use desktop_activity::{Metric, Snapshot, prefs::Binding, rate, ratio};
use std::{
    sync::{
        Arc,
        atomic::{AtomicIsize, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, WPARAM},
        UI::{Input::KeyboardAndMouse::*, Shell::*, WindowsAndMessaging::*},
    },
    core::{PCWSTR, w},
};
pub enum Notice {
    Show,
    Toggle,
    Meter,
    Quit,
    HotkeyError(Binding),
    TrayError,
    Unavailable,
}
type Bus = async_channel::Sender<Notice>;
const ICON: u32 = WM_APP + 9;
const SIGNAL: u32 = WM_APP + 10;
const KEY: i32 = 0x1437;
enum Input {
    Config(bool, Option<Binding>),
    Point(f32, String),
    Alert(String),
    Exit,
}
struct Port {
    tx: mpsc::Sender<Input>,
    window: Arc<AtomicIsize>,
    ended: mpsc::Receiver<()>,
}
#[derive(Default)]
pub struct Host {
    port: Option<Port>,
    config: (bool, Option<Binding>),
    metric: Metric,
}
impl Host {
    pub fn set(
        &mut self,
        tray: bool,
        hotkey: Option<Binding>,
        metric: Metric,
    ) -> anyhow::Result<Option<async_channel::Receiver<Notice>>> {
        self.metric = metric;
        if self.config == (tray, hotkey) && self.port.is_some() {
            return Ok(None);
        }
        if !tray && hotkey.is_none() {
            self.port = None;
            self.config = (false, None);
            return Ok(None);
        }
        let mut inbox = None;
        if self.port.is_none() {
            let (tx, rx) = mpsc::channel();
            let (send, events) = async_channel::unbounded();
            let handle = Arc::new(AtomicIsize::new(0));
            let window = handle.clone();
            let (done, ended) = mpsc::channel();
            std::thread::Builder::new()
                .name("activity-status".into())
                .spawn(move || {
                    if pump(&handle, rx, &send).is_err() {
                        let _ = send.try_send(Notice::Unavailable);
                    }
                    handle.store(0, Ordering::Release);
                    let _ = done.send(());
                })?;
            self.port = Some(Port { tx, window, ended });
            inbox = Some(events)
        }
        self.config = (tray, hotkey);
        if let Some(port) = &self.port {
            port.post(Input::Config(tray, hotkey))
        }
        Ok(inbox)
    }
    pub fn display(&self, frame: &Snapshot) {
        if self.config.0
            && let Some(port) = &self.port
        {
            let m = frame.metrics;
            let mut val = self.metric.read(&m).unwrap_or(0.);
            if !self.metric.percent() {
                val = ((val / 1024. + 1.).log2() * 6.).min(100.)
            }
            let text = format!(
                "活动监视器\nCPU {}   内存 {}   GPU {}\n磁盘 {}   网络 {}",
                ratio(Some(m.cpu)),
                ratio(Some(m.memory)),
                ratio(m.gpu),
                rate(m.disk.total()),
                rate(m.network.total())
            );
            port.post(Input::Point(val, text))
        }
    }
    pub fn alert(&self, message: &str) {
        if let Some(port) = &self.port {
            port.post(Input::Alert(message.into()))
        }
    }
}
impl Port {
    fn post(&self, item: Input) {
        if self.tx.send(item).is_err() {
            return;
        }
        let h = self.window.load(Ordering::Acquire);
        if h != 0 {
            let _ = unsafe { PostMessageW(Some(HWND(h as _)), SIGNAL, WPARAM(0), LPARAM(0)) };
        }
    }
}
impl Drop for Port {
    fn drop(&mut self) {
        let h = self.window.load(Ordering::Acquire);
        if h != 0 {
            let _ =
                unsafe { PostMessageW(Some(HWND(h as _)), WM_CANCELMODE, WPARAM(0), LPARAM(0)) };
        }
        self.post(Input::Exit);
        let _ = self.ended.recv_timeout(Duration::from_millis(180));
    }
}
fn pump(handle: &AtomicIsize, input: mpsc::Receiver<Input>, bus: &Bus) -> anyhow::Result<()> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("MAC Desktop Activity Status"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?
    };
    handle.store(hwnd.0 as isize, Ordering::Release);
    let created = unsafe { RegisterWindowMessageW(w!("TaskbarCreated")) };
    let mut tray = Tray::new(hwnd);
    let mut bound = None;
    let mut enabled = false;
    let mut msg = MSG::default();
    'events: loop {
        loop {
            match input.try_recv() {
                Ok(Input::Config(show, listen)) => {
                    enabled = show;
                    if !show {
                        tray.remove()
                    } else if !tray.active && !tray.paint() {
                        let _ = bus.try_send(Notice::TrayError);
                    }
                    if listen != bound {
                        if bound.take().is_some() {
                            let _ = unsafe { UnregisterHotKey(Some(hwnd), KEY) };
                        }
                        if let Some(choice) = listen {
                            let mut mods = MOD_CONTROL | MOD_NOREPEAT;
                            if choice.alt {
                                mods |= MOD_ALT
                            }
                            if choice.shift {
                                mods |= MOD_SHIFT
                            }
                            if choice.supported()
                                && unsafe {
                                    RegisterHotKey(Some(hwnd), KEY, mods, choice.code as u32)
                                }
                                .is_ok()
                            {
                                bound = Some(choice);
                            } else {
                                let _ = bus.try_send(Notice::HotkeyError(choice));
                            }
                        }
                    }
                }
                Ok(Input::Point(val, tip)) if enabled => {
                    tray.bars.rotate_left(1);
                    tray.bars[7] = val.clamp(0., 100.).round() as u8;
                    tray.tip = tip;
                    if !tray.paint() {
                        let _ = bus.try_send(Notice::TrayError);
                    }
                }
                Ok(Input::Alert(text)) if enabled => tray.balloon(&text),
                Ok(Input::Exit) | Err(mpsc::TryRecvError::Disconnected) => break 'events,
                Err(mpsc::TryRecvError::Empty) => break,
                _ => (),
            }
        }
        if unsafe { GetMessageW(&mut msg, None, 0, 0) }.0 <= 0 {
            break;
        }
        match msg.message {
            SIGNAL => (),
            WM_HOTKEY if bound.is_some() && msg.wParam.0 == KEY as usize => {
                let _ = bus.try_send(Notice::Toggle);
            }
            ICON if enabled && msg.wParam.0 == 1 => match msg.lParam.0 as u32 {
                WM_LBUTTONUP | NIN_BALLOONUSERCLICK => {
                    let _ = bus.try_send(Notice::Show);
                }
                WM_RBUTTONUP => {
                    if let Some(e) = menu(hwnd) {
                        let _ = bus.try_send(e);
                    }
                }
                _ => (),
            },
            kind if kind == created && created != 0 && enabled => {
                tray.active = false;
                tray.paint();
            }
            WM_CLOSE | WM_DESTROY => break,
            _ => unsafe {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            },
        }
    }
    handle.store(0, Ordering::Release);
    if bound.is_some() {
        let _ = unsafe { UnregisterHotKey(Some(hwnd), KEY) };
    }
    tray.remove();
    let _ = unsafe { DestroyWindow(hwnd) };
    Ok(())
}
fn menu(hwnd: HWND) -> Option<Notice> {
    unsafe {
        let menu = CreatePopupMenu().ok()?;
        let _ = AppendMenuW(menu, MF_STRING, 1, w!("打开活动监视器"));
        let _ = AppendMenuW(menu, MF_STRING, 2, w!("显示或隐藏悬浮窗"));
        let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
        let _ = AppendMenuW(menu, MF_STRING, 3, w!("退出活动监视器"));
        let mut p = POINT::default();
        let _ = GetCursorPos(&mut p);
        let _ = SetForegroundWindow(hwnd);
        let choice = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON | TPM_RETURNCMD | TPM_NONOTIFY,
            p.x,
            p.y,
            None,
            hwnd,
            None,
        );
        let _ = DestroyMenu(menu);
        let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
        match choice.0 {
            1 => Some(Notice::Show),
            2 => Some(Notice::Meter),
            3 => Some(Notice::Quit),
            _ => None,
        }
    }
}
fn copy_text(out: &mut [u16], value: &str) {
    for (c, unit) in out.iter_mut().zip(value.encode_utf16()) {
        *c = unit
    }
    if let Some(last) = out.last_mut() {
        *last = 0
    }
}
struct Glyph(HICON);
impl Drop for Glyph {
    fn drop(&mut self) {
        let _ = unsafe { DestroyIcon(self.0) };
    }
}
fn graph(bars: [u8; 8]) -> windows::core::Result<Glyph> {
    let mut bits = [0u8; 32 * 32 * 4];
    let mask = [0u8; 128];
    for y in 0..32 {
        for x in 0..32 {
            let a = (x as i32 - 15).unsigned_abs().saturating_sub(10);
            let b = (y as i32 - 15).unsigned_abs().saturating_sub(10);
            if a * a + b * b > 32 {
                continue;
            }
            let i = (y * 32 + x) * 4;
            let high = bars[x / 4] as usize * 24 / 100;
            let c = if y >= 2 && y <= high + 2 && x % 4 != 3 && (1..=30).contains(&x) {
                if high >= 22 {
                    [82, 151, 251, 255]
                } else {
                    [188, 236, 54, 255]
                }
            } else {
                [55, 41, 30, 255]
            };
            bits[i..i + 4].copy_from_slice(&c)
        }
    }
    unsafe { CreateIcon(None, 32, 32, 1, 32, mask.as_ptr(), bits.as_ptr()) }.map(Glyph)
}
struct Tray {
    window: HWND,
    active: bool,
    bars: [u8; 8],
    tip: String,
    icon: Option<Glyph>,
}
impl Tray {
    fn new(window: HWND) -> Self {
        Self {
            window,
            active: false,
            bars: [0; 8],
            tip: "活动监视器".into(),
            icon: None,
        }
    }
    fn info(&self) -> NOTIFYICONDATAW {
        NOTIFYICONDATAW {
            cbSize: size_of::<NOTIFYICONDATAW>() as u32,
            hWnd: self.window,
            uID: 1,
            ..Default::default()
        }
    }
    fn paint(&mut self) -> bool {
        let mut d = self.info();
        let Ok(icon) = graph(self.bars) else {
            return false;
        };
        d.hIcon = icon.0;
        d.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        d.uCallbackMessage = ICON;
        copy_text(&mut d.szTip, &self.tip);
        let ok = (self.active && unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) }.as_bool())
            || unsafe { Shell_NotifyIconW(NIM_ADD, &d) }.as_bool();
        if ok {
            self.icon = Some(icon);
            self.active = true
        }
        ok
    }
    fn balloon(&self, text: &str) {
        if !self.active {
            return;
        }
        let mut d = self.info();
        d.uFlags = NIF_INFO;
        d.dwInfoFlags = NIIF_INFO | NIIF_RESPECT_QUIET_TIME;
        copy_text(&mut d.szInfoTitle, "活动监视器");
        copy_text(&mut d.szInfo, text);
        let _ = unsafe { Shell_NotifyIconW(NIM_MODIFY, &d) };
    }
    fn remove(&mut self) {
        if self.active {
            let _ = unsafe { Shell_NotifyIconW(NIM_DELETE, &self.info()) };
        }
        self.active = false;
        self.icon = None;
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_chart_releases_icons() {
        use windows::Win32::System::Threading::*;
        let n = || unsafe { GetGuiResources(GetCurrentProcess(), GR_USEROBJECTS) };
        let before = n();
        for i in 0..512 {
            let _owned = graph([(i % 101) as u8; 8]).unwrap();
        }
        assert!(n() <= before + 4)
    }
}
