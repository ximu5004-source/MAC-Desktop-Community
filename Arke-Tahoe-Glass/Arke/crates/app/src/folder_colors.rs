// Copyright (C) 2026 JONA
// SPDX-License-Identifier: AGPL-3.0-only

//! Folder colors are display preferences. No directory probing or desktop.ini writes.
//! Colors are resolved while drawing; only a layer, a tone and a size key the image cache.

use std::borrow::Cow;
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use arke_core::path::key;
use gpui::App;
use rust_i18n::t;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::settings::Settings;
use crate::workspace::Renames;

const PALETTE: [(&str, [&str; 6]); 8] = include!("../assets/folder-palette.in");
pub(crate) const TONES: [u8; PALETTE.len()] = [0, 1, 2, 3, 4, 5, 6, 7];

pub(crate) fn valid(tone: u8) -> u8 {
    if usize::from(tone) < PALETTE.len() {
        tone
    } else {
        0
    }
}

pub(crate) fn name(tone: u8) -> Cow<'static, str> {
    match tone {
        1 => t!("accent.purple"),
        2 => t!("accent.pink"),
        3 => t!("accent.red"),
        4 => t!("tag.orange"),
        5 => t!("tag.yellow"),
        6 => t!("accent.green"),
        7 => t!("accent.graphite"),
        _ => t!("accent.blue"),
    }
}

/// Only tint the glass. White paper, highlights, shadows and the user's photos stay intact.
pub(super) fn tint(mut art: String, tone: u8) -> String {
    let index = usize::from(valid(tone));
    if index != 0 {
        for (blue, paint) in PALETTE[0].1.into_iter().zip(PALETTE[index].1) {
            art = art.replace(blue, paint);
        }
    }
    art
}

/// Settings and each window's look are cloned frequently. Only copy the paths on edit.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Overrides(Arc<BTreeMap<String, u8>>);

impl Serialize for Overrides {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.0.serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Overrides {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let map = BTreeMap::<String, u8>::deserialize(deserializer)?;
        Ok(Self(Arc::new(
            map.into_iter()
                .filter(|(path, color)| !path.is_empty() && *color == valid(*color))
                .map(|(path, color)| (key(Path::new(&path)), color))
                .collect(),
        )))
    }
}

impl Overrides {
    pub(crate) fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub(crate) fn get(&self, path: &Path) -> Option<u8> {
        if self.is_empty() {
            return None;
        }
        self.0.get(&key(path)).copied()
    }

    pub(crate) fn set(&mut self, targets: &[(PathBuf, bool)], tone: Option<u8>) {
        if tone.is_some_and(|t| valid(t) != t) {
            return;
        }
        for (path, folder) in targets {
            if !can_color(path, *folder) || self.get(path) == tone {
                continue;
            }
            let colors = Arc::make_mut(&mut self.0);
            if let Some(color) = tone {
                colors.insert(key(path), color);
            } else {
                colors.remove(&key(path));
            }
        }
    }

    pub(crate) fn follow_renames(&mut self, renames: &Renames) {
        // Collect before assigning: one item may take another one's name.
        let moved: Vec<_> = self
            .0
            .iter()
            .filter_map(|(old, color)| {
                let new = renames.rebased(Path::new(old))?;
                Some((old.clone(), key(&new), *color))
            })
            .collect();
        if moved.is_empty() {
            return;
        }
        let colors = Arc::make_mut(&mut self.0);
        for (old, _, _) in &moved {
            colors.remove(old);
        }
        colors.extend(moved.into_iter().map(|(_, new, color)| (new, color)));
    }
}

/// Drives, shells, servers and archive entries have their own artwork.
pub(crate) fn can_color(path: &Path, folder: bool) -> bool {
    folder && path.file_name().is_some() && !arke_core::site::off_disk(path)
}

thread_local! {
    // GPUI draws all the app's windows on the same thread. Sharing the map is cheap.
    static CURRENT: RefCell<(u8, Overrides)> = RefCell::default();
}

pub(crate) fn apply(settings: &Settings, cx: &mut App) {
    let default = valid(settings.folder_tone);
    let changed = CURRENT.with_borrow_mut(|(tone, overrides)| {
        if *tone == default && Arc::ptr_eq(&overrides.0, &settings.folder_tones.0) {
            return false;
        }
        let changed = *tone != default || *overrides != settings.folder_tones;
        *tone = default;
        *overrides = settings.folder_tones.clone();
        changed
    });
    if changed {
        cx.refresh_windows();
    }
}

pub(crate) fn default_tone() -> u8 {
    CURRENT.with_borrow(|(tone, _)| *tone)
}

pub(crate) fn override_for(path: &Path) -> Option<u8> {
    CURRENT.with_borrow(|(_, colors)| colors.get(path))
}

/// No path allocation for the usual case with no per-folder colors.
pub(crate) fn listing_root(dir: &Path) -> Option<PathBuf> {
    CURRENT.with_borrow(|(_, colors)| (!colors.is_empty()).then(|| dir.to_owned()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn folder_colors_are_local_to_the_path_and_compatible_with_old_settings() {
        let mut settings: Settings = serde_json::from_str("{}").unwrap();
        assert_eq!(settings.folder_tone, 0);
        assert!(settings.folder_tones.is_empty());
        let path = PathBuf::from("work").join("项目 A");
        let elsewhere = PathBuf::from("other").join("项目 A");
        let targets = [(path.clone(), true), (elsewhere.clone(), false)];
        settings.folder_tone = 3;
        settings.folder_tones.set(&targets, Some(0));
        let snapshot = settings.clone();
        settings.folder_tones.set(&targets, Some(6));
        settings.folder_tones.set(&targets, Some(255));
        assert_eq!(snapshot.folder_tones.get(&path), Some(0));
        assert_eq!(settings.folder_tones.get(&path), Some(6));
        assert_eq!(settings.folder_tones.get(&elsewhere), None);
        let json = serde_json::to_string(&settings).unwrap();
        let mut loaded: Settings = serde_json::from_str(&json).unwrap();
        assert_eq!(loaded.folder_tone, 3);
        assert_eq!(loaded.folder_tones, settings.folder_tones);
        loaded.folder_tones.set(&targets, None);
        assert!(loaded.folder_tones.is_empty());
        assert!(
            !serde_json::to_string(&loaded)
                .unwrap()
                .contains("folder_tones")
        );
    }

    #[test]
    fn folder_colors_ignore_bad_data() {
        let loaded: Settings =
            serde_json::from_str(r#"{"folder_tone":255, "folder_tones":{"bad":8, "ok":2, "":3}}"#)
                .unwrap();
        assert_eq!(valid(loaded.folder_tone), 0);
        assert_eq!(loaded.folder_tones.get(Path::new("ok")), Some(2));
        assert_eq!(loaded.folder_tones.get(Path::new("bad")), None);
        assert_eq!(loaded.folder_tones.get(Path::new("")), None);
        assert!(!can_color(Path::new(""), true));
    }

    #[test]
    #[cfg(windows)]
    fn folder_colors_use_ordinary_windows_path_identity() {
        let mut colors = Overrides::default();
        colors.set(&[(PathBuf::from(r"C:\PROJECT\蓝图"), true)], Some(4));
        assert_eq!(colors.get(Path::new(r"\\?\C:\project\蓝图")), Some(4));
        assert!(!can_color(Path::new(r"C:\"), true));
    }
}
