use super::*;

pub(super) fn captions(title: impl Into<SharedString>, note: impl Into<SharedString>) -> Div {
    div()
        .min_w_0()
        .flex_1()
        .flex()
        .flex_col()
        .gap(px(2.))
        .child(div().truncate().child(title.into()))
        .child(sub(note).truncate())
}

pub(super) fn status(label: impl Into<SharedString>, color: Rgba) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(6.))
        .px(px(9.))
        .py(px(4.))
        .rounded_full()
        .bg(theme::wash())
        .child(div().size(px(7.)).rounded_full().bg(color))
        .child(div().text_size(px(12.)).child(label.into()))
}

pub(super) fn empty_state(icon: Icon, label: impl Into<SharedString>) -> Div {
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(10.))
        .p(px(21.))
        .child(glyph(icon, 21., theme::text_muted()))
        .child(sub(label))
}

pub(super) fn meter(fraction: f32, color: Rgba) -> Div {
    div()
        .w_full()
        .h(px(7.))
        .rounded_full()
        .overflow_hidden()
        .bg(theme::wash_strong())
        .child(
            div()
                .h_full()
                .rounded_full()
                .w(relative(fraction.clamp(0., 1.)))
                .bg(color),
        )
}

fn usage(free: u64, total: u64) -> Option<(f32, String)> {
    if total == 0 {
        return None;
    }
    let used = total.saturating_sub(free);
    let fraction = (used as f64 / total as f64) as f32;
    Some((
        fraction,
        format!(
            "{:.1} GB 可用，共 {:.1} GB",
            free.min(total) as f64 / 1073741824.,
            total as f64 / 1073741824.
        ),
    ))
}

#[::core::prelude::v1::test]
fn capacity_accounts_for_reserved_and_missing_space() {
    assert_eq!(usage(4, 8).unwrap().0, 0.5);
    assert_eq!(usage(0, 8).unwrap().0, 1.);
    assert_eq!(usage(10, 8).unwrap().0, 0.);
    assert!(usage(0, 0).is_none());
}

fn capacity(title: &str, free: u64, total: u64, disk: bool) -> Div {
    let mut card = div().min_w_0().flex_1().flex().flex_col().gap(px(8.));
    let Some((fraction, caption)) = usage(free, total) else {
        return card.child(captions(title.to_owned(), "容量不可用"));
    };
    let color = if disk && fraction >= 0.9 {
        rgb(0xf38632)
    } else {
        theme::signal()
    };
    card = card.child(
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .truncate()
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(title.to_owned()),
            )
            .child(sub(caption))
            .child(
                div()
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(format!("已用 {:.0}%", fraction * 100.)),
            ),
    );
    card.child(meter(fraction, color))
}

pub(super) fn quick_link(
    id: &'static str,
    label: &'static str,
    icon: Icon,
    color: u32,
    action: Action,
    cx: &Context<Desktop>,
) -> AnyElement {
    settings_group()
        .id(id)
        .flex_row()
        .flex_1()
        .min_w_0()
        .h(px(58.))
        .px(px(11.))
        .gap(px(9.))
        .items_center()
        .cursor_pointer()
        .hover(|s| {
            s.border_color(theme::signal_line())
                .bg(theme::signal_wash())
        })
        .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
        .child(tile(icon, 29., color))
        .child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_size(px(13.))
                .child(label),
        )
        .child(glyph(Icon::ChevronRight, 13., theme::text_muted()))
        .into_any_element()
}

