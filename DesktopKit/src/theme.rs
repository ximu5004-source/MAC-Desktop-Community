//! A process-local palette. The three executables listen for preference
//! changes independently; rendering never reads the registry or the filesystem.
use gpui::{Pixels, Rgba, px, rgb, rgba};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
static DARK: AtomicBool = AtomicBool::new(false);
static ACCENT: AtomicU32 = AtomicU32::new(0x0878ec);

pub fn is_dark() -> bool {
    DARK.load(Ordering::Relaxed)
}
pub fn set_dark(enabled: bool) {
    DARK.store(enabled, Ordering::Relaxed)
}
pub fn set_accent(value: Option<u32>) {
    ACCENT.store(value.unwrap_or(0x0878ec) & 0xff_ffff, Ordering::Relaxed)
}
pub fn pick(light: u32, dark: u32) -> Rgba {
    rgba(if is_dark() { dark } else { light })
}
pub fn text() -> Rgba {
    pick(0x1b1c20ff, 0xf5f6f8ff)
}
pub fn text_muted() -> Rgba {
    pick(0x494c54ff, 0xc0c2caff)
}
pub fn text_disabled() -> Rgba {
    pick(0x72747bff, 0x999ca5ff)
}
pub fn line() -> Rgba {
    pick(0x14162318, 0xffffff1a)
}
pub fn line_strong() -> Rgba {
    pick(0x0c102032, 0xffffff3b)
}
pub fn wash() -> Rgba {
    pick(0x1014200c, 0xffffff0e)
}
pub fn wash_strong() -> Rgba {
    pick(0x10142018, 0xffffff1a)
}
pub fn danger() -> Rgba {
    pick(0xc83127ff, 0xff6d66ff)
}
pub fn accent_preview(value: u32) -> Rgba {
    match (value, is_dark()) {
        (0x0878ec, true) => rgb(0x3396ff),
        (0x0878ec, false) => rgb(0x086fd7),
        _ => rgb(value & 0xffffff),
    }
}
pub fn signal() -> Rgba {
    accent_preview(ACCENT.load(Ordering::Relaxed))
}
pub fn signal_line() -> Rgba {
    Rgba {
        a: 0.55,
        ..signal()
    }
}
pub fn signal_wash() -> Rgba {
    Rgba {
        a: if is_dark() { 0.26 } else { 0.14 },
        ..signal()
    }
}
pub fn on_signal() -> Rgba {
    let c = signal();
    if c.r * 0.21 + c.g * 0.72 + c.b * 0.07 > 0.64 {
        rgb(0x12151a)
    } else {
        rgb(0xffffff)
    }
}
pub fn h_bar() -> Pixels {
    px(54.)
}
pub fn h_ctl() -> Pixels {
    px(29.)
}
pub fn scaled_px(v: f32) -> Pixels {
    px(v)
}
pub fn r_sheet() -> Pixels {
    px(24.)
}
pub fn s_20() -> Pixels {
    px(20.)
}
pub fn s_12() -> Pixels {
    px(12.)
}

static REDUCE_MOTION: AtomicBool = AtomicBool::new(false);
pub fn set_reduce_motion(reduced: bool) {
    REDUCE_MOTION.store(reduced, Ordering::Relaxed)
}
pub fn motion_enabled() -> bool {
    !REDUCE_MOTION.load(Ordering::Relaxed)
}
