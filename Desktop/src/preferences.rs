use windows::Win32::UI::{
    Accessibility::{FILTERKEYS, MOUSEKEYS, TOGGLEKEYS},
    WindowsAndMessaging::*,
};
use winreg::{RegKey, enums::*};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
pub fn cpu_name() -> String {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"HARDWARE\DESCRIPTION\System\CentralProcessor\0")
        .and_then(|k| k.get_value::<String, _>("ProcessorNameString"))
        .map(|s| s.trim().to_string())
        .unwrap_or_else(|_| "不可用".into())
}
pub fn version() -> String {
    let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey(r"SOFTWARE\Microsoft\Windows NT\CurrentVersion")
    else {
        return "Windows".to_owned();
    };
    let get = |k: &str| key.get_value::<String, _>(k).unwrap_or_default();
    let build = get("CurrentBuildNumber");
    let major = if build.parse::<u32>().unwrap_or(0) >= 22000 {
        11
    } else {
        10
    };
    format!(
        "Windows {major} {}   ·   {}   ·   {build}.{}",
        get("EditionID"),
        get("DisplayVersion"),
        key.get_value::<u32, _>("UBR").unwrap_or_default()
    )
}
const ADV: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced";
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
fn registry(id: &str) -> Option<(&'static str, &'static str, bool, bool)> {
    Some(match id {
        "appdark" => (THEME, "AppsUseLightTheme", true, true),
        "windark" => (THEME, "SystemUsesLightTheme", true, true),
        "winlight" => (THEME, "SystemUsesLightTheme", true, false),
        "transparent" => (THEME, "EnableTransparency", true, false),
        "accent" => (THEME, "ColorPrevalence", false, false),
        "scrollbar" => (
            r"Control Panel\Accessibility",
            "DynamicScrollbars",
            true,
            true,
        ),
        "taskview" => (ADV, "ShowTaskViewButton", true, false),
        "allbars" => (ADV, "MMTaskbarEnabled", true, false),
        "widgets" => (ADV, "TaskbarDa", true, false),
        "desktop" => (ADV, "TaskbarSd", true, false),
        "badges" => (ADV, "TaskbarBadges", true, false),
        "track" => (ADV, "Start_TrackProgs", true, false),
        "docs" => (ADV, "Start_TrackDocs", true, false),
        "clip" => (
            r"Software\Microsoft\Clipboard",
            "EnableClipboardHistory",
            false,
            false,
        ),
        "auto" => (
            r"Software\Microsoft\Windows\CurrentVersion\Explorer\AutoplayHandlers",
            "DisableAutoplay",
            false,
            true,
        ),
        "game" => (
            r"Software\Microsoft\GameBar",
            "AutoGameModeEnabled",
            true,
            false,
        ),
        "print" => (
            r"Control Panel\Keyboard",
            "PrintScreenKeyForSnippingEnabled",
            true,
            false,
        ),
        _ => return None,
    })
}
fn flag(flags: &mut u32, mask: u32, change: Option<bool>) -> bool {
    if let Some(on) = change {
        *flags = (*flags & !mask) | if on { mask } else { 0 };
    }
    *flags & mask != 0
}
// Unit and private-desktop tests can exercise the complete settings UI and
// read back their own writes without changing the logged-in user's preferences.
#[cfg(test)]
static STAGED: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<String, bool>>> =
    std::sync::LazyLock::new(Default::default);