fn mock_window(dark: bool) -> Div {
    let (paper, sidebar, ink, muted) = if dark {
        (0x27292f, 0x3b3d45, 0xe3e5ef, 0x585a63)
    } else {
        (0xfefefe, 0xe8eaf2, 0x353842, 0xd7dce4)
    };
    div()
        .w(px(97.))
        .h(px(56.))
        .rounded(px(6.))
        .overflow_hidden()
        .flex()
        .bg(rgb(paper))
        .shadow_md()
        .child(
            div()
                .w(px(31.))
                .bg(rgb(sidebar))
                .p(px(4.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(
                    div().flex().gap(px(2.)).children(
                        [0xff6258, 0xffbd36, 0x30c64c]
                            .map(|c| div().size(px(4.)).rounded_full().bg(rgb(c))),
                    ),
                )
                .child(div().h(px(6.)).rounded(px(2.)).bg(theme::signal()))
                .children(
                    [21., 16., 20.]
                        .map(|size| div().rounded_full().h(px(3.)).w(px(size)).bg(rgb(muted))),
                ),
        )
        .child(
            div()
                .flex_1()
                .p(px(7.))
                .flex()
                .flex_col()
                .gap(px(6.))
                .child(div().w(px(23.)).h(px(4.)).rounded_full().bg(rgb(ink)))
                .children(
                    [51., 42., 49., 32.]
                        .map(|size| div().rounded_full().h(px(3.)).w(px(size)).bg(rgb(muted))),
                ),
        )
}

fn appearance_sample(choice: Option<bool>) -> Div {
    let mut sample = div()
        .relative()
        .w(px(97.))
        .h(px(56.))
        .child(mock_window(choice.unwrap_or(false)));
    if choice.is_none() {
        sample = sample.child(
            div()
                .absolute()
                .right_0()
                .top_0()
                .h_full()
                .w(px(48.))
                .overflow_hidden()
                .child(div().absolute().right_0().top_0().child(mock_window(true))),
        );
    }
    sample
}

fn desktop_sample(mac_mode: bool) -> Div {
    let mut sample = div().relative().size_full().child(
        div()
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .h(px(7.))
            .bg(rgba(0x141821a6))
            .flex()
            .justify_center()
            .child(div().w(px(33.)).h(px(6.)).rounded_full().bg(rgb(0x101012))),
    );
    for (i, count) in if mac_mode { [4, 3] } else { [6, 4] }
        .into_iter()
        .enumerate()
    {
        let mut cluster = div()
            .absolute()
            .top(px(12.))
            .right(px(9. + i as f32 * if mac_mode { 16. } else { 70. }))
            .flex()
            .gap(px(5.))
            .when(mac_mode, |v| v.flex_col())
            .when(!mac_mode, |v| {
                v.w(px(64.))
                    .h(px(49.))
                    .rounded(px(6.))
                    .p(px(5.))
                    .bg(rgba(0x202b4299))
                    .flex_wrap()
                    .content_start()
                    .border_1()
                    .border_color(rgba(0xffffff4a))
            });
        for j in 0..count {
            cluster = cluster.child(
                div()
                    .size(px(9.))
                    .rounded(px(2.))
                    .bg(rgb([0x82ceff, 0xffffff, 0x75beff, 0xffca60][(j + i) % 4])),
            )
        }
        sample = sample.child(cluster);
    }
    sample.child(
        div()
            .absolute()
            .bottom(px(4.))
            .left_0()
            .right_0()
            .flex()
            .justify_center()
            .child(
                div()
                    .flex()
                    .gap(px(3.))
                    .rounded(px(5.))
                    .p(px(2.))
                    .bg(rgba(0xffffff8c))
                    .children(
                        [
                            0x3987ff, 0x87b7fd, 0xf87592, 0xffffff, 0x57bd7d, 0x5abcf4, 0xaaaaac,
                        ]
                        .map(|c| div().size(px(9.)).rounded(px(3.)).bg(rgb(c))),
                    ),
            ),
    )
}

impl Desktop {
    pub(super) fn segments(
        &self,
        name: &'static str,
        options: [(&'static str, u32); 4],
        current: u32,
        cx: &Context<Self>,
    ) -> Div {
        div()
            .flex()
            .flex_none()
            .gap(px(2.))
            .rounded(px(9.))
            .bg(theme::wash_strong())
            .p(px(2.))
            .children(options.map(|(label, value)| {
                let active = current == value;
                div()
                    .id((name, value as usize))
                    .flex()
                    .items_center()
                    .justify_center()
                    .w(px(51.))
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
                    .when(!active, |s| s.hover(|d| d.bg(theme::wash())))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if name == "dock-size" {
                            d.dispatch(Action::Size(value), w, cx)
                        } else {
                            d.original.island_duration = value;
                            d.layout.island_speed = Some(value);
                            d.save();
                            cx.notify()
                        }
                    }))
            }))
    }
    pub(super) fn account_link(&self, cx: &Context<Self>) -> AnyElement {
        div()
            .id("account-info")
            .flex_none()
            .flex()
            .h(px(57.))
            .px(px(7.))
            .gap(px(10.))
            .items_center()
            .rounded(px(10.))
            .hover(|d| d.bg(theme::wash()))
            .cursor_pointer()
            .on_click(cx.listener(|d, _, _, cx| {
                if d.trial.is_none() {
                    d.select_page(Page::Security, cx);
                    d.open_detail(detail::Pane::Account, cx)
                }
            }))
            .child(
                img(self.mac.clone())
                    .size(px(40.))
                    .flex_none()
                    .object_fit(ObjectFit::Cover)
                    .rounded_full(),
            )
            .child(
                captions(
                    std::env::var("USERNAME").unwrap_or_else(|_| "当前用户".into()),
                    "账户信息",
                )
                .font_weight(FontWeight::MEDIUM),
            )
            .child(glyph(Icon::ChevronRight, 13., theme::text_muted()))
            .into_any_element()
    }

    fn sample(&self, label: &'static str, selected: bool, content: Div) -> Div {
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .items_center()
            .w_full()
            .child(
                div()
                    .p(px(2.))
                    .border_2()
                    .border_color(if selected { theme::signal() } else { rgba(0) })
                    .rounded(px(13.))
                    .w_full()
                    .child(
                        div()
                            .w_full()
                            .h(px(85.))
                            .relative()
                            .rounded(px(9.))
                            .overflow_hidden()
                            .bg(theme::wash_strong())
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(
                                img(self.wallpaper.clone())
                                    .absolute()
                                    .inset_0()
                                    .size_full()
                                    .rounded(px(9.))
                                    .object_fit(ObjectFit::Cover),
                            )
                            .child(content),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(5.))
                    .text_size(px(13.))
                    .when(selected, |d| {
                        d.font_weight(FontWeight::SEMIBOLD).child(
                            div()
                                .size(px(15.))
                                .rounded_full()
                                .bg(theme::signal())
                                .flex()
                                .items_center()
                                .justify_center()
                                .child(glyph(Icon::Check, 11., theme::on_signal())),
                        )
                    })
                    .child(label),
            )
    }

    pub(super) fn layout_samples(&self, cx: &Context<Self>) -> Div {
        div().flex().flex_none().gap(px(12.)).children(
            [(false, "整理盒"), (true, "macOS 桌面")].map(|(mode, label)| {
                div()
                    .id(("layout-sample", mode as usize))
                    .flex_1()
                    .min_w_0()
                    .cursor_pointer()
                    .rounded(px(13.))
                    .pb(px(5.))
                    .hover(|d| d.bg(theme::wash()))
                    .child(self.sample(label, self.layout.mac_mode == mode, desktop_sample(mode)))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        if d.layout.mac_mode != mode {
                            d.dispatch(Action::DesktopMode(mode), w, cx)
                        }
                    }))
            }),
        )
    }

    pub(super) fn appearance_page(&self, body: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let modes = div()
            .flex()
            .flex_none()
            .gap(px(9.))
            .p(px(11.))
            .relative()
            .child(row_separator())
            .children(
                [("浅色", Some(false)), ("深色", Some(true)), ("自动", None)]
                    .into_iter()
                    .enumerate()
                    .map(|(i, (title, choice))| {
                        div()
                            .id(("appearance", i))
                            .flex_1()
                            .min_w_0()
                            .cursor_pointer()
                            .rounded(px(13.))
                            .pb(px(5.))
                            .hover(|s| s.bg(theme::wash()))
                            .child(self.sample(
                                title,
                                self.layout.dark == choice,
                                appearance_sample(choice),
                            ))
                            .on_click(cx.listener(move |d, _, _, cx| {
                                if d.layout.dark != choice {
                                    d.layout.dark = choice;
                                    sync_appearance(choice);
                                    d.save();
                                    cx.refresh_windows();
                                    cx.notify();
                                }
                            }))
                    }),
            );
        let colors = [
            (DEFAULT_ACCENT, "蓝色"),
            (0xaf52de, "紫色"),
            (0xff2d76, "粉色"),
            (0xf93532, "红色"),
            (0xfe8b10, "橙色"),
            (0xe8ae00, "黄色"),
            (0x22af54, "绿色"),
            (0x81828a, "石墨色"),
        ];
        let active = self.layout.accent.unwrap_or(DEFAULT_ACCENT);
        let swatches =
            div()
                .flex()
                .items_center()
                .gap(px(3.))
                .children(
                    colors
                        .into_iter()
                        .enumerate()
                        .map(|(index, (color, title))| {
                            let ink = theme::accent_preview(color);
                            div()
                                .id(("accent", index))
                                .size(px(29.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(theme::wash_strong()))
                                .tooltip(move |_, cx| {
                                    cx.new(|_| glass::Tip(title.to_owned())).into()
                                })
                                .child(
                                    div()
                                        .size(px(23.))
                                        .rounded_full()
                                        .bg(ink)
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .when(active == color, |s| {
                                            s.child(glyph(Icon::Check, 16., theme::on_signal()))
                                        }),
                                )
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    if color != active {
                                        d.layout.accent =
                                            (color != DEFAULT_ACCENT).then_some(color);
                                        theme::set_accent(Some(color));
                                        d.save();
                                        cx.refresh_windows();
                                        cx.notify();
                                    }
                                }))
                        }),
                );
        let selected = art::folder::index(self.layout.folder_tone);
        let folders = div()
            .flex()
            .items_center()
            .gap(px(3.))
            .children(art::folder::choices().map(|(tone, label)| {
                let pick = div()
                    .id(("desktop-folder-tone", tone as usize))
                    .relative()
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_center()
                    .size(px(34.))
                    .rounded(px(10.))
                    .border_2()
                    .border_color(if selected == tone as usize {
                        theme::signal()
                    } else {
                        rgba(0)
                    })
                    .hover(|s| s.bg(theme::wash_strong()))
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(label.to_owned())).into())
                    .child(picture(art::folder::image(tone), 25.))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        if d.layout.folder_tone != tone {
                            d.layout.folder_tone = tone;
                            d.refresh_folder_art(cx);
                            cx.emit(Redraw::Settings);
                        }
                    }));
                #[cfg(test)]
                let pick = pick.when(tone == if selected == 0 { 6 } else { 0 }, |p| {
                    p.child(
                        canvas(
                            |bounds, _, _| FOLDER_COLOR.set(Some(bounds.center())),
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                });
                pick
            }));
        body.child(settings_group().child(modes))
            .child(section("液态玻璃"))
            .child(
                settings_group()
                    .child(
                        div()
                            .p(px(10.))
                            .relative()
                            .child(row_separator())
                            .child(glass::example(self.wallpaper.clone())),
                    )
                    .child(self.glass_tint_slider(cx)),
            )
            .child(sub(
                "调整控制中心、网络、蓝牙和通知等面板的模糊与不透明度。Dock 保持默认效果。",
            ))
            .child(section("颜色"))
            .child(
                settings_group()
                    .child(row("强调色", swatches))
                    .child(row("桌面文件夹", folders)),
            )
            .child(section("Windows"))
            .child(settings_group().child(self.toggle_row(Dark, cx)))
    }

    fn login_row(&self, cx: &Context<Self>) -> Div {
        use settings_data::login::{self, State};
        let state = self.hardware.login.as_ref();
        let note = match state {
            Some(Ok(State::OtherCopy)) => "另一份 MAC Desktop 已注册。开启后将改用当前版本。",
            Some(Ok(State::Disabled)) => "已在 Windows 中禁用。开启后将恢复登录启动。",
            Some(Ok(_)) => "登录当前 Windows 账户时自动运行 MAC Desktop。",
            Some(Err(error)) => error,
            None => "正在读取启动设置…",
        };
        let expected = state.and_then(|r| r.as_ref().ok()).copied();
        let weak = cx.weak_entity();
        let switch = Switch::new("desktop-login", expected == Some(State::On))
            .label("开机自启动")
            .disabled(expected.is_none())
            .on_toggle(move |enabled, _, cx| {
                let Some(expected) = expected else { return };
                let _ = weak.update(cx, |d, cx| {
                    let result = login::set(expected, enabled);
                    d.refresh_login();
                    if let Err(error) = result {
                        d.hardware.login_error = Some(format!("更改失败 · {error}"));
                        diagnostics::error("settings.login", "apply_failed");
                    }
                    cx.emit(Redraw::Settings);
                });
            });
        let row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(17.))
            .py(px(13.))
            .child(captions(
                "开机自启动",
                self.hardware
                    .login_error
                    .as_deref()
                    .unwrap_or(note)
                    .to_owned(),
            ))
            .child(switch);
        #[cfg(test)]
        let row = row.on_children_prepainted(|children, _, _| {
            LOGIN_BUTTON.set(children.last().map(|b| b.center()));
        });
        row
    }

    fn tool_options(&self, cx: &Context<Self>) -> Div {
        use shell::ActivityView;
        let launch = |id: &'static str, title: &'static str, open: fn() -> Result<(), String>| {
            Button::new(id, title).on_click(cx.listener(move |s, _, _, cx| {
                if let Err(e) = open() {
                    s.report(e);
                    cx.notify();
                }
            }))
        };
        let actions = || div().flex().items_center().gap(px(7.)).flex_none();
        settings_group()
            .child(self.toggle_row(BuiltInFiles, cx))
            .when(!self.layout.windows_files, |g| {
                g.child(row(
                    "Arke 文件管理器",
                    actions()
                        .child(launch("arke-home", "打开 Arke", || {
                            shell::file_manager(None, None)
                        }))
                        .child(
                            Button::new("arke-settings", "Arke 设置…").on_click(cx.listener(
                                |_, _, _, cx| {
                                    cx.spawn(async move |weak, cx| {
                                        if let Err(e) = cx
                                            .background_spawn(
                                                async move { shell::file_preferences() },
                                            )
                                            .await
                                        {
                                            let _ = weak.update(cx, |s, cx| {
                                                s.report(e);
                                                cx.notify()
                                            });
                                        }
                                    })
                                    .detach();
                                },
                            )),
                        ),
                ))
            })
            .child(self.toggle_row(BuiltInTasks, cx))
            .when(!self.layout.windows_task_manager, |g| {
                g.child(row(
                    "Argus 活动监视器",
                    actions()
                        .child(launch("monitor-past", "性能历史…", || {
                            ActivityView::History.open(0)
                        }))
                        .child(launch("monitor-widgets", "监视组件…", || {
                            ActivityView::Widgets.open(0)
                        }))
                        .child(launch("monitor-prefs", "设置…", || {
                            ActivityView::Preferences.open(0)
                        })),
                ))
            })
    }

    pub(super) fn general_page(&self, body: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "这台电脑".into());
        let computer = div()
            .flex()
            .items_center()
            .px(px(19.))
            .py(px(17.))
            .gap(px(21.))
            .bg(linear_gradient(
                125.,
                linear_color_stop(theme::signal_wash(), 0.),
                linear_color_stop(rgba(0x9076e70c), 1.),
            ))
            .child(self.monitor(116., 16. / 9.).flex_none())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(heading(name).truncate())
                    .child(
                        div()
                            .text_size(px(13.))
                            .truncate()
                            .child(preferences::version()),
                    )
                    .child(sub(format!("{}   ·   x64", preferences::cpu_name())).truncate())
                    .child(sub(format!("主显示器   {}", system::display())).truncate()),
            );
        let mut about = settings_group().child(computer);
        if let Some((free, total)) = system::physical_memory() {
            about = about.child(
                div()
                    .flex()
                    .items_center()
                    .px(px(17.))
                    .py(px(14.))
                    .child(capacity("物理内存", free, total, false)),
            );
        } else {
            about = about.child(row("物理内存", sub("不可用")));
        }
        body.child(about.child(detail::navigation(detail::Pane::Hardware, cx)))
            .child(section("默认工具"))
            .child(self.tool_options(cx))
            .child(section("登录选项"))
            .child(settings_group().child(self.login_row(cx)))
            .child(section("窗口与剪贴板"))
            .child(
                settings_group()
                    .child(self.system_row("arrange", "拖至屏幕边缘时自动贴靠窗口", cx))
                    .child(self.system_row("dragwindow", "拖动时显示窗口内容", cx))
                    .child(self.system_row("clip", "剪贴板历史记录", cx))
                    .child(detail::navigation(detail::Pane::Pasteboard, cx))
                    .child(self.system_row("docs", "在 Windows 中显示最近打开的项目", cx))
                    .child(detail::navigation(detail::Pane::Effects, cx)),
            )
            .child(section("诊断与反馈"))
            .child(
                settings_group().child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .px(px(17.))
                        .py(px(14.))
                        .child(captions(
                            concat!("MAC Desktop  ", env!("CARGO_PKG_VERSION")),
                            self.log_status
                                .unwrap_or("运行状态和错误仅保存在本机，不会自动上传。"),
                        ))
                        .child(
                            Button::new(
                                "export-logs",
                                if self.exporting_logs {
                                    "正在导出…"
                                } else {
                                    "导出诊断日志"
                                },
                            )
                            .on_click(cx.listener(|d, _, _, cx| d.export_logs(cx))),
                        ),
                ),
            )
            .child(settings_group().child(row(
                "主题、液态玻璃与强调色",
                cmd("外观…", Action::Page(Page::Appearance), cx),
            )))
            .child(section("常用设置"))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .gap(px(9.))
                    .child(quick_link(
                        "desktop-page",
                        "桌面与 Dock",
                        Icon::KfDesktop,
                        0x2479e9,
                        Action::Page(DeskPage),
                        cx,
                    ))
                    .child(quick_link(
                        "arke-files",
                        self.layout.open_manager_label(),
                        Icon::Folder,
                        0xde7342,
                        Action::FileManager,
                        cx,
                    ))
                    .child(quick_link(
                        "settings-all",
                        "全部设置",
                        Icon::Menu,
                        0x7762df,
                        Action::Page(Page::Index),
                        cx,
                    )),
            )
    }

    pub(super) fn storage_view(&self, cx: &Context<Self>) -> Div {
        let Some(drives) = &self.hardware.drives else {
            return settings_group().child(empty_state(Icon::Drive, "正在读取磁盘容量…"));
        };
        if drives.is_empty() {
            return settings_group().child(empty_state(Icon::Drive, "没有可读取的本地磁盘"));
        }
        settings_group().children(drives.iter().enumerate().map(|(i, drive)| {
            let path = drive.path.clone();
            let kind = if drive.removable {
                "可移动磁盘"
            } else {
                "本地磁盘"
            };
            div()
                .id(("storage-drive", i))
                .flex()
                .relative()
                .items_center()
                .px(px(16.))
                .py(px(19.))
                .gap(px(14.))
                .cursor_pointer()
                .hover(|d| d.bg(theme::wash()))
                .child(row_separator())
                .child(tile(
                    Icon::Drive,
                    38.,
                    if drive.removable { 0xe48633 } else { 0x647690 },
                ))
                .child(capacity(
                    &format!("{kind}  {}", drive.path.trim_end_matches('\\')),
                    drive.free,
                    drive.total,
                    true,
                ))
                .child(glyph(Icon::ChevronRight, 15., theme::text_muted()))
                .on_click(
                    cx.listener(move |d, _, w, cx| d.dispatch(Action::Open(path.clone()), w, cx)),
                )
        }))
    }
}

