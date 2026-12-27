use std::collections::BTreeMap;

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Layout {
    pub experience: crate::experience::Experience,
    #[serde(skip_serializing_if = "crate::corners::disabled")]
    pub corners: [crate::corners::Binding; 4],
    pub stacks: BTreeMap<String, crate::stacks::Options>,
    pub launch_folders: BTreeMap<String, crate::favorites::Folder>,
    pub organizer: crate::organizer::Data,
    pub card_bounds: BTreeMap<String, [f32; 4]>,
    pub folded: BTreeMap<String, bool>,
    pub pinned: Vec<String>,
    pub favorites: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub launch_order: Vec<String>,
    pub launch_personal: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub known_games: Vec<String>,
    pub boxes: Vec<Folder>,
    pub grouped: bool,
    pub mac_mode: bool,
    pub island_hover: Option<bool>,
    pub online_lyrics: bool,
    pub player_lyrics: bool,
    pub island_spring: Option<bool>,
    pub island_speed: Option<u32>,
    pub island_timer: Option<crate::island::SavedTimer>,
    pub countdown: Option<String>,
    pub stacked: bool,
    pub mac_positions: BTreeMap<String, [f32; 2]>,
    pub dark: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub accent: Option<u32>,
    pub folder_tone: u8,
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub folder_tones: BTreeMap<String, u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub glass_tint: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dock_tint: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub quick_controls: Option<Vec<String>>,
    pub wallpaper: Option<String>,
    pub album: crate::backgrounds::Album,
    pub desktop_display: Option<String>,
    pub positions: BTreeMap<String, [f32; 2]>,
    pub dock_size: u32,
    pub hide_dock_window_count: bool,
    pub magnify: bool,
    pub dock_magnification: Option<u32>,
    pub auto_hide: bool,
    #[serde(alias = "hide_on_overlap")]
    pub hide_when_maximized: Option<bool>,
    pub keep_menu_when_maximized: bool,
    pub keep_bars_in_fullscreen: bool,
    pub hide_island_with_menu: bool,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub game_apps: Vec<String>,
    pub keep_taskbar: bool,
    pub disable_global_shortcuts: bool,
    pub registered_hotkeys_only: bool,
    pub keep_start: bool,
    pub keep_search: bool,
    pub windows_files: bool,
    pub windows_task_manager: bool,
    #[serde(default)]
    pub keep_input_switcher: bool,
    pub close_explorer_on_start: bool,
    pub tray_pins: Option<Vec<String>>,
    pub sidebar_collapsed: bool,
    pub quiet_badges: bool,
    pub focus: crate::focus::Focus,
}

#[derive(Clone, Debug, Default, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct Folder {
    pub name: String,
    pub paths: Vec<String>,
    pub collapsed: bool,
}

