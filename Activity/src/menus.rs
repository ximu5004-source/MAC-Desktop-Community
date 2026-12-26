use super::*;
struct Items {
    rows: Vec<AnyElement>,
    height: f32,
}
impl Items {
    fn new() -> Self {
        Self {
            rows: Vec::new(),
            height: 16.,
        }
    }
    fn add(
        &mut self,
        text: impl Into<SharedString>,
        icon: Icon,
        on: bool,
        run: impl Fn(&mut Monitor, &mut Window, &mut Cx) + 'static,
        cx: &Cx,
    ) {
        let i = self.rows.len();
        self.rows.push(
            cell(("menu-item", i), text, Some(icon), on)
                .on_click(cx.listener(move |s, _, w, cx| {
                    cx.stop_propagation();
                    s.menu = None;
                    s.grid.pressed = false;
                    run(s, w, cx);
                    s.unfreeze(cx)
                }))
                .into_any_element(),
        );
        self.height += 29.;
    }
    fn rule(&mut self) {
        self.rows.push(
            div()
                .py(px(4.))
                .flex_none()
                .child(rule())
                .into_any_element(),
        );
        self.height += 9.
    }
    fn title(&mut self, text: impl Into<SharedString>) {
        self.rows.push(
            quiet(text)
                .px(px(10.))
                .h(px(26.))
                .line_height(px(24.))
                .flex_none()
                .into_any_element(),
        );
        self.height += 26.
    }
}
impl Monitor {
    pub(super) fn dropdown(&self, pop: &Popup, cx: &mut Cx) -> Div {
        let mut items = Items::new();
        match &pop.target {
            Menu::Process(id, chosen) => {
                let id = *id;
                if let Some(t) = self.get(id) {
                    items.title(if chosen.len() > 1 {
                        format!("{} 个进程", chosen.len())
                    } else {
                        format!("{}   ·   {}", t.name, id.pid)
                    });
                    if let Some(hwnd) = t.window {
                        items.add(
                            "切换到窗口",
                            Icon::Window,
                            false,
                            move |s, _, cx| {
                                if let Err(e) = native::activate(id, hwnd) {
                                    s.error(e, cx)
                                }
                            },
                            cx,
                        )
                    }
                    items.add(
                        "详细信息",
                        Icon::Info,
                        false,
                        move |s, w, cx| s.inspect(id, w, cx),
                        cx,
                    );
                    if t.window.is_some() && id.pid != std::process::id() && id.can_address() {
                        items.add(
                            "管理窗口…",
                            Icon::Stack,
                            false,
                            move |s, w, cx| s.window_list(id, w, cx),
                            cx,
                        )
                    }
                    if let Some(path) = t.path.clone() {
                        items.add(
                            "打开文件所在位置",
                            Icon::Folder,
                            false,
                            move |s, _, cx| s.reveal(path.clone(), cx),
                            cx,
                        )
                    }
                    let ids = chosen.clone();
                    items.add(
                        "复制所选进程…",
                        Icon::Copy,
                        false,
                        move |s, w, cx| s.present(Panel::Copy(ids.clone()), w, cx),
                        cx,
                    );
                    let watched = self.prefs.outline.watched.contains(&t.key());
                    items.add(
                        if watched {
                            "取消关注"
                        } else {
                            "关注此应用"
                        },
                        Icon::Star,
                        watched,
                        move |s, _, cx| s.watch(id, cx),
                        cx,
                    );
                    items.add(
                        "查看网络连接",
                        Icon::Globe,
                        false,
                        move |s, w, cx| {
                            s.go(Page::Connections, w, cx);
                            s.search = format!("pid:{}", id.pid);
                            s.find.update(cx, |t, cx| t.set_text(&s.search, cx));
                            s.sys.filter = Filter::All;
                            s.rebuild(cx)
                        },
                        cx,
                    );
                    if t.id.can_address() && !t.system() && t.id.pid != std::process::id() {
                        items.rule();
                        let ids = chosen.clone();
                        items.add(
                            "优先级与 CPU 核心…",
                            Icon::Chip,
                            false,
                            move |s, w, cx| s.present(Panel::Adjust(ids.clone()), w, cx),
                            cx,
                        );
                        let current = t.eco == Some(true);
                        let ids = chosen.clone();
                        items.add(
                            if current {
                                "关闭效率模式…"
                            } else {
                                "开启效率模式…"
                            },
                            Icon::Bolt,
                            current,
                            move |s, w, cx| {
                                s.ask(
                                    Confirm::Tasks(
                                        ids.clone(),
                                        Operation::Adjust(Setting::Efficiency(!current)),
                                    ),
                                    w,
                                    cx,
                                )
                            },
                            cx,
                        );
                        if t.path.is_some() {
                            items.add(
                                "添加应用规则…",
                                Icon::Sliders,
                                false,
                                move |s, w, cx| s.present(Panel::Rule(id), w, cx),
                                cx,
                            )
                        }
                        items.rule();
                        items.add(
                            "结束所选进程…",
                            Icon::Stop,
                            false,
                            |s, w, cx| s.request_end(false, w, cx),
                            cx,
                        );
                        items.add(
                            "结束进程树…",
                            Icon::Stack,
                            false,
                            |s, w, cx| s.request_end(true, w, cx),
                            cx,
                        )
                    }
                }
            }
            Menu::Sort => {
                let current = &self.prefs.outline;
                for sort in Sort::ALL {
                    let chosen = current.sort == sort;
                    items.add(
                        sort.title(),
                        if chosen && current.descending {
                            Icon::ChevronDown
                        } else if chosen {
                            Icon::ArrowUp
                        } else {
                            Icon::Sort
                        },
                        chosen,
                        move |s, _, cx| {
                            s.prefs.outline.click(sort);
                            s.list.reset();
                            s.changed(cx)
                        },
                        cx,
                    );
                }
            }
            Menu::Service(item) => {
                items.title(item.name.clone());
                let i = item.clone();
                items.add(
                    "服务详情与启动方式…",
                    Icon::Sliders,
                    false,
                    move |s, w, cx| s.present(Panel::Service(i.clone()), w, cx),
                    cx,
                );
                if let Some(t) = self.frame.pid(item.pid).filter(|t| t.id.pid != 0) {
                    let id = t.id;
                    items.add(
                        "在进程中显示",
                        Icon::Stack,
                        false,
                        move |s, w, cx| {
                            s.go(Page::Tasks, w, cx);
                            s.jump(id, cx)
                        },
                        cx,
                    )
                }
                for change in [
                    services::Change::Start,
                    services::Change::Stop,
                    services::Change::Restart,
                ] {
                    if !item.permits(change) {
                        continue;
                    }
                    let i = item.clone();
                    items.add(
                        format!("{}…", change.label()),
                        match change {
                            services::Change::Stop => Icon::Stop,
                            services::Change::Start => Icon::Play,
                            _ => Icon::Refresh,
                        },
                        false,
                        move |s, w, cx| s.ask(Confirm::Service(i.clone(), change), w, cx),
                        cx,
                    )
                }
            }
            Menu::Startup(item) => {
                items.title(item.title.clone());
                if item.can_edit(self.admin) {
                    let i = item.clone();
                    items.add(
                        if i.enabled == Some(true) {
                            "停用…"
                        } else {
                            "启用…"
                        },
                        Icon::Power,
                        false,
                        move |s, w, cx| s.configure_login(i.clone(), w, cx),
                        cx,
                    )
                }
                if let Some(file) = item.target.clone() {
                    items.add(
                        "打开所在位置",
                        Icon::Folder,
                        false,
                        move |s, _, cx| s.reveal(file.clone(), cx),
                        cx,
                    )
                }
                if item.can_remove() {
                    let target = item.clone();
                    items.add(
                        "移除启动项…",
                        Icon::Trash,
                        false,
                        move |s, w, cx| s.ask(Confirm::RemoveStartup(target.clone()), w, cx),
                        cx,
                    )
                }
                items.add(
                    "系统启动应用",
                    Icon::External,
                    false,
                    |_, _, cx| cx.open_url("ms-settings:startupapps"),
                    cx,
                )
            }
            Menu::Connection(item) => {
                items.title(item.app.clone());
                let e = item.clone();
                items.add(
                    "连接详情",
                    Icon::Info,
                    false,
                    move |s, w, cx| s.present(Panel::Endpoint(e.clone()), w, cx),
                    cx,
                );
                if let Some(id) = item.owner {
                    items.add(
                        "转到进程",
                        Icon::Stack,
                        false,
                        move |s, w, cx| {
                            s.go(Page::Tasks, w, cx);
                            s.jump(id, cx)
                        },
                        cx,
                    );
                    if item.socket.can_disconnect() && self.admin {
                        let e = item.clone();
                        items.add(
                            "断开此连接…",
                            Icon::Link,
                            false,
                            move |s, w, cx| s.ask(Confirm::Disconnect(e.clone()), w, cx),
                            cx,
                        )
                    }
                }
            }
            Menu::More => {
                items.add(
                    "运行新任务…",
                    Icon::Plus,
                    false,
                    |s, w, cx| s.present(Panel::Run, w, cx),
                    cx,
                );
                items.add(
                    "检查文件占用…",
                    Icon::Lock,
                    false,
                    |s, w, cx| s.pick_locks(w, cx),
                    cx,
                );
                items.rule();
                items.add(
                    "刷新间隔",
                    Icon::Clock,
                    false,
                    |s, w, cx| s.popup(Menu::Interval, w.mouse_position(), w, cx),
                    cx,
                );
                items.add(
                    "保持窗口置顶",
                    Icon::Pin,
                    self.prefs.sticky,
                    |s, w, cx| {
                        s.prefs.sticky = !s.prefs.sticky;
                        s.settings_refresh(w, cx)
                    },
                    cx,
                );
                items.add(
                    "显示悬浮窗",
                    Icon::Pulse,
                    self.prefs.floating,
                    |s, w, cx| {
                        s.prefs.floating = !s.prefs.floating;
                        s.settings_refresh(w, cx)
                    },
                    cx,
                );
                items.rule();
                items.add(
                    "快捷键…",
                    Icon::Terminal,
                    false,
                    |s, w, cx| s.present(Panel::Shortcuts, w, cx),
                    cx,
                );
                items.add(
                    "设置",
                    Icon::Settings,
                    false,
                    |s, w, cx| s.go(Page::Settings, w, cx),
                    cx,
                );
                items.add(
                    "退出活动监视器",
                    Icon::Power,
                    false,
                    |s, w, cx| s.close(true, w, cx),
                    cx,
                );
            }
            Menu::Interval => {
                items.title("刷新间隔");
                for n in prefs::INTERVALS {
                    let chosen = self.prefs.interval_ms == n;
                    items.add(
                        format!("{} 秒", n as f32 / 1000.),
                        if chosen { Icon::Check } else { Icon::Clock },
                        chosen,
                        move |s, _, cx| {
                            s.prefs.interval_ms = n;
                            s.changed(cx)
                        },
                        cx,
                    );
                }
            }
        }
        let height = items.height.min((self.height - 24.).max(80.));
        let left = f32::from(pop.at.x).clamp(8., (self.width - 245.).max(8.));
        let top = f32::from(pop.at.y).clamp(8., (self.height - height - 8.).max(8.));
        let card = popover()
            .absolute()
            .top(px(top))
            .left(px(left))
            .w(px(236.))
            .h(px(height))
            .child(
                column()
                    .id("menu-options")
                    .size_full()
                    .overflow_y_scroll()
                    .children(items.rows),
            );
        div()
            .absolute()
            .inset_0()
            .child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.escape(w, cx)
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|s, _, w, cx| {
                            cx.stop_propagation();
                            s.escape(w, cx)
                        }),
                    ),
            )
            .child(card)
    }
}
