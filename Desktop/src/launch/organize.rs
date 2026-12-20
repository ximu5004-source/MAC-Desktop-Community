use super::*;

pub(crate) fn store_games(items: &[Entry]) -> Vec<String> {
    use windows::{Management::Deployment::PackageManager, core::HSTRING};
    let mut families = HashSet::from([
        "microsoft.microsoftsolitairecollection_8wekyb3d8bbwe".to_owned(),
        "microsoft.minesweeper_8wekyb3d8bbwe".to_owned(),
        "microsoft.minecraftuwp_8wekyb3d8bbwe".to_owned(),
    ]);
    if let Ok(manager) = PackageManager::new()
        && let Ok(packages) = manager.FindPackagesByUserSecurityId(&HSTRING::new())
    {
        for p in packages {
            let Ok(root) = p.InstalledPath() else {
                continue;
            };
            if Path::new(&root.to_string())
                .join("MicrosoftGame.config")
                .is_file()
                && let Ok(family) = p.Id().and_then(|id| id.FamilyName())
            {
                families.insert(family.to_string().to_lowercase());
            }
        }
    }
    items
        .iter()
        .filter(|e| {
            e.path
                .strip_prefix("shell:AppsFolder\\")
                .and_then(|p| p.split_once('!'))
                .is_some_and(|(family, _)| families.contains(&family.to_lowercase()))
        })
        .map(|e| e.path.clone())
        .collect()
}

impl Layout {
    pub(crate) fn import_games(&mut self, games: Vec<String>) -> bool {
        let mut changed = false;
        for app in games {
            if self.known_games.contains(&app) {
                continue;
            }
            self.known_games.push(app.clone());
            changed = true;
            if self
                .launch_order
                .iter()
                .filter(|k| !self.favorites.contains(k) && !k.starts_with("folder:start-folder:"))
                .filter_map(|k| self.launch_folders.get(k))
                .any(|f| f.items.contains(&app))
            {
                continue;
            }
            let key = self
                .launch_folders
                .iter()
                .find(|(k, f)| {
                    f.name == "游戏"
                        && !self.favorites.contains(k)
                        && !k.starts_with("folder:start-folder:")
                })
                .map(|(k, _)| k.clone())
                .unwrap_or_else(|| self.create_group("游戏", vec![]));
            if !self.launch_order.contains(&key) && !self.favorites.contains(&key) {
                self.launch_order.push(key.clone());
            }
            if let Some(group) = self.launch_folders.get_mut(&key) {
                group.items.push(app);
            }
        }
        changed
    }

    pub(super) fn visible_order(&self, apps: &[Entry], favorites: bool) -> Vec<String> {
        let mut seen = HashSet::new();
        let order = if favorites {
            &self.favorites
        } else {
            &self.launch_order
        };
        let installed: HashMap<_, _> = if favorites {
            // Personal shortcuts can live outside the installed catalogue.
            // Their order does not need an index of every app on each key.
            HashMap::new()
        } else {
            apps.iter()
                .map(|e| (e.path.to_lowercase(), &e.path))
                .collect()
        };
        let show_folder = |key: &String| {
            favorites || (!key.starts_with("folder:start-folder:") && !self.favorites.contains(key))
        };
        for folder in order
            .iter()
            .filter(|k| show_folder(k))
            .filter_map(|k| self.launch_folders.get(k))
        {
            seen.extend(folder.items.iter().map(|p| p.to_lowercase()));
        }
        let mut list = vec![];
        let mut add = |p: &String| {
            if seen.insert(p.to_lowercase()) {
                list.push(p.clone());
            }
        };
        for key in order {
            if favorites {
                add(key);
            } else if let Some(group) = self.launch_folders.get(key) {
                if show_folder(key) {
                    if group.items.is_empty()
                        || group
                            .items
                            .iter()
                            .any(|p| installed.contains_key(&p.to_lowercase()))
                    {
                        add(key);
                    }
                } else if key.starts_with("folder:start-folder:") {
                    for child in &group.items {
                        if let Some(path) = installed.get(&child.to_lowercase()) {
                            add(path);
                        }
                    }
                }
            } else if let Some(path) = installed.get(&key.to_lowercase()) {
                add(path);
            }
        }
        if !favorites {
            for app in apps {
                add(&app.path);
            }
        }
        list
    }

    pub(crate) fn dissolve(&mut self, key: &str) {
        let Some(group) = self.launch_folders.remove(key) else {
            return;
        };
        for list in [&mut self.launch_order, &mut self.favorites] {
            if let Some(i) = list.iter().position(|p| p == key) {
                list.splice(i..=i, group.items.clone());
            }
        }
    }

