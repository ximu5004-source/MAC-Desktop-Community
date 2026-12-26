use super::*;
use commands::{Act, keys};
use desktop_kit::components::{Button, Switch};
impl Browser {
    pub(super) fn switch(
        &self,
        name: &'static str,
        on: bool,
        change: impl Fn(&mut Settings, bool) + 'static,
        cx: &mut Cx,
    ) -> Div {
        let weak = cx.weak_entity();
        row()
            .h(px(42.))
            .flex_none()
            .w_full()
            .gap(px(7.))
            .child(label(name).flex_1())
            .child(
                Switch::new(name, on)
                    .label(name)
                    .key_stop()
                    .on_toggle(move |value, _, cx| {
                        let _ = weak.update(cx, |s, cx| {
                            change(&mut s.prefs, value);
                            s.refresh_theme(cx);
                            s.save(cx);
                            if matches!(
                                name,
                                "显示隐藏项目"
                                    | "显示主页上的磁盘"
                                    | "显示主页上的个人收藏"
                                    | "显示主页上的最近项目"
                            ) {
                                s.refresh(cx)
                            }
                        });
                    }),
            )
    }
    pub(super) fn group(&self, title: &str, body: Vec<Div>) -> Div {
        let mut content = column()
            .flex_none()
            .w_full()
            .px(px(14.))
            .rounded(px(12.))
            .bg(t::wash())
            .border_1()
            .border_color(t::line());
        for (i, d) in body.into_iter().enumerate() {
            if i != 0 {
                content = content.child(rule())
            }
            content = content.child(d)
        }
        column()
            .flex_none()
            .w_full()
            .gap(px(5.))
            .child(section(title.to_owned()))
            .child(content)
    }
    pub(super) fn show_config(&mut self, tab: Section, w: &mut Window, cx: &mut Cx) {
        self.popup = None;
        self.panel_scroll = Default::default();
        self.config = Some(tab);
        w.focus(&self.focus, cx);
        match tab {
            Section::Windows => self.integration_action(None, cx),
            Section::Search => self.index_action(None, cx),
            _ => {}
        }
        cx.notify()
    }
    pub(super) fn preferences(&self, active: Section, cx: &mut Cx) -> Div {
        let mut side = column().w(px(145.)).flex_none().gap(px(4.));
        for (i, (title, icon, tab)) in [
            ("通用", Icon::Settings, Section::General),
            ("外观", Icon::Sun, Section::Appearance),
            ("自定义布局", Icon::Sliders, Section::Customize),
            ("浏览", Icon::Folder, Section::Browse),
            ("键盘快捷键", Icon::Details, Section::Shortcuts),
            ("Windows 集成", Icon::External, Section::Windows),
            ("备份与还原", Icon::Download, Section::Transfer),
            ("搜索与索引", Icon::Search, Section::Search),
        ]
        .into_iter()
        .enumerate()
        {
            side = side.child(
                nav(("preferences-section", i), icon, title, tab == active)
                    .on_click(cx.listener(move |s, _, w, cx| s.show_config(tab, w, cx))),
            )
        }
        let p = &self.prefs;
        let mut main = column()
            .w_full()
            .flex_none()
            .px(px(10.))
            .gap(px(7.))
            .pb(px(16.));
        if !self.preferences_notice.is_empty() {
            main = main.child(quiet(self.preferences_notice.clone()).text_color(t::danger()))
        }
        macro_rules! setting {
            ($title:literal,$field:ident) => {
                self.switch($title, p.$field, |p, v| p.$field = v, cx)
            };
        }
        match active {
            Section::General => {
                main = main
                    .child(self.group(
                        "启动与标签页",
                        vec![
                            setting!("在已有窗口中打开文件夹", single_window),
                            setting!("启动时恢复上次的标签页", reopen),
                            setting!("标签页放在侧边栏", tabs_side),
                            setting!("双击关闭未固定标签", double_close),
                            setting!("新标签页打开个人主页", home),
                            setting!("记录最近访问的文件与文件夹", remember_recent),
                            row().h(px(43.)).child(label("浏览记录").flex_1()).child(
                                Button::new("reset-recents", "清除").on_click(cx.listener(
                                    |s, _, _, cx| {
                                        s.prefs.recent.clear();
                                        s.prefs.recent_dirs.clear();
                                        s.save(cx);
                                        s.refresh(cx)
                                    },
                                )),
                            ),
                        ],
                    ))
                    .child(self.group(
                        "个人主页",
                        vec![
                            setting!("显示主页上的个人收藏", home_bookmarks),
                            setting!("显示主页上的磁盘", home_drives),
                            setting!("显示主页上的最近项目", home_recent),
                        ],
                    ));
                if !p.workspaces.is_empty() {
                    let mut rows = vec![];
                    for (i, name) in p.workspaces.keys().enumerate() {
                        let name = name.clone();
                        rows.push(
                            row()
                                .h(px(42.))
                                .gap(px(8.))
                                .child(label(name.clone()).flex_1())
                                .child(Button::new(("remove-space", i), "移除").on_click(
                                    cx.listener(move |s, _, _, cx| {
                                        s.prefs.workspaces.remove(&name);
                                        s.save(cx)
                                    }),
                                )),
                        )
                    }
                    main = main.child(self.group("工作区", rows))
                }
            }
            Section::Appearance => {
                let mut choices = row().h(px(56.)).gap(px(5.));
                for (i, (title, dark, graphite)) in [
                    ("跟随桌面", None, false),
                    ("浅色", Some(false), false),
                    ("深色", Some(true), false),
                    ("石墨", Some(true), true),
                ]
                .into_iter()
                .enumerate()
                {
                    let on = p.look.dark == dark && p.look.graphite == graphite;
                    choices = choices.child(
                        row()
                            .id(("scheme", i))
                            .h(px(28.))
                            .rounded(px(8.))
                            .flex_1()
                            .justify_center()
                            .text_size(px(12.))
                            .cursor_pointer()
                            .when(on, |d| d.bg(t::signal()).text_color(t::on_signal()))
                            .when(!on, |d| d.bg(t::wash()).hover(|h| h.bg(t::wash_strong())))
                            .child(title)
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.prefs.look.dark = dark;
                                s.prefs.look.graphite = graphite;
                                s.refresh_theme(cx);
                                s.save(cx)
                            })),
                    );
                }
                let mut color = row()
                    .h(px(50.))
                    .gap(px(10.))
                    .child(label("强调色").flex_1());
                for (i, rgb_value) in [
                    None,
                    Some(0x0878ec),
                    Some(0x8056dc),
                    Some(0xce3874),
                    Some(0xd44332),
                    Some(0xc47714),
                    Some(0x19895a),
                ]
                .into_iter()
                .enumerate()
                {
                    color = color.child(
                        row()
                            .id(("accent", i))
                            .size(px(20.))
                            .rounded_full()
                            .justify_center()
                            .bg(rgb(rgb_value.unwrap_or(0x8490ab)))
                            .cursor_pointer()
                            .when(p.look.accent == rgb_value, |d| {
                                d.child(mark(Icon::Check, 13., rgb(0xffffff)))
                            })
                            .tooltip(show_tip(if i == 0 {
                                "跟随桌面"
                            } else {
                                "使用此颜色"
                            }))
                            .on_click(cx.listener(move |s, _, _, cx| {
                                s.prefs.look.accent = rgb_value;
                                s.save(cx);
                                s.refresh_theme(cx)
                            })),
                    );
                }
                main = main
                    .child(self.group(
                        "窗口外观",
                        vec![
                            choices,
                            color,
                            self.switch("减少透明度", p.look.opaque, |p, v| p.look.opaque = v, cx),
                        ],
                    ))
                    .child(self.group(
                        "布局",
                        vec![
                            setting!("显示侧边栏", sidebar),
                            setting!("显示状态栏", show_status),
                            setting!("默认显示预览栏", preview),
                        ],
                    ));
            }
            Section::Browse => {
                let mut choices = row()
                    .h(px(44.))
                    .gap(px(7.))
                    .child(label("默认视图").flex_1());
                for view in View::ALL {
                    choices = choices.child(
                        action(
                            ("preferred-view", view as usize),
                            view.label(),
                            view.icon(),
                            view == p.default.view,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.prefs.default.view = view;
                            s.save(cx)
                        })),
                    )
                }
                main = main
                    .child(self.group(
                        "文件和文件夹",
                        vec![
                            choices,
                            setting!("为照片较多的文件夹自动选用图标视图", auto_icons),
                            setting!("显示文件扩展名", extensions),
                            setting!("显示文件缩略图", thumbnails),
                            setting!("显示隐藏项目", hidden),
                            setting!("按 KB 显示大小", show_kb),
                        ],
                    ))
                    .child(self.group(
                        "操作",
                        vec![
                            setting!("单击打开项目", single_click),
                            setting!("在文件窗口中浏览压缩包", open_archives),
                            setting!("移到回收站前确认", confirm_trash),
                            setting!("复制后逐字节校验文件内容", verify_copy),
                        ],
                    ))
                    .child(
                        row()
                            .h(px(40.))
                            .gap(px(10.))
                            .child(quiet("记住各文件夹的视图与排序"))
                            .child(space())
                            .child(Button::new("restore-view", "重置此文件夹").on_click(
                                cx.listener(|s, _, w, cx| s.perform(Act::ClearView, w, cx)),
                            )),
                    );
            }
            Section::Shortcuts => {
                let mut rows = Vec::new();
                for (id, key, _) in keys() {
                    let code = p.shortcuts.get(id).map(String::as_str).unwrap_or(key);
                    rows.push(
                        row()
                            .h(px(38.))
                            .flex_none()
                            .child(label(id).flex_1())
                            .when_some(commands::binding_warning(code), |d, message| {
                                d.child(quiet(message).text_color(t::danger()).mr(px(9.)))
                            })
                            .child(
                                Button::new(
                                    id,
                                    if code.is_empty() {
                                        "添加".to_string()
                                    } else {
                                        code.to_string()
                                    },
                                )
                                .on_click(cx.listener(
                                    move |s, _, w, cx| s.ask(Prompt::Shortcut(id.into()), w, cx),
                                )),
                            ),
                    );
                }
                main = main
                    .child(
                        row()
                            .h(px(37.))
                            .child(quiet("只在文件窗口内生效"))
                            .child(space())
                            .child(Button::new("reset-keys", "恢复默认").on_click(cx.listener(
                                |s, _, _, cx| {
                                    s.prefs.shortcuts.clear();
                                    s.save(cx)
                                },
                            ))),
                    )
                    .child(self.group("快捷键", rows))
            }
            Section::Customize => main = main.child(self.customize(cx)),
            Section::Windows => main = main.child(self.integration_panel(cx)),
            Section::Transfer => main = main.child(self.transfer_panel(cx)),
            Section::Search => {
                main = main.child(self.index_preferences(cx));
                let mut rows = Vec::new();
                for (title, sample) in [
                    ("文件名", "合同 *.pdf"),
                    ("精确短语", "\"会议 摘要\""),
                    ("只找文件夹", "folder:海报"),
                    ("按种类", "type:image,video"),
                    ("文件后缀", "ext:pdf,docx"),
                    ("范围", "size:1MB..10MB"),
                    ("修改日期", "dm:本周"),
                    ("正文", "内容:\"外观设计\""),
                    ("组合条件", "type:document dm:今天"),
                ] {
                    rows.push(
                        row()
                            .flex_none()
                            .h(px(43.))
                            .child(label(title).flex_1())
                            .child(quiet(sample).font_family("Consolas")),
                    )
                }
                main=main.child(self.group("组合搜索条件",rows)).child(div().text_size(px(12.)).text_color(t::text_muted()).child("用空格连接多个条件。正文搜索支持文本、PDF、Office 文档与 OpenDocument 文件。仅联机项目不会触发自动下载。"));
            }
        }
        let body = column()
            .flex_1()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .id("preferences-scroll")
                    .overflow_y_scroll()
                    .track_scroll(&self.panel_scroll)
                    .size_full()
                    .child(main),
            )
            .child(scrollbar(
                self.panel_scroll.clone(),
                self.panel_thumb.clone(),
            ));
        self.sheet("文件设置", 748., 568., cx).child(
            row()
                .flex_1()
                .min_h_0()
                .w_full()
                .gap(px(10.))
                .items_start()
                .child(side)
                .child(body.h_full()),
        )
    }
}
