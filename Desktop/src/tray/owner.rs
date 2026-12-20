use crate::shell;
use std::collections::HashMap;
use windows::{
    Win32::{
        Foundation::{HWND, RECT},
        UI::{
            Shell::{NOTIFYICONIDENTIFIER, Shell_NotifyIconGetRect},
            WindowsAndMessaging::{FindWindowExW, GetWindowThreadProcessId, HWND_MESSAGE},
        },
    },
    core::GUID,
};
use winreg::RegKey;

#[derive(Default)]
pub(super) struct Owners {
    guids: Vec<(GUID, String)>,
    uids: HashMap<String, Vec<u32>>,
}

impl Owners {
    pub fn register(&mut self, key: &RegKey, path: &str) {
        if let Ok(value) = key.get_value::<String, _>("IconGuid")
            && let Ok(guid) = GUID::try_from(value.trim_matches(['{', '}']))
        {
            self.guids.push((guid, path.to_owned()));
        } else if let Ok(uid) = key.get_value::<u32, _>("UID") {
            self.uids.entry(path.to_lowercase()).or_default().push(uid);
        }
    }

    // A registry record is usable only if Explorer locates that live icon
    // inside the unnamed button. Collapsed icons have no usable screen bounds.
    pub fn at(&self, button: RECT) -> Option<String> {
        if button.right <= button.left || button.bottom <= button.top {
            return None;
        }
        let matches = |id: NOTIFYICONIDENTIFIER| {
            let Ok(icon) = (unsafe { Shell_NotifyIconGetRect(&id) }) else {
                return false;
            };
            inside(button, icon)
        };
        let cb_size = size_of::<NOTIFYICONIDENTIFIER>() as u32;
        for (guid, path) in &self.guids {
            if matches(NOTIFYICONIDENTIFIER {
                cbSize: cb_size,
                guidItem: *guid,
                ..Default::default()
            }) {
                return Some(path.clone());
            }
        }
        let mut processes = HashMap::new();
        for parent in [None, Some(HWND_MESSAGE)] {
            let mut after: Option<HWND> = None;
            while let Ok(window) = unsafe { FindWindowExW(parent, after, None, None) } {
                after = Some(window);
                let mut pid = 0;
                unsafe {
                    GetWindowThreadProcessId(window, Some(&mut pid));
                }
                let Some(path) = processes.entry(pid).or_insert_with(|| {
                    shell::window_executable(window).map(|p| p.to_string_lossy().into_owned())
                }) else {
                    continue;
                };
                let Some(ids) = self.uids.get(&path.to_lowercase()) else {
                    continue;
                };
                if ids.iter().any(|&uid| {
                    matches(NOTIFYICONIDENTIFIER {
                        cbSize: cb_size,
                        hWnd: window,
                        uID: uid,
                        ..Default::default()
                    })
                }) {
                    return Some(path.clone());
                }
            }
        }
        None
    }
}

fn inside(button: RECT, icon: RECT) -> bool {
    icon.left < icon.right
        && icon.top < icon.bottom
        && (button.left..button.right).contains(&icon.left.midpoint(icon.right))
        && (button.top..button.bottom).contains(&icon.top.midpoint(icon.bottom))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn bounds_match_only_a_live_icon_in_the_requested_slot() {
        let button = RECT {
            left: -50,
            top: 50,
            right: -18,
            bottom: 98,
        };
        let icon = RECT {
            left: -43,
            top: 66,
            right: -25,
            bottom: 82,
        };
        assert!(inside(button, icon));
        assert!(!inside(button, RECT::default()));
        assert!(!inside(
            button,
            RECT {
                left: -11,
                right: 7,
                ..icon
            }
        ));
    }
}
