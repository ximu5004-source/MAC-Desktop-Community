//! Per-user settings shared by the standalone companion tools. Shell
//! preferences are read only. Each app owns a different, versioned JSON file.
use anyhow::{Context, Result, bail};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{
    fs::{self, File, OpenOptions},
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::atomic::{AtomicU64, Ordering},
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub fn directory() -> PathBuf {
    std::env::var_os("MAC_DESKTOP_PROFILE")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| {
            std::env::var_os("LOCALAPPDATA")
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .unwrap_or_else(std::env::temp_dir)
                .join("MAC Desktop")
        })
}
const MAX_SETTINGS: u64 = 16 * 1024 * 1024;

pub fn read<T: DeserializeOwned>(path: &Path) -> Result<Option<T>> {
    let f = match File::open(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        r => r.context("无法读取本地设置")?,
    };
    let mut buffer = Vec::new();
    f.take(MAX_SETTINGS + 1).read_to_end(&mut buffer)?;
    if buffer.len() as u64 > MAX_SETTINGS {
        bail!("设置文件过大")
    }
    Ok(Some(
        serde_json::from_slice(&buffer).context("本地设置格式异常，已保留原文件")?,
    ))
}

/// Rename on the same volume. Never truncate the previous settings file if
/// serialization, sync, or replacement fails.
pub fn save<T: Serialize>(path: &Path, value: &T) -> Result<()> {
    let json = serde_json::to_vec_pretty(value)?;
    if json.len() as u64 > MAX_SETTINGS {
        bail!("设置过大，未覆盖原文件")
    }
    atomic(path, |f| {
        f.write_all(&json)?;
        Ok(())
    })
}

static SERIAL: AtomicU64 = AtomicU64::new(1);
pub fn atomic(path: &Path, mut write: impl FnMut(&mut File) -> Result<()>) -> Result<()> {
    let parent = path.parent().context("无效位置")?;
    fs::create_dir_all(parent)?;
    let mut tmp = None;
    for _ in 0..16 {
        let name = format!(
            ".md-{}-{}.tmp",
            std::process::id(),
            SERIAL.fetch_add(1, Ordering::Relaxed)
        );
        let scratch = parent.join(name);
        match OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&scratch)
        {
            Ok(f) => {
                tmp = Some((f, scratch));
                break;
            }
            Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e.into()),
        }
    }
    let (mut f, scratch) = tmp.context("无法创建临时文件")?;
    let outcome = write(&mut f).and_then(|()| f.sync_all().map_err(Into::into));
    drop(f);
    let result = outcome.and_then(|()| fs::rename(&scratch, path).map_err(Into::into));
    if result.is_err() {
        let _ = fs::remove_file(scratch);
    }
    result
}

#[derive(Deserialize, Default, Clone, Copy)]
#[serde(default)]
struct Experience {
    reduce_motion: bool,
    reduce_transparency: bool,
}
#[derive(Deserialize, Default)]
#[serde(default)]
struct Desktop {
    windows_files: bool,
    dark: Option<bool>,
    accent: Option<u32>,
    glass_tint: Option<u8>,
    experience: Experience,
}

#[derive(Serialize, Deserialize, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[serde(default)]
pub struct Look {
    /// None follows the desktop, otherwise use the tool's local choice.
    pub dark: Option<bool>,
    pub graphite: bool,
    pub accent: Option<u32>,
    pub opaque: bool,
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub accent: u32,
    pub tint: u8,
    pub glass: bool,
    pub motion: bool,
    pub graphite: bool,
}
impl Palette {
    pub fn apply(self) {
        crate::theme::set_dark(self.dark);
        crate::theme::set_reduce_motion(!self.motion);
        crate::theme::set_accent(Some(self.accent));
    }
}
fn personalization(name: &str) -> Option<u32> {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize")
        .ok()?
        .get_value(name)
        .ok()
}
fn high_contrast() -> bool {
    use windows::Win32::UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::*,
    };
    let mut contrast = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            contrast.cbSize,
            Some((&raw mut contrast).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS::default(),
        )
        .is_ok()
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON)
    }
}
pub fn windows_file_manager() -> bool {
    read::<Desktop>(&directory().join("desktop.json"))
        .ok()
        .flatten()
        .is_some_and(|d| d.windows_files)
}
impl Look {
    pub fn resolve(self) -> Palette {
        let desktop = read::<Desktop>(&directory().join("desktop.json"))
            .unwrap_or_default()
            .unwrap_or_default();
        let dark = self.graphite
            || self
                .dark
                .or(desktop.dark)
                .unwrap_or_else(|| personalization("AppsUseLightTheme") == Some(0));
        Palette {
            dark,
            accent: self.accent.or(desktop.accent).unwrap_or(0x0878ec) & 0xffffff,
            tint: desktop.glass_tint.unwrap_or(36).min(100),
            glass: !self.opaque
                && !desktop.experience.reduce_transparency
                && personalization("EnableTransparency") != Some(0)
                && !high_contrast(),
            graphite: self.graphite,
            motion: !desktop.experience.reduce_motion,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn incomplete_write_preserves_previous_preferences() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("偏好.json");
        save(&file, &Look::default()).unwrap();
        assert!(
            atomic(&file, |f| {
                f.write_all(b"bad")?;
                bail!("simulate interruption")
            })
            .is_err()
        );
        assert_eq!(read::<Look>(&file).unwrap(), Some(Look::default()));
        assert_eq!(fs::read_dir(root.path()).unwrap().count(), 1);
        save(
            &file,
            &Look {
                opaque: true,
                ..Default::default()
            },
        )
        .unwrap();
        assert!(read::<Look>(&file).unwrap().unwrap().opaque);
    }
    #[test]
    fn simultaneous_replacements_never_publish_invalid_json() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("settings.json");
        save(&p, &[0; 4]).unwrap();
        std::thread::scope(|s| {
            for x in 0..3 {
                let path = &p;
                s.spawn(move || {
                    for i in 0..32 {
                        save(path, &[x, i, x, i]).unwrap();
                        let [a, b, c, d] = read::<[i32; 4]>(path).unwrap().unwrap();
                        assert_eq!((a, b), (c, d));
                    }
                });
            }
        });
    }
}

/// Assign revisions on the GUI thread before dispatching a write. A
/// slow background save must not replace an explicit save at shutdown.
pub struct Revisions {
    issued: AtomicU64,
    writer: std::sync::Mutex<()>,
}
impl Revisions {
    pub const fn new() -> Self {
        Self {
            issued: AtomicU64::new(0),
            writer: std::sync::Mutex::new(()),
        }
    }
    pub fn issue(&self) -> u64 {
        self.issued.fetch_add(1, Ordering::AcqRel) + 1
    }
    pub fn current(&self, n: u64) -> bool {
        self.issued.load(Ordering::Acquire) == n
    }
    pub fn apply(&self, n: u64, f: impl FnOnce() -> Result<()>) -> Result<()> {
        let _lock = self.writer.lock().unwrap_or_else(|e| e.into_inner());
        if self.current(n) {
            f()?
        }
        Ok(())
    }
}
impl Default for Revisions {
    fn default() -> Self {
        Self::new()
    }
}

#[test]
fn newer_explicit_save_wins_after_an_idle_timer_wakes() {
    let versions = Revisions::new();
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("settings.json");
    let idle = versions.issue();
    let close = versions.issue();
    versions.apply(close, || save(&file, &"new")).unwrap();
    versions.apply(idle, || save(&file, &"stale")).unwrap();
    assert_eq!(read::<String>(&file).unwrap().as_deref(), Some("new"));
}
