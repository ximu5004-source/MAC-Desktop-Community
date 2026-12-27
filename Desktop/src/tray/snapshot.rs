//! Use Explorer's saved artwork only for an existing tray button. A saved
//! image is never evidence that an app is running or an action target.
use crate::{art, shell};
use std::path::Path;
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub(crate) const PREFIX: &str = "tray-snapshot:";

pub(super) fn executable(k: &RegKey) -> Option<String> {
    let mut path = k.get_value::<String, _>("ExecutablePath").ok()?;
    if let Some((prefix, tail)) = path.split_once('}')
        && prefix.starts_with('{')
        && let Ok(guid) = windows::core::GUID::try_from(prefix.trim_start_matches('{'))
        && let Some(base) = shell::known(&guid)
    {
        path = base
            .join(tail.trim_start_matches('\\'))
            .to_string_lossy()
            .into_owned();
    }
    Path::new(&path).is_absolute().then_some(path)
}

pub(super) fn key(paths: &[String]) -> String {
    format!("{PREFIX}{}", serde_json::json!(paths))
}

pub(crate) fn shared(data: &str) -> Option<art::Picture> {
    let paths: Vec<String> = serde_json::from_str(data).ok()?;
    load(&paths.iter().map(String::as_str).collect::<Vec<_>>())
}

// Never choose the first of several different icons. Multiple registry
// records can point at one executable (for example audio and display).
fn common(count: usize, records: impl Iterator<Item = (usize, Vec<u8>)>) -> Option<Vec<u8>> {
    let mut found = vec![false; count];
    let mut shared = None;
    for (i, bytes) in records {
        *found.get_mut(i)? = true;
        if let Some(first) = &shared {
            if first != &bytes {
                return None;
            }
        } else {
            shared = Some(bytes);
        }
    }
    if found.contains(&false) {
        return None;
    }
    shared
}

fn decode(data: &[u8]) -> Option<art::Picture> {
    if data.len() > 512 * 1024 || !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return None;
    }
    for offset in [16, 20] {
        let dimension = u32::from_be_bytes(data.get(offset..offset + 4)?.try_into().ok()?);
        if !(1..=256).contains(&dimension) {
            return None;
        }
    }
    let icon = art::png(data)?;
    icon.as_bytes(0)?
        .as_chunks::<4>()
        .0
        .iter()
        .any(|p| p[3] > 0)
        .then_some(icon)
}

pub(crate) fn load(paths: &[&str]) -> Option<art::Picture> {
    if paths.is_empty() {
        return None;
    }
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Control Panel\NotifyIconSettings")
        .ok()?;
    let records = key.enum_keys().flatten().filter_map(|name| {
        let record = key.open_subkey(name).ok()?;
        let path = executable(&record)?;
        let index = paths
            .iter()
            .position(|p| shell::packaged::same_executable(p, &path))?;
        Some((
            index,
            record
                .get_raw_value("IconSnapshot")
                .ok()?
                .bytes
                .into_owned(),
        ))
    });
    decode(&common(paths.len(), records)?)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    #[ignore = "reads the current Explorer tray and cached artwork"]
    fn live_snapshot_visible_for_registered_button() {
        let buttons = crate::tray::list();
        let paths: Vec<_> = buttons
            .iter()
            .filter(|t| !t.path.is_empty())
            .map(|t| &t.path)
            .collect();
        let count = paths
            .iter()
            .filter(|path| {
                let key = key(std::slice::from_ref(*path));
                shared(key.strip_prefix(PREFIX).unwrap()).is_some()
            })
            .count();
        eprintln!(
            "Visible tray artwork available for {count} of {} resolved buttons",
            paths.len()
        );
        assert!(count > 0);
    }
    #[test]
    fn only_matching_art_from_every_candidate_can_be_shared() {
        assert_eq!(
            common(2, [(1, vec![8]), (0, vec![8])].into_iter()),
            Some(vec![8])
        );
        assert!(common(2, [(1, vec![8])].into_iter()).is_none());
        assert!(common(1, [(0, vec![8]), (0, vec![9])].into_iter()).is_none());
        assert!(common(2, [(1, vec![8]), (0, vec![9])].into_iter()).is_none());
    }
    #[test]
    fn reject_transparent_and_oversized_snapshots() {
        use ::image::{ExtendedColorType, ImageEncoder, codecs::png::PngEncoder};
        let image = |alpha: u8, width: u32| {
            let mut bytes = vec![];
            PngEncoder::new(&mut bytes)
                .write_image(
                    &[8, 16, 32, alpha].repeat(width as usize),
                    width,
                    1,
                    ExtendedColorType::Rgba8,
                )
                .unwrap();
            bytes
        };
        assert!(decode(&image(255, 16)).is_some());
        assert!(decode(&image(0, 16)).is_none());
        assert!(decode(&image(255, 257)).is_none());
        assert!(decode(&[0; 8]).is_none());
    }
}
