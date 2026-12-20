//! One immutable result per Launchpad view. Reuse it for paint, keyboard
//! navigation and drag hit testing until the query, layout or catalogue changes.
use crate::{
    catalog::{Entry, Query},
    layout::Layout,
    shell,
};
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

#[derive(Default, PartialEq, Eq, Clone)]
pub(super) struct View {
    pub query: String,
    pub folder: Option<String>,
    pub personal: bool,
    pub edit: bool,
}

#[derive(Default)]
pub(super) struct Results(Option<(View, Arc<[Entry]>)>);
impl Results {
    pub fn clear(&mut self) {
        self.0 = None;
    }

    pub fn folder_len(&self, key: &str, personal: bool) -> Option<usize> {
        let (view, entries) = self.0.as_ref()?;
        (view.folder.as_deref() == Some(key)
            && view.personal == personal
            && !view.edit
            && view.query.is_empty())
        .then_some(entries.len())
    }

    pub fn get(
        &mut self,
        view: View,
        layout: &Layout,
        installed: &[Entry],
        names: &HashMap<String, String>,
    ) -> Arc<[Entry]> {
        if let Some((cached, items)) = &self.0
            && *cached == view
        {
            return items.clone();
        }
        let result: Arc<[Entry]> = view.build(layout, installed, names).into();
        self.0 = Some((view, result.clone()));
        result
    }
}