impl Layout {
    pub fn manager_name(&self) -> &'static str {
        if self.windows_files {
            "文件资源管理器"
        } else {
            "文件管理器"
        }
    }
    pub fn open_manager_label(&self) -> &'static str {
        if self.windows_files {
            "打开文件资源管理器"
        } else {
            "打开文件管理器"
        }
    }
    pub fn monitor_name(&self) -> &'static str {
        if self.windows_task_manager {
            "Windows 任务管理器"
        } else {
            "Argus"
        }
    }
    pub fn monitor_target(&self) -> &'static str {
        if self.windows_task_manager {
            "taskmgr.exe"
        } else {
            crate::shell::ACTIVITY
        }
    }
    pub fn close_explorer_at_login(&self) -> bool {
        self.close_explorer_on_start && !self.windows_files
    }
    pub fn hide_dock_on_maximize(&self) -> bool {
        self.hide_when_maximized.unwrap_or(true)
    }

    pub fn marked_game(&self, path: &str) -> bool {
        self.game_apps.iter().any(|p| p.eq_ignore_ascii_case(path))
    }

    pub fn toggle_game(&mut self, path: String) {
        if self.marked_game(&path) {
            self.game_apps.retain(|p| !p.eq_ignore_ascii_case(&path));
        } else {
            self.game_apps.push(path);
        }
    }

    pub fn pin(&mut self, path: &str) {
        if !contains_path(&self.pinned, path) {
            self.pinned.push(path.to_owned());
        }
    }

    pub fn restore_folders(&mut self, folders: &[String]) {
        for p in &self.pinned {
            if !self.stacks.contains_key(p)
                && (contains_path(folders, p) || std::path::Path::new(p).is_dir())
            {
                self.stacks.entry(p.clone()).or_default();
            }
        }
    }

    pub fn map_folder(&mut self, old: Option<&str>, path: String) {
        let previous =
            old.and_then(|old| self.pinned.iter().position(|p| p.eq_ignore_ascii_case(old)));
        let existing = self
            .pinned
            .iter()
            .position(|p| p.eq_ignore_ascii_case(&path));
        if let Some(i) = existing {
            self.stacks.entry(self.pinned[i].clone()).or_default();
            if let Some(j) = previous
                && i != j
            {
                let removed = self.pinned.remove(j);
                self.stacks.remove(&removed);
            }
        } else if let Some(i) = previous {
            let removed = std::mem::replace(&mut self.pinned[i], path.clone());
            let options = self.stacks.remove(&removed).unwrap_or_default();
            self.stacks.insert(path, options);
        } else {
            self.pinned.push(path.clone());
            self.stacks.entry(path).or_default();
        }
    }

    pub fn unpin(&mut self, path: &str) {
        self.stacks.retain(|key, _| !key.eq_ignore_ascii_case(path));
        self.pinned
            .retain(|pinned| !pinned.eq_ignore_ascii_case(path));
    }

    pub fn move_pin(&mut self, path: &str, offset: isize) {
        let Some(index) = self
            .pinned
            .iter()
            .position(|pinned| pinned.eq_ignore_ascii_case(path))
        else {
            return;
        };

        let last_index = self.pinned.len() - 1;
        let destination = index.saturating_add_signed(offset).min(last_index);
        if index != destination {
            let item = self.pinned.remove(index);
            self.pinned.insert(destination, item);
        }
    }

    pub fn is_favorite(&self, path: &str) -> bool {
        contains_path(&self.favorites, path)
            || self
                .favorites
                .iter()
                .filter_map(|k| self.launch_folders.get(k))
                .any(|f| contains_path(&f.items, path))
    }

    pub fn toggle_favorite(&mut self, path: &str) {
        if self.is_favorite(path) {
            for key in &self.favorites {
                if let Some(group) = self.launch_folders.get_mut(key) {
                    group.items.retain(|p| !p.eq_ignore_ascii_case(path));
                }
            }
            self.favorites
                .retain(|favorite| !favorite.eq_ignore_ascii_case(path));
        } else {
            self.favorites.push(path.to_owned());
        }
    }

    pub fn assign(&mut self, path: &str, folder: Option<usize>) {
        if folder.is_some_and(|index| index >= self.boxes.len()) {
            return;
        }

        for item in &mut self.boxes {
            item.paths
                .retain(|existing| !existing.eq_ignore_ascii_case(path));
        }

        if let Some(index) = folder {
            self.boxes[index].paths.push(path.to_owned());
        }
    }

    pub fn add_box(&mut self, name: &str) -> Option<usize> {
        let name = name.trim();
        if name.is_empty()
            || self
                .boxes
                .iter()
                .any(|folder| folder.name.eq_ignore_ascii_case(name))
        {
            return None;
        }

        let index = self.boxes.len();
        self.boxes.push(Folder {
            name: name.to_owned(),
            paths: Vec::new(),
            collapsed: false,
        });
        Some(index)
    }

    pub fn remove_box(&mut self, index: usize) {
        if index < self.boxes.len() {
            self.boxes.remove(index);
        }
    }

    pub fn category(path: &str) -> usize {
        if path.contains("://") {
            return 0;
        }

        let extension = path_extension(path);

        if matches!(extension.as_str(), "lnk" | "exe" | "url" | "appref-ms") {
            return 0;
        }

        if matches!(
            extension.as_str(),
            "png"
                | "jpg"
                | "jpeg"
                | "gif"
                | "bmp"
                | "webp"
                | "tif"
                | "tiff"
                | "heic"
                | "svg"
                | "ico"
                | "mp3"
                | "wav"
                | "flac"
                | "aac"
                | "ogg"
                | "m4a"
                | "wma"
                | "mp4"
                | "m4v"
                | "mov"
                | "avi"
                | "mkv"
                | "webm"
                | "wmv"
                | "mpeg"
                | "mpg"
        ) {
            return 1;
        }

        if matches!(
            extension.as_str(),
            "pdf"
                | "doc"
                | "docx"
                | "odt"
                | "rtf"
                | "txt"
                | "md"
                | "markdown"
                | "xls"
                | "xlsx"
                | "ods"
                | "csv"
                | "ppt"
                | "pptx"
                | "odp"
                | "epub"
        ) {
            return 2;
        }

        3
    }
}

