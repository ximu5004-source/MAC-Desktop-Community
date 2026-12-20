use std::collections::BTreeMap;
use std::env;
use std::fs;
use std::path::PathBuf;

#[derive(Clone, Default, Debug, serde::Serialize, serde::Deserialize)]
pub struct Folder {
    pub name: String,
    pub items: Vec<String>,
}

const FAVORITES_FILE: &str = "launchpad-favorites-v2.json";

pub fn read() -> (Vec<String>, BTreeMap<String, Folder>) {
    let Some(data_dir) = data_directory() else {
        return (Vec::new(), BTreeMap::new());
    };

    fs::read_to_string(data_dir.join(FAVORITES_FILE))
        .ok()
        .and_then(|contents| parse_favorites(&contents))
        .unwrap_or_default()
}

fn data_directory() -> Option<PathBuf> {
    env::var_os("APPDATA").map(|app_data| {
        PathBuf::from(app_data)
            .join("com.jona.mac-ui")
            .join("data")
            .join("macui-apps-menu")
    })
}

fn parse_favorites(contents: &str) -> Option<(Vec<String>, BTreeMap<String, Folder>)> {
    let document: serde_json::Value = serde_json::from_str(contents).ok()?;
    if document.get("version").and_then(serde_json::Value::as_u64) != Some(2) {
        return None;
    }

    let entries = document.get("items")?.as_array()?;
    let mut root = Vec::new();
    let mut folders = BTreeMap::new();

    for entry in entries {
        match entry.get("type").and_then(serde_json::Value::as_str) {
            Some("app") => {
                if let Some(path) = entry
                    .get("itemId")
                    .and_then(serde_json::Value::as_str)
                    .and_then(map_app_id)
                {
                    root.push(path);
                }
            }
            Some("folder") => {
                let Some(item_id) = entry
                    .get("itemId")
                    .and_then(serde_json::Value::as_str)
                    .filter(|item_id| !item_id.trim().is_empty())
                else {
                    continue;
                };
                let Some(children) = entry.get("itemIds").and_then(serde_json::Value::as_array)
                else {
                    continue;
                };

                let key = folder_key(item_id);
                if folders.contains_key(&key) {
                    continue;
                }

                let name = entry
                    .get("name")
                    .and_then(serde_json::Value::as_str)
                    .unwrap_or_default()
                    .to_owned();
                let items = children
                    .iter()
                    .filter_map(serde_json::Value::as_str)
                    .filter_map(map_app_id)
                    .collect();

                root.push(key.clone());
                folders.insert(key, Folder { name, items });
            }
            _ => {}
        }
    }

    Some((root, folders))
}

fn folder_key(item_id: &str) -> String {
    if item_id.starts_with("folder:") {
        item_id.to_owned()
    } else {
        format!("folder:{item_id}")
    }
}

fn map_app_id(item_id: &str) -> Option<String> {
    let item_id = item_id.trim();
    if item_id.is_empty() {
        return None;
    }

    if is_apps_folder_path(item_id) || is_absolute_windows_path(item_id) {
        return Some(item_id.to_owned());
    }

    if has_uri_scheme(item_id) {
        return None;
    }

    Some(format!("shell:AppsFolder\\{item_id}"))
}

fn is_apps_folder_path(item_id: &str) -> bool {
    const PREFIX: &str = "shell:AppsFolder";

    if item_id.eq_ignore_ascii_case(PREFIX) {
        return true;
    }

    item_id
        .get(..PREFIX.len())
        .is_some_and(|prefix| prefix.eq_ignore_ascii_case(PREFIX))
        && item_id[PREFIX.len()..]
            .chars()
            .next()
            .is_some_and(|separator| separator == '\\' || separator == '/')
}

fn is_absolute_windows_path(value: &str) -> bool {
    let bytes = value.as_bytes();
    (bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && (bytes[2] == b'\\' || bytes[2] == b'/'))
        || value.starts_with("\\\\")
        || value.starts_with("//")
}

fn has_uri_scheme(value: &str) -> bool {
    let Some((scheme, _)) = value.split_once(':') else {
        return false;
    };

    let mut characters = scheme.chars();
    characters
        .next()
        .is_some_and(|first| first.is_ascii_alphabetic())
        && characters.all(|character| {
            character.is_ascii_alphanumeric()
                || character == '+'
                || character == '-'
                || character == '.'
        })
}

#[cfg(test)]
mod tests {
    use super::{folder_key, map_app_id, parse_favorites};

    #[test]
    fn parses_root_order_folder_names_and_child_order() {
        let contents = r#"{
            "version": 2,
            "items": [
                {"type":"app", "itemId":"MSEdge"},
                {"type":"folder", "itemId":"start-folder:tools", "name":"工具 / 实用程序", "itemIds":["c:\\apps\\one.lnk", "Vendor.Tool_1!App", "MSEdge"]},
                {"type":"app", "itemId":"shell:AppsFolder\\Existing.App"}
            ]
        }"#;

        let (root, folders) = parse_favorites(contents).expect("valid favorites layout");
        assert_eq!(
            root,
            vec![
                "shell:AppsFolder\\MSEdge",
                "folder:start-folder:tools",
                "shell:AppsFolder\\Existing.App"
            ]
        );
        assert_eq!(folders.len(), 1);
        let folder = &folders["folder:start-folder:tools"];
        assert_eq!(folder.name, "工具 / 实用程序");
        assert_eq!(
            folder.items,
            vec![
                "c:\\apps\\one.lnk",
                "shell:AppsFolder\\Vendor.Tool_1!App",
                "shell:AppsFolder\\MSEdge"
            ]
        );
    }

    #[test]
    fn keeps_folder_ids_that_already_use_the_folder_prefix() {
        assert_eq!(folder_key("folder:1234"), "folder:1234");
        assert_eq!(
            folder_key("start-folder:tools"),
            "folder:start-folder:tools"
        );
    }

    #[test]
    fn maps_app_ids_without_passing_through_arbitrary_protocols() {
        assert_eq!(
            map_app_id("c:\\program files\\app.lnk"),
            Some("c:\\program files\\app.lnk".to_owned())
        );
        assert_eq!(
            map_app_id("MSEdge"),
            Some("shell:AppsFolder\\MSEdge".to_owned())
        );
        assert_eq!(
            map_app_id("shell:AppsFolder\\Vendor.App"),
            Some("shell:AppsFolder\\Vendor.App".to_owned())
        );
        assert_eq!(map_app_id("https://example.com"), None);
        assert_eq!(map_app_id("ms-settings:display"), None);
    }

    #[test]
    fn rejects_unsupported_favorites_version() {
        assert!(parse_favorites(r#"{"version":1,"items":[]}"#).is_none());
    }
}
