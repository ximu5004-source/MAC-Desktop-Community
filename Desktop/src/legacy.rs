use std::collections::HashMap;
use std::env;
use std::fs;
use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Original {
    pub pinned: Vec<String>,
    pub folders: Vec<String>,
    pub size: u32,
    pub gap: u32,
    pub magnify: u32,
    pub range: u32,
    pub duration: u32,
    pub delay_to_hide: u32,
    pub delay_to_show: u32,
    pub always_hide: bool,
    pub bounce: u32,
    pub island_hover: bool,
    pub hover_delay: u32,
    pub island_duration: u32,
    pub spring: bool,
    pub countdown: Option<String>,
    pub icons: HashMap<String, String>,
    pub explorer: String,
    pub favorites: Vec<String>,
}

impl Default for Original {
    fn default() -> Self {
        Self {
            pinned: Vec::new(),
            folders: Vec::new(),
            size: 45,
            gap: 8,
            magnify: 144,
            range: 216,
            duration: 120,
            delay_to_hide: 800,
            delay_to_show: 100,
            always_hide: false,
            bounce: 62,
            island_hover: false,
            hover_delay: 350,
            island_duration: 320,
            spring: true,
            countdown: None,
            icons: HashMap::new(),
            explorer: String::new(),
            favorites: Vec::new(),
        }
    }
}

/// Optional layout and icon imports belong to the active desktop profile.
/// Never probe another application's roaming settings or cache.
pub(crate) fn import_dir() -> PathBuf {
    crate::config().with_file_name("import")
}

pub fn read() -> Original {
    read_from(&import_dir())
}

fn read_from(root: &Path) -> Original {
    let mut original = Original::default();
    if let Ok(contents) = fs::read_to_string(root.join("settings.json"))
        && let Ok(settings) = serde_json::from_str::<serde_json::Value>(&contents)
    {
        parse_settings(&settings, &mut original);
    }
    if let Ok(contents) = fs::read_to_string(root.join("state.yml"))
        && let Ok(state) = serde_yaml::from_str::<serde_yaml::Value>(&contents)
    {
        parse_state(&state, &mut original);
    }
    let icon_pack = root.join("icons");
    if let Ok(contents) = fs::read_to_string(icon_pack.join("metadata.yml"))
        && let Ok(metadata) = serde_yaml::from_str::<serde_yaml::Value>(&contents)
    {
        original.icons = parse_icons(&metadata, &icon_pack);
    }
    original
}

pub(crate) fn widget<'a>(
    settings: &'a serde_json::Value,
    name: &str,
) -> Option<&'a serde_json::Value> {
    let map = settings.get("byWidget")?.as_object()?;
    map.get(name).or_else(|| {
        map.iter()
            .find(|(id, _)| id.rsplit('/').next() == Some(name))
            .map(|(_, v)| v)
    })
}

fn parse_settings(settings: &serde_json::Value, original: &mut Original) {
    if let Some(config) = widget(settings, "dynamic-island") {
        original.island_hover = config["openOnHover"].as_bool().unwrap_or(false);
        set_u32(config, "hoverDelayMs", &mut original.hover_delay);
        original.hover_delay = original.hover_delay.clamp(100, 1000);
        original.island_duration = match config["motionSpeed"].as_str() {
            Some("fast") => 190,
            Some("slow") => 470,
            _ => 320,
        };
        original.spring = config["springMotion"].as_bool().unwrap_or(true);
        original.countdown = config["countdownDate"]
            .as_str()
            .and_then(|v| chrono::NaiveDate::parse_from_str(v, "%Y-%m-%d").ok())
            .map(|d| d.to_string());
    }
    let dock = widget(settings, "dock").or_else(|| widget(settings, "weg"));

    if let Some(dock) = dock {
        set_u32(dock, "size", &mut original.size);
        set_u32(dock, "delayToHide", &mut original.delay_to_hide);
        set_u32(dock, "delayToShow", &mut original.delay_to_show);
        if let Some(mode) = dock["hideMode"].as_str() {
            original.always_hide = mode == "Always";
        }
        set_u32(dock, "spaceBetweenItems", &mut original.gap);
        set_u32(dock, "hoverMagnification", &mut original.magnify);
        set_u32(dock, "hoverRange", &mut original.range);
        set_u32(dock, "hoverDuration", &mut original.duration);
        set_u32(dock, "launchBounceHeight", &mut original.bounce);
    }

    let favorites = widget(settings, "apps-menu").and_then(|apps_menu| apps_menu.get("favorites"));
    if let Some(favorites) = favorites {
        collect_favorites(favorites, &mut original.favorites);
    }
}

fn set_u32(value: &serde_json::Value, key: &str, destination: &mut u32) {
    if let Some(parsed) = value
        .get(key)
        .and_then(serde_json::Value::as_u64)
        .and_then(|number| u32::try_from(number).ok())
    {
        *destination = parsed;
    }
}

