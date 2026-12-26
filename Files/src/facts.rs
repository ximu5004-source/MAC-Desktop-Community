use super::*;
use desktop_files::properties::{self, Attribute, Facts, Footprint};
use desktop_kit::components::{Button, Switch};

#[derive(Default)]
pub(super) struct Detail {
    pub(super) facts: Option<Facts>,
    pub(super) folder: Option<Footprint>,
    pub(super) digest: Option<String>,
    reading: Option<Progress>,
    updating: bool,
}
impl Drop for Detail {
    fn drop(&mut self) {
        self.cancel()
    }
}
impl Detail {
    pub(super) fn cancel(&mut self) {
        if let Some(p) = &self.reading {
            p.cancel()
        }
    }
    pub(super) fn fields(&self, rows: &mut Vec<(String, String)>) {
        if let Some(f) = &self.facts {
            if let Some(app) = &f.default_app {
                rows.push(("打开方式".into(), app.clone()))
            }
            if let Some(n) = f.allocation {
                rows.push(("占用空间".into(), bytes(n)))
            }
            if f.marked {
                rows.push(("来源".into(), "带有 Windows 区域标记".into()))
            }
        }
        if let Some(folder) = &self.folder {
            rows.push(("总大小".into(), bytes(folder.bytes)));
            rows.push((
                "内容".into(),
                format!("{} 个文件 · {} 个文件夹", folder.files, folder.folders),
            ));
        }
    }
}
enum Output {
    Folder(Footprint),
    Hash(String),
}
impl Browser {
    pub(super) fn inspect_content(&mut self, cx: &mut Cx) {
        let Some(item) = self.inspector.source.clone() else {
            return;
        };
        let detail = &mut self.inspector.detail;
        if detail.reading.is_some() || self.inspector.busy || detail.updating {
            return;
        }
        let facts = detail.facts.clone();
        let token = self.inspector.generation;
        let ctrl = Progress::default();
        detail.reading = Some(ctrl.clone());
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    if item.is_folder() {
                        properties::measure(&item, &ctrl).map(Output::Folder)
                    } else if let Some(info) = facts {
                        info.sha256(&item, &ctrl).map(Output::Hash)
                    } else {
                        anyhow::bail!("请重新打开简介")
                    }
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.inspector.generation != token {
                    return;
                }
                let d = &mut s.inspector.detail;
                let stopped = d.reading.take().is_none_or(|p| p.snapshot().cancelled);
                if !stopped {
                    match result {
                        Ok(Output::Hash(text)) => d.digest = Some(text),
                        Ok(Output::Folder(measured)) => d.folder = Some(measured),
                        Err(e) => s.message(e.to_string(), cx),
                    }
                }
                cx.notify();
            });
        })
        .detach();
        cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(135))
                    .await;
                if !weak
                    .update(cx, |s, cx| {
                        if s.inspector.generation == token && s.inspector.detail.reading.is_some() {
                            cx.notify();
                            true
                        } else {
                            false
                        }
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
        cx.notify()
    }
    fn attribute(&mut self, feature: Attribute, value: bool, cx: &mut Cx) {
        let Some(item) = self.inspector.source.clone() else {
            return;
        };
        let detail = &mut self.inspector.detail;
        let Some(facts) = detail.facts.clone() else {
            return;
        };
        if detail.reading.is_some() || detail.updating {
            return;
        }
        let token = self.inspector.generation;
        detail.updating = true;
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { facts.attribute(&item, feature, value) })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.inspector.generation == token {
                    s.inspector.detail.updating = false;
                    match result {
                        Ok(new) => {
                            s.inspector.source = Some(new);
                            s.refresh(cx)
                        }
                        Err(e) => s.message(format!("{e:#}"), cx),
                    }
                    cx.notify()
                }
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn detail_card(&self, item: &Item, cx: &mut Cx) -> Div {
        let detail = &self.inspector.detail;
        let mut card = column().flex_none().w_full().gap(px(7.)).mt(px(3.));
        if let Some(facts) = &detail.facts
            && facts.editable(item)
        {
            let mut actions = row().w_full().gap(px(9.)).flex_none().pl(px(4.)).py(px(6.));
            for (name, feature, on) in [
                ("只读", Attribute::ReadOnly, item.readonly()),
                ("隐藏", Attribute::Hidden, item.hidden()),
            ] {
                if feature == Attribute::ReadOnly && item.is_folder() {
                    continue;
                }
                let weak = cx.weak_entity();
                actions = actions
                    .child(label(name))
                    .child(Switch::new(name, on).label(name).key_stop().on_toggle(
                        move |value, _, cx| {
                            let _ = weak.update(cx, |s, cx| s.attribute(feature, value, cx));
                        },
                    ))
                    .child(space())
            }
            card = card.child(rule()).child(actions);
        }
        if let Some(p) = &detail.reading {
            let state = p.snapshot();
            let msg = if item.is_folder() {
                format!("已统计 {} 个文件", state.completed)
            } else {
                format!("SHA-256   {} / {}", bytes(state.done), bytes(state.total))
            };
            return card.child(
                row().child(quiet(msg)).child(space()).child(
                    Button::new("cancel-read", "取消")
                        .on_click(cx.listener(|s, _, _, _| s.inspector.detail.cancel())),
                ),
            );
        }
        if let Some(folder) = &detail.folder {
            let mut sections = folder.kinds.iter().collect::<Vec<_>>();
            sections.sort_by_key(|(_, n)| std::cmp::Reverse(n.bytes));
            let mut track = row()
                .w_full()
                .h(px(9.))
                .rounded(px(4.5))
                .flex_none()
                .bg(t::wash())
                .overflow_hidden();
            let mut legend = div().flex().flex_wrap().gap(px(8.)).w_full();
            for (kind, count) in sections {
                let tone = rgb(match kind {
                    Kind::Code => 0x6565db,
                    Kind::Archive => 0x9871ca,
                    Kind::Image => 0x2e91f3,
                    Kind::Video => 0x30b9ab,
                    Kind::Audio => 0xee586f,
                    Kind::Document => 0xf69f31,
                    Kind::Font => 0x5aaf59,
                    Kind::App => 0xbf77a4,
                    _ => 0x9293a0,
                });
                if count.bytes > 0 {
                    track = track.child(
                        div()
                            .h_full()
                            .flex_none()
                            .w(relative(count.bytes as f32 / folder.bytes.max(1) as f32))
                            .bg(tone),
                    )
                }
                legend = legend.child(
                    row()
                        .gap(px(4.))
                        .child(div().size(px(7.)).rounded_full().bg(tone))
                        .child(quiet(format!("{} {}", kind.name(), bytes(count.bytes)))),
                )
            }
            card = card.child(track).child(legend);
            if folder.skipped > 0 {
                card = card.child(quiet(format!(
                    "跳过了 {} 项，包含链接、仅联机或无权访问的项目",
                    folder.skipped
                )));
            }
            if !folder.largest.is_empty() {
                card = card.child(rule()).child(quiet("占用最多的项目"));
                for (name, n) in &folder.largest {
                    card = card.child(
                        row()
                            .w_full()
                            .gap(px(7.))
                            .child(label(name.clone()).flex_1())
                            .child(quiet(bytes(*n))),
                    )
                }
            }
        } else if let Some(hash) = &detail.digest {
            let hash = hash.clone();
            card = card
                .child(rule())
                .child(row().child(label("SHA-256")).child(space()).child(
                    action("copy-digest", "复制 SHA-256", Icon::Copy, false).on_click(cx.listener(
                        {
                            let value = hash.clone();
                            move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(value.clone()));
                                s.message("已复制校验值", cx);
                            }
                        },
                    )),
                ))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_family("Consolas")
                        .child(format!("{}\n{}", &hash[..32], &hash[32..])),
                );
        } else if item.is_folder() || detail.facts.is_some() {
            card = card.child(
                row().w_full().child(space()).child(
                    Button::new(
                        "inspect-content",
                        if item.is_folder() {
                            "统计空间占用"
                        } else {
                            "计算 SHA-256"
                        },
                    )
                    .disabled(self.inspector.busy || detail.updating)
                    .on_click(cx.listener(|s, _, _, cx| s.inspect_content(cx))),
                ),
            )
        }
        card
    }
}
