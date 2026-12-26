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