fn collect_favorites(value: &serde_json::Value, favorites: &mut Vec<String>) {
    match value {
        serde_json::Value::Array(items) => {
            for item in items {
                collect_favorites(item, favorites);
            }
        }
        serde_json::Value::Object(item) => {
            let item_type = item
                .get("type")
                .and_then(serde_json::Value::as_str)
                .unwrap_or_default();
            if !item_type.eq_ignore_ascii_case("app") && !item_type.eq_ignore_ascii_case("folder") {
                return;
            }

            if let Some(item_id) = item.get("itemId").and_then(serde_json::Value::as_str) {
                push_unique_path(favorites, item_id);
            }

            if item_type.eq_ignore_ascii_case("folder")
                && let Some(children) = item.get("children")
            {
                collect_favorites(children, favorites);
            }
        }
        _ => {}
    }
}

fn parse_state(state: &serde_yaml::Value, original: &mut Original) {
    for side in ["left", "center", "right"] {
        let Some(items) = yaml_field(state, side).and_then(serde_yaml::Value::as_sequence) else {
            continue;
        };

        for item in items {
            let item_type = yaml_field(item, "type")
                .and_then(serde_yaml::Value::as_str)
                .unwrap_or_default();
            let Some(path) = yaml_field(item, "path").and_then(serde_yaml::Value::as_str) else {
                continue;
            };

            if item_type.eq_ignore_ascii_case("folder") {
                push_unique_path(&mut original.pinned, path);
                push_unique_path(&mut original.folders, path);
                continue;
            }

            if !item_type.eq_ignore_ascii_case("apporfile")
                || !yaml_field(item, "pinned")
                    .and_then(serde_yaml::Value::as_bool)
                    .unwrap_or(false)
            {
                continue;
            }

            let is_explorer = yaml_field(item, "umid")
                .and_then(serde_yaml::Value::as_str)
                .is_some_and(|umid| umid.eq_ignore_ascii_case("Microsoft.Windows.Explorer"));
            if is_explorer {
                if original.explorer.is_empty() {
                    original.explorer = normalize_path(path);
                }
            } else {
                push_unique_path(&mut original.pinned, path);
            }
        }
    }
}

fn parse_icons(metadata: &serde_yaml::Value, icon_pack: &Path) -> HashMap<String, String> {
    let mut icons = HashMap::new();
    let Some(entries) = yaml_field(metadata, "entries").and_then(serde_yaml::Value::as_sequence)
    else {
        return icons;
    };

    for entry in entries {
        let Some(path) = yaml_field(entry, "path").and_then(serde_yaml::Value::as_str) else {
            continue;
        };
        let Some(icon) = yaml_field(entry, "icon") else {
            continue;
        };

        let asset = ["base", "light", "dark"]
            .iter()
            .filter_map(|variant| yaml_field(icon, variant).and_then(serde_yaml::Value::as_str))
            .find_map(|asset| icon_asset_path(icon_pack, asset));
        let Some(asset) = asset else {
            continue;
        };

        icons.insert(normalize_icon_key(path), asset);
    }

    icons
}

fn icon_asset_path(icon_pack: &Path, asset: &str) -> Option<String> {
    let root = if icon_pack.is_absolute() {
        icon_pack.to_path_buf()
    } else {
        env::current_dir().ok()?.join(icon_pack)
    };

    let mut relative = PathBuf::new();
    for component in Path::new(asset).components() {
        match component {
            Component::Normal(part) => relative.push(part),
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir | Component::ParentDir => return None,
        }
    }

    if relative.as_os_str().is_empty() {
        return None;
    }

    Some(root.join(relative).to_string_lossy().into_owned())
}

fn yaml_field<'a>(value: &'a serde_yaml::Value, key: &str) -> Option<&'a serde_yaml::Value> {
    value
        .as_mapping()?
        .get(serde_yaml::Value::String(key.to_owned()))
}

fn push_unique_path(paths: &mut Vec<String>, path: &str) {
    let normalized = normalize_path(path);
    if !normalized.is_empty()
        && !paths
            .iter()
            .any(|existing| existing.eq_ignore_ascii_case(&normalized))
    {
        paths.push(normalized);
    }
}

fn normalize_path(path: &str) -> String {
    path.replace('/', "\\")
}

fn normalize_icon_key(path: &str) -> String {
    normalize_path(path).to_lowercase()
}

#[cfg(test)]
mod tests {
    use super::{Original, parse_icons, parse_settings, parse_state};

    #[test]
    fn imports_stay_in_the_selected_profile() {
        let profile = tempfile::tempdir().unwrap();
        let file = profile.path().join("settings.json");
        std::fs::write(
            &file,
            r#"{"byWidget":{"dock":{"size":69},"example/dynamic-island":{"openOnHover":true}}}"#,
        )
        .unwrap();
        let root = profile.path().join("import");
        assert_eq!(super::read_from(&root), Original::default());
        std::fs::create_dir(&root).unwrap();
        std::fs::copy(&file, root.join("settings.json")).unwrap();
        let imported = super::read_from(&root);
        assert_eq!(imported.size, 69);
        assert!(imported.island_hover);
    }

