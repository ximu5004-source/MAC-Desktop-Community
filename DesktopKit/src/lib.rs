//! Shared Windows desktop controls. Local actions only; no global keyboard hooks.
pub mod application;
pub mod assets;
pub mod chrome;
pub mod components;
pub mod instance;
pub mod scrollbar;
pub mod text_input;
pub mod theme;

pub mod backdrop;
pub mod gpu;

pub mod shell;

pub mod picture;

pub mod profile;
#[cfg(feature = "visual-tests")]
pub mod test_host;

pub mod ui;

pub mod startup;
pub mod transfer;

/// Virtual-key letters registered with Ctrl+Alt by the desktop. Position is the
/// correspondence between WM_HOTKEY IDs and actions in the desktop's event loop.
pub const DESKTOP_HOTKEYS: &[u8] = b"LFCSNQ";
