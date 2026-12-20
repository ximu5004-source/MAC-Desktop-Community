use crate::shell;
use std::{collections::HashSet, time::Duration};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, POINT, RECT},
        Graphics::Gdi::*,
        UI::WindowsAndMessaging::*,
    },
    core::BOOL,
};

fn menu_class(class: &str) -> bool {
    class == "#32768" || (class.starts_with("Qt") && class.ends_with("QWindowPopupSaveBits"))
}

fn known_menu(window: HWND) -> bool {
    let mut class = [0u16; 96];
    let len = unsafe { GetClassNameW(window, &mut class) } as usize;
    menu_class(&String::from_utf16_lossy(&class[..len]))
}

unsafe extern "system" fn collect(window: HWND, data: LPARAM) -> BOOL {
    unsafe {
        if IsWindowVisible(window).as_bool() {
            let style = GetWindowLongPtrW(window, GWL_STYLE) as u32;
            // Qt can give a menu its own class without setting WS_POPUP.
            if known_menu(window) || borderless_popup(style) {
                (*(data.0 as *mut HashSet<isize>)).insert(window.0 as isize);
            }
        }
        BOOL(1)
    }
}

fn borderless_popup(style: u32) -> bool {
    style & WS_POPUP.0 != 0 && style & (WS_CAPTION.0 | WS_THICKFRAME.0 | WS_DISABLED.0) == 0
}

fn visible() -> Option<HashSet<isize>> {
    let mut windows = HashSet::new();
    unsafe { EnumWindows(Some(collect), LPARAM((&raw mut windows) as isize)) }.ok()?;
    Some(windows)
}

fn touches_button(menu: RECT, button: RECT) -> bool {
    button.right > button.left
        && button.bottom > button.top
        && menu.right >= button.left
        && menu.left <= button.right
        && menu.bottom >= button.top
        && menu.top <= button.bottom
}

pub(super) fn unrelated_menus(button: Option<RECT>) -> Option<HashSet<isize>> {
    let mut menus = visible()?;
    if let Some(button) = button {
        // A client can reuse the menu already attached to its Explorer button.
        menus.retain(|&raw| {
            let mut rect = RECT::default();
            (unsafe { GetWindowRect(HWND(raw as _), &mut rect).is_err() })
                || !known_menu(HWND(raw as _))
                || !touches_button(rect, button)
        });
    }
    Some(menus)
}

pub(super) struct Anchor {
    cursor: POINT,
    area: RECT,
}
impl Anchor {
    pub(super) fn at_cursor() -> Option<Self> {
        let mut cursor = POINT::default();
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            GetCursorPos(&mut cursor).ok()?;
            let monitor = MonitorFromPoint(cursor, MONITOR_DEFAULTTONEAREST);
            GetMonitorInfoW(monitor, &mut info)
                .as_bool()
                .then_some(Self {
                    cursor,
                    area: info.rcWork,
                })
        }
    }
    fn position(&self, rect: RECT) -> Option<(i32, i32)> {
        let POINT { x, y } = self.cursor;
        let (w, h) = (rect.right - rect.left, rect.bottom - rect.top);
        let a = self.area;
        if w < 20 || h < 16 || w > a.right - a.left || h > a.bottom - a.top {
            return None;
        }
        if rect.top >= a.top
            && rect.bottom <= a.bottom
            && rect.left >= a.left
            && rect.right <= a.right
            && self.near_cursor(rect)
        {
            return None;
        }
        let left = if x + w > a.right { x - w } else { x };
        let top = if y + h + 5 > a.bottom {
            y - h - 5
        } else {
            y + 5
        };
        Some((
            left.clamp(a.left, a.right - w),
            top.clamp(a.top, a.bottom - h),
        ))
    }
    // Some clients position their menu at the hidden Windows notification area.
    pub(super) fn place_menu(&self, path: &str, unrelated: HashSet<isize>) -> Option<Popup> {
        for delay in [0, 12, 24, 40, 64, 96, 120, 160, 200] {
            std::thread::sleep(Duration::from_millis(delay));
            let now = visible()?;
            for &raw in now.difference(&unrelated) {
                let window = HWND(raw as _);
                let mut rect = RECT::default();
                unsafe {
                    if GetWindowRect(window, &mut rect).is_err()
                        || !IsWindowVisible(window).as_bool()
                        || rect.right <= rect.left
                        || rect.bottom <= rect.top
                    {
                        continue;
                    }
                    let owner_matches = !path.is_empty()
                        && shell::window_executable(window)
                            .is_some_and(|p| p.to_string_lossy().eq_ignore_ascii_case(path));
                    let known = known_menu(window);
                    let nearby = self.near_cursor(rect);
                    if !(if known {
                        owner_matches || nearby
                    } else {
                        owner_matches && nearby
                    }) {
                        continue;
                    }
                    let thread = GetWindowThreadProcessId(window, None);
                    if known
                        && owner_matches
                        && let Some((x, y)) = self.position(rect)
                    {
                        let _ = SetWindowPos(
                            window,
                            None,
                            x,
                            y,
                            0,
                            0,
                            SWP_NOACTIVATE
                                | SWP_NOSIZE
                                | SWP_NOZORDER
                                | SWP_NOOWNERZORDER
                                | SWP_ASYNCWINDOWPOS,
                        );
                    }
                    return Some(Popup { raw, thread });
                }
            }
        }
        None
    }

    fn near_cursor(&self, rect: RECT) -> bool {
        (rect.left - 48..=rect.right + 48).contains(&self.cursor.x)
            && (rect.top - 48..=rect.bottom + 48).contains(&self.cursor.y)
    }
}