pub fn access(id: &str, change: Option<bool>) -> Result<bool> {
    #[cfg(test)]
    {
        if let Some(next) = change {
            // Validate the id and availability just like a real read.
            access(id, None)?;
            STAGED.lock().insert(id.to_owned(), next);
            return Ok(next);
        }
        if let Some(value) = STAGED.lock().get(id) {
            return Ok(*value);
        }
    }
    if let Some((path, name, default, invert)) = registry(id) {
        let hkcu = RegKey::predef(HKEY_CURRENT_USER);
        if let Some(on) = change {
            let (key, _) = hkcu.create_subkey(path)?;
            key.set_value(name, &u32::from(on ^ invert))?;
            crate::system::broadcast();
        }
        let raw = match hkcu
            .open_subkey(path)
            .and_then(|k| k.get_value::<u32, _>(name))
        {
            Ok(n) => n != 0,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => default,
            Err(e) => return Err(e.into()),
        };
        return Ok(raw ^ invert);
    }
    let persist = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
    unsafe {
        macro_rules! keys {
            ($ty:ty,$read:ident,$write:ident,$mask:expr,$($field:tt)+)=>{{
                let mut value=<$ty>::default();
                let len=size_of::<$ty>() as u32;
                value.cbSize=len;
                SystemParametersInfoW($read,len,Some((&raw mut value).cast()),Default::default())?;
                let result=flag(&mut value.$($field)+,$mask,change);
                if change.is_some(){SystemParametersInfoW($write,len,Some((&raw mut value).cast()),persist)?;}
                return Ok(result)
            }}
        }
        let (get, set, ui) = match id {
            "sticky" | "sticky_hot" | "sticky_twice" | "sticky_cancel" | "sticky_sound"
            | "sticky_show" | "sticky_confirm" | "sticky_beep" => {
                use windows::Win32::UI::Accessibility::*;
                let bit = match id {
                    "sticky_hot" => SKF_HOTKEYACTIVE,
                    "sticky_twice" => SKF_TRISTATE,
                    "sticky_cancel" => SKF_TWOKEYSOFF,
                    "sticky_sound" => SKF_AUDIBLEFEEDBACK,
                    "sticky_show" => SKF_INDICATOR,
                    "sticky_confirm" => SKF_CONFIRMHOTKEY,
                    "sticky_beep" => SKF_HOTKEYSOUND,
                    _ => SKF_STICKYKEYSON,
                };
                keys!(
                    STICKYKEYS,
                    SPI_GETSTICKYKEYS,
                    SPI_SETSTICKYKEYS,
                    bit.0,
                    dwFlags.0
                )
            }
            "filter" | "filter_hot" | "filter_show" | "filter_sound" | "filter_confirm"
            | "filter_beep" => {
                let bit = match id {
                    "filter_hot" => FKF_HOTKEYACTIVE,
                    "filter_show" => FKF_INDICATOR,
                    "filter_sound" => FKF_CLICKON,
                    "filter_confirm" => FKF_CONFIRMHOTKEY,
                    "filter_beep" => FKF_HOTKEYSOUND,
                    _ => FKF_FILTERKEYSON,
                };
                keys!(
                    FILTERKEYS,
                    SPI_GETFILTERKEYS,
                    SPI_SETFILTERKEYS,
                    bit,
                    dwFlags
                )
            }
            "toggle" | "toggle_hot" | "toggle_confirm" | "toggle_beep" => {
                let bit = match id {
                    "toggle_hot" => TKF_HOTKEYACTIVE,
                    "toggle_confirm" => TKF_CONFIRMHOTKEY,
                    "toggle_beep" => TKF_HOTKEYSOUND,
                    _ => TKF_TOGGLEKEYSON,
                };
                keys!(
                    TOGGLEKEYS,
                    SPI_GETTOGGLEKEYS,
                    SPI_SETTOGGLEKEYS,
                    bit,
                    dwFlags
                )
            }
            "mousekeys" | "keys_mod" | "keys_num" | "keys_show" | "keys_hot" => {
                let bit = match id {
                    "keys_mod" => MKF_MODIFIERS,
                    "keys_num" => MKF_REPLACENUMBERS,
                    "keys_show" => MKF_INDICATOR,
                    "keys_hot" => MKF_HOTKEYACTIVE,
                    _ => MKF_MOUSEKEYSON,
                };
                keys!(MOUSEKEYS, SPI_GETMOUSEKEYS, SPI_SETMOUSEKEYS, bit, dwFlags)
            }
            "zoom_motion" => {
                let len = size_of::<ANIMATIONINFO>() as u32;
                let mut v = ANIMATIONINFO {
                    cbSize: len,
                    iMinAnimate: 0,
                };
                if let Some(on) = change {
                    v.iMinAnimate = i32::from(on);
                    SystemParametersInfoW(
                        SPI_SETANIMATION,
                        len,
                        Some((&raw mut v).cast()),
                        persist,
                    )?;
                }
                SystemParametersInfoW(
                    SPI_GETANIMATION,
                    len,
                    Some((&raw mut v).cast()),
                    Default::default(),
                )?;
                return Ok(v.iMinAnimate != 0);
            }
            "per_window_input" => (
                SPI_GETTHREADLOCALINPUTSETTINGS,
                SPI_SETTHREADLOCALINPUTSETTINGS,
                false,
            ),
            "language_bar" => {
                let mut n = u32::from(change.unwrap_or(false));
                if change.is_some() {
                    SystemParametersInfoW(
                        SPI_SETSYSTEMLANGUAGEBAR,
                        0,
                        Some((&raw mut n).cast()),
                        persist,
                    )?;
                }
                SystemParametersInfoW(
                    SPI_GETSYSTEMLANGUAGEBAR,
                    0,
                    Some((&raw mut n).cast()),
                    Default::default(),
                )?;
                return Ok(n != 0);
            }
            "swap" => {
                if let Some(on) = change {
                    SystemParametersInfoW(SPI_SETMOUSEBUTTONSWAP, on.into(), None, persist)?;
                }
                return Ok(GetSystemMetrics(SM_SWAPBUTTON) != 0);
            }
            "speedup" => {
                let mut v = [0i32; 3];
                SystemParametersInfoW(
                    SPI_GETMOUSE,
                    0,
                    Some(v.as_mut_ptr().cast()),
                    Default::default(),
                )?;
                if let Some(on) = change {
                    v[2] = i32::from(on);
                    SystemParametersInfoW(SPI_SETMOUSE, 0, Some(v.as_mut_ptr().cast()), persist)?;
                }
                return Ok(v[2] != 0);
            }
            "wheel" => {
                let mut n = 0u32;
                if let Some(on) = change {
                    n = if on {
                        MOUSEWHEEL_ROUTING_MOUSE_POS
                    } else {
                        MOUSEWHEEL_ROUTING_FOCUS
                    };
                    SystemParametersInfoW(
                        SPI_SETMOUSEWHEELROUTING,
                        0,
                        Some((&raw mut n).cast()),
                        persist,
                    )?;
                }
                SystemParametersInfoW(
                    SPI_GETMOUSEWHEELROUTING,
                    0,
                    Some((&raw mut n).cast()),
                    Default::default(),
                )?;
                return Ok(n == MOUSEWHEEL_ROUTING_MOUSE_POS);
            }
            "dockmoving" => (SPI_GETDOCKMOVING, SPI_SETDOCKMOVING, false),
            "snapsizing" => (SPI_GETSNAPSIZING, SPI_SETSNAPSIZING, false),
            "listmotion" => (
                SPI_GETLISTBOXSMOOTHSCROLLING,
                SPI_SETLISTBOXSMOOTHSCROLLING,
                false,
            ),
            "combomotion" => (SPI_GETCOMBOBOXANIMATION, SPI_SETCOMBOBOXANIMATION, false),
            "menufade" => (SPI_GETMENUFADE, SPI_SETMENUFADE, false),
            "tipfade" => (SPI_GETTOOLTIPFADE, SPI_SETTOOLTIPFADE, false),
            "dragwindow" => (SPI_GETDRAGFULLWINDOWS, SPI_SETDRAGFULLWINDOWS, true),
            "menumotion" => (SPI_GETMENUANIMATION, SPI_SETMENUANIMATION, false),
            "tipmotion" => (SPI_GETTOOLTIPANIMATION, SPI_SETTOOLTIPANIMATION, false),
            "shadow" => (SPI_GETDROPSHADOW, SPI_SETDROPSHADOW, false),
            "motion" => (
                SPI_GETCLIENTAREAANIMATION,
                SPI_SETCLIENTAREAANIMATION,
                false,
            ),
            "snap" => (SPI_GETSNAPTODEFBUTTON, SPI_SETSNAPTODEFBUTTON, true),
            "sonar" => (SPI_GETMOUSESONAR, SPI_SETMOUSESONAR, false),
            "cursor" => (SPI_GETCURSORSHADOW, SPI_SETCURSORSHADOW, false),
            "vanish" => (SPI_GETMOUSEVANISH, SPI_SETMOUSEVANISH, false),
            "click" => (SPI_GETMOUSECLICKLOCK, SPI_SETMOUSECLICKLOCK, false),
            "trails" => (SPI_GETMOUSETRAILS, SPI_SETMOUSETRAILS, true),
            "activate" => (
                SPI_GETACTIVEWINDOWTRACKING,
                SPI_SETACTIVEWINDOWTRACKING,
                false,
            ),
            "arrange" => (SPI_GETWINARRANGING, SPI_SETWINARRANGING, false),
            "cues" => (SPI_GETKEYBOARDCUES, SPI_SETKEYBOARDCUES, false),
            "saver" => (SPI_GETSCREENSAVEACTIVE, SPI_SETSCREENSAVEACTIVE, true),
            _ => return Err("未找到这项设置".into()),
        };
        if let Some(on) = change {
            let n = if id == "trails" && on {
                5
            } else {
                u32::from(on)
            };
            if ui {
                SystemParametersInfoW(set, n, None, persist)?;
            } else {
                SystemParametersInfoW(set, 0, Some(n as usize as *mut _), persist)?;
            }
        }
        let mut n = 0u32;
        SystemParametersInfoW(get, 0, Some((&raw mut n).cast()), Default::default())?;
        Ok(if id == "trails" { n > 1 } else { n != 0 })
    }
}
#[cfg(test)]
mod tests {
    #[test]
    fn accessibility_preserves_other_options() {
        let mut flags = 0b10110;
        assert!(super::flag(&mut flags, 1, Some(true)));
        assert_eq!(flags, 0b10111);
        assert!(!super::flag(&mut flags, 1, Some(false)));
        assert_eq!(flags, 0b10110);
    }
    #[test]
    fn unknown_names_are_not_registry_paths() {
        assert!(super::access("unlisted", None).is_err());
        assert!(super::access("unlisted", Some(true)).is_err());
    }
    #[test]
    fn secondary_options_never_change_the_main_enable_bit() {
        for mask in [4, 8, 16, 32, 64, 128, 256] {
            for mut before in [u32::MAX, 0, 0x30000001, 0xcc] {
                let old = before;
                assert!(super::flag(&mut before, mask, Some(true)));
                assert_eq!(before, old | mask);
                assert!(!super::flag(&mut before, mask, Some(false)));
                assert_eq!(before, old & !mask);
            }
        }
    }
}
