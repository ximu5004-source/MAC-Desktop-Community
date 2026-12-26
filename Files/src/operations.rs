use super::*;
impl Browser {
    pub(super) fn inspect_locks(&mut self, paths: Vec<PathBuf>, cx: &mut Cx) {
        cx.spawn(async move |view, cx| {
            let result = cx
                .background_spawn(async move { desktop_kit::shell::show_file_owners(&paths) })
                .await;
            let _ = view.update(cx, |s, cx| {
                if s.report(result, cx).is_some() {
                    s.message("正在活动监视器中检查文件占用", cx);
                }
            });
        })
        .detach();
    }
    pub(super) fn submit(&mut self, job: Job, cx: &mut Cx) {
        self.queue(job, Direction::New, cx)
    }
    pub(super) fn reverse(&mut self, undo: bool, cx: &mut Cx) {
        if self.ops.active > 0 || !self.ops.queue.is_empty() {
            self.message("请先完成正在执行的文件操作", cx);
            return;
        }
        let next = if undo {
            self.ops.undo.pop_back()
        } else {
            self.ops.redo.pop_back()
        };
        if let Some(step) = next {
            self.queue(
                Job::Reverse(step),
                if undo {
                    Direction::Undo
                } else {
                    Direction::Redo
                },
                cx,
            )
        } else {
            self.message(
                if undo {
                    "没有可撤销的文件操作"
                } else {
                    "没有可重做的文件操作"
                },
                cx,
            )
        }
    }
    fn queue(&mut self, job: Job, way: Direction, cx: &mut Cx) {
        self.ops.serial += 1;
        let id = self.ops.serial;
        let title = match way {
            Direction::New => job.title(),
            Direction::Undo => "撤销",
            Direction::Redo => "重做",
        }
        .to_owned();
        self.ops.history.push_front(Work {
            id,
            title,
            control: Default::default(),
            done: false,
            err: None,
            outputs: vec![],
            inspectable: vec![],
            started: Instant::now(),
        });
        self.ops.queue.push_back((id, job, way));
        self.start_jobs(cx);
        cx.notify()
    }
    fn start_jobs(&mut self, cx: &mut Cx) {
        // Jobs own their STA thread. This avoids blocking GPUI's shared executor
        // when both transfers are paused or the shell is waiting for a reply.
        while self.ops.active < 2 && !self.ops.queue.is_empty() {
            let Some((id, job, way)) = self.ops.queue.pop_front() else {
                break;
            };
            let Some(work) = self.ops.history.iter_mut().find(|j| j.id == id) else {
                continue;
            };
            let moved = match &job {
                Job::Send(paths, _, Transfer::Move) | Job::Trash(paths) => paths.clone(),
                _ => vec![],
            };
            let control = work.control.clone();
            control.verify_copy(self.prefs.verify_copy);
            work.started = Instant::now();
            let title = work.title.clone();
            let previous = if let Job::Reverse(step) = &job {
                Some(step.clone())
            } else {
                None
            };
            let (tx, result) = async_channel::bounded(1);
            let spawned = std::thread::Builder::new()
                .name(format!("file-job-{id}"))
                .spawn(move || {
                    let r = job.run(&control);
                    let _ = tx.send_blocking(r);
                });
            if let Err(e) = spawned {
                work.done = true;
                work.err = Some(e.to_string());
                if let Some(step) = previous {
                    if way == Direction::Undo {
                        self.ops.undo.push_back(step)
                    } else {
                        self.ops.redo.push_back(step)
                    }
                }
                continue;
            }
            self.ops.active += 1;
            cx.spawn(async move |weak, cx| {
                let report = result.recv().await;
                let _ = weak.update(cx, |s, cx| {
                    s.ops.active = s.ops.active.saturating_sub(1);
                    if let Some(work) = s.ops.history.iter_mut().find(|j| j.id == id) {
                        work.done = true;
                        if let Ok(report) = report {
                            let undo = report.action();
                            work.outputs = report.outputs;
                            work.inspectable = report.inspectable;
                            work.err = report.error;
                            let reveal = work.outputs.first().cloned();
                            if let Some(step) = undo {
                                match way {
                                    Direction::New => {
                                        s.ops.redo.clear();
                                        s.ops.undo.push_back(step)
                                    }
                                    Direction::Undo => s.ops.redo.push_back(step),
                                    Direction::Redo => s.ops.undo.push_back(step),
                                }
                                while s.ops.undo.len() > 40 {
                                    s.ops.undo.pop_front();
                                }
                            } else if work.err.is_some()
                                && let Some(step) = previous
                            {
                                if way == Direction::Undo {
                                    s.ops.undo.push_back(step)
                                } else {
                                    s.ops.redo.push_back(step)
                                }
                            }
                            if let Some(p) = reveal
                                && p.parent() == s.pane().place().writable()
                            {
                                s.pane_mut().reveal = Some(p)
                            }
                        } else {
                            work.err = Some("任务意外结束，请核对磁盘内容".into())
                        }
                    }
                    let err = s
                        .ops
                        .history
                        .iter()
                        .find(|j| j.id == id)
                        .and_then(|j| j.err.clone());
                    if let Some(e) = err {
                        s.message(format!("{title} · {e}"), cx);
                        if e != "已取消" {
                            s.progress = true
                        }
                    } else {
                        s.message(format!("已完成{title}"), cx);
                        for path in moved {
                            s.location_cut.remove(&path);
                        }
                    }
                    while s.ops.history.len() > 45 && s.ops.history.back().is_some_and(|j| j.done) {
                        s.ops.history.pop_back();
                    }
                    s.refresh(cx);
                    s.start_jobs(cx);
                    s.feedback.sync(&s.ops);
                });
            })
            .detach();
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(160))
                        .await;
                    let busy = weak
                        .update(cx, |s, cx| {
                            let live = s.ops.history.iter().any(|j| j.id == id && !j.done);
                            if live {
                                s.feedback.sync(&s.ops);
                                if s.progress {
                                    cx.notify()
                                }
                            }
                            live
                        })
                        .unwrap_or_default();
                    if !busy {
                        break;
                    }
                }
            })
            .detach();
        }
    }
    pub(super) fn operations_panel(&self, cx: &mut Cx) -> Div {
        let mut body = column().gap(px(8.)).p(px(6.));
        for job in &self.ops.history {
            let state = job.control.snapshot();
            let ratio = if state.total > 0 {
                state.done as f32 / state.total as f32
            } else if state.count > 0 {
                state.completed as f32 / state.count as f32
            } else {
                0.
            };
            let ratio = if job.done && job.err.is_none() {
                1.
            } else {
                ratio.clamp(0., 1.)
            };
            let queued = self.ops.queue.iter().any(|q| q.0 == job.id);
            let caption = if let Some(e) = &job.err {
                e.clone()
            } else if job.done {
                format!(
                    "已完成　  {} 项",
                    state.completed.max(job.outputs.len() as u64)
                )
            } else if queued {
                "正在等待".into()
            } else if state.paused {
                "已暂停".into()
            } else if state.total > 0 {
                format!(
                    "{} / {}    ·    {}%",
                    bytes(state.done),
                    bytes(state.total),
                    (ratio * 100.) as i32
                )
            } else {
                format!("{} / {} 项", state.completed, state.count)
            };
            let mut head = row()
                .gap(px(7.))
                .child(label(job.title.clone()).font_weight(FontWeight::SEMIBOLD))
                .child(quiet(state.file).min_w_0().truncate())
                .child(space());
            if !job.done {
                let pause = job.control.clone();
                let stop = job.control.clone();
                head = head
                    .child(
                        action(
                            ("pause-job", job.id),
                            if state.paused { "继续" } else { "暂停" },
                            if state.paused {
                                Icon::Play
                            } else {
                                Icon::Pause
                            },
                            state.paused,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            pause.pause(!state.paused);
                            cx.notify()
                        })),
                    )
                    .child(
                        action(("cancel-job", job.id), "取消", Icon::Close, false).on_click(
                            cx.listener(move |_, _, _, cx| {
                                stop.cancel();
                                cx.notify()
                            }),
                        ),
                    )
            } else if let Some(p) = job.outputs.first() {
                let p = p.clone();
                head = head.child(
                    action(("show-job", job.id), "显示位置", Icon::Folder, false).on_click(
                        cx.listener(move |s, _, w, cx| {
                            s.progress = false;
                            s.reveal(&p, w, cx);
                        }),
                    ),
                )
            }
            if !job.inspectable.is_empty() {
                let inputs = job.inspectable.clone();
                head = head.child(
                    action(
                        ("why-busy", job.id),
                        "在活动监视器中查看文件占用",
                        Icon::Gauge,
                        false,
                    )
                    .on_click(cx.listener(move |s, _, _, cx| s.inspect_locks(inputs.clone(), cx))),
                )
            }
            body =
                body.child(
                    column()
                        .flex_none()
                        .p(px(11.))
                        .rounded(px(11.))
                        .bg(t::wash())
                        .gap(px(6.))
                        .child(head)
                        .child(div().h(px(4.)).rounded_full().bg(t::wash_strong()).child(
                            div().rounded_full().h_full().w(relative(ratio)).bg(
                                if job.err.is_some() {
                                    t::danger()
                                } else {
                                    t::signal()
                                },
                            ),
                        ))
                        .child(
                            div()
                                .text_size(px(12.))
                                .text_color(if job.err.is_some() {
                                    t::danger()
                                } else {
                                    t::text_muted()
                                })
                                .child(caption),
                        ),
                );
        }
        if self.ops.history.is_empty() {
            body = body.child(div().h(px(220.)).child(empty(
                Icon::Tray,
                "没有文件任务",
                "复制、移动和压缩任务将显示在这里",
            )))
        }
        self.sheet("文件操作", 450., 465., cx)
            .child(
                div()
                    .id("jobs-scroll")
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .child(body),
            )
            .child(row().justify_end().child(
                desktop_kit::components::Button::new("clear-jobs", "清除已完成").on_click(
                    cx.listener(|s, _, _, cx| {
                        s.ops.history.retain(|j| !j.done);
                        cx.notify()
                    }),
                ),
            ))
    }
    pub(super) fn copy_selected(&mut self, how: Transfer, cx: &mut Cx) {
        if self.pane().place().virtual_files() {
            self.message("请先解压或还原所选项目", cx);
            return;
        }
        let paths = self.pane().table.paths();
        if paths.is_empty() {
            return;
        }
        if self.report(native::clipboard(&paths, how), cx).is_some() {
            self.location_cut.clear();
            let n = paths.len();
            if how == Transfer::Move {
                self.location_cut.extend(paths)
            }
            self.message(
                if how == Transfer::Move {
                    format!("已剪切 {n} 项")
                } else {
                    format!("已复制 {n} 项")
                },
                cx,
            )
        }
    }
    pub(super) fn paste_to(&mut self, path: Option<PathBuf>, w: &mut Window, cx: &mut Cx) {
        if path.is_none()
            && let Place::Archive { file, sub } = self.pane().place().clone()
        {
            if !archives::editable(&file) {
                self.message("目前可向 ZIP 添加文件", cx);
                return;
            }
            if let Some((paths, _)) = self.report(native::paste(), cx) {
                self.submit(Job::AddToZip { file, sub, paths }, cx);
            }
            return;
        }
        let Some(path) = path.or_else(|| self.pane().place().writable().map(PathBuf::from)) else {
            self.message("请先进入目标文件夹", cx);
            return;
        };
        match native::paste() {
            Ok((files, how)) => self.submit(Job::Send(files, path, how), cx),
            Err(e) => {
                let Some(clip) = cx.read_from_clipboard() else {
                    self.message(e.to_string(), cx);
                    return;
                };
                if let Some(contents) = self.report(desktop_files::paste::Paste::read(&clip), cx) {
                    self.ask(Prompt::Paste(path, contents), w, cx);
                }
            }
        }
    }
    pub(super) fn collect_shelf(&mut self, files: Vec<PathBuf>, cx: &mut Cx) {
        let before = self.prefs.shelf.len();
        for file in files {
            if !self.prefs.shelf.contains(&file) {
                self.prefs.shelf.push(file)
            }
        }
        self.shelf_height = true;
        self.message(format!("已暂存 {} 项", self.prefs.shelf.len() - before), cx);
        if *self.pane().place() == Place::Shelf {
            self.refresh(cx)
        }
        self.save(cx)
    }
    pub(super) fn add_bookmark(&mut self, p: PathBuf, cx: &mut Cx) {
        if !self.prefs.favorites.iter().any(|v| v.path == p) {
            self.prefs.favorites.push(Bookmark::new(p));
            self.message("已加入个人收藏", cx)
        } else {
            self.message("已在个人收藏中", cx)
        }
        if *self.pane().place() == Place::Home {
            self.refresh(cx)
        }
        self.save(cx)
    }
}
