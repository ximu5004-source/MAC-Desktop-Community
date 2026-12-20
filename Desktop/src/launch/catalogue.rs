use super::*;
use winreg::{
    RegKey,
    enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_WOW64_32KEY, KEY_WOW64_64KEY},
};

pub(crate) fn favorite_ids(layout: &Layout) -> Vec<String> {
    let mut distinct = HashSet::new();
    layout
        .favorites
        .iter()
        .chain(layout.launch_folders.values().flat_map(|f| f.items.iter()))
        .filter(|path| {
            const PREFIX: &str = "shell:AppsFolder\\";
            path.get(..PREFIX.len())
                .is_some_and(|p| p.eq_ignore_ascii_case(PREFIX))
                && distinct.insert(path.to_lowercase())
        })
        .cloned()
        .collect()
}

/// Resolve a legacy AppsFolder reference only when neither source has it.
/// A missing or removed reference remains in the user's layout for recovery.
pub(crate) fn app_names(
    items: &[Entry],
    mut aliases: HashMap<String, String>,
    favorites: &[String],
    mut lookup: impl FnMut(&str) -> Option<String>,
) -> HashMap<String, String> {
    let mut names: HashMap<_, _> = items
        .iter()
        .map(|e| (e.path.to_lowercase(), e.name.clone()))
        .collect();
    for path in favorites {
        let key = path.to_lowercase();
        if !names.contains_key(&key)
            && let Some(name) = aliases.remove(&key).or_else(|| lookup(path))
        {
            names.insert(key, name);
        }
    }
    names
}

fn utility(value: &str) -> bool {
    let n = value.trim().to_ascii_lowercase();
    [
        "unins",
        "unwise",
        "remove ",
        "setup.exe",
        "install.exe",
        "install additional",
        "安装向导",
        "readme",
        "read me",
        "website",
        "release notes",
        "卸载",
        "解除安装",
        "自述文件",
        "使用说明",
        "访问网站",
        "官方网站",
    ]
    .iter()
    .any(|k| n.starts_with(k))
        || [
            "卸载程序",
            "卸载",
            "帮助文档",
            "用户手册",
            "官方网站",
            " uninstall",
            " website",
            " help",
            " documentation",
        ]
        .iter()
        .any(|k| n.ends_with(k))
}

fn registered_paths() -> Vec<Entry> {
    const APP_PATHS: &str = r"Software\Microsoft\Windows\CurrentVersion\App Paths";
    let mut result = Vec::new();
    let programs = app_inventory::programs();
    let roots: Vec<_> = programs
        .iter()
        .filter_map(|p| {
            let root = Path::new(p.location.trim().trim_matches('"'));
            (root.is_absolute() && root.components().count() > 2)
                .then(|| (root.to_string_lossy().to_lowercase(), &p.name))
        })
        .collect();
    for hive in [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE] {
        for view in [KEY_WOW64_64KEY, KEY_WOW64_32KEY] {
            let Ok(root) = RegKey::predef(hive).open_subkey_with_flags(APP_PATHS, KEY_READ | view)
            else {
                continue;
            };
            for key in root.enum_keys().flatten() {
                let Ok(value) = root
                    .open_subkey(&key)
                    .and_then(|s| s.get_value::<String, _>(""))
                else {
                    continue;
                };
                let file = Path::new(value.trim().trim_matches('"'));
                if !file.is_absolute()
                    || !file
                        .extension()
                        .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
                    || !file
                        .file_name()
                        .is_some_and(|n| n.eq_ignore_ascii_case(key.as_str()))
                    || utility(&key)
                {
                    continue;
                }
                let lower = file.to_string_lossy().to_lowercase();
                let Some((_, name)) = roots
                    .iter()
                    .filter(|(dir, _)| Path::new(&lower).starts_with(dir))
                    .max_by_key(|(dir, _)| dir.len())
                else {
                    continue;
                };
                if file.is_file() {
                    result.push(Entry {
                        name: (*name).clone(),
                        path: file.to_string_lossy().into_owned(),
                    });
                }
            }
        }
    }
    result
}