    pub(crate) fn take_out(&mut self, key: &str, path: &str) {
        let Some(group) = self.launch_folders.get_mut(key) else {
            return;
        };
        let len = group.items.len();
        group.items.retain(|p| p != path);
        if group.items.len() == len {
            return;
        }
        let empty = group.items.is_empty();
        if empty {
            self.launch_folders.remove(key);
        }
        for list in [&mut self.launch_order, &mut self.favorites] {
            if let Some(i) = list.iter().position(|p| p == key) {
                if !list.iter().any(|p| p == path) {
                    list.insert(i + 1, path.into());
                }
                if empty {
                    list.remove(i);
                }
            }
        }
    }
}

impl Desktop {
    #[cfg(test)]
    pub(crate) fn launch_test_center(&self, slot: usize) -> [f32; 2] {
        self.launch_grid().point(slot)
    }

    pub(super) fn move_launch_item(
        &mut self,
        source: &str,
        target: &str,
        combine: bool,
        cx: &mut Context<Self>,
    ) {
        if source == target {
            return;
        }
        if let Some(key) = self.launch.folder.as_ref() {
            if let Some(f) = self.layout.launch_folders.get_mut(key) {
                reorder(&mut f.items, source, target);
            }
        } else {
            let mut order = self.layout.visible_order(&self.apps, self.favorites);
            let Some(index) = self.layout.arrange(&mut order, source, target, combine) else {
                return;
            };
            if combine {
                // A merge on the first slot of a later page can shift the
                // folder back one page. Keep the result in view.
                self.launch.movement.merged(source, target, &order[index]);
                self.launch_page = index / self.geometry().1;
                self.selected = index;
            }
            if self.favorites {
                self.layout.favorites = order;
            } else {
                self.layout.launch_order = order;
            }
        }
        self.save();
        cx.notify();
    }
    pub(super) fn launch_menu(&mut self, point: Point<Pixels>, cx: &mut Context<Self>) {
        let mut items = vec![];
        if self.launch.edit {
            items.push(("完成".into(), A::AllApps(true)));
        }
        if self.launch.folder.is_some() || self.favorites {
            items.push(("全部应用".into(), A::AllApps(false)));
        }
        if !self.favorites && !self.layout.favorites.is_empty() {
            items.push(("我的应用".into(), A::AllApps(true)));
        }
        items.extend([
            ("选择我的应用…".into(), A::ChooseFavorites),
            ("新建文件夹…".into(), A::LaunchName(None)),
            ("刷新应用".into(), A::Refresh),
        ]);
        if self.backup.is_some() {
            items.push(("撤销清空".into(), A::Undo));
        }
        if !self.layout.favorites.is_empty() {
            items.push(("清空收藏…".into(), A::Panel(Panel::ConfirmClear)));
        }
        self.menu = Some(Menu {
            pos: [point.x.into(), point.y.into()],
            items,
        });
        cx.notify();
    }
    pub(super) fn pin_launch_app(&mut self, src: &str, cx: &mut Context<Self>) {
        if !self.layout.launch_folders.contains_key(src)
            && !self.layout.pinned.iter().any(|p| {
                shell::packaged::same_executable(self.dock_target(p), self.dock_target(src))
            })
        {
            self.layout.pin(src);
            self.save();
            cx.emit(Redraw::Dock(None));
        }
    }
    pub(super) fn launch_drop_outside(
        &mut self,
        src: &str,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut geo = self.launch_grid();
        let x = f32::from(pos.x);
        let y = f32::from(pos.y);
        if let Some(key) = self.launch.folder.clone()
            && geo.outside_folder(x, y)
        {
            self.layout.take_out(&key, src);
            self.leave_launch_folder();
            geo = self.launch_grid();
            self.launch
                .movement
                .release(src, [x, y + (geo.icon_height() - geo.size) * 0.5 - 6.]);
        }
        let col = (((x - geo.left) / geo.cell) as usize).min(geo.cols - 1);
        let row = (((y - geo.top) / geo.row) as usize).min(geo.rows - 1);
        let idx = (self.launch_page * geo.rows + row) * geo.cols + col;
        let place = |list: &mut Vec<String>| {
            if let Some(i) = list.iter().position(|p| p == src) {
                let item = list.remove(i);
                list.insert(idx.min(list.len()), item);
            }
        };
        if let Some(key) = self.launch.folder.clone() {
            if let Some(group) = self.layout.launch_folders.get_mut(&key) {
                place(&mut group.items);
            }
        } else {
            let mut list = self.layout.visible_order(&self.apps, self.favorites);
            place(&mut list);
            if self.favorites {
                self.layout.favorites = list;
            } else {
                self.layout.launch_order = list;
            }
        }
        self.save();
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{Entry, Layout};
    fn entry(p: &str) -> Entry {
        Entry {
            name: p.into(),
            path: p.into(),
        }
    }
    #[test]
    fn every_app_is_reachable_once_and_dragging_out_survives_rescan() {
        let mut l = Layout {
            favorites: vec!["b".into()],
            ..Default::default()
        };
        let apps = [entry("a"), entry("b"), entry("c")];
        let mut order = l.visible_order(&apps, false);
        assert_eq!(order, ["a", "b", "c"]);
        assert_eq!(l.visible_order(&apps, true), ["b"]);
        l.arrange(&mut order, "a", "b", true);
        let key = order[0].clone();
        l.launch_order = order;
        assert_eq!(l.visible_order(&apps, false), [key.as_str(), "c"]);
        l.take_out(&key, "a");
        assert_eq!(l.visible_order(&apps, false), [key.as_str(), "a", "c"]);
        l.dissolve(&key);
        assert_eq!(l.visible_order(&apps, false), ["b", "a", "c"]);
    }
    #[test]
    fn creating_and_extending_a_folder_survives_reload_in_either_view() {
        let apps = [entry("a"), entry("b"), entry("c"), entry("d")];
        for personal in [false, true] {
            let mut layout = Layout {
                favorites: vec!["a".into(), "b".into(), "c".into(), "d".into()],
                ..Default::default()
            };
            let mut order = layout.visible_order(&apps, personal);
            assert_eq!(layout.arrange(&mut order, "a", "c", true), Some(1));
            let key = order[1].clone();
            assert_eq!(layout.arrange(&mut order, "d", &key, true), Some(1));
            if personal {
                layout.favorites = order;
            } else {
                layout.launch_order = order;
            }
            let saved = serde_json::to_vec_pretty(&layout).unwrap();
            let restored: Layout = serde_json::from_slice(&saved).unwrap();
            assert_eq!(restored.launch_folders.len(), 1);
            assert_eq!(restored.launch_folders[&key].items, ["c", "a", "d"]);
            assert_eq!(restored.visible_order(&apps, personal), ["b", key.as_str()]);
            assert_eq!(
                restored.visible_order(&apps, !personal),
                ["a", "b", "c", "d"]
            );
            assert!(apps.iter().all(|a| restored.is_favorite(&a.path)));
        }
    }
    #[test]
    fn stale_or_self_drops_leave_the_original_order_intact() {
        let mut layout = Layout::default();
        let mut order = vec!["a".into(), "b".into(), "c".into()];
        for (source, target) in [("b", "b"), ("gone", "b"), ("a", "gone")] {
            assert!(layout.arrange(&mut order, source, target, true).is_none());
            assert_eq!(order, ["a", "b", "c"]);
            assert!(layout.launch_folders.is_empty());
        }
        assert_eq!(layout.arrange(&mut order, "a", "b", false), Some(1));
        assert_eq!(order, ["b", "a", "c"]);
        assert!(layout.launch_folders.is_empty());
    }
    #[test]
    fn merging_folders_removes_the_source_in_both_views() {
        let mut l = Layout::default();
        let from = l.create_group("办公", vec!["a".into()]);
        let to = l.create_group("工具", vec!["b".into()]);
        l.favorites = vec![from.clone()];
        l.launch_order = vec![to.clone()];
        let apps = [entry("a"), entry("b")];
        let mut order = vec![from.clone(), to.clone()];
        l.arrange(&mut order, &from, &to, true);
        l.launch_order = order;
        assert!(l.visible_order(&apps, true).is_empty());
        assert_eq!(l.visible_order(&apps, false), [to.as_str()]);
        assert_eq!(l.launch_folders[&to].items, ["b", "a"]);
    }
    #[test]
    fn new_games_are_grouped_only_on_first_discovery() {
        let mut l = Layout::default();
        assert!(l.import_games(vec!["Solitaire".into()]));
        let key = l.launch_order[0].clone();
        assert_eq!(l.launch_folders[&key].name, "游戏");
        l.take_out(&key, "Solitaire");
        assert!(!l.import_games(vec!["Solitaire".into()]));
        assert!(!l.launch_folders.contains_key(&key));
        assert_eq!(l.launch_order, ["Solitaire"]);
        assert!(l.import_games(vec!["Other".into()]));
        let next = l.launch_order.last().unwrap();
        assert_eq!(l.launch_folders[next].items, ["Other"]);
    }
}
