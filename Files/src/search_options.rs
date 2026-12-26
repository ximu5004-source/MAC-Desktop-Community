use super::*;
use desktop_files::{
    ScanControl,
    library::{self, Edit, Library, Status},
};
use desktop_kit::components::{Button, Switch};
use std::sync::OnceLock;

static WATCHER: OnceLock<Option<library::Monitor>> = OnceLock::new();
pub(super) fn start() {
    WATCHER.get_or_init(|| Library::default().monitor().ok());
}
#[derive(Default)]
pub(super) struct Options {
    pub status: Option<Status>,
    pub running: Option<ScanControl>,
    pub notice: String,
    count: usize,
}
impl Drop for Options {
    fn drop(&mut self) {
        if let Some(job) = self.running.take() {
            job.cancel();
        }
    }
}
impl Browser {
    pub(super) fn index_action(&mut self, edit: Option<Edit>, cx: &mut Cx) {
        if self.index.running.is_some() {
            return;
        }
        let rev = self.index.status.as_ref().map_or(0, |it| it.revision);
        let ctl = ScanControl::default();
        self.index.running = Some(ctl.clone());
        self.index.count = 0;
        self.index.notice.clear();
        cx.notify();
        let (tx, rx) = async_channel::bounded(1);
        cx.spawn(async move |weak, cx| {
            let job = cx.background_spawn(async move {
                let store = Library::default();
                let change = edit.is_some();
                let result = match edit {
                    None => store.status(),
                    Some(action) => store.update(rev, action, &ctl, |n| {
                        let _ = tx.try_send(n);
                    }),
                };
                drop(tx);
                if change
                    && result.is_ok()
                    && let Some(Some(h)) = WATCHER.get()
                {
                    h.refresh();
                }
                let latest = if result.is_err() {
                    store.status().ok()
                } else {
                    None
                };
                (result, latest)
            });
            while let Ok(n) = rx.recv().await {
                if weak
                    .update(cx, |s, cx| {
                        s.index.count = n;
                        if s.config == Some(Section::Search) {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
            let (result, fallback) = job.await;
            let _ = weak.update(cx, |s, cx| {
                s.index.running = None;
                match result {
                    Ok(status) => s.index.status = Some(status),
                    Err(e) => {
                        s.index.status = fallback;
                        s.index.notice = format!("{e:#}");
                    }
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn add_index_folder(&mut self, omit: bool, cx: &mut Cx) {
        let request = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(
                if omit {
                    "排除子文件夹"
                } else {
                    "加入名称索引"
                }
                .into(),
            ),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(result) = request.await else { return };
            let _ = weak.update(cx, |s, cx| match result {
                Ok(Some(paths)) if !paths.is_empty() => s.index_action(
                    Some(if omit {
                        Edit::Omit(paths[0].clone())
                    } else {
                        Edit::Include(paths[0].clone())
                    }),
                    cx,
                ),
                Err(e) => {
                    s.index.notice = e.to_string();
                    cx.notify();
                }
                _ => (),
            });
        })
        .detach();
    }
    pub(super) fn index_preferences(&self, cx: &mut Cx) -> Div {
        let v = &self.index;
        let busy = v.running.is_some();
        let has = v.status.as_ref().is_some_and(|it| !it.roots.is_empty());
        let title = if busy {
            format!("正在读取 · {} 项", v.count)
        } else if let Some(it) = v.status.as_ref().filter(|_| has) {
            format!(
                "{} 项 · {}",
                it.entries,
                at(it.updated as i64, "%m/%d  %H:%M")
            )
        } else {
            "尚未添加位置".into()
        };
        let mut tools = row().h(px(49.)).gap(px(6.)).child(label(title).flex_1());
        if let Some(ctrl) = v.running.clone() {
            tools = tools
                .child(Button::new("cancel-index", "停止").on_click(move |_, _, _| ctrl.cancel()));
        } else {
            tools = tools
                .child(
                    Button::new("index-info", "刷新")
                        .icon(Icon::Refresh)
                        .on_click(cx.listener(|s, _, _, cx| s.index_action(None, cx))),
                )
                .child(
                    Button::new("add-index", "添加文件夹…")
                        .on_click(cx.listener(|s, _, _, cx| s.add_index_folder(false, cx))),
                );
        }
        let mut rows = vec![tools];
        if v.status.is_none() && !busy && !v.notice.is_empty() {
            rows.push(
                row()
                    .h(px(42.))
                    .child(label("索引无法读取").flex_1())
                    .child(Button::new("reset-index", "清除损坏的索引").on_click(
                        cx.listener(|s, _, _, cx| s.index_action(Some(Edit::Clear), cx)),
                    )),
            );
        }
        if let Some(state) = &v.status
            && has
        {
            for (i, path) in state.roots.iter().cloned().enumerate() {
                let caption = path
                    .file_name()
                    .unwrap_or_else(|| path.as_os_str())
                    .to_string_lossy()
                    .into_owned();
                rows.push(
                    row()
                        .h(px(51.))
                        .gap(px(8.))
                        .child(mark(Icon::Folder, 21., t::signal()))
                        .child(
                            column()
                                .min_w_0()
                                .flex_1()
                                .child(label(caption))
                                .child(quiet(path.to_string_lossy().into_owned())),
                        )
                        .child(
                            Button::new(("remove-index", i), "移除")
                                .disabled(busy)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.index_action(Some(Edit::Exclude(path.clone())), cx)
                                })),
                        ),
                );
            }
            let fast_mode = if state.fast {
                if state.fast_volumes() == 0 {
                    "当前使用文件夹扫描".to_owned()
                } else {
                    format!("{} 个磁盘使用日志", state.fast_volumes())
                }
            } else {
                "仅适用于整盘，无法读取时使用文件夹扫描".into()
            };
            let weak = cx.weak_entity();
            rows.push(
                row()
                    .h(px(58.))
                    .gap(px(8.))
                    .child(
                        column()
                            .min_w_0()
                            .flex_1()
                            .child(label("NTFS 加速"))
                            .child(quiet(fast_mode)),
                    )
                    .when(!busy, |d| {
                        d.child(
                            Switch::new("fast-index", state.fast)
                                .label("NTFS 加速")
                                .key_stop()
                                .on_toggle(move |on, _, cx| {
                                    let _ = weak.update(cx, |s, cx| {
                                        s.index_action(Some(Edit::Fast(on)), cx)
                                    });
                                }),
                        )
                    }),
            );
            rows.push(
                row()
                    .h(px(45.))
                    .child(label("不在全局搜索中显示").flex_1())
                    .child(
                        Button::new("omit-index", "排除子文件夹…")
                            .disabled(busy)
                            .on_click(cx.listener(|s, _, _, cx| s.add_index_folder(true, cx))),
                    ),
            );
            for (i, path) in state.omitted.iter().cloned().enumerate() {
                rows.push(
                    row()
                        .h(px(42.))
                        .gap(px(8.))
                        .child(
                            quiet(path.to_string_lossy().into_owned())
                                .min_w_0()
                                .flex_1(),
                        )
                        .child(
                            Button::new(("allow-index", i), "恢复")
                                .disabled(busy)
                                .on_click(cx.listener(move |s, _, _, cx| {
                                    s.index_action(Some(Edit::Allow(path.clone())), cx)
                                })),
                        ),
                );
            }
            let weak = cx.weak_entity();
            rows.push(
                row()
                    .h(px(45.))
                    .child(label("文件管理器运行时自动更新").flex_1())
                    .when(!busy, |d| {
                        d.child(
                            Switch::new("watch-index", state.auto)
                                .label("自动更新名称索引")
                                .key_stop()
                                .on_toggle(move |on, _, cx| {
                                    let _ = weak.update(cx, |s, cx| {
                                        s.index_action(Some(Edit::Automatic(on)), cx)
                                    });
                                }),
                        )
                    }),
            );
            rows.push(
                row()
                    .h(px(45.))
                    .gap(px(6.))
                    .child(
                        quiet(if state.incremental {
                            format!("增量更新 · 跳过 {} 项", state.skipped)
                        } else {
                            format!("跳过 {} 项", state.skipped)
                        })
                        .flex_1(),
                    )
                    .child(
                        Button::new("delete-index", "清除索引")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|s, _, _, cx| s.index_action(Some(Edit::Clear), cx)),
                            ),
                    )
                    .child(
                        Button::new("build-index", "立即更新")
                            .disabled(busy)
                            .on_click(
                                cx.listener(|s, _, _, cx| s.index_action(Some(Edit::Rebuild), cx)),
                            ),
                    ),
            );
        }
        let note = if !v.notice.is_empty() {
            &v.notice
        } else if v.status.as_ref().is_some_and(|it| it.limited) {
            "索引已达到容量限制。可移除较大的位置后重新添加子文件夹。"
        } else if v.status.as_ref().is_some_and(|it| it.auto)
            && (library::unavailable() || matches!(WATCHER.get(), Some(None)))
        {
            "部分目录无法自动跟踪。请检查文件夹后手动更新。"
        } else {
            ""
        };
        column().gap(px(7.)).flex_none()
            .child(self.group("快速搜索 · 名称索引",rows))
            .when(!note.is_empty(),|d|d.child(div().text_size(px(12.)).text_color(t::danger()).child(note.to_owned())))
            .child(div().text_color(t::text_muted()).text_size(px(12.)).child("桌面搜索和“这台电脑”优先显示这些位置。仅在本机保存文件名和路径，跳过隐藏项、链接和仅联机文件。移除位置只清除索引。"))
    }
}
