use super::*;
use windows::Win32::{
    Foundation::{LPARAM, RECT},
    UI::{
        HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
        WindowsAndMessaging::MONITORINFOF_PRIMARY,
    },
};

pub type Device = [u16; 32];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Screen {
    pub handle: isize,
    pub device: Device,
    pub primary: bool,
    pub dpi: u32,
    pub left: i32,
    pub top: i32,
    pub width: i32,
    pub height: i32,
}

impl Screen {
    pub fn scale(self) -> f32 {
        self.dpi as f32 / 96.
    }
    pub fn bounds(self) -> gpui::Bounds<gpui::Pixels> {
        use gpui::{Bounds, point, px, size};
        let logical = |n: i32| px(n as f32 / self.scale());
        Bounds::new(
            point(logical(self.left), logical(self.top)),
            size(logical(self.width), logical(self.height)),
        )
    }
    pub fn size(self) -> [f32; 2] {
        [
            self.width as f32 / self.scale(),
            self.height as f32 / self.scale(),
        ]
    }
    pub fn id(self) -> gpui::DisplayId {
        gpui::DisplayId::new(self.handle as u64)
    }
    pub fn name(self) -> String {
        String::from_utf16_lossy(&self.device)
            .trim_end_matches('\0')
            .to_owned()
    }
    pub fn contains(self, x: i32, y: i32) -> bool {
        (self.left..self.left + self.width).contains(&x)
            && (self.top..self.top + self.height).contains(&y)
    }
}

unsafe extern "system" fn collect(
    h: HMONITOR,
    _: HDC,
    _: *mut RECT,
    param: LPARAM,
) -> windows::core::BOOL {
    unsafe {
        let mut info = MONITORINFOEXW::default();
        info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
        if GetMonitorInfoW(h, &mut info.monitorInfo).as_bool() {
            let r = info.monitorInfo.rcMonitor;
            if r.right > r.left && r.bottom > r.top {
                let (mut dpi, mut y) = (96, 96);
                let _ = GetDpiForMonitor(h, MDT_EFFECTIVE_DPI, &mut dpi, &mut y);
                let screens = &mut *(param.0 as *mut Vec<Screen>);
                screens.push(Screen {
                    device: info.szDevice,
                    handle: h.0 as isize,
                    primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                    dpi: dpi.max(96),
                    left: r.left,
                    top: r.top,
                    width: r.right - r.left,
                    height: r.bottom - r.top,
                });
            }
        }
    }
    true.into()
}

// Populated only by a private desktop integration test. Both Docks are real
// windows. The second rectangle does not change the machine's monitor topology.
#[cfg(test)]
pub(crate) static EXTRA_SCREEN: std::sync::OnceLock<Screen> = std::sync::OnceLock::new();

pub fn screens() -> Vec<Screen> {
    let mut out = Vec::<Screen>::new();
    if !unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect),
            LPARAM(&mut out as *mut _ as isize),
        )
    }
    .as_bool()
    {
        return Vec::new();
    }
    #[cfg(test)]
    if out.len() == 1
        && let Some(extra) = EXTRA_SCREEN.get()
    {
        out.push(*extra);
    }
    out.sort_by_key(|s| (!s.primary, s.device));
    out.dedup_by_key(|s| s.device);
    out
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Monitor {
    pub screen: Screen,
    pub label: String,
    pub key: String,
    pub copies: usize,
}
pub fn monitors(screens: &[Screen]) -> Vec<Monitor> {
    let sources = paths().unwrap_or_default();
    screens
        .iter()
        .enumerate()
        .map(|(i, &screen)| {
            let mut names = Vec::new();
            let mut key = screen.name();
            for (_, label, path) in sources.iter().filter(|(s, _, _)| s.device == screen.device) {
                if names.is_empty() && !path.is_empty() {
                    key = path.clone();
                }
                names.push(label.as_str());
            }
            Monitor {
                screen,
                key,
                copies: names.len().max(1),
                label: if names.is_empty() {
                    format!("显示器 {}", i + 1)
                } else {
                    names.join(" / ")
                },
            }
        })
        .collect()
}
pub fn desktop_monitor(monitors: &[Monitor], preferred: Option<&str>) -> Option<Screen> {
    preferred
        .and_then(|key| monitors.iter().find(|m| m.key == key))
        .or_else(|| monitors.iter().find(|m| m.screen.primary))
        .or_else(|| monitors.first())
        .map(|m| m.screen)
}

pub fn selected_device(monitors: &[Monitor], selected: Option<Device>) -> Option<Device> {
    selected
        .filter(|device| monitors.iter().any(|m| m.screen.device == *device))
        .or_else(|| desktop_monitor(monitors, None).map(|s| s.device))
}

pub fn diagram(screens: &[Screen], width: f32, height: f32) -> Vec<[f32; 4]> {
    let Some(left) = screens.iter().map(|s| s.left).min() else {
        return vec![];
    };
    let top = screens.iter().map(|s| s.top).min().unwrap();
    let w = (screens.iter().map(|s| s.left + s.width).max().unwrap() - left) as f32;
    let h = (screens.iter().map(|s| s.top + s.height).max().unwrap() - top) as f32;
    let scale = (width / w).min(height / h);
    let (x, y) = ((width - w * scale) * 0.5, (height - h * scale) * 0.5);
    screens
        .iter()
        .map(|s| {
            [
                x + (s.left - left) as f32 * scale,
                y + (s.top - top) as f32 * scale,
                s.width as f32 * scale,
                s.height as f32 * scale,
            ]
        })
        .collect()
}
