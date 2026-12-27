use super::*;

fn symbol(id: &'static str, icon: Icon) -> Stateful<Div> {
    div()
        .id(id)
        .size(px(28.))
        .flex_none()
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .bg(theme::wash())
        .hover(|d| d.bg(theme::wash_strong()))
        .cursor_pointer()
        .child(glyph(icon, 15., theme::text()))
}

pub(super) fn file_mark(name: &str) -> (Icon, Rgba) {
    let ext = Path::new(name)
        .extension()
        .and_then(|v| v.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match ext.as_str() {
        "pdf" => (Icon::FtDoc, theme::pick(0xe34542ff, 0xff655cff)),
        "wav" | "mp3" | "flac" | "m4a" => (Icon::KfMusic, theme::pick(0xf94273ff, 0xff6792ff)),
        "jpg" | "jpeg" | "png" | "bmp" | "webp" | "gif" | "heic" => {
            (Icon::Image, theme::pick(0x0a935aff, 0x41cf8aff))
        }
        "zip" | "rar" | "7z" | "tar" => (Icon::Package, theme::pick(0xb66e07ff, 0xfcb14fff)),
        "mp4" | "mov" | "avi" | "mkv" => (Icon::Film, theme::pick(0x7361e8ff, 0xab97ffff)),
        "docx" | "doc" | "rtf" | "txt" | "md" => (Icon::FtText, theme::signal()),
        _ => (Icon::FtDoc, theme::text_muted()),
    }
}

fn tip(text: &'static str) -> impl Fn(&mut Window, &mut App) -> AnyView {
    move |_, cx| cx.new(|_| glass::Tip(text.into())).into()
}

impl Viewer {
    pub(super) fn folder_picture(&self, path: &Path, cx: &App) -> Picture {
        self.owner.upgrade().map_or_else(
            || art::folder::image(0),
            |d| d.read(cx).layout.folder_image(&path.to_string_lossy()),
        )
    }

    fn body(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        if self.sheet.is_some() {
            return self.sheet_view(w, cx);
        }
        let centered = || {
            div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(14.))
                .text_color(theme::text_muted())
        };
        let Some(p) = &self.preview else {
            return centered().child("正在读取…").into_any_element();
        };
        match &p.content {
            Content::Info(msg) => centered()
                .child(glyph(Icon::Info, 48., theme::text_muted()))
                .child(*msg)
                .into_any_element(),
            Content::Image(_) => self.canvas(w.viewport_size(), cx),
            Content::Text(text) => div()
                .id(("preview-text", self.epoch))
                .size_full()
                .overflow_y_scroll()
                .px(px(24.))
                .py(px(18.))
                .font_family("Cascadia Mono")
                .text_size(px(14.))
                .line_height(px(22.))
                .child(text.clone())
                .into_any_element(),
            Content::Folder(items) if items.is_empty() => centered()
                .child(
                    img(self.folder_picture(&self.files[self.index], cx))
                        .size(px(96.))
                        .object_fit(ObjectFit::Contain),
                )
                .child("没有可显示的项目")
                .into_any_element(),
            Content::Folder(items) => {
                let mut list = div()
                    .id(("preview-folder", self.epoch))
                    .size_full()
                    .overflow_y_scroll()
                    .px(px(16.))
                    .py(px(10.))
                    .child(
                        div()
                            .h(px(86.))
                            .w_full()
                            .flex()
                            .items_center()
                            .gap(px(16.))
                            .px(px(10.))
                            .child(
                                img(self.folder_picture(&self.files[self.index], cx))
                                    .size(px(70.))
                                    .object_fit(ObjectFit::Contain),
                            )
                            .child(
                                div()
                                    .min_w_0()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .gap(px(4.))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(18.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(
                                                self.files[self.index]
                                                    .file_name()
                                                    .unwrap_or_default()
                                                    .to_string_lossy()
                                                    .into_owned(),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .text_size(px(12.))
                                            .text_color(theme::text_muted())
                                            .child(p.detail.clone()),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .px(px(11.))
                            .h(px(29.))
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("名称")
                            .child("大小"),
                    );
                for (i, f) in items.iter().enumerate() {
                    let icon = if f.folder {
                        img(self.folder_picture(&self.files[self.index].join(&f.name), cx))
                            .size(px(24.))
                            .object_fit(ObjectFit::Contain)
                            .into_any_element()
                    } else {
                        let (mark, color) = file_mark(&f.name);
                        glyph(mark, 18., color).into_any_element()
                    };
                    list = list.child(
                        div()
                            .w_full()
                            .h(px(36.))
                            .rounded(px(8.))
                            .flex()
                            .items_center()
                            .px(px(10.))
                            .gap(px(10.))
                            .when(i % 2 == 0, |d| d.bg(theme::wash()))
                            .child(
                                div()
                                    .size(px(24.))
                                    .flex_none()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon),
                            )
                            .child(div().flex_1().min_w_0().truncate().child(f.name.clone()))
                            .child(
                                div()
                                    .flex_none()
                                    .text_color(theme::text_muted())
                                    .text_size(px(12.))
                                    .child(f.size.clone()),
                            ),
                    );
                }
                list.into_any_element()
            }
        }
    }
}

impl Render for Viewer {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let radius = glass::window_radius(w);
        self.corners
            .sync(w, WindowBackgroundAppearance::Transparent, radius);
        glass::begin(w, None, cx);
        let t = motion::enter("quicklook-window", 175, w, cx);
        let t = motion::curve(t, 0.2, 0.76, 0.23, 1.);
        let in_sheet = self.sheet.is_some();
        let at = self.sheet.as_ref().map_or(self.index, |s| s.picked);
        let path = &self.files[at];
        let name = path
            .file_name()
            .unwrap_or(path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let mut header = div()
            .h(px(52.))
            .w_full()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .child(
                symbol("close-quick-look", Icon::Close)
                    .on_click(cx.listener(|_, _, w, _| w.remove_window())),
            );
        if self.files.len() > 1 {
            header = header
                .child(symbol("previous", Icon::ChevronLeft).on_click(cx.listener(
                    |s, _, _, cx| {
                        if s.sheet.is_some() {
                            s.step_sheet(-1, cx)
                        } else {
                            s.next(false, cx)
                        }
                    },
                )))
                .child(
                    div()
                        .text_size(px(12.))
                        .text_color(theme::text_muted())
                        .child(format!("{} / {}", at + 1, self.files.len())),
                )
                .child(
                    symbol("next", Icon::ChevronRight).on_click(cx.listener(|s, _, _, cx| {
                        if s.sheet.is_some() {
                            s.step_sheet(1, cx)
                        } else {
                            s.next(true, cx)
                        }
                    })),
                )
                .child(
                    symbol("quick-sheet", Icon::ViewGrid)
                        .tooltip(tip("索引表  Ctrl + Enter"))
                        .when(in_sheet, |d| d.bg(theme::signal().opacity(0.34)))
                        .on_click(cx.listener(|s, _, _, cx| s.toggle_sheet(cx))),
                );
        }
        header = header
            .child(
                div()
                    .min_w_0()
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name),
                    ),
            )
            .child(
                Button::new("quick-look-open", if in_sheet { "查看" } else { "打开" }).on_click(
                    cx.listener(|s, _, w, cx| {
                        if s.sheet.is_some() {
                            s.toggle_sheet(cx)
                        } else {
                            s.open(w, cx)
                        }
                    }),
                ),
            );
        let mut footer = div()
            .h(px(42.))
            .flex_none()
            .w_full()
            .px(px(18.))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(12.))
            .text_color(theme::text_muted())
            .child(
                div().flex_1().min_w_0().truncate().child(
                    if in_sheet {format!("已选择 {} 项",self.files.len())} else if matches!(self.preview.as_ref().map(|p|&p.content),Some(Content::Folder(items)) if !items.is_empty()) {
                        path.parent().unwrap_or(path).to_string_lossy().into_owned()
                    } else {
                        self.preview
                            .as_ref()
                            .map_or_else(String::new, |p| p.detail.clone())
                    },
                ),
            );
        if in_sheet {
            let step = Self::sheet_step(w.viewport_size());
            if self.files.len() > step as usize {
                footer = footer
                    .child(
                        symbol("sheet-prev", Icon::ChevronLeft)
                            .on_click(cx.listener(move |v, _, _, cx| v.step_sheet(-step, cx))),
                    )
                    .child(format!(
                        "{} / {}",
                        at / step as usize + 1,
                        self.files.len().div_ceil(step as usize)
                    ))
                    .child(
                        symbol("sheet-next", Icon::ChevronRight)
                            .on_click(cx.listener(move |v, _, _, cx| v.step_sheet(step, cx))),
                    );
            }
        } else if self.image().is_some() {
            footer = footer
                .child(
                    symbol("look-rotate", Icon::Refresh)
                        .tooltip(tip("向左旋转预览，按住 Alt 向右旋转"))
                        .on_click(
                            cx.listener(|s, e: &ClickEvent, _, cx| s.rotate(e.modifiers().alt, cx)),
                        ),
                )
                .child(
                    symbol("look-minus", Icon::WinMin)
                        .tooltip(tip("缩小  Ctrl + −"))
                        .on_click(cx.listener(|s, _, w, cx| s.zoom(0.8, None, w, cx))),
                )
                .child(
                    div()
                        .id("look-fit")
                        .h(px(26.))
                        .min_w(px(52.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .rounded_full()
                        .bg(theme::wash())
                        .hover(|d| d.bg(theme::wash_strong()))
                        .cursor_pointer()
                        .child(if (self.lens.scale - 1.).abs() < 0.005 {
                            "适合".into()
                        } else {
                            format!("{:.0}%", self.lens.scale * 100.)
                        })
                        .tooltip(tip("适合窗口  Ctrl + 0"))
                        .on_click(cx.listener(|s, _, w, cx| s.zoom(0., None, w, cx))),
                )
                .child(
                    symbol("look-plus", Icon::Plus)
                        .tooltip(tip("放大  Ctrl + +"))
                        .on_click(cx.listener(|s, _, w, cx| s.zoom(1.25, None, w, cx))),
                );
        }
        if !in_sheet && self.pages > 1 {
            footer = footer
                .child(
                    symbol("prev-page", Icon::ChevronLeft)
                        .on_click(cx.listener(|s, _, _, cx| s.turn(false, cx))),
                )
                .child(
                    div()
                        .flex_none()
                        .child(format!("{} / {}", self.page + 1, self.pages)),
                )
                .child(
                    symbol("next-page", Icon::ChevronRight)
                        .on_click(cx.listener(|s, _, _, cx| s.turn(true, cx))),
                );
        }
        glass::window_surface(radius, w.is_window_active())
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::key))
            .relative()
            .size_full()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .text_color(theme::text())
            .opacity(0.54 + 0.46 * t)
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .top(px(10. * (1. - t)))
                    .flex()
                    .flex_col()
                    .child(header)
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .mx(px(10.))
                            .rounded(px(12.))
                            .overflow_hidden()
                            .bg(theme::pick(0xfdfdfeff, 0x1d1e21ff))
                            .child(self.body(w, cx)),
                    )
                    .child(footer),
            )
            .child(glass::window_rim(radius, w.is_window_active()))
            .child(glass::finish())
    }
}