pub(super) fn system_symbol(code: &'static str, s: f32, color: u32) -> AnyElement {
    let base = rgb(color);
    let bright = Rgba {
        r: base.r * 0.73 + 0.27,
        g: base.g * 0.73 + 0.27,
        b: base.b * 0.73 + 0.27,
        a: 1.,
    };
    div()
        .size(px(s))
        .flex_none()
        .rounded(px(s * 0.25))
        .overflow_hidden()
        .bg(linear_gradient(
            180.,
            linear_color_stop(bright, 0.),
            linear_color_stop(base, 1.),
        ))
        .border_1()
        .border_color(rgba(0xffffff3d))
        .flex()
        .items_center()
        .justify_center()
        .child(
            div()
                .font_family("Segoe Fluent Icons")
                .text_color(rgb(0xffffff))
                .text_size(px(s * 0.66))
                .line_height(px(s * 0.85))
                .child(code),
        )
        .into_any_element()
}

pub(super) fn page_icon(p: Page, icon: Icon, color: u32, size: f32) -> AnyElement {
    match p {
        General => system_symbol("\u{e713}", size, 0x737782),
        Page::Appearance => div()
            .size(px(size))
            .rounded(px(size * 0.24))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0x4bb6ff), 0.),
                linear_color_stop(rgb(0x0665f4), 1.),
            ))
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .size(px(size * 0.71))
                    .rounded_full()
                    .bg(linear_gradient(
                        90.,
                        linear_color_stop(rgb(0xffffff), 0.49),
                        linear_color_stop(rgb(0x163262), 0.51),
                    ))
                    .border_1()
                    .border_color(rgb(0xffffff)),
            )
            .into_any_element(),
        DeskPage => system_symbol("\u{e7f4}", size, 0x17171b),
        Input => system_symbol("\u{e765}", size, 0x757882),
        Power => system_symbol("\u{e83f}", size, 0x20b84b),
        Apps => tile(Icon::ViewGrid, size, 0x177ceb),
        More => system_symbol("\u{e90f}", size, 0x656974),
        Page::MenuBar => system_symbol("\u{e700}", size, 0x212736),
        Page::Backdrop => system_symbol("\u{eb9f}", size, 0x2395c4),
        Page::Focus => system_symbol("\u{e708}", size, 0x6857d7),
        Page::Notifications => system_symbol("\u{ea8f}", size, 0xf43f55),
        Page::Accessibility => system_symbol("\u{e776}", size, 0x1673f2),
        Page::Index => system_symbol("\u{e71d}", size, 0x087cde),
        _ => tile(icon, size, color),
    }
}