pub(super) struct Popup {
    raw: isize,
    thread: u32,
}

impl Popup {
    pub(super) fn window(&self) -> Option<HWND> {
        self.open().then_some(HWND(self.raw as _))
    }
    pub(super) fn open(&self) -> bool {
        unsafe {
            let window = HWND(self.raw as _);
            if self.thread == 0 {
                return false;
            }
            if IsWindowVisible(window).as_bool()
                && GetWindowThreadProcessId(window, None) == self.thread
            {
                return true;
            }
            // The owner can keep a submenu active while switching popup windows.
            let mut info = GUITHREADINFO {
                cbSize: size_of::<GUITHREADINFO>() as u32,
                ..Default::default()
            };
            GetGUIThreadInfo(self.thread, &mut info).is_ok()
                && info.flags.0 & (GUI_INMENUMODE.0 | GUI_POPUPMENUMODE.0) != 0
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }
    #[test]
    fn native_and_qt_menus_only() {
        assert!(menu_class("Qt51513QWindowPopupSaveBits"));
        assert!(menu_class("#32768"));
        for name in [
            "Qt51514QWindowIcon",
            "Chrome_WidgetWin_1",
            "tooltips_class32",
            "ToastChildWindowClass",
        ] {
            assert!(!menu_class(name));
        }
    }
    #[test]
    fn custom_popups_exclude_regular_windows_and_disabled_shadows() {
        assert!(borderless_popup(WS_POPUP.0 | WS_VISIBLE.0));
        assert!(!borderless_popup(WS_POPUP.0 | WS_DISABLED.0));
        assert!(!borderless_popup(WS_POPUP.0 | WS_CAPTION.0));
        assert!(!borderless_popup(WS_OVERLAPPEDWINDOW.0));
        assert!(menu_class("Qt51514QWindowPopupSaveBits"));
    }
    #[test]
    fn reused_menu_must_touch_its_windows_tray_button() {
        let menu = rect(3219, 1681, 3475, 2160);
        assert!(touches_button(menu, rect(3203, 2112, 3235, 2160)));
        assert!(!touches_button(menu, rect(3491, 2112, 3523, 2160)));
        assert!(!touches_button(menu, RECT::default()));
    }
    #[test]
    fn menu_clears_the_reserved_top_bar() {
        let anchor = Anchor {
            cursor: POINT { x: 3473, y: 16 },
            area: rect(0, 33, 3840, 2112),
        };
        assert_eq!(anchor.position(rect(3351, 16, 3473, 44)), Some((3473, 33)));
        assert_eq!(anchor.position(rect(3351, 33, 3473, 61)), None);
    }
    #[test]
    fn menu_follows_tray_icon_and_stays_on_the_clicked_monitor() {
        let anchor = Anchor {
            cursor: POINT { x: 2385, y: 783 },
            area: rect(0, 33, 3840, 2112),
        };
        assert_eq!(
            anchor.position(rect(3219, 1681, 3475, 2160)),
            Some((2385, 788))
        );
        assert_eq!(anchor.position(rect(2384, 800, 2640, 1279)), None);
        let other = Anchor {
            cursor: POINT { x: -10, y: 16 },
            area: rect(-1920, 33, 0, 1080),
        };
        assert_eq!(
            other.position(rect(3219, 1681, 3475, 2160)),
            Some((-266, 33))
        );
        assert_eq!(other.position(rect(0, 0, 2400, 300)), None);
    }
}