    #[test]
    fn state_import_preserves_side_order_folders_and_explorer() {
        let state = serde_yaml::from_str::<serde_yaml::Value>(
            r#"
left:
  - type: AppOrFile
    path: C:/Apps/Left.exe
    pinned: true
  - type: AppOrFile
    path: c:/apps/left.exe
    pinned: true
  - type: AppOrFile
    path: C:/Apps/NotPinned.exe
    pinned: false
center:
  - type: Folder
    path: D:/Projects
right:
  - type: AppOrFile
    path: C:/Windows/explorer.exe
    umid: Microsoft.Windows.Explorer
    pinned: true
  - type: AppOrFile
    path: E:/Apps/Right.exe
    pinned: true
"#,
        )
        .unwrap();
        let mut original = Original::default();

        parse_state(&state, &mut original);

        assert_eq!(
            original.pinned,
            vec![
                r"C:\Apps\Left.exe".to_owned(),
                r"D:\Projects".to_owned(),
                r"E:\Apps\Right.exe".to_owned()
            ]
        );
        assert_eq!(original.explorer, r"C:\Windows\explorer.exe");
    }

    #[test]
    fn settings_import_dock_values_favorites_and_defaults() {
        let mut original = Original::default();
        let settings = serde_json::json!({
            "byWidget": {
                "dock": {
                    "size": 52,
                    "spaceBetweenItems": 10,
                    "hoverMagnification": 155,
                    "hoverRange": 230,
                    "hoverDuration": 90,
                    "delayToHide": 640,
                    "delayToShow": 0,
                    "hideMode": "OnOverlap",
                    "launchBounceHeight": 70
                },
                "apps-menu": {
                    "favorites": [
                        {"type": "app", "itemId": "C:/Apps/Editor.exe"},
                        {
                            "type": "folder",
                            "itemId": "D:/Projects",
                            "children": [
                                {"type": "app", "itemId": "D:/Projects/Plan.exe"},
                                {"type": "plugin", "itemId": "ignored"}
                            ]
                        }
                    ]
                }
            }
        });

        parse_settings(&settings, &mut original);

        assert_eq!(original.size, 52);
        assert_eq!(original.gap, 10);
        assert_eq!(original.magnify, 155);
        assert_eq!(original.range, 230);
        assert_eq!(original.duration, 90);
        assert_eq!(original.delay_to_hide, 640);
        assert_eq!(original.delay_to_show, 0);
        assert!(!original.always_hide);
        assert_eq!(original.bounce, 70);
        assert_eq!(
            original.favorites,
            vec![
                r"C:\Apps\Editor.exe".to_owned(),
                r"D:\Projects".to_owned(),
                r"D:\Projects\Plan.exe".to_owned()
            ]
        );

        let mut defaults = Original::default();
        parse_settings(&serde_json::json!({}), &mut defaults);
        assert_eq!(defaults.size, 45);
        assert_eq!(defaults.gap, 8);
        assert_eq!(defaults.magnify, 144);
        assert_eq!(defaults.range, 216);
        assert_eq!(defaults.duration, 120);
        assert_eq!(defaults.bounce, 62);
    }

    #[test]
    fn icons_use_base_then_light_then_dark_and_stay_under_pack_root() {
        let metadata = serde_yaml::from_str::<serde_yaml::Value>(
            r#"
entries:
  - type: unique
    path: C:/Apps/Editor.exe
    icon:
      base: images/editor.svg
      light: images/editor-light.svg
      dark: images/editor-dark.svg
  - type: unique
    path: D:\Apps\Viewer.exe
    icon:
      light: images/viewer-light.webp
      dark: images/viewer-dark.webp
  - type: unique
    path: F:/Apps/OnlyDark.exe
    icon:
      dark: images/dark-only.webp
  - type: unique
    path: E:/Apps/Unsafe.exe
    icon:
      base: ../outside.png
"#,
        )
        .unwrap();
        let root = std::env::temp_dir().join("desktop-test-icons");

        let icons = parse_icons(&metadata, &root);

        assert_eq!(
            icons.get(r"c:\apps\editor.exe").map(String::as_str),
            Some(root.join("images").join("editor.svg").to_str().unwrap())
        );
        assert_eq!(
            icons.get(r"d:\apps\viewer.exe").map(String::as_str),
            Some(
                root.join("images")
                    .join("viewer-light.webp")
                    .to_str()
                    .unwrap()
            )
        );
        assert_eq!(
            icons.get(r"f:\apps\onlydark.exe").map(String::as_str),
            Some(root.join("images").join("dark-only.webp").to_str().unwrap())
        );
        assert!(!icons.contains_key(r"e:\apps\unsafe.exe"));
    }
}