pub(super) fn input_heading(keyboard: bool) -> Div {
    let (code, label) = if keyboard {
        ("\u{e765}", "键盘")
    } else {
        ("\u{e962}", "鼠标")
    };
    div()
        .flex()
        .flex_none()
        .items_center()
        .gap(px(9.))
        .pl(px(3.))
        .mt(px(4.))
        .child(system_symbol(code, 25., 0x707681))
        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
}

pub(super) fn power_view() -> Div {
    let (supply, charge) = system::power_state();
    let mut card = settings_group()
        .flex_row()
        .p(px(17.))
        .gap(px(14.))
        .items_center()
        .child(tile(Icon::Bolt, 42., 0x20ad57))
        .child(
            div()
                .flex_1()
                .font_weight(FontWeight::SEMIBOLD)
                .child(supply),
        );
    if let Some(n) = charge {
        card = card
            .child(div().w(px(135.)).child(meter(
                n as f32 / 100.,
                rgb(if n <= 20 { 0xe98323 } else { 0x2cba62 }),
            )))
            .child(format!("{n}%"));
    }
    card
}

impl Desktop {
    pub(super) fn audio_status(&self, idx: usize, title: &'static str) -> Div {
        let device = self.hardware.devices[idx]
            .iter()
            .find(|v| v.2)
            .map_or("未检测到默认设备", |v| v.0.as_str());
        let state = if idx == 0 {
            self.hardware.audio
        } else {
            self.hardware.mic
        };
        let muted = state.is_some_and(|v| v.1);
        let icon = if idx == 0 {
            tile(
                if muted {
                    Icon::VolumeMuted
                } else {
                    Icon::Volume
                },
                34.,
                0xec4558,
            )
        } else {
            system_symbol("\u{e720}", 34., 0x356fe0)
        };
        div()
            .flex()
            .items_center()
            .relative()
            .gap(px(12.))
            .p(px(14.))
            .child(row_separator())
            .child(icon)
            .child(captions(title, device.to_owned()))
            .when_some(state, |d, (n, muted)| {
                let control = if idx == 0 {
                    Setting::Volume
                } else {
                    Setting::Microphone
                };
                let n = self.slider_display(control).unwrap_or(n);
                d.child(status(
                    if muted {
                        "已静音".into()
                    } else {
                        format!("{n}%")
                    },
                    if muted {
                        theme::text_muted()
                    } else {
                        rgb(0x37b66b)
                    },
                ))
            })
    }

