use super::*;
use crate::{
    backgrounds::{self, Selection},
    widgets::{KINDS, Style},
};

#[cfg(test)]
thread_local! {
    pub(crate) static WIDGETS_SETTINGS:Cell<Option<Point<Pixels>>> = const{Cell::new(None)};
}

impl Desktop {
    fn choose_background(&mut self, cx: &mut Context<Self>) {
        if self.wallpaper_load.picking {
            return;
        }
        self.wallpaper_load.picking = true;
        let dialog = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("选择墙纸".into()),
        });
        cx.spawn(async move |weak, cx| {
            let paths = dialog.await;
            let _ = weak.update(cx, |d, cx| {
                d.wallpaper_load.picking = false;
                match paths {
                    Ok(Ok(Some(p))) => d.import_photos(p, cx),
                    Ok(Ok(None)) => {}
                    _ => {
                        d.report("无法打开文件选择窗口");
                        d.refresh_feedback(cx)
                    }
                }
            });
        })
        .detach();
    }
    fn import_photos(&mut self, paths: Vec<std::path::PathBuf>, cx: &mut Context<Self>) {
        if paths.is_empty() {
            return;
        }
        if paths.len() > backgrounds::LIMIT {
            self.report(format!("每次最多选择 {} 张图片", backgrounds::LIMIT));
            self.refresh_feedback(cx);
            return;
        }
        let Some(names) = paths
            .iter()
            .map(|p| p.to_str().filter(|_| p.is_absolute()).map(String::from))
            .collect::<Option<Vec<_>>>()
        else {
            self.report("请选择本地图片文件");
            self.refresh_feedback(cx);
            return;
        };
        self.select_background(Selection::New(names), cx);
    }
    fn paper_intro(&self, cx: &Context<Self>) -> Stateful<Div> {
        let count = self.layout.album.photos.len();
        let note = if self.wallpaper_load.busy {
            "正在载入…".into()
        } else if self.layout.wallpaper.is_some() && !self.wallpaper_load.custom {
            "原图不可用，暂时跟随系统".into()
        } else if count > 1 {
            format!("{count} 张照片 · 填充屏幕")
        } else if !self.wallpaper_load.custom {
            "保留每块屏幕的实时背景".into()
        } else {
            "应用到所有显示器".into()
        };
        let preview = div()
            .relative()
            .w(px(162.))
            .h(px(98.))
            .rounded(px(12.))
            .overflow_hidden()
            .border_1()
            .border_color(theme::line())
            .shadow_sm()
            .flex_none()
            .child(
                img(self.wallpaper.clone())
                    .absolute()
                    .inset_0()
                    .size_full()
                    .rounded(px(12.))
                    .object_fit(ObjectFit::Cover),
            )
            .child(
                div()
                    .absolute()
                    .top(px(5.))
                    .left(relative(0.39))
                    .w(relative(0.22))
                    .h(px(4.))
                    .rounded_full()
                    .bg(rgb(0x0a0b0e)),
            )
            .child(
                div()
                    .absolute()
                    .bottom(px(5.))
                    .left(relative(0.27))
                    .w(relative(0.46))
                    .h(px(10.))
                    .rounded_full()
                    .bg(rgba(0xffffff56))
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(2.))
                    .children(
                        [
                            0x2b9afb, 0xeaedf5, 0xff7479, 0x43d781, 0x4786ea, 0xf4c858, 0xe3e8ee,
                            0xb3c0d9,
                        ]
                        .map(|c| div().size(px(6.)).rounded(px(2.)).bg(rgb(c))),
                    ),
            );
        div()
            .id("background-target")
            .flex_none()
            .flex()
            .items_center()
            .gap(px(19.))
            .py(px(6.))
            .rounded(px(13.))
            .on_drag_move::<ExternalPaths>(|e, _, _| {
                let copy = gpui_windows::DropEffect::Copy;
                gpui_windows::set_drop_effect(
                    (e.bounds.contains(&e.event.position) && gpui_windows::drop_allows(copy))
                        .then_some(copy),
                );
            })
            .on_drop(cx.listener(|d, p: &ExternalPaths, _, cx| {
                if gpui_windows::drop_allows(gpui_windows::DropEffect::Copy) {
                    cx.stop_propagation();
                    d.import_photos(p.0.to_vec(), cx);
                }
            }))
            .drag_over::<ExternalPaths>(|s, _, _, _| s.bg(theme::signal_wash()))
            .child(preview)
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(5.))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(backgrounds::title(self.layout.wallpaper.as_deref())),
                    )
                    .child(sub(note).truncate())
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .items_center()
                            .pt(px(6.))
                            .gap(px(6.))
                            .child(
                                Button::new("photo-choose", "选择图片…")
                                    .on_click(cx.listener(|d, _, _, cx| d.choose_background(cx))),
                            )
                            .when(self.layout.wallpaper.is_some(), |r| {
                                r.child(cmd("跟随系统", Action::Wallpaper(None), cx))
                            })
                            .when(count > 1, |r| {
                                r.child(Button::new("photo-next", "下一张").on_click(cx.listener(
                                    |d, _, _, cx| d.select_background(d.layout.next_photo(), cx),
                                )))
                            }),
                    ),
            )
    }
    fn color_row(&self, cx: &Context<Self>) -> Div {
        let current = self
            .layout
            .wallpaper
            .as_deref()
            .and_then(backgrounds::parse_color);
        div()
            .flex()
            .items_center()
            .flex_wrap()
            .gap(px(8.))
            .children(backgrounds::COLORS.map(|(name, color)| {
                div()
                    .id(("paper-color", color as usize))
                    .size(px(30.))
                    .cursor_pointer()
                    .rounded_full()
                    .border_2()
                    .border_color(if current == Some(color) {
                        theme::signal()
                    } else {
                        rgba(0)
                    })
                    .p(px(2.))
                    .hover(|s| s.border_color(theme::signal_line()))
                    .child(
                        div()
                            .size_full()
                            .bg(rgb(color))
                            .rounded_full()
                            .border_1()
                            .border_color(theme::line()),
                    )
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(name.into())).into())
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.load_wallpaper(Some(backgrounds::color_path(color)), cx)
                    }))
            }))
    }
    fn album_options(&self, cx: &Context<Self>) -> Div {
        let album = &self.layout.album;
        let weak = cx.weak_entity();
        let random = Switch::new("album-random", album.shuffle)
            .label("随机顺序")
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| {
                    d.layout.album.shuffle = on;
                    d.save();
                    cx.emit(Redraw::Settings)
                });
            });
        let time = div()
            .flex()
            .flex_wrap()
            .items_center()
            .rounded(px(9.))
            .gap(px(2.))
            .bg(theme::wash_strong())
            .p(px(2.))
            .children(backgrounds::SPEEDS.map(|(name, seconds)| {
                segment(
                    "photo-change",
                    seconds as usize,
                    name,
                    album.seconds == seconds,
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.layout.album.seconds = seconds;
                    d.wallpaper_load.rotated = None;
                    d.save();
                    cx.emit(Redraw::Settings)
                }))
            }));
        settings_group()
            .child(row("更换频率", time))
            .child(row("随机顺序", random))
    }
    fn widget_item(&self, kind: &'static str, name: &'static str, cx: &Context<Self>) -> Div {
        let enabled = self.layout.organizer.widgets[kind] == true;
        let wide = self.widget_wide(kind);
        let sizes = div()
            .flex()
            .items_center()
            .rounded(px(9.))
            .gap(px(2.))
            .bg(theme::wash_strong())
            .p(px(2.))
            .children([("小号", false), ("中号", true)].map(|(label, value)| {
                segment(kind, value as usize, label, wide == value).on_click(cx.listener(
                    move |d, _, _, cx| {
                        d.set_widget_width(kind, value, cx);
                    },
                ))
            }));
        let weak = cx.weak_entity();
        let check = Switch::new(SharedString::from(format!("show-widget-{kind}")), enabled)
            .label(name)
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| {
                    if (d.layout.organizer.widgets[kind] == true) != on {
                        d.toggle_widget(kind, cx);
                    }
                });
            });
        let (code, color) = match kind {
            "weather" => (Icon::Sun, 0x1486d6),
            "clock" => (Icon::Clock, 0x21232b),
            "calendar" => (Icon::Calendar, 0xec493f),
            _ => (Icon::ViewList, 0x297bed),
        };
        let label = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(
                div()
                    .size(px(24.))
                    .rounded(px(6.))
                    .bg(rgb(color))
                    .text_color(rgb(0xffffff))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(glyph(code, 16., rgb(0xffffff))),
            )
            .child(name);
        row_with_label(
            label,
            div()
                .flex()
                .items_center()
                .gap(px(16.))
                .child(sizes)
                .child(check),
        )
    }
    pub(super) fn backdrop_page(&self, body: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let weak = cx.weak_entity();
        let visible = !self.layout.experience.hide_widgets;
        let control = Switch::new("all-widgets", visible)
            .label("在桌面显示小组件")
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| {
                    d.layout.experience.hide_widgets = !on;
                    if on {
                        d.refresh_weather(false, cx)
                    }
                    d.save();
                    d.refresh_board(cx);
                    cx.emit(Redraw::Settings);
                });
            });
        let visibility = row("在桌面显示小组件", control);
        #[cfg(test)]
        let visibility = visibility.on_children_prepainted(move |r, _, _| {
            WIDGETS_SETTINGS.set(r.last().map(|b| b.center()))
        });
        let style = div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .p(px(2.))
            .rounded(px(9.))
            .bg(theme::wash_strong())
            .children(Style::CHOICES.map(|(choice, label)| {
                segment(
                    "widget-style",
                    choice as usize,
                    label,
                    choice == self.layout.experience.widget_style,
                )
                .on_click(cx.listener(move |d, _, _, cx| {
                    d.layout.experience.widget_style = choice;
                    d.save();
                    d.refresh_board(cx);
                    cx.emit(Redraw::Settings)
                }))
            }));
        body.child(self.paper_intro(cx))
            .child(sub(
                "将图片拖到上方，或多选图片以轮换墙纸。只更改 MAC Desktop 的背景。",
            ))
            .child(settings_group().child(row("纯色", self.color_row(cx))))
            .when(self.layout.album.photos.len() > 1, |d| {
                d.child(self.album_options(cx))
            })
            .child(section("小组件"))
            .child(settings_group().child(visibility).child(row("样式", style)))
            .child(sub(
                "自动样式在桌面显示全彩，使用其他应用时渐变为半透明玻璃。",
            ))
            .child(
                settings_group().children(
                    KINDS
                        .into_iter()
                        .map(|(kind, label)| self.widget_item(kind, label, cx)),
                ),
            )
    }
}
fn segment(id: &'static str, n: usize, label: &'static str, active: bool) -> Stateful<Div> {
    div()
        .id((id, n))
        .flex()
        .items_center()
        .justify_center()
        .px(px(13.))
        .min_w(px(52.))
        .h(px(25.))
        .rounded(px(7.))
        .text_size(px(12.))
        .cursor_pointer()
        .child(label)
        .when(active, |s| {
            s.bg(theme::signal())
                .text_color(theme::on_signal())
                .shadow_sm()
        })
        .when(!active, |s| s.hover(|h| h.bg(theme::wash())))
}