/// Retain the targets already read by this worker so even a click on a tile
/// whose icon is still loading can identify a running app without blocking.
pub(crate) fn installed(entries: Vec<Entry>) -> (Vec<Entry>, HashMap<String, String>) {
    let mut list = Vec::new();
    let mut links = HashMap::new();
    let mut seen = HashSet::new();
    let mut names = HashSet::new();
    let mut destinations = HashSet::new();
    for mut entry in entries {
        if utility(&entry.name) {
            continue;
        }
        if entry.path.starts_with(r"shell:AppsFolder\") {
            if seen.insert(entry.path.to_lowercase()) {
                names.insert(entry.name.to_lowercase());
                list.push(entry);
            }
            continue;
        }
        let file = Path::new(&entry.path);
        let target = shell::link_target(&entry.path);
        let resolved = target.as_deref().map(Path::new).unwrap_or(file);
        if !resolved
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
            || !resolved.is_file()
            || resolved
                .file_name()
                .is_some_and(|n| utility(&n.to_string_lossy()))
        {
            continue;
        }
        let exe = resolved.to_string_lossy().to_lowercase();
        // Sogou exposes each pane of its settings utility as a separate shortcut.
        if exe.ends_with(r"\sogouexe.exe") {
            if entry.name != "设置" && entry.name != "搜狗输入法" {
                continue;
            }
            entry.name = "搜狗输入法".into();
        }
        let name = entry.name.to_lowercase();
        destinations.insert(exe.clone());
        if seen.insert(format!("{name}\0{exe}")) {
            names.insert(name);
            if let Some(target) = target {
                links.insert(entry.path.clone(), target);
            }
            list.push(entry);
        }
    }
    for entry in registered_paths() {
        if !utility(&entry.name)
            && !destinations.contains(&entry.path.to_lowercase())
            && names.insert(entry.name.to_lowercase())
        {
            destinations.insert(entry.path.to_lowercase());
            list.push(entry);
        }
    }
    list.sort_by_cached_key(|e| e.name.to_lowercase());
    (list, links)
}

#[cfg(test)]
mod tests {
    use super::{Entry, HashMap, Layout, app_names, favorite_ids, utility};

    #[test]
    fn favorite_aliases_are_unique_across_folders_and_preserve_display_names() {
        let app = r"shell:AppsFolder\Sample!Main";
        let alias = r"SHELL:AppsFolder\Sample.Editor";
        let old = r"shell:AppsFolder\Sample.Old";
        let removed = r"shell:AppsFolder\Missing";
        let layout = Layout {
            favorites: vec![
                app.into(),
                alias.into(),
                removed.into(),
                "folder:f".into(),
                r"C:\app.lnk".into(),
            ],
            launch_folders: std::collections::BTreeMap::from([(
                "folder:f".into(),
                crate::favorites::Folder {
                    name: "工具".into(),
                    items: vec![alias.to_lowercase(), removed.to_uppercase(), old.into()],
                },
            )]),
            ..Default::default()
        };
        let ids = favorite_ids(&layout);
        assert_eq!(ids, [app, alias, removed, old]);
        let mut lookups = Vec::new();
        let names = app_names(
            &[Entry {
                path: app.into(),
                name: "主应用".into(),
            }],
            HashMap::from([
                (app.to_lowercase(), "旧名称".into()),
                (alias.to_lowercase(), "编辑器".into()),
                ("not-installed".into(), "其他".into()),
            ]),
            &ids,
            |path| {
                lookups.push(path.to_owned());
                (path == old).then(|| "旧版工具".into())
            },
        );
        assert_eq!(lookups, [removed, old]);
        assert_eq!(names.len(), 3);
        assert_eq!(names[&app.to_lowercase()], "主应用");
        assert_eq!(names[&alias.to_lowercase()], "编辑器");
        assert_eq!(names[&old.to_lowercase()], "旧版工具");
        assert!(layout.is_favorite(removed));
    }
    #[test]
    fn maintenance_and_documentation_shortcuts_are_not_apps() {
        for n in [
            "卸载程序",
            "Uninstall Product",
            "unins000.exe",
            "App Help",
            "ReadMe.txt",
            "Setup.exe",
        ] {
            assert!(utility(n));
        }
        for n in [
            "企业微信",
            "飞书",
            "Windows Terminal",
            "ChatGPT",
            "计算器",
            "设置",
        ] {
            assert!(!utility(n));
        }
    }
}