    pub(super) fn connection_status(&self) -> Div {
        let name = self.hardware.network.trim();
        let ip = self.hardware.ip.trim();
        let title = if name.is_empty() {
            "正在读取网络…"
        } else {
            name
        };
        div()
            .flex()
            .items_center()
            .relative()
            .gap(px(13.))
            .p(px(16.))
            .child(row_separator())
            .child(tile(Icon::Globe, 38., 0x197feb))
            .child(captions(
                title.to_owned(),
                format!("IPv4 地址   {}", if ip.is_empty() { "—" } else { ip }),
            ))
    }
}

pub(super) fn category_icon(category: &str) -> AnyElement {
    let (code, color) = match category {
        "系统" => ("\u{e713}", 0x777a87),
        "蓝牙和设备" => ("\u{e702}", 0x0c82f4),
        "网络和 Internet" => ("\u{e774}", 0x1987db),
        "个性化" => ("\u{e790}", 0x8853cf),
        "应用" => ("\u{e71d}", 0xe84359),
        "账户" => ("\u{e77b}", 0x137de6),
        "时间和语言" => ("\u{e823}", 0x383d43),
        "游戏" => ("\u{e7fc}", 0x8143cb),
        "辅助功能" => ("\u{e776}", 0x2685ee),
        "隐私和安全性" => ("\u{e72e}", 0x1875ce),
        "Windows 更新" => ("\u{e895}", 0x1caa65),
        _ => ("\u{e90f}", 0x757782),
    };
    system_symbol(code, 29., color)
}
