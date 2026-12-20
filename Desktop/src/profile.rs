//! Do not treat an unreadable profile as a first run. Never replace a user's
//! only copy when a field is malformed or a newer build wrote a different type.
use crate::{Layout, diagnostics};
use std::{
    fs,
    io::{self, Write},
    path::Path,
};

pub(crate) enum State {
    Normal,
    Damaged(Vec<u8>),
    ReadOnly,
}

impl State {
    pub(crate) fn read(path: &Path, first_run: impl FnOnce() -> Layout) -> (Layout, Self) {
        let state = match fs::read(path) {
            Ok(bytes) => {
                let json = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&bytes);
                match serde_json::from_slice::<Layout>(json) {
                    Ok(layout) => {
                        diagnostics::info("config", "loaded");
                        return (layout, Self::Normal);
                    }
                    Err(e) => {
                        diagnostics::error("config", diagnostics::json_failure(&e));
                        Self::Damaged(bytes)
                    }
                }
            }
            Err(e) if e.kind() == io::ErrorKind::NotFound => {
                diagnostics::info("config", "first_run");
                return (first_run(), Self::Normal);
            }
            Err(e) => {
                diagnostics::io_error("config.read", &e);
                Self::ReadOnly
            }
        };
        let mut layout = first_run();
        layout.disable_global_shortcuts = true;
        layout.keep_taskbar = true;
        layout.keep_start = true;
        layout.keep_search = true;
        layout.keep_input_switcher = true;
        layout.close_explorer_on_start = false;
        (layout, state)
    }

    pub(crate) fn notice(&self) -> Option<(String, std::time::Instant)> {
        let message = match self {
            Self::Normal => return None,
            Self::Damaged(_) => "布局无法读取，已停用全局快捷键。首次保存时会备份原文件。",
            Self::ReadOnly => "无法访问布局文件，已停用全局快捷键。本次更改不会保存。",
        };
        Some((message.into(), std::time::Instant::now()))
    }

    pub(crate) fn write(&mut self, path: &Path, layout: &Layout) -> io::Result<()> {
        match self {
            Self::Normal => {}
            Self::ReadOnly => {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "布局当前为只读",
                ));
            }
            Self::Damaged(original) => {
                if fs::read(path)? != *original {
                    return Err(io::Error::other("原布局已被其他程序修改，请重新启动"));
                }
                let name = format!(
                    "desktop.invalid-{}.bak",
                    chrono::Local::now().format("%Y%m%d-%H%M%S-%f")
                );
                let mut backup = fs::File::create_new(path.with_file_name(name))?;
                backup.write_all(original)?;
                backup.sync_all()?;
                diagnostics::info("config", "invalid_profile_backed_up");
            }
        }
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let part = path.with_extension(format!("{}.tmp", std::process::id()));
        fs::write(&part, serde_json::to_vec_pretty(layout)?)?;
        fs::rename(part, path)?;
        *self = Self::Normal;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let dir = std::env::temp_dir().join(format!(
                "mac-desktop-profile-{:x}",
                windows::core::GUID::new().unwrap().to_u128()
            ));
            fs::create_dir(&dir).unwrap();
            Self(dir)
        }
        fn path(&self) -> PathBuf {
            self.0.join("desktop.json")
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            for entry in fs::read_dir(&self.0).unwrap().flatten() {
                let _ = fs::remove_file(entry.path());
            }
            let _ = fs::remove_dir(&self.0);
        }
    }

    #[test]
    fn malformed_pin_does_not_enable_hotkeys_and_has_an_exact_backup() {
        let dir = Temp::new();
        let path = dir.path();
        let bytes = br#"{"pinned":[null],"disable_global_shortcuts":true}"#;
        fs::write(&path, bytes).unwrap();
        let (mut layout, mut profile) = State::read(&path, || Layout {
            close_explorer_on_start: true,
            ..Default::default()
        });
        assert!(layout.disable_global_shortcuts && layout.keep_taskbar);
        assert!(layout.keep_start && layout.keep_search && layout.keep_input_switcher);
        assert!(!layout.close_explorer_on_start);
        assert!(profile.notice().is_some());
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert_eq!(fs::read_dir(&dir.0).unwrap().count(), 1);
        for value in [38, 52] {
            layout.dock_size = value;
            profile.write(&path, &layout).unwrap();
        }
        let backups: Vec<_> = fs::read_dir(&dir.0)
            .unwrap()
            .flatten()
            .map(|e| e.path())
            .filter(|p| p != &path)
            .collect();
        assert_eq!(backups.len(), 1);
        assert_eq!(fs::read(&backups[0]).unwrap(), bytes);
        let (loaded, state) = State::read(&path, || panic!("valid profile"));
        assert_eq!(loaded.dock_size, 52);
        assert!(loaded.disable_global_shortcuts);
        assert!(state.notice().is_none());
    }

    #[test]
    fn repair_from_another_program_and_unreadable_layout_are_never_overwritten() {
        let dir = Temp::new();
        let path = dir.path();
        fs::write(&path, b"{").unwrap();
        let (layout, mut profile) = State::read(&path, Layout::default);
        fs::write(&path, br#"{"dock_size":53}"#).unwrap();
        assert!(profile.write(&path, &layout).is_err());
        let (_, mut locked) = State::read(&dir.0, Layout::default);
        assert!(locked.write(&path, &layout).is_err());
        assert_eq!(fs::read(&path).unwrap(), br#"{"dock_size":53}"#);
    }

    #[test]
    fn first_run_and_utf8_with_bom_keep_their_shortcut_choices() {
        let dir = Temp::new();
        let path = dir.path();
        let (layout, profile) = State::read(&path, Layout::default);
        assert!(profile.notice().is_none());
        assert!(!layout.disable_global_shortcuts);
        fs::write(
            &path,
            "\u{feff}{\"pinned\":[\"测试\"],\"registered_hotkeys_only\":true}",
        )
        .unwrap();
        let (loaded, profile) = State::read(&path, || panic!("valid BOM"));
        assert!(profile.notice().is_none());
        assert_eq!(loaded.pinned, ["测试"]);
        assert!(loaded.registered_hotkeys_only);
    }
}
