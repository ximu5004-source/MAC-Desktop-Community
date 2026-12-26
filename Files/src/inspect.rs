use super::*;
use commands::Act;
use desktop_kit::components::Button;
impl Browser {
    pub(super) fn stop_preview(&mut self, cx: &mut Cx) {
        let old = &mut self.inspector;
        old.generation += 1;
        old.control.cancel();
        old.player = None;
        if let Some(image) = old.preview.image.take() {
            cx.drop_image(image, None)
        }
        old.preview = Default::default();
        old.source = None;
        old.busy = false;
        old.scroll = Default::default();
        old.quick = false;
        old.info = false;
        old.zoom = 0;
        old.folder_total = None
    }
    pub(super) fn ensure_preview(&mut self, cx: &mut Cx) {
        let wanted = self.inspector.quick
            || self.inspector.info
            || self.prefs.preview
            || self.pane().layout.view == View::Columns;
        if !wanted {
            if self.inspector.source.is_some() {
                self.stop_preview(cx)
            }
            return;
        }
        let new = self.pane().table.focused().map(|e| e.item.clone());
        if new == self.inspector.source {
            return;
        }
        let Some(item) = new else {
            self.stop_preview(cx);
            return;
        };
        self.inspector.zoom = 0;
        self.inspector.source = Some(item);
        self.fetch_preview(0, cx);
    }
    fn fetch_preview(&mut self, page: u32, cx: &mut Cx) {
        let virtual_item = self.pane().place().virtual_files();
        let archived = match (self.pane().place(), self.pane().table.focused()) {
            (Place::Archive { file, .. }, Some(e))
                if e.item.size <= 32 << 20
                    && matches!(e.item.kind, Kind::Document | Kind::Code | Kind::Image) =>
            {
                e.member.as_ref().map(|name| (file.clone(), name.clone()))
            }
            _ => None,
        };
        let state = &mut self.inspector;
        let Some(item) = state.source.clone() else {
            return;
        };
        state.generation += 1;
        let tag = state.generation;
        state.control.cancel();
        state.control = Progress::default();
        state.player = None;
        if let Some(old) = state.preview.image.take() {
            cx.drop_image(old, None)
        }
        state.scroll = Default::default();
        state.preview = Default::default();
        state.folder_total = None;
        if virtual_item && archived.is_none() {
            state.busy = false;
            state.preview.note = "请先将项目保存到本地文件夹再预览".into();
            cx.notify();
            return;
        }
        state.busy = true;
        let full = state.quick;
        let control = state.control.clone();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(if full { 10 } else { 92 }))
                .await;
            if control.check().is_err() {
                return;
            }
            let preview = cx
                .background_spawn(async move {
                    let side = if full { 1920 } else { 760 };
                    if let Some((file, name)) = archived {
                        Preview::archived(&file, &name, page, side, &control)
                    } else {
                        Preview::of(&item, page, side, &control)
                    }
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                let state = &mut s.inspector;
                if tag != state.generation {
                    return;
                }
                state.preview = preview;
                state.busy = false;
                if page > 0 && state.preview.pages == 0 {
                    s.message("无法显示此页", cx)
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify()
    }
    pub(super) fn info(&mut self, quick: bool, w: &mut Window, cx: &mut Cx) {
        let Some(item) = self.pane().table.focused().map(|e| e.item.clone()) else {
            return;
        };
        self.popup = None;
        self.prompt = None;
        self.progress = false;
        self.config = None;
        self.drag = None;
        w.focus(&self.focus, cx);
        self.inspector.info = !quick;
        self.inspector.quick = quick;
        self.inspector.source = Some(item);
        self.inspector.zoom = 0;
        self.fetch_preview(0, cx)
    }
    pub(super) fn pdf_move(&mut self, steps: i32, cx: &mut Cx) {
        if self.inspector.busy {
            return;
        }
        let data = &self.inspector.preview;
        let next = data.page.saturating_add_signed(steps);
        if next < data.pages && next != data.page {
            self.fetch_preview(next, cx)
        }
    }
    pub(super) fn copy_preview(&mut self, cx: &mut Cx) {
        let data = &self.inspector.preview;
        if !data.text.is_empty() {
            cx.write_to_clipboard(ClipboardItem::new_string(data.text.clone()));
            self.message("已复制预览文字", cx)
        }
    }
    pub(super) fn zoom_preview(&mut self, steps: i16, cx: &mut Cx) {
        self.inspector.zoom = (self.inspector.zoom + steps).clamp(-3, 8);
        cx.notify()
    }
    fn count_folder(&mut self, cx: &mut Cx) {
        let Some(item) = self.inspector.source.clone() else {
            return;
        };
        if !preview::local(&item) {
            return;
        }
        let id = self.inspector.generation;
        let control = self.inspector.control.clone();
        self.inspector.busy = true;
        cx.spawn(async move |weak, cx| {
            let values = cx
                .background_spawn(async move {
                    let mut stack = vec![item.path];
                    let (mut count, mut total) = (0u64, 0u64);
                    while let Some(folder) = stack.pop() {
                        let Ok(inputs) = std::fs::read_dir(folder) else {
                            continue;
                        };
                        for entry in inputs {
                            if control.check().is_err() {
                                return None;
                            }
                            if let Ok(file) = entry.and_then(Item::from_entry) {
                                if file.is_folder() {
                                    if !file.link() && !file.online_only() {
                                        stack.push(file.path)
                                    }
                                } else {
                                    count += 1;
                                    total = total.saturating_add(file.size)
                                }
                            }
                        }
                    }
                    Some((count, total))
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.inspector.generation == id {
                    s.inspector.busy = false;
                    s.inspector.folder_total = values;
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn play(&mut self, w: &mut Window, cx: &mut Cx) {
        if let Some(ref player) = self.inspector.player {
            self.report(player.toggle(), cx);
            cx.notify();
            return;
        }
        let Some(file) = self.inspector.source.as_ref() else {
            return;
        };
        let video = file.kind == Kind::Video;
        if !preview::local(file) {
            self.message("请先将此媒体保存到本地磁盘", cx);
            return;
        }
        let Some(parent) = ui::hwnd(w) else { return };
        let r = Player::start(parent, &file.path, video);
        self.inspector.player = self.report(r, cx);
        if self.inspector.player.is_some() {
            let epoch = self.inspector.generation;
            cx.spawn(async move |weak, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(240))
                        .await;
                    if !weak
                        .update(cx, |s, cx| {
                            if s.inspector.generation != epoch || s.inspector.player.is_none() {
                                return false;
                            }
                            cx.notify();
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.notify()
    }
    pub(super) fn position_video(&mut self, w: &mut Window) {
        let scale = w.scale_factor();
        let (width, height) = self.window_size;
        let Some(ref mut player) = self.inspector.player else {
            return;
        };
        let rect = if self.inspector.quick
            && self
                .inspector
                .source
                .as_ref()
                .is_some_and(|p| p.kind == Kind::Video)
        {
            let (mw, mh) = ((width - 66.).min(1050.), (height - 58.).min(795.));
            Some((
                (((width - mw) * 0.5 + 16.) * scale) as i32,
                (((height - mh) * 0.5 + 58.) * scale) as i32,
                ((mw - 32.) * scale) as i32,
                ((mh - 130.) * scale) as i32,
            ))
        } else {
            None
        };
        player.place(rect);
    }
    fn player_bar(&self, cx: &mut Cx) -> Div {
        let p = self.inspector.player.as_ref();
        let playing = p.is_some_and(Player::playing);
        let (now, end) = p.map(Player::time).unwrap_or_default();
        let play = if playing { Icon::Pause } else { Icon::Play };
        let mut buttons = row()
            .px(px(10.))
            .py(px(4.))
            .gap(px(7.))
            .flex_none()
            .rounded_full()
            .bg(t::wash())
            .child(
                action("play", if playing { "暂停" } else { "播放" }, play, true)
                    .on_click(cx.listener(|s, _, w, cx| s.play(w, cx))),
            );
        if let Some(player) = p {
            let fraction = (now / end.max(1.)).clamp(0., 1.) as f32;
            buttons = buttons
                .child(quiet(preview::duration(now as u64)))
                .child(row().flex_1().min_w_0().children((0usize..60).map(|i| {
                    div()
                        .id(("seek", i))
                        .flex_1()
                        .h(px(16.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .child(div().w_full().h(px(4.)).bg(if i as f32 / 60. <= fraction {
                            t::signal()
                        } else {
                            t::line_strong()
                        }))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if let Some(ref player) = s.inspector.player {
                                s.report(player.seek(i as f64 / 60.), cx);
                                cx.notify()
                            }
                        }))
                })))
                .child(quiet(preview::duration(end as u64)))
                .child(
                    action(
                        "mute",
                        "静音",
                        if player.muted() {
                            Icon::VolumeMuted
                        } else {
                            Icon::Volume
                        },
                        false,
                    )
                    .on_click(cx.listener(|s, _, _, cx| {
                        if let Some(ref player) = s.inspector.player {
                            s.report(player.mute(), cx);
                            cx.notify()
                        }
                    })),
                );
        } else {
            buttons = buttons.child(label("播放本地媒体"))
        }
        buttons
    }
    fn reading(&self, item: &Item, full: bool) -> Div {
        let text = &self.inspector.preview.text;
        let markdown = matches!(item.extension.as_str(), "md" | "markdown" | "mdx");
        let code = item.kind == Kind::Code;
        let scale = if full {
            1. + self.inspector.zoom as f32 * 0.125
        } else {
            1.
        };
        let font = if full { 15. } else { 12. };
        let mut content = column()
            .flex_none()
            .w_full()
            .gap(px(3.))
            .p(px(if full { 22. } else { 11. }))
            .rounded(px(9.))
            .bg(t::wash());
        let mut in_code = code;
        let limit = if full { 1200 } else { 64 };
        for (i, line) in text.lines().take(limit).enumerate() {
            if markdown && line.trim_start().starts_with("```") {
                in_code = !in_code;
                continue;
            }
            let level = if markdown && !in_code {
                line.chars().take_while(|&c| c == '#').count()
            } else {
                0
            };
            let size = match level {
                1 => font * 1.65,
                2 => font * 1.38,
                3.. => font * 1.18,
                _ => font,
            } * scale;
            let text = if level > 0 {
                line[level..].trim_start()
            } else {
                line
            };
            let text = if text.chars().count() > 1300 {
                format!("{}…", text.chars().take(1300).collect::<String>())
            } else {
                text.to_string()
            };
            let mut entry = div()
                .w_full()
                .min_h(px(size * 1.4))
                .text_size(px(size))
                .line_height(px(size * 1.42))
                .flex_none()
                .overflow_hidden();
            if in_code {
                let content = text.trim_start();
                let color = if content.starts_with("//") || content.starts_with('#') {
                    t::pick(0x16734bff, 0x78cb91ff)
                } else if [
                    "fn ", "pub ", "struct ", "class ", "import ", "let ", "const ", "return ",
                    "for ", "use ", "def ",
                ]
                .iter()
                .any(|p| content.starts_with(p))
                {
                    t::pick(0x7b3fbbff, 0xc499ffff)
                } else {
                    t::text()
                };
                entry = entry.font_family("Consolas").text_color(color);
                if full && code {
                    entry = entry
                        .child(quiet((i + 1).to_string()).w(px(39.)).flex_none())
                        .flex()
                }
            } else if level > 0 {
                entry = entry.font_weight(FontWeight::SEMIBOLD).mt(px(6.))
            }
            content = content.child(entry.child(text));
        }
        if text.lines().nth(limit).is_some() {
            content = content.child(quiet("预览已截断，在原应用中打开可查看全文"))
        }
        content
    }
    fn preview_body(&self, full: bool, cx: &mut Cx) -> Div {
        let data = &self.inspector;
        let Some(item) = &data.source else {
            return empty(Icon::Inspector, "预览", "选择一个项目以查看详细信息");
        };
        let scroll = data.scroll.clone();
        let mut body = column()
            .flex_none()
            .w_full()
            .items_center()
            .gap(px(10.))
            .p(px(if full { 6. } else { 14. }));
        if data.busy && data.preview.image.is_none() {
            body = body.child(quiet("正在读取…"))
        }
        if !data.preview.text.is_empty() {
            body = body.child(self.reading(item, full))
        } else if let Some(image) = &data.preview.image {
            let max_w = (self.window_size.0 - 142.).min(976.);
            let max_h = (self.window_size.1 - 230.).min(610.);
            let factor = 1. + data.zoom as f32 * 0.175;
            let fit = full && !data.info;
            let mut card = row()
                .justify_center()
                .flex_none()
                .overflow_hidden()
                .rounded(px(9.))
                .h(px(if fit { max_h * factor } else { 176. }))
                .w_full();
            if fit {
                card = card.w(px(max_w * factor))
            }
            body = body.child(
                card.child(
                    img(image.clone())
                        .object_fit(ObjectFit::Contain)
                        .size_full(),
                ),
            );
        } else if !full || data.preview.contents.is_empty() {
            body = body.child(self.fallback_icon(item, if full { 94. } else { 72. }))
        }
        if data.info || !full {
            body = body
                .child(heading(item.name.clone()).max_w_full())
                .child(quiet(item.display_kind()));
            let mut info = column()
                .w_full()
                .gap(px(8.))
                .mt(px(3.))
                .px(px(3.))
                .flex_none();
            let mut rows = Vec::new();
            if !item.is_folder() {
                rows.push((
                    "大小".to_owned(),
                    format!("{}  ({})", bytes(item.size), item.size),
                ))
            }
            if item.modified != 0 {
                rows.push(("修改时间".into(), at(item.modified, "%Y/%m/%d %H:%M")))
            }
            if item.created != 0 {
                rows.push(("创建时间".into(), at(item.created, "%Y/%m/%d %H:%M")))
            }
            if let Some(cloud) = item.cloud() {
                rows.push(("云端".into(), cloud.into()))
            }
            if let Some(bin) = self.pane().table.focused().and_then(|e| e.bin.as_ref()) {
                rows.push(("原位置".into(), bin.original_parent.display().to_string()))
            } else if let Some(dir) = item.path.parent() {
                rows.push(("位置".into(), dir.display().to_string()))
            }
            rows.extend(data.preview.details.clone());
            if let Some((n, b)) = data.folder_total {
                rows.push(("内容".into(), format!("{n} 个文件  ·  {}", bytes(b))))
            }
            for (key, value) in rows {
                info = info.child(
                    row()
                        .w_full()
                        .items_start()
                        .gap(px(6.))
                        .child(quiet(key).w(px(55.)).flex_none())
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .text_size(px(12.))
                                .overflow_hidden()
                                .child(value),
                        ),
                )
            }
            body = body.child(rule()).child(info);
            if item.is_folder()
                && !self.pane().place().virtual_files()
                && data.folder_total.is_none()
            {
                body = body.child(
                    Button::new("size", "计算大小")
                        .disabled(data.busy)
                        .on_click(cx.listener(|s, _, _, cx| s.count_folder(cx))),
                )
            }
            if data.preview.link.is_some() {
                body = body.child(
                    Button::new("link", "显示原项目")
                        .on_click(cx.listener(|s, _, w, cx| s.perform(Act::ShowLink, w, cx))),
                )
            }
        }
        if !data.preview.contents.is_empty() {
            let mut entries = column().w_full().flex_none().gap(px(4.)).mt(px(4.));
            for (n, folder, len) in &data.preview.contents {
                entries = entries.child(
                    row()
                        .w_full()
                        .h(px(24.))
                        .gap(px(8.))
                        .px(px(5.))
                        .child(mark(
                            if *folder { Icon::Folder } else { Icon::FtDoc },
                            15.,
                            t::signal(),
                        ))
                        .child(label(n.clone()).text_size(px(12.)).flex_1())
                        .when(!folder, |d| d.child(quiet(bytes(*len)))),
                )
            }
            body = body.child(entries)
        }
        if !data.preview.note.is_empty() {
            body = body.child(
                div()
                    .text_color(t::text_muted())
                    .text_size(px(12.))
                    .child(data.preview.note.clone()),
            )
        }
        column()
            .relative()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .overflow_hidden()
            .child(
                div()
                    .id("preview-scroll")
                    .size_full()
                    .overflow_scroll()
                    .track_scroll(&scroll)
                    .child(body),
            )
            .child(scrollbar(scroll, data.thumb.clone()))
    }
    fn page_bar(&self, cx: &mut Cx) -> Div {
        let d = &self.inspector;
        let prev = &d.preview;
        let mut bar = row().gap(px(4.)).justify_center().flex_none();
        if prev.pages > 1 {
            bar = bar
                .child(
                    action("pdf-back", "上一页", Icon::ChevronLeft, false)
                        .on_click(cx.listener(|s, _, _, cx| s.pdf_move(-1, cx))),
                )
                .child(quiet(format!("{} / {}", prev.page + 1, prev.pages)))
                .child(
                    action("pdf-next", "下一页", Icon::ChevronRight, false)
                        .on_click(cx.listener(|s, _, _, cx| s.pdf_move(1, cx))),
                );
        }
        if !prev.text.is_empty() {
            bar = bar.child(
                action("copy-preview", "复制文字", Icon::Copy, false)
                    .on_click(cx.listener(|s, _, _, cx| s.copy_preview(cx))),
            )
        }
        bar
    }
    pub(super) fn inspector_pane(&self, width: f32, cx: &mut Cx) -> Div {
        column()
            .w(px(width))
            .flex_none()
            .h_full()
            .bg(paper())
            .pb(px(8.))
            .child(
                row()
                    .h(px(42.))
                    .px(px(14.))
                    .flex_none()
                    .child(heading("预览"))
                    .child(space())
                    .child(
                        action("hide-inspector", "隐藏预览", Icon::Close, false).on_click(
                            cx.listener(|s, _, w, cx| {
                                if s.pane().layout.view == View::Columns {
                                    s.perform(Act::View(View::Details), w, cx)
                                }
                                s.prefs.preview = false;
                                s.ensure_preview(cx);
                                s.save(cx)
                            }),
                        ),
                    ),
            )
            .child(self.preview_body(false, cx))
            .child(self.page_bar(cx))
    }
    pub(super) fn info_panel(&self, cx: &mut Cx) -> Div {
        let data = &self.inspector;
        let title = data
            .source
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "简介".into());
        let mut panel = self.sheet(
            &title,
            if data.quick { 1050. } else { 480. },
            if data.quick { 795. } else { 650. },
            cx,
        );
        let media = data.quick
            && data
                .source
                .as_ref()
                .is_some_and(|f| matches!(f.kind, Kind::Video | Kind::Audio));
        panel = panel.child(self.preview_body(data.quick, cx)).child(rule());
        if media {
            return panel.child(self.player_bar(cx));
        }
        let mut bar = row()
            .flex_none()
            .gap(px(8.))
            .child(self.page_bar(cx))
            .child(space());
        if data.quick {
            bar = bar
                .child(quiet(format!("{}%", 100 + data.zoom * 15)))
                .child(
                    Button::new("zoom-less", "−")
                        .on_click(cx.listener(|s, _, _, cx| s.zoom_preview(-1, cx))),
                )
                .child(
                    Button::new("zoom-more", "＋")
                        .on_click(cx.listener(|s, _, _, cx| s.zoom_preview(1, cx))),
                )
        }
        if !self.pane().place().virtual_files() {
            bar = bar.child(
                Button::new(
                    "open-default",
                    if data.quick {
                        "打开"
                    } else {
                        "Windows 属性…"
                    },
                )
                .on_click(cx.listener(|s, _, w, cx| {
                    let quick = s.inspector.quick;
                    s.dismiss(w, cx);
                    s.perform(if quick { Act::Open } else { Act::Properties }, w, cx)
                })),
            )
        }
        panel.child(bar)
    }
}