impl View {
    fn build(
        &self,
        layout: &Layout,
        installed: &[Entry],
        names: &HashMap<String, String>,
    ) -> Vec<Entry> {
        let searching = !self.query.is_empty();
        let query = Query::new(&self.query);
        let matches = |name: &str, path: &str| {
            if !searching || query.matches(name) {
                return true;
            }
            // A common parent directory (or the user's account name) should
            // not make every installed app match an ordinary name search.
            if self.query.contains(['\\', '/']) {
                return query.matches(path);
            }
            let leaf = path.rsplit(['\\', '/']).next().unwrap_or(path);
            let stem = leaf
                .rsplit_once('.')
                .filter(|(_, extension)| {
                    ["lnk", "exe", "url", "appref-ms"]
                        .iter()
                        .any(|e| extension.eq_ignore_ascii_case(e))
                })
                .map_or(leaf, |(name, _)| name);
            query.matches(stem)
        };
        let mut apps: Vec<Entry> =
            if self.edit || (!self.personal && searching && self.folder.is_none()) {
                installed
                    .iter()
                    .filter(|e| matches(&e.name, &e.path))
                    .cloned()
                    .collect()
            } else {
                let mut list = self
                    .folder
                    .as_ref()
                    .and_then(|s| layout.launch_folders.get(s))
                    .map(|f| f.items.clone())
                    .unwrap_or_else(|| layout.visible_order(installed, self.personal));
                if searching && self.folder.is_none() {
                    let children = list
                        .iter()
                        .filter_map(|p| layout.launch_folders.get(p))
                        .flat_map(|f| f.items.iter().cloned())
                        .collect::<Vec<_>>();
                    list.extend(children);
                }
                let mut seen = HashSet::with_capacity(list.len());
                list.into_iter()
                    .filter_map(|path| {
                        let id = path.to_lowercase();
                        if !seen.insert(id.clone()) {
                            return None;
                        }
                        let name = if let Some(folder) = layout.launch_folders.get(&path) {
                            folder.name.clone()
                        } else if let Some(name) = names.get(&id) {
                            name.clone()
                        } else if !self.personal
                            || (path.starts_with("shell:AppsFolder") && !names.is_empty())
                        {
                            return None;
                        } else {
                            shell::label(&path)
                                .rsplit('!')
                                .next()
                                .unwrap_or_default()
                                .to_owned()
                        };
                        matches(&name, &path).then_some(Entry { name, path })
                    })
                    .collect()
            };
        if searching {
            let prefix = self.query.to_lowercase();
            // Enter opens the first item. An exact app name should win over
            // longer variants even if the user arranged those earlier.
            apps.sort_by_cached_key(|e| {
                let name = e.name.to_lowercase();
                if name == prefix {
                    0
                } else if name.starts_with(&prefix) {
                    1
                } else {
                    2
                }
            });
        }
        apps
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn catalogue(count: usize) -> (Vec<Entry>, HashMap<String, String>) {
        let apps: Vec<_> = (0..count)
            .map(|i| Entry {
                name: format!("画板 {i:05} Studio"),
                path: format!(r"C:\Users\Shared\Programs\Tools\Canvas{i:05}.exe"),
            })
            .collect();
        let names = apps
            .iter()
            .map(|a| (a.path.to_lowercase(), a.name.clone()))
            .collect();
        (apps, names)
    }

    #[test]
    fn search_uses_names_and_leaves_without_matching_a_shared_install_path() {
        let (apps, names) = catalogue(50);
        let mut results = Results::default();
        let mut run = |q: &str| {
            results.get(
                View {
                    query: q.into(),
                    ..View::default()
                },
                &Layout::default(),
                &apps,
                &names,
            )
        };
        assert_eq!(run("画板 00040").as_ref(), &apps[40..41]);
        assert_eq!(run("canVas00012").as_ref(), &apps[12..13]);
        assert_eq!(run("studio").len(), 50);
        for q in ["tools", "shared", "programs", "exe", ".."] {
            assert!(run(q).is_empty());
        }
        assert_eq!(run(r"Tools\Canvas00012").len(), 1);
    }

    #[test]
    fn exact_match_comes_first_and_variants_keep_their_order() {
        let names = ["My Studio", "Studio Beta", "Studio Pro", "Studio", "Other"];
        let apps: Vec<_> = names
            .iter()
            .map(|name| Entry {
                name: name.to_string(),
                path: format!(r"C:\Tools\{name}.exe"),
            })
            .collect();
        let names = apps
            .iter()
            .map(|e| (e.path.to_lowercase(), e.name.clone()))
            .collect();
        let layout = Layout {
            favorites: apps.iter().map(|e| e.path.clone()).collect(),
            ..Layout::default()
        };
        for personal in [false, true] {
            let view = View {
                query: "sTudIo".into(),
                personal,
                ..View::default()
            };
            let found = view.build(&layout, &apps, &names);
            assert_eq!(
                found.iter().map(|e| e.name.as_str()).collect::<Vec<_>>(),
                ["Studio", "Studio Beta", "Studio Pro", "My Studio"],
            );
        }
    }

    #[test]
    fn drag_and_page_frames_share_results_until_layout_or_catalogue_change() {
        let (apps, names) = catalogue(4096);
        let mut layout = Layout::default();
        let mut results = Results::default();
        let all = View::default();
        let original = results.get(all.clone(), &layout, &apps, &names);
        assert_eq!(original.len(), apps.len());
        for _ in 0..10_000 {
            assert!(Arc::ptr_eq(
                &original,
                &results.get(all.clone(), &layout, &apps, &names)
            ));
        }
        let personal = View {
            personal: true,
            ..View::default()
        };
        assert!(
            results
                .get(personal.clone(), &layout, &apps, &names)
                .is_empty()
        );
        let folder = layout.create_group("绘图", vec![apps[9].path.clone(), apps[1].path.clone()]);
        layout.favorites.push(folder.clone());
        results.clear();
        assert_eq!(
            results.get(personal.clone(), &layout, &apps, &names)[0].name,
            "绘图"
        );
        let folder_view = View {
            folder: Some(folder.clone()),
            ..personal.clone()
        };
        assert_eq!(
            results.get(folder_view.clone(), &layout, &apps, &names)[0],
            apps[9]
        );
        assert_eq!(results.folder_len(&folder, true), Some(2));
        assert_eq!(results.folder_len(&folder, false), None);
        assert_eq!(results.folder_len("folder:other", true), None);
        let edit = View {
            edit: true,
            ..personal.clone()
        };
        assert_eq!(results.get(edit, &layout, &apps, &names).len(), apps.len());
        assert_eq!(results.folder_len(&folder, true), None);
        let search = View {
            query: "画板".into(),
            ..personal.clone()
        };
        assert_eq!(results.get(search, &layout, &apps, &names).len(), 2);
        let group = layout.launch_folders.get_mut(&folder).unwrap();
        group.name = "创作".into();
        group.items.swap(0, 1);
        results.clear();
        assert_eq!(results.get(folder_view, &layout, &apps, &names)[0], apps[1]);
        assert_eq!(
            results.get(personal, &layout, &apps, &names)[0].name,
            "创作"
        );
        assert_eq!(results.get(all.clone(), &layout, &apps, &names).len(), 4096);
        results.clear();
        assert_eq!(results.get(all, &layout, &apps[..120], &names).len(), 120);
    }

    #[test]
    #[ignore = "measures synthetic Launchpad search and layout work"]
    fn stress_launchpad_list() {
        use std::{hint::black_box, time::Instant};
        let (apps, names) = catalogue(10_000);
        let layout = Layout::default();
        let mut results = Results::default();
        let mut cold = Vec::new();
        let mut warm = Vec::new();
        for prefix in [
            "",
            "画",
            "画板",
            "000",
            "00042",
            "Canvas",
            "Canvas00034",
            "Studio",
        ] {
            for _ in 0..8 {
                results.clear();
                let view = View {
                    query: prefix.into(),
                    ..View::default()
                };
                let begin = Instant::now();
                let snapshot = results.get(view.clone(), &layout, &apps, &names);
                cold.push(begin.elapsed().as_micros());
                assert!(!snapshot.is_empty());
                let start = Instant::now();
                for _ in 0..1000 {
                    let next = results.get(black_box(view.clone()), &layout, &apps, &names);
                    assert!(Arc::ptr_eq(&next, &snapshot));
                }
                warm.push(start.elapsed().as_micros());
            }
        }
        crate::native::stress::stats("list_10k_rebuild", cold);
        crate::native::stress::stats("list_10k_1000_resolves", warm);
    }
}
