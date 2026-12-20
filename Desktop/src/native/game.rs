use crate::layout::Layout;
use std::{
    ffi::c_void,
    sync::atomic::{AtomicBool, Ordering},
};
use windows::Win32::{
    Foundation::RECT,
    System::Power::{
        EFFECTIVE_POWER_MODE, EFFECTIVE_POWER_MODE_V2, EffectivePowerModeGameMode,
        PowerRegisterForEffectivePowerModeNotifications,
        PowerUnregisterFromEffectivePowerModeNotifications,
    },
};

#[cfg(test)]
mod tests;

static GAME_MODE: AtomicBool = AtomicBool::new(false);
static MODE_CHANGED: AtomicBool = AtomicBool::new(false);

pub(super) fn changed() -> bool {
    MODE_CHANGED.swap(false, Ordering::AcqRel)
}

unsafe extern "system" fn mode_changed(mode: EFFECTIVE_POWER_MODE, _: *const c_void) {
    let next = mode == EffectivePowerModeGameMode;
    if GAME_MODE.swap(next, Ordering::Relaxed) != next {
        MODE_CHANGED.store(true, Ordering::Release);
    }
}

pub(crate) struct GameModeWatch(*mut c_void);
impl GameModeWatch {
    pub fn register() -> Option<Self> {
        let mut handle = std::ptr::null_mut();
        unsafe {
            PowerRegisterForEffectivePowerModeNotifications(
                EFFECTIVE_POWER_MODE_V2,
                Some(mode_changed),
                None,
                &mut handle,
            )
            .ok()?;
        }
        Some(Self(handle))
    }
}

impl Drop for GameModeWatch {
    fn drop(&mut self) {
        unsafe {
            let _ = PowerUnregisterFromEffectivePowerModeNotifications(self.0);
        }
    }
}

// DWM can exclude the resize frame along the sides and bottom of a borderless game.
pub(super) fn covers_display(frame: RECT, screen: RECT, scale: f32) -> bool {
    let border = (8. * scale).ceil() as i32;
    frame.left <= screen.left + border
        && frame.right >= screen.right - border
        && frame.top <= screen.top + (2. * scale) as i32
        && frame.bottom >= screen.bottom - border
}

fn identified(class: &str, path: &str, game_mode: bool, marked: bool) -> bool {
    if game_mode
        || marked
        || [
            "UnityWndClass",
            "UnrealWindow",
            "Godot",
            "Godot_Engine",
            "Valve001",
        ]
        .iter()
        .any(|s| class.eq_ignore_ascii_case(s))
    {
        return true;
    }
    let path = path.replace('/', "\\").to_ascii_lowercase();
    path.contains(r"\steamapps\common\")
        || path.contains(r"\xboxgames\")
        || (path.contains(r"\epic games\") && !path.contains(r"\epic games\launcher\"))
}

pub(super) fn is_game(class: &str, path: &str, layout: &Layout, foreground: bool) -> bool {
    identified(
        class,
        path,
        foreground && GAME_MODE.load(Ordering::Relaxed),
        layout.marked_game(path),
    )
}
