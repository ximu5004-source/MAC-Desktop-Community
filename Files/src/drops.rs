//! Negotiate a single explicit file operation with Windows, then use the
//! same background jobs and undo history as the keyboard and context menu.
use super::*;
use desktop_kit::shell::{accepts_paths, provider_drop};
use gpui_windows::DropEffect::{self, Copy, Link, Move};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Allowed {
    pub copy: bool,
    pub move_files: bool,
    pub link: bool,
}
impl Allowed {
    fn offered() -> Self {
        Self {
            copy: gpui_windows::drop_allows(Copy),
            move_files: gpui_windows::drop_allows(Move),
            link: gpui_windows::drop_allows(Link),
        }
    }
    fn allows(self, mode: DropEffect) -> bool {
        match mode {
            Copy => self.copy,
            Move => self.move_files,
            Link => self.link,
        }
    }
    fn intent(self, keys: Modifiers) -> Option<DropEffect> {
        let action = if keys.alt || keys.control && keys.shift {
            Link
        } else if keys.shift {
            Move
        } else {
            Copy
        };
        if self.allows(action) {
            Some(action)
        } else if self.copy {
            Some(Copy)
        } else {
            None
        }
    }
    fn example(self) -> Option<DropEffect> {
        [Copy, Link, Move]
            .into_iter()
            .find(|mode| self.allows(*mode))
    }
}
#[derive(Clone, Debug)]
pub(super) struct Offer {
    files: Vec<PathBuf>,
    dir: PathBuf,
    pub allowed: Allowed,
}
impl Offer {
    fn same_directory(&self) -> bool {
        let dest = names::key(&self.dir);
        !self.files.is_empty()
            && self
                .files
                .iter()
                .all(|p| p.parent().is_some_and(|d| names::key(d) == dest))
    }
}