fn contains_path(paths: &[String], path: &str) -> bool {
    paths
        .iter()
        .any(|existing| existing.eq_ignore_ascii_case(path))
}

fn path_extension(path: &str) -> String {
    let filename = path.rsplit(['/', '\\']).next().unwrap_or(path);
    filename
        .rsplit_once('.')
        .map(|(_, extension)| extension.to_ascii_lowercase())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{Folder, Layout};
    #[test]
    fn game_marks_survive_reload_and_apply_to_the_selected_executable_only() {
        let mut layout: Layout = serde_json::from_str("{}").unwrap();
        let game = r"E:\Games\Demo.exe";
        assert!(!layout.marked_game(game));
        layout.toggle_game(game.into());
        let mut stored: Layout =
            serde_json::from_str(&serde_json::to_string(&layout).unwrap()).unwrap();
        assert!(stored.marked_game(&game.to_ascii_lowercase()));
        assert!(!stored.marked_game(r"C:\Tools\Demo.exe"));
        stored.toggle_game(game.to_ascii_lowercase());
        assert!(stored.game_apps.is_empty());
    }

    #[test]
    fn pins_are_unique_case_insensitively_and_move_within_bounds() {
        let mut layout = Layout::default();
        layout.pin("C:\\Apps\\Editor.exe");
        layout.pin("c:\\apps\\EDITOR.EXE");
        layout.pin("C:\\Apps\\Browser.exe");

        assert_eq!(layout.pinned.len(), 2);
        layout.move_pin("c:\\APPS\\editor.exe", 1);
        assert_eq!(layout.pinned[0], "C:\\Apps\\Browser.exe");
        layout.move_pin("C:\\Apps\\Browser.exe", isize::MIN);
        assert_eq!(layout.pinned[0], "C:\\Apps\\Browser.exe");
        layout.unpin("c:\\apps\\EDITOR.exe");
        assert_eq!(layout.pinned, ["C:\\Apps\\Browser.exe"]);
    }

    #[test]
    fn favorite_toggle_keeps_one_case_insensitive_entry() {
        let mut layout = Layout::default();
        layout.toggle_favorite("C:\\Docs\\Notes.txt");
        layout.toggle_favorite("c:\\docs\\NOTES.TXT");
        assert!(layout.favorites.is_empty());

        layout.favorites = vec!["A".to_owned(), "a".to_owned()];
        layout.toggle_favorite("A");
        assert!(layout.favorites.is_empty());
    }

    #[test]
    fn assignment_moves_paths_and_ignores_invalid_indexes() {
        let mut layout = Layout {
            boxes: vec![
                Folder {
                    name: "Work".to_owned(),
                    paths: vec!["C:\\Docs\\Plan.pdf".to_owned()],
                    collapsed: false,
                },
                Folder::default(),
            ],
            ..Layout::default()
        };

        layout.assign("c:\\docs\\PLAN.PDF", Some(1));
        assert!(layout.boxes[0].paths.is_empty());
        assert_eq!(layout.boxes[1].paths, ["c:\\docs\\PLAN.PDF"]);

        layout.assign("another.txt", Some(2));
        assert_eq!(layout.boxes[1].paths.len(), 1);
        layout.assign("C:\\DOCS\\plan.pdf", None);
        assert!(layout.boxes[1].paths.is_empty());
    }

    #[test]
    fn boxes_reject_empty_or_duplicate_names_and_remove_valid_indexes() {
        let mut layout = Layout::default();
        assert_eq!(layout.add_box(" Work "), Some(0));
        assert_eq!(layout.boxes[0].name, "Work");
        assert_eq!(layout.add_box("work"), None);
        assert_eq!(layout.add_box("   "), None);
        layout.remove_box(1);
        assert_eq!(layout.boxes.len(), 1);
        layout.remove_box(0);
        assert!(layout.boxes.is_empty());
    }

    #[test]
    fn categories_cover_apps_media_documents_and_miscellaneous() {
        assert_eq!(Layout::category("C:\\Apps\\Editor.EXE"), 0);
        assert_eq!(Layout::category("https://example.com"), 0);
        assert_eq!(Layout::category("C:\\Photos\\cat.JPG"), 1);
        assert_eq!(Layout::category("C:\\Videos\\clip.mp4"), 1);
        assert_eq!(Layout::category("C:\\Docs\\report.PDF"), 2);
        assert_eq!(Layout::category("C:\\Other\\archive.zip"), 3);
    }

    #[test]
    fn repeated_folder_mapping_is_case_insensitive() {
        let mut layout = Layout::default();
        layout.map_folder(None, "C:\\Apps\\Tools".to_owned());
        layout.map_folder(Some("c:\\apps\\TOOLS"), "c:\\apps\\tools".to_owned());

        assert_eq!(layout.pinned, ["C:\\Apps\\Tools"]);
        assert_eq!(layout.stacks.len(), 1);
        assert!(layout.stacks.contains_key("C:\\Apps\\Tools"));
    }

    #[test]
    fn replacing_folder_keeps_its_position_and_stack_options() {
        let mut layout = Layout {
            pinned: vec![
                "C:\\Apps\\First".to_owned(),
                "C:\\Apps\\Old".to_owned(),
                "C:\\Apps\\Last".to_owned(),
            ],
            ..Layout::default()
        };
        layout.stacks.insert(
            "C:\\Apps\\Old".to_owned(),
            crate::stacks::Options {
                view: crate::stacks::View::List,
                sort: crate::stacks::Sort::Modified,
                plain: true,
            },
        );

        layout.map_folder(Some("c:\\apps\\old"), "D:\\Mapped".to_owned());

        assert_eq!(
            layout.pinned,
            ["C:\\Apps\\First", "D:\\Mapped", "C:\\Apps\\Last"]
        );
        assert!(!layout.stacks.contains_key("C:\\Apps\\Old"));
        let options = layout.stacks.get("D:\\Mapped").unwrap();
        assert_eq!(options.view, crate::stacks::View::List);
        assert_eq!(options.sort, crate::stacks::Sort::Modified);
        assert!(options.plain);
    }

    #[test]
    fn unpin_removes_all_case_insensitive_pin_and_stack_entries() {
        let mut layout = Layout {
            pinned: vec![
                "C:\\Apps\\Tools".to_owned(),
                "c:\\apps\\TOOLS".to_owned(),
                "C:\\Apps\\Other".to_owned(),
            ],
            ..Layout::default()
        };
        layout
            .stacks
            .insert("C:\\Apps\\Tools".to_owned(), Default::default());
        layout
            .stacks
            .insert("c:\\apps\\TOOLS".to_owned(), Default::default());
        layout
            .stacks
            .insert("C:\\Apps\\Other".to_owned(), Default::default());

        layout.unpin("c:\\APPS\\tools");

        assert_eq!(layout.pinned, ["C:\\Apps\\Other"]);
        assert_eq!(layout.stacks.len(), 1);
        assert!(layout.stacks.contains_key("C:\\Apps\\Other"));
    }

    #[test]
    fn window_count_is_visible_by_default_and_independent_of_notification_badges() {
        for quiet in [false, true] {
            let mut layout: Layout = serde_json::from_value(serde_json::json!({
                "quiet_badges": quiet
            }))
            .unwrap();
            assert!(!layout.hide_dock_window_count);
            for hidden in [true, false] {
                layout.hide_dock_window_count = hidden;
                layout = serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
                assert_eq!(layout.hide_dock_window_count, hidden);
                assert_eq!(layout.quiet_badges, quiet);
            }
        }
    }

    #[test]
    fn island_stays_visible_for_older_layouts_and_can_be_hidden_independently() {
        for maximized in [false, true] {
            for fullscreen in [false, true] {
                let mut layout: Layout = serde_json::from_value(serde_json::json!({
                    "keep_menu_when_maximized": maximized,
                    "keep_bars_in_fullscreen": fullscreen
                }))
                .unwrap();
                assert!(!layout.hide_island_with_menu);
                for hide in [true, false] {
                    layout.hide_island_with_menu = hide;
                    layout = serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
                    assert_eq!(layout.hide_island_with_menu, hide);
                    assert_eq!(layout.keep_menu_when_maximized, maximized);
                    assert_eq!(layout.keep_bars_in_fullscreen, fullscreen);
                }
            }
        }
    }

    #[test]
    fn maximized_menu_defaults_to_hidden_and_is_independent_of_dock_and_fullscreen() {
        for auto in [false, true] {
            for dock in [false, true] {
                for fullscreen in [false, true] {
                    let mut layout: Layout = serde_json::from_value(serde_json::json!({
                        "auto_hide": auto,
                        "hide_when_maximized": dock,
                        "keep_bars_in_fullscreen": fullscreen
                    }))
                    .unwrap();
                    assert!(!layout.keep_menu_when_maximized);
                    for keep in [true, false] {
                        layout.keep_menu_when_maximized = keep;
                        let bytes = serde_json::to_vec(&layout).unwrap();
                        layout = serde_json::from_slice(&bytes).unwrap();
                        assert_eq!(layout.keep_menu_when_maximized, keep);
                        assert_eq!(layout.keep_bars_in_fullscreen, fullscreen);
                        assert_eq!(layout.hide_dock_on_maximize(), dock);
                        assert_eq!(layout.auto_hide, auto);
                    }
                }
            }
        }
    }

    #[test]
    fn fullscreen_hides_both_bars_by_default_independently_of_dock_preferences() {
        for auto in [false, true] {
            for maximized in [false, true] {
                let mut layout: Layout = serde_json::from_value(serde_json::json!({
                    "auto_hide": auto,
                    "hide_when_maximized": maximized
                }))
                .unwrap();
                assert!(!layout.keep_bars_in_fullscreen);
                for keep in [true, false] {
                    layout.keep_bars_in_fullscreen = keep;
                    layout = serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
                    assert_eq!(layout.keep_bars_in_fullscreen, keep);
                    assert_eq!(layout.auto_hide, auto);
                    assert_eq!(layout.hide_dock_on_maximize(), maximized);
                }
            }
        }
    }
    #[test]
    fn hide_on_maximize_by_default_and_respect_explicit_preferences() {
        for (json, enabled) in [
            (r#"{}"#, true),
            (r#"{"hide_on_overlap":null}"#, true),
            (r#"{"hide_when_maximized":null}"#, true),
            (r#"{"hide_when_maximized":false}"#, false),
            (r#"{"hide_on_overlap":false}"#, false),
            (r#"{"hide_on_overlap":true}"#, true),
            (r#"{"hide_when_maximized":true}"#, true),
        ] {
            let layout: Layout = serde_json::from_str(json).unwrap();
            assert_eq!(layout.hide_dock_on_maximize(), enabled);
            assert!(!layout.auto_hide);
        }
    }

    #[test]
    fn restore_folders_keeps_temporarily_unavailable_pins_and_existing_options() {
        let unavailable = "Z:\\Unavailable\\Folder".to_owned();
        let configured = "Y:\\Unavailable\\Configured".to_owned();
        let mut layout = Layout {
            pinned: vec![unavailable.clone(), configured.clone()],
            ..Layout::default()
        };
        layout.stacks.insert(
            configured.clone(),
            crate::stacks::Options {
                view: crate::stacks::View::Grid,
                sort: crate::stacks::Sort::Created,
                plain: true,
            },
        );

        layout.restore_folders(&[unavailable.clone(), configured.clone()]);

        assert_eq!(layout.pinned, [unavailable.clone(), configured.clone()]);
        assert!(layout.stacks.contains_key(&unavailable));
        let options = layout.stacks.get(&configured).unwrap();
        assert_eq!(options.view, crate::stacks::View::Grid);
        assert_eq!(options.sort, crate::stacks::Sort::Created);
        assert!(options.plain);
    }
}
