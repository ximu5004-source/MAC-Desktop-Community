use crate::catalog::Entry;
use serde_json::{Map, Value};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Data {
    pub groups: Vec<Group>,
    pub loose: BTreeMap<String, [f32; 2]>,
    pub snap: bool,
    pub locked: bool,
    pub size: u32,
    pub widgets: serde_json::Value,
    pub deskgo: bool,
    pub alpha: u32,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Group {
    pub id: String,
    pub name: String,
    pub paths: Vec<String>,
    pub rect: [f32; 4],
    pub collapsed: bool,
    pub folder: String,
}

const DEFAULT_ICON_SIZE: u32 = 64;
const DEFAULT_ALPHA: u32 = 88;
const DEFAULT_RECT: [f32; 4] = [32.0, 32.0, 320.0, 240.0];

/// Reads the original MAC-UI desktop organizer configuration, if present.
pub fn read(files: &[Entry]) -> Data {
    let mut data = defaults();
    let Some(app_data) = std::env::var_os("APPDATA").map(PathBuf::from) else {
        return data;
    };
    let path = app_data
        .join("com.jona.mac-ui")
        .join("data")
        .join("macui-desktop-shell")
        .join("desktop-shell.json");
    let Ok(contents) = std::fs::read_to_string(path) else {
        return data;
    };
    let Ok(value) = serde_json::from_str::<Value>(&contents) else {
        return data;
    };

    import(&value, files, &mut data);
    data
}

fn defaults() -> Data {
    Data {
        snap: true,
        size: DEFAULT_ICON_SIZE,
        widgets: Value::Object(Map::new()),
        alpha: DEFAULT_ALPHA,
        ..Data::default()
    }
}

fn import(value: &Value, files: &[Entry], data: &mut Data) {
    data.snap = value
        .get("snapToGrid")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    data.locked = value
        .get("layoutLocked")
        .and_then(Value::as_bool)
        .unwrap_or(false);
    data.size = value
        .get("iconSize")
        .and_then(Value::as_u64)
        .and_then(|size| u32::try_from(size).ok())
        .filter(|size| (16..=256).contains(size))
        .unwrap_or(DEFAULT_ICON_SIZE);
    data.alpha = value
        .get("alpha")
        .or_else(|| value.get("glassTransparency"))
        .and_then(Value::as_u64)
        .and_then(|alpha| u32::try_from(alpha).ok())
        .filter(|alpha| *alpha <= 100)
        .unwrap_or(DEFAULT_ALPHA);
    data.widgets = value
        .get("desktopWidgets")
        .cloned()
        .unwrap_or_else(|| Value::Object(Map::new()));

    let organization = value.get("organization").unwrap_or(&Value::Null);
    data.deskgo = organization
        .get("strategy")
        .and_then(Value::as_str)
        .is_some_and(|strategy| strategy.eq_ignore_ascii_case("deskgo"));

    let available = available_files(files);
    let orders = value.get("iconOrders").unwrap_or(&Value::Null);
    let collapsed = string_set(value.get("collapsed"));
    let boxes = organization
        .get("boxes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();

    let mut groups = Vec::new();
    let mut group_ids = HashSet::new();
    for box_value in &boxes {
        let Some(id) = box_value.get("id").and_then(Value::as_str) else {
            continue;
        };
        if data.deskgo && matches!(id, "deskgo-folders" | "deskgo-files") {
            continue;
        }
        if id.is_empty() || !group_ids.insert(id.to_owned()) {
            continue;
        }
        let name = box_value
            .get("title")
            .or_else(|| box_value.get("name"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let folder = box_value
            .get("folder")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_owned();
        let mut paths = Vec::new();
        let mut path_keys = HashSet::new();

        if let Some(box_paths) = box_value.get("paths").and_then(Value::as_array) {
            for path in box_paths.iter().filter_map(Value::as_str) {
                add_available_path(path, &available, &mut paths, &mut path_keys);
            }
        }

        groups.push(Group {
            id: id.to_owned(),
            name,
            paths,
            rect: group_rect(value, organization, id),
            collapsed: box_value
                .get("collapsed")
                .and_then(Value::as_bool)
                .unwrap_or_else(|| contains_case_insensitive(&collapsed, id)),
            folder,
        });
    }

    if let Some(assignments) = organization.get("assignments").and_then(Value::as_object) {
        for (path, group_id) in assignments {
            let Some(group_id) = group_id.as_str() else {
                continue;
            };
            let Some(group) = groups.iter_mut().find(|group| group.id == group_id) else {
                continue;
            };
            let mut keys: HashSet<String> = group.paths.iter().map(|path| path_key(path)).collect();
            add_available_path(path, &available, &mut group.paths, &mut keys);
        }
    }

    for group in &mut groups {
        order_paths(&mut group.paths, orders.get(group.id.as_str()));
    }

    if data.deskgo {
        for (index, id) in ["deskgo-folders", "deskgo-files"].iter().enumerate() {
            if group_ids.insert((*id).to_owned()) {
                let mut rect = group_rect(value, organization, id);
                if !has_saved_rect(value, organization, id) {
                    rect = [32.0 + index as f32 * 344.0, 32.0, 320.0, 240.0];
                }
                groups.push(Group {
                    id: (*id).to_owned(),
                    name: String::new(),
                    paths: Vec::new(),
                    rect,
                    collapsed: contains_case_insensitive(&collapsed, id),
                    folder: String::new(),
                });
            }
        }
    }

    data.groups = groups;
    data.loose = loose_positions(value, &available);
}

fn available_files(files: &[Entry]) -> HashMap<String, &str> {
    let mut available = HashMap::new();
    for file in files {
        available
            .entry(path_key(&file.path))
            .or_insert(file.path.as_str());
    }
    available
}

fn add_available_path(
    path: &str,
    available: &HashMap<String, &str>,
    paths: &mut Vec<String>,
    seen: &mut HashSet<String>,
) {
    let key = path_key(path);
    let Some(actual_path) = available.get(&key) else {
        return;
    };
    if seen.insert(key) {
        paths.push((*actual_path).to_owned());
    }
}

fn path_key(path: &str) -> String {
    path.replace('/', "\\").to_lowercase()
}

fn order_paths(paths: &mut [String], order: Option<&Value>) {
    let Some(order) = order.and_then(Value::as_array) else {
        return;
    };
    let ranks: HashMap<String, usize> = order
        .iter()
        .enumerate()
        .filter_map(|(index, path)| path.as_str().map(|path| (path_key(path), index)))
        .collect();
    paths.sort_by_key(|path| ranks.get(&path_key(path)).copied().unwrap_or(usize::MAX));
}

fn loose_positions(value: &Value, available: &HashMap<String, &str>) -> BTreeMap<String, [f32; 2]> {
    let mut loose = BTreeMap::new();
    let Some(scopes) = value.get("looseIconPositions").and_then(Value::as_object) else {
        return loose;
    };
    for positions in scopes.values().filter_map(Value::as_object) {
        for (path, position) in positions {
            let key = path_key(path);
            let Some(actual_path) = available.get(&key) else {
                continue;
            };
            if let Some(point) = pair(position, "x", "y") {
                loose.entry((*actual_path).to_owned()).or_insert(point);
            }
        }
    }
    loose
}

fn group_rect(value: &Value, organization: &Value, id: &str) -> [f32; 4] {
    let box_value = organization
        .get("boxes")
        .and_then(Value::as_array)
        .and_then(|boxes| {
            boxes
                .iter()
                .find(|box_value| box_value.get("id").and_then(Value::as_str) == Some(id))
        });

    if let Some(rect) = box_value.and_then(|box_value| box_value.get("rect")) {
        if let Some(rect) = quad(rect) {
            return rect;
        }
        if let (Some([x, y]), Some([width, height])) =
            (pair(rect, "x", "y"), pair(rect, "width", "height"))
        {
            return [x, y, width, height];
        }
    }

    let monitor = organization
        .get("monitors")
        .and_then(|monitors| monitors.get(id))
        .and_then(Value::as_str);
    let native_layouts = value
        .get("nativeDesktop")
        .and_then(|native| native.get("layouts"));
    let organization_layouts = organization.get("layouts");
    let position = layout_value(
        value,
        organization,
        native_layouts,
        organization_layouts,
        monitor,
        id,
        "positions",
    );
    let size = layout_value(
        value,
        organization,
        native_layouts,
        organization_layouts,
        monitor,
        id,
        "sizes",
    );

    let position = position.and_then(|position| pair(position, "x", "y"));
    let size = size.and_then(|size| pair(size, "width", "height"));
    match (position, size) {
        (Some([x, y]), Some([width, height])) => [x, y, width, height],
        (Some([x, y]), None) => [x, y, DEFAULT_RECT[2], DEFAULT_RECT[3]],
        (None, Some([width, height])) => [DEFAULT_RECT[0], DEFAULT_RECT[1], width, height],
        (None, None) => DEFAULT_RECT,
    }
}

fn layout_value<'a>(
    value: &'a Value,
    organization: &'a Value,
    native_layouts: Option<&'a Value>,
    organization_layouts: Option<&'a Value>,
    monitor: Option<&str>,
    id: &str,
    kind: &str,
) -> Option<&'a Value> {
    if let Some(layouts) = native_layouts.and_then(Value::as_object) {
        if let Some(found) = monitor
            .and_then(|monitor| layouts.get(monitor))
            .and_then(|layout| layout.get(kind))
            .and_then(|map| map.get(id))
        {
            return Some(found);
        }
        if let Some(found) = layouts
            .values()
            .find_map(|layout| layout.get(kind).and_then(|map| map.get(id)))
        {
            return Some(found);
        }
    }

    if let Some(layouts) = organization_layouts.and_then(Value::as_object) {
        if let Some(found) = monitor
            .and_then(|monitor| layouts.get(monitor))
            .and_then(|layout| layout.get(kind))
            .and_then(|map| map.get(id))
        {
            return Some(found);
        }
        if let Some(found) = layouts
            .values()
            .find_map(|layout| layout.get(kind).and_then(|map| map.get(id)))
        {
            return Some(found);
        }
    }

    value
        .get(kind)
        .and_then(|map| map.get(id))
        .or_else(|| organization.get(kind).and_then(|map| map.get(id)))
}

fn has_saved_rect(value: &Value, organization: &Value, id: &str) -> bool {
    let monitor = organization
        .get("monitors")
        .and_then(|monitors| monitors.get(id))
        .and_then(Value::as_str);
    for kind in ["positions", "sizes"] {
        if layout_value(
            value,
            organization,
            value
                .get("nativeDesktop")
                .and_then(|native| native.get("layouts")),
            organization.get("layouts"),
            monitor,
            id,
            kind,
        )
        .is_some()
        {
            return true;
        }
    }
    false
}

fn pair(value: &Value, first: &str, second: &str) -> Option<[f32; 2]> {
    if let Some(values) = value.as_array()
        && values.len() >= 2
    {
        return Some([number(&values[0])?, number(&values[1])?]);
    }
    Some([number(value.get(first)?)?, number(value.get(second)?)?])
}

fn quad(value: &Value) -> Option<[f32; 4]> {
    let values = value.as_array()?;
    if values.len() < 4 {
        return None;
    }
    Some([
        number(&values[0])?,
        number(&values[1])?,
        number(&values[2])?,
        number(&values[3])?,
    ])
}

fn number(value: &Value) -> Option<f32> {
    let number = value.as_f64()?;
    (number.is_finite() && number >= f32::MIN as f64 && number <= f32::MAX as f64)
        .then_some(number as f32)
}

fn string_set(value: Option<&Value>) -> HashSet<String> {
    value
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .map(path_key)
        .collect()
}

fn contains_case_insensitive(values: &HashSet<String>, value: &str) -> bool {
    values.contains(&path_key(value))
}

#[cfg(test)]
mod tests {
    use super::{Data, import};
    use crate::catalog::Entry;
    use serde_json::json;

    fn entries() -> Vec<Entry> {
        vec![
            Entry {
                name: "Editor".to_owned(),
                path: r"C:\Apps\Editor.exe".to_owned(),
            },
            Entry {
                name: "Shell".to_owned(),
                path: "::{ABCDEF01-2345-6789-ABCD-EF0123456789}".to_owned(),
            },
            Entry {
                name: "Loose".to_owned(),
                path: r"C:\Desktop\Loose.txt".to_owned(),
            },
        ]
    }

    #[test]
    fn imports_manual_boxes_with_live_paths_and_icon_order() {
        let value = json!({
            "snapToGrid": false,
            "layoutLocked": true,
            "iconSize": 72,
            "glassTransparency": 91,
            "organization": {
                "strategy": "categories",
                "boxes": [{"id": "box:work", "title": "Work", "folder": "D:/Projects"}],
                "assignments": {
                    "c:/apps/editor.exe": "box:work",
                    "::{abcdef01-2345-6789-abcd-ef0123456789}": "box:work",
                    "C:/Apps/Missing.exe": "box:work"
                },
                "monitors": {"box:work": "monitor-b"}
            },
            "iconOrders": {
                "box:work": ["::{ABCDEF01-2345-6789-ABCD-EF0123456789}", "C:/Apps/EDITOR.EXE"]
            },
            "nativeDesktop": {"layouts": {
                "monitor-a": {"positions": {"box:work": {"x": 1, "y": 2}}, "sizes": {"box:work": {"width": 300, "height": 200}}},
                "monitor-b": {"positions": {"box:work": {"x": 11, "y": 22}}, "sizes": {"box:work": {"width": 330, "height": 240}}}
            }}
        });
        let files = entries();
        let mut data = Data::default();

        import(&value, &files, &mut data);

        let group = &data.groups[0];
        assert_eq!(group.name, "Work");
        assert_eq!(group.folder, "D:/Projects");
        assert_eq!(group.paths, [files[1].path.clone(), files[0].path.clone()]);
        assert_eq!(group.rect, [11.0, 22.0, 330.0, 240.0]);
        assert!(!data.snap);
        assert!(data.locked);
        assert_eq!(data.size, 72);
        assert_eq!(data.alpha, 91);
    }

    #[test]
    fn imports_loose_coordinates_and_preserves_widgets() {
        let value = json!({
            "desktopWidgets": {"clock": true, "positions": {"clock": {"x": 16, "y": 24}}},
            "looseIconPositions": {
                "desktop": {
                    "c:/desktop/loose.txt": {"x": 42.5, "y": 63},
                    "C:/Desktop/Absent.txt": {"x": 0, "y": 0}
                }
            }
        });
        let files = entries();
        let mut data = Data::default();

        import(&value, &files, &mut data);

        assert_eq!(data.loose.get(&files[2].path), Some(&[42.5, 63.0]));
        assert_eq!(data.widgets, value["desktopWidgets"]);
    }

    #[test]
    fn imports_automatic_groups_with_geometry_but_no_paths() {
        let value = json!({
            "organization": {"strategy": "deskgo", "boxes": []},
            "nativeDesktop": {"layouts": {
                "monitor-c": {
                    "positions": {"deskgo-folders": {"x": 9, "y": 12}},
                    "sizes": {"deskgo-folders": {"width": 400, "height": 280}}
                }
            }}
        });
        let files = entries();
        let mut data = Data::default();

        import(&value, &files, &mut data);

        assert!(data.deskgo);
        assert_eq!(data.groups.len(), 2);
        assert_eq!(data.groups[0].id, "deskgo-folders");
        assert_eq!(data.groups[0].name, "");
        assert!(data.groups[0].paths.is_empty());
        assert_eq!(data.groups[0].rect, [9.0, 12.0, 400.0, 280.0]);
        assert_eq!(data.groups[1].id, "deskgo-files");
        assert!(data.groups[1].paths.is_empty());
    }

    #[test]
    fn invalid_settings_use_meaningful_defaults_and_geometry_fallback() {
        let value = json!({
            "iconSize": 999,
            "alpha": 400,
            "organization": {
                "boxes": [{"id": "box:fallback", "name": "Fallback"}],
                "layouts": {"old-monitor": {
                    "positions": {"box:fallback": {"x": 5, "y": 6}},
                    "sizes": {"box:fallback": {"width": 220, "height": 180}}
                }}
            }
        });
        let files = entries();
        let mut data = Data::default();

        import(&value, &files, &mut data);

        assert!(data.snap);
        assert_eq!(data.size, 64);
        assert_eq!(data.alpha, 88);
        assert_eq!(data.groups[0].rect, [5.0, 6.0, 220.0, 180.0]);
    }
}