pub(super) fn feedback(e: &DragMoveEvent<ExternalPaths>, w: &mut Window, _: &mut App) {
    if e.bounds.contains(&e.event.position) {
        let available = Allowed::offered();
        let intent = if e
            .dragged_item()
            .downcast_ref::<ExternalPaths>()
            .is_some_and(|p| provider_drop(p.paths()))
        {
            available.copy.then_some(Copy)
        } else if gpui_windows::dragged_with_right_button() {
            available.example()
        } else {
            available.intent(w.modifiers())
        };
        gpui_windows::set_drop_effect(intent)
    }
}
pub(super) fn program_feedback(e: &DragMoveEvent<ExternalPaths>, w: &mut Window, cx: &mut App) {
    if e.bounds.contains(&e.event.position)
        && e.dragged_item()
            .downcast_ref::<ExternalPaths>()
            .is_some_and(|p| provider_drop(p.paths()))
    {
        gpui_windows::set_drop_effect(None)
    } else {
        feedback(e, w, cx)
    }
}
impl Browser {
    pub(super) fn dropped_zip(
        &mut self,
        file: PathBuf,
        sub: String,
        files: &ExternalPaths,
        cx: &mut Cx,
    ) {
        cx.stop_propagation();
        self.drag = None;
        if !accepts_paths(files.paths()) {
            self.message("请先在原应用中将项目保存为本地文件", cx);
            return;
        }
        if files
            .paths()
            .iter()
            .any(|p| names::key(p) == names::key(&file))
        {
            self.message("不能把压缩包拖入自身", cx);
            return;
        }
        self.submit(
            Job::AddToZip {
                file,
                sub,
                paths: files.paths().to_vec(),
            },
            cx,
        )
    }
    pub(super) fn dropped(
        &mut self,
        files: &ExternalPaths,
        dir: PathBuf,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        cx.stop_propagation();
        self.drag = None;
        if files.paths().is_empty() {
            return;
        }
        if dir.is_absolute() && provider_drop(files.paths()) {
            if !Allowed::offered().copy {
                self.message("来源应用不允许复制此附件", cx);
                return;
            }
            // Capture the OLE object before the dispatch ends. Use the same
            // apartment after GPUI releases its mutable borrow for this event.
            let Some(data) = gpui_windows::take_dropped_data_object() else {
                self.message("未能读取附件，请重新拖入", cx);
                return;
            };
            cx.spawn(async move |weak, cx| {
                let result = native::copy_provider_files(&dir, &data);
                let _ = weak.update(cx, |s, cx| match result {
                    Ok(()) => {
                        if s.pane().place().writable() == Some(dir.as_path()) {
                            s.refresh(cx)
                        }
                        s.message("已将附件交给 Windows 复制", cx);
                    }
                    Err(e) => s.message(format!("无法复制附件 · {e}"), cx),
                });
            })
            .detach();
            return;
        }
        if files.paths().iter().any(|p| !p.is_absolute()) || !dir.is_absolute() {
            self.message("请先在原应用中将项目保存为本地文件", cx);
            return;
        }
        let allowed = Allowed::offered();
        self.offer_files(
            Offer {
                files: files.paths().to_vec(),
                dir,
                allowed,
            },
            gpui_windows::dragged_with_right_button() || w.modifiers().alt,
            w.modifiers(),
            w,
            cx,
        )
    }
    fn offer_files(
        &mut self,
        offer: Offer,
        ask: bool,
        keys: Modifiers,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        if !ask && !keys.alt && !keys.control && offer.same_directory() {
            cx.notify();
            return;
        }
        let allowed = offer.allowed;
        if ask && allowed.example().is_some() {
            self.menu(MenuKind::Drop(allowed), w.mouse_position(), w, cx);
            if let Some(menu) = self.popup.as_mut() {
                menu.files = Some(std::sync::Arc::new(offer))
            }
        } else if let Some(mode) = allowed.intent(keys) {
            self.accept_files(offer, Some(mode), cx)
        } else {
            self.message("来源应用不允许执行此操作", cx)
        }
    }
    pub(super) fn accept_files(&mut self, offer: Offer, selected: Option<DropEffect>, cx: &mut Cx) {
        let Offer {
            files,
            dir,
            allowed,
        } = offer;
        let Some(mode) = selected.filter(|mode| allowed.allows(*mode)) else {
            cx.notify();
            return;
        };
        let job = match mode {
            Copy => Job::Send(files, dir, Transfer::Copy),
            Move => Job::Send(files, dir, Transfer::Move),
            Link => Job::Links(files, dir),
        };
        self.submit(job, cx)
    }
    #[cfg(all(test, feature = "visual-tests"))]
    pub(super) fn exercise_drop_request(
        &mut self,
        from: PathBuf,
        to: PathBuf,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.offer_files(
            Offer {
                files: vec![from],
                dir: to,
                allowed: Allowed {
                    copy: true,
                    move_files: false,
                    link: true,
                },
            },
            true,
            w.modifiers(),
            w,
            cx,
        )
    }
}
impl Browser {
    pub(super) fn drop_onto_item(
        &mut self,
        path: PathBuf,
        files: &ExternalPaths,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        cx.stop_propagation();
        self.drag = None;
        let allowed = Allowed::offered();
        let values = files.paths().to_vec();
        if values.is_empty()
            || provider_drop(&values)
            || values.iter().any(|f| !f.is_absolute() || *f == path)
        {
            return;
        }
        let id = self.pane().id;
        let epoch = self.pane().epoch;
        let keys = w.modifiers();
        let ask = gpui_windows::dragged_with_right_button() || keys.alt;
        cx.spawn_in(w, async move |weak, cx| {
            let target = cx
                .background_spawn(async move { native::destination(&path) })
                .await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if s.pane().id != id || s.pane().epoch != epoch || s.modal() {
                    return;
                }
                match target {
                    Ok(native::Destination::Folder(dir)) => s.offer_files(
                        Offer {
                            files: values,
                            dir,
                            allowed,
                        },
                        ask,
                        keys,
                        w,
                        cx,
                    ),
                    Ok(native::Destination::Program(app)) if allowed.copy || allowed.link => {
                        s.ask(Prompt::OpenIn(app, values), w, cx)
                    }
                    Ok(_) => s.message("来源应用不允许执行此操作", cx),
                    Err(e) => s.message(format!("{e:#}"), cx),
                }
            });
        })
        .detach()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn accidental_drop_back_on_the_same_folder_is_ignored() {
        let mut offer = Offer {
            files: vec![r"c:\Documents\a.mov".into(), "C:/Documents/中文.txt".into()],
            dir: r"C:\DOCUMENTS\".into(),
            allowed: Allowed::default(),
        };
        assert!(offer.same_directory());
        offer.files.push(r"C:\Other\b.mov".into());
        assert!(!offer.same_directory());
    }
    #[::core::prelude::v1::test]
    fn never_move_on_implicit_or_restricted_drop() {
        for m in 0..8 {
            let a = Allowed {
                copy: m & 1 == 1,
                move_files: m & 2 == 2,
                link: m & 4 == 4,
            };
            for key in 0..8 {
                let keys = Modifiers {
                    control: key & 1 == 1,
                    shift: key & 2 == 2,
                    alt: key & 4 == 4,
                    ..Default::default()
                };
                if let Some(chosen) = a.intent(keys) {
                    assert!(a.allows(chosen));
                    if chosen == Move {
                        assert!(keys.shift && !keys.alt && !keys.control)
                    }
                    if chosen == Link {
                        assert!(keys.alt || keys.shift && keys.control)
                    }
                } else {
                    assert!(!a.copy)
                }
            }
        }
    }
}
