//! Explicit, versioned transfer of preferences, separate from session state.
use super::*;
use anyhow::{Context as _, Result, ensure};
use desktop_kit::{
    components::{Button, Switch},
    profile,
};
use serde::{Deserialize, Serialize};

#[derive(Default)]
pub(super) struct TransferPanel {
    locations: bool,
    pending: Option<(Snapshot, String)>,
    previous: Option<Box<Snapshot>>,
    pub(super) active: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    source: String,
    format: u32,
    locations: bool,
    settings: Settings,
}
impl Snapshot {
    fn take(mut settings: Settings, locations: bool) -> Self {
        settings.recent.clear();
        settings.recent_dirs.clear();
        settings.last.clear();
        settings.shelf.clear();
        if !locations {
            settings.favorites.clear();
            settings.folders.clear();
            settings.tags.clear();
            settings.workspaces.clear();
        } else {
            for tabs in settings.workspaces.values_mut() {
                tabs.retain(|tab| {
                    [Some(&tab.first), tab.second.as_ref()]
                        .into_iter()
                        .flatten()
                        .all(|p| !matches!(p, Place::Remote { .. } | Place::Search { .. }))
                });
            }
            settings.workspaces.retain(|_, tabs| !tabs.is_empty())
        }
        Self {
            source: "MAC Desktop Files".into(),
            format: 1,
            locations,
            settings,
        }
    }
    fn read(file: &Path) -> Result<Self> {
        let mut b: Self = profile::read(file)?.context("备份不存在")?;
        ensure!(
            b.source == "MAC Desktop Files" && b.format == 1,
            "请选择文件管理器导出的第 1 版备份"
        );
        let s = &mut b.settings;
        ensure!(
            s.tags.len() <= 1024
                && s.favorites.len() <= 2000
                && s.folders.len() <= 40_000
                && s.workspaces.len() <= 200
                && s.workspaces
                    .values()
                    .all(|v| !v.is_empty() && v.len() <= 48),
            "备份中的项目数超过限制"
        );
        ensure!(
            s.favorites
                .iter()
                .all(|v| v.path.is_absolute() && v.title.chars().count() <= 300),
            "收藏位置无效"
        );
        ensure!(
            s.workspaces.values().flatten().all(|tab| {
                [Some(&tab.first), tab.second.as_ref()]
                    .into_iter()
                    .flatten()
                    .all(|p| !matches!(p, Place::Remote { .. } | Place::Search { .. }))
            }),
            "备份中包含无法恢复的连接或搜索"
        );
        s.normalize();
        let keys = commands::keys();
        let mut used = HashSet::new();
        for (title, default, _) in &keys {
            let chord = s
                .shortcuts
                .get(*title)
                .map(String::as_str)
                .unwrap_or(default);
            ensure!(
                chord.is_empty()
                    || chord.len() <= 50
                        && used.insert(chord)
                        && !matches!(
                            chord,
                            "escape" | "enter" | "left" | "up" | "down" | "right" | "alt+f4"
                        ),
                "备份中的快捷键有冲突"
            );
        }
        Ok(b)
    }
    fn merge(mut self, current: &Settings) -> Settings {
        let s = &mut self.settings;
        s.last = current.last.clone();
        s.recent = current.recent.clone();
        s.recent_dirs = current.recent_dirs.clone();
        s.shelf = current.shelf.clone();
        if !self.locations {
            s.favorites = current.favorites.clone();
            s.tags = current.tags.clone();
            s.folders = current.folders.clone();
            s.workspaces = current.workspaces.clone();
        }
        self.settings
    }
}
impl Browser {
    fn export(&mut self, cx: &mut Cx) {
        if self.transfer.active {
            return;
        }
        let target = cx.prompt_for_new_path(&scan::home(), Some("文件管理器设置.json"));
        self.transfer.active = true;
        let b = Snapshot::take(self.prefs.clone(), self.transfer.locations);
        cx.spawn(async move |weak, cx| {
            let result = match target.await {
                Ok(Ok(Some(file))) => {
                    cx.background_spawn(async move {
                        ensure!(
                            file.extension()
                                .is_some_and(|s| s.eq_ignore_ascii_case("json")),
                            "请使用 .json 扩展名"
                        );
                        ensure!(
                            names::key(&file) != names::key(&Settings::file()),
                            "不能覆盖正在使用的设置文件"
                        );
                        profile::save(&file, &b)?;
                        Ok::<_, anyhow::Error>(true)
                    })
                    .await
                }
                Ok(Err(e)) => Err(e),
                _ => Ok(false),
            };
            let _ = weak.update(cx, |s, cx| {
                s.transfer.active = false;
                if s.report(result, cx) == Some(true) {
                    s.message("已导出文件管理器设置", cx)
                }
                cx.notify();
            });
        })
        .detach()
    }
    fn import(&mut self, cx: &mut Cx) {
        if self.transfer.active {
            return;
        }
        let select = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("检查备份".into()),
        });
        self.transfer.active = true;
        self.transfer.pending = None;
        cx.spawn(async move |weak, cx| {
            let result = match select.await {
                Ok(Ok(Some(paths))) if !paths.is_empty() => {
                    cx.background_spawn(async move {
                        let file = &paths[0];
                        Snapshot::read(file).map(|b| Some((b, name(file))))
                    })
                    .await
                }
                Ok(Err(e)) => Err(e),
                _ => Ok(None),
            };
            let _ = weak.update(cx, |s, cx| {
                s.transfer.active = false;
                if let Some(result) = s.report(result, cx) {
                    s.transfer.pending = result
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn apply_transfer(&mut self, undo: bool, cx: &mut Cx) {
        if !self.safe_write {
            self.message("当前偏好设置无法保存，已保留原有文件", cx);
            return;
        }
        if undo {
            let Some(old) = self.transfer.previous.take() else {
                return;
            };
            self.prefs = old.merge(&self.prefs)
        } else {
            let Some((b, _)) = self.transfer.pending.take() else {
                return;
            };
            self.transfer.previous = Some(Box::new(Snapshot {
                source: "MAC Desktop Files".into(),
                format: 1,
                locations: b.locations,
                settings: self.prefs.clone(),
            }));
            self.prefs = b.merge(&self.prefs);
        }
        self.refresh_theme(cx);
        self.save(cx);
        self.refresh(cx);
        self.message(
            if undo {
                "已还原导入前的设置"
            } else {
                "设置已导入，当前窗口与暂存架已保留"
            },
            cx,
        );
    }
    pub(super) fn transfer_panel(&self, cx: &mut Cx) -> Div {
        let weak = cx.weak_entity();
        let locations = self.transfer.locations;
        let mut panel = column()
            .gap(px(8.))
            .w_full()
            .flex_none()
            .child(self.group(
                "导出",
                vec![
                        row()
                            .h(px(44.))
                            .child(label("包含位置和文件夹布局").flex_1())
                            .child(
                                Switch::new("with-folders", locations)
                                    .label("包含位置和文件夹布局")
                                    .key_stop()
                                    .on_toggle(move |v, _, cx| {
                                        let _ = weak.update(cx, |s, cx| {
                                            s.transfer.locations = v;
                                            cx.notify()
                                        });
                                    }),
                            ),
                        row()
                            .h(px(44.))
                            .child(label("通用、外观、浏览和快捷键").flex_1())
                            .child(
                                Button::new("export", "导出到文件…")
                                    .on_click(cx.listener(|s, _, _, cx| s.export(cx))),
                            ),
                    ],
            ))
            .child(quiet(if locations {
                "包含收藏、标签、工作区和文件路径，请妥善保管。"
            } else {
                "不包含文件路径、工作区、最近使用和服务器密码。"
            }))
            .child(self.group(
                "导入",
                vec![
                        row()
                            .h(px(44.))
                            .child(label("先检查文件，再确认替换").flex_1())
                            .child(
                                Button::new("import", "选择备份…")
                                    .on_click(cx.listener(|s, _, _, cx| s.import(cx))),
                            ),
                    ],
            ));
        if self.transfer.active {
            panel = panel.child(quiet("正在检查文件…"))
        }
        if let Some((pending, filename)) = &self.transfer.pending {
            let s = &pending.settings;
            panel = panel.child(self.group(
                filename,
                vec![
                            row().h(px(37.)).child(quiet(if pending.locations {
                                format!(
                                    "替换设置、{} 个收藏、{} 个工作区及文件夹布局",
                                    s.favorites.len(),
                                    s.workspaces.len()
                                )
                            } else {
                                "仅替换设置和快捷键，保留本机位置".into()
                            })),
                            row()
                                .gap(px(8.))
                                .h(px(43.))
                                .child(space())
                                .child(Button::new("ignore-restore", "取消").on_click(cx.listener(
                                    |s, _, _, cx| {
                                        s.transfer.pending = None;
                                        cx.notify()
                                    },
                                )))
                                .child(Button::new("go-restore", "确认导入").on_click(
                                    cx.listener(|s, _, _, cx| s.apply_transfer(false, cx)),
                                )),
                        ],
            ))
        }
        if self.transfer.previous.is_some() {
            panel = panel.child(
                row()
                    .h(px(43.))
                    .child(quiet("关闭当前窗口前可以撤销导入").flex_1())
                    .child(
                        Button::new("undo-import", "恢复上次设置")
                            .on_click(cx.listener(|s, _, _, cx| s.apply_transfer(true, cx))),
                    ),
            )
        }
        panel
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn transfer_does_not_export_browsing_history_or_connection_identifiers() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("备份.json");
        let mut conf = Settings {
            favorites: vec![Bookmark::new(dir.path().join("favorite-only"))],
            ..Default::default()
        };
        conf.recent.push(dir.path().join("private-visit"));
        conf.recent_dirs = conf.recent.clone();
        conf.last = vec![Session {
            first: Place::Remote {
                key: "sensitive-server-name".into(),
                sub: "docs".into(),
            },
            ..Default::default()
        }];
        conf.shelf = conf.recent.clone();
        conf.workspaces.insert("live".into(), conf.last.clone());
        conf.tags
            .insert("favorite-only".into(), vec![dir.path().to_owned()]);
        for locations in [false, true] {
            profile::save(&file, &Snapshot::take(conf.clone(), locations)).unwrap();
            let data = std::fs::read_to_string(&file).unwrap();
            assert_eq!(data.contains("favorite-only"), locations);
            assert!(!data.contains("private-visit") && !data.contains("sensitive-server-name"));
            let mut current = Settings::default();
            current.shelf.push("do-not-remove".into());
            let m = Snapshot::read(&file).unwrap().merge(&current);
            assert_eq!(m.shelf, current.shelf);
            assert_eq!(m.favorites == conf.favorites, locations)
        }
        conf.shortcuts.insert("新建文件夹".into(), "ctrl+k".into());
        profile::save(&file, &Snapshot::take(conf, false)).unwrap();
        assert!(Snapshot::read(&file).is_err());
        std::fs::write(&file, "{}").unwrap();
        assert!(Snapshot::read(&file).is_err())
    }
}
