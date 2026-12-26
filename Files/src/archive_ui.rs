use super::*;
use commands::Act;

impl Browser {
    pub(super) fn pick_archive_files(&mut self, cx: &mut Cx) {
        let Place::Archive { file, sub } = self.pane().place().clone() else {
            return;
        };
        if !archives::editable(&file) {
            return;
        }
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添加到 ZIP".into()),
        });
        cx.spawn(async move |weak, cx| {
            let Ok(result) = picked.await else { return };
            let _ = weak.update(cx, |s, cx| match result {
                Ok(Some(paths)) if !paths.is_empty() => {
                    s.submit(Job::AddToZip { file, sub, paths }, cx)
                }
                Err(e) => s.message(e.to_string(), cx),
                _ => (),
            });
        })
        .detach();
    }
    pub(super) fn archive_actions(&self, p: &Pane, file: &Path, cx: &mut Cx) -> Div {
        let id = p.id;
        let mut bar = row()
            .flex_none()
            .h(px(39.))
            .gap(px(5.))
            .px(px(10.))
            .border_b_1()
            .border_color(t::line());
        for (name, icon, title, command) in [
            (
                "unpack",
                Icon::Package,
                if p.table.selected().next().is_some() {
                    "解压所选"
                } else {
                    "解压全部"
                },
                Act::Extract,
            ),
            ("add-to-zip", Icon::Plus, "添加文件…", Act::ZipAdd),
            ("password", Icon::Lock, "输入密码…", Act::ArchiveUnlock),
        ] {
            if command == Act::ZipAdd && (!archives::editable(file) || p.fail) {
                continue;
            }
            if command == Act::Extract && p.fail {
                continue;
            }
            if command == Act::ArchiveUnlock {
                if !archives::can_unlock(file) {
                    continue;
                }
                bar = bar.child(space())
            }
            bar = bar.child(
                action((name, id), title, icon, false)
                    .when(p.width >= 336., |d| {
                        d.w_auto().px(px(8.)).gap(px(5.)).child(quiet(title))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.perform(command, w, cx)
                    })),
            )
        }
        bar
    }
}

#[derive(Default)]
pub(super) struct Exports {
    next: u64,
    working: Option<(Progress, bool)>,
    recent: VecDeque<std::sync::Arc<archives::Export>>,
    clipboard: Option<std::sync::Arc<archives::Export>>,
}
impl Exports {
    pub fn cancel(&mut self, drag_only: bool) -> bool {
        if self
            .working
            .as_ref()
            .is_some_and(|(_, drag)| !drag_only || *drag)
        {
            let (work, _) = self.working.take().unwrap();
            work.cancel();
            self.next = self.next.wrapping_add(1);
            true
        } else {
            false
        }
    }
}
impl Drop for Exports {
    fn drop(&mut self) {
        self.cancel(false);
    }
}
fn clipboard_serial() -> u32 {
    unsafe { windows::Win32::System::DataExchange::GetClipboardSequenceNumber() }
}
impl Browser {
    pub(super) fn export_archive(&mut self, drag: bool, w: &mut Window, cx: &mut Cx) {
        let Place::Archive { file, .. } = self.pane().place().clone() else {
            return;
        };
        let names = self
            .pane()
            .table
            .selected()
            .filter_map(|v| v.member.clone())
            .collect::<Vec<_>>();
        if names.is_empty() {
            return;
        }
        let (id, epoch) = (self.pane().id, self.pane().epoch);
        let sequence = clipboard_serial();
        let owner = ui::hwnd(w);
        let progress = Progress::default();
        self.exports.cancel(false);
        self.exports.next = self.exports.next.wrapping_add(1);
        let ticket = self.exports.next;
        self.exports.working = Some((progress.clone(), drag));
        self.message(
            if drag {
                "正在准备副本，请保持按住鼠标"
            } else {
                "正在复制压缩包内的项目，按 Esc 取消"
            },
            cx,
        );
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { archives::export(&file, &names, &progress) })
                .await;
            let Some(copy) = weak
                .update(cx, |s, cx| {
                    if s.exports.next != ticket {
                        return None;
                    }
                    s.exports.working = None;
                    if s.pane().id != id || s.pane().epoch != epoch {
                        return None;
                    }
                    let copy = std::sync::Arc::new(s.report(result, cx)?);
                    let n = copy.paths.len();
                    if drag {
                        use windows::Win32::UI::Input::KeyboardAndMouse::{
                            GetAsyncKeyState, VK_LBUTTON,
                        };
                        if unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) } >= 0 {
                            s.message("已停止拖出", cx);
                            return None;
                        }
                        s.exports.recent.push_back(copy.clone());
                        if s.exports.recent.len() > 4 {
                            let old = s.exports.recent.pop_front();
                            cx.background_spawn(async move { drop(old) }).detach();
                        }
                        s.message(format!("拖出 {n} 项副本"), cx);
                        Some(copy)
                    } else {
                        if clipboard_serial() != sequence {
                            s.message("剪贴板已更改，已取消复制", cx);
                            return None;
                        }
                        s.report(native::clipboard(&copy.paths, Transfer::Copy), cx)?;
                        let old = s.exports.clipboard.replace(copy);
                        cx.background_spawn(async move { drop(old) }).detach();
                        s.location_cut.clear();
                        s.message(format!("已复制 {n} 项，请在关闭窗口前粘贴"), cx);
                        None
                    }
                })
                .ok()
                .flatten()
            else {
                return;
            };
            let result = native::drag_copies(owner, &copy.paths);
            let _ = weak.update(cx, |s, cx| {
                s.drag = None;
                if let Err(e) = result {
                    s.message(format!("无法拖出 · {e}"), cx)
                }
                cx.notify()
            });
        })
        .detach();
    }
}
