use super::*;
enum Data {
    Services(Vec<Service>),
    Logins(startup::Catalog),
    Endpoints(connections::Table),
    Devices(Devices),
    OwnLogin(Result<login::State, String>),
}
impl Monitor {
    pub(super) fn refresh_page(&mut self, force: bool, cx: &mut Cx) {
        let page = self.page;
        let i = page.index();
        let age = match page {
            Page::Startup => 10,
            Page::Services => 5,
            Page::Connections => 2,
            Page::Performance => 60,
            Page::Settings => 10,
            _ => return,
        };
        if !force
            && self.sys.refreshed[i].is_some_and(|when| when.elapsed() < Duration::from_secs(age))
        {
            return;
        }
        if !self.sys.fetching.insert(i) {
            if force {
                self.sys.refreshed[i] = None
            }
            return;
        }
        self.sys.refreshed[i] = Some(Instant::now());
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    match page {
                        Page::Services => services::list().map(Data::Services),
                        Page::Startup => Ok(Data::Logins(startup::load())),
                        Page::Connections => Ok(Data::Endpoints(connections::Table::load())),
                        Page::Performance => Ok(Data::Devices(Devices::read())),
                        Page::Settings => {
                            Ok(Data::OwnLogin(login::read().map_err(|e| e.to_string())))
                        }
                        _ => unreachable!(),
                    }
                })
                .await;
            let _ = weak.update(cx, |s, cx| {
                s.sys.fetching.remove(&i);
                if s.page == page && s.grid.pressed {
                    s.sys.refreshed[i] = None;
                    return;
                }
                s.sys.failure[i].clear();
                match result {
                    Ok(Data::Services(rows)) => s.sys.services = rows,
                    Ok(Data::Logins(items)) => s.sys.startup = items,
                    Ok(Data::Endpoints(conns)) => s.sys.connections = conns,
                    Ok(Data::Devices(dev)) => s.data.devices = Some(dev),
                    Ok(Data::OwnLogin(state)) => s.sys.login = Some(state),
                    Err(e) => s.sys.failure[i] = format!("{e:#}"),
                }
                if s.page == page {
                    s.rebuild(cx);
                    cx.notify();
                    if s.sys.refreshed[i].is_none() {
                        s.refresh_page(true, cx)
                    }
                }
            });
        })
        .detach()
    }
    pub(super) fn selected_service(&self) -> Option<Service> {
        let rows = &self.sys.service_rows;
        let i = rows
            .iter()
            .find(|&&i| self.sys.services[i].key == self.sys.service_key)
            .or(rows.first())?;
        self.sys.services.get(*i).cloned()
    }
    pub(super) fn selected_startup(&self) -> Option<Entry> {
        let rows = &self.sys.start_rows;
        let i = rows
            .iter()
            .find(|&&i| {
                self.sys
                    .start_key
                    .as_ref()
                    .is_some_and(|key| key.matches(&self.sys.startup.items[i]))
            })
            .or(rows.first())?;
        self.sys.startup.items.get(*i).cloned()
    }
    pub(super) fn selected_endpoint(&self) -> Option<Endpoint> {
        self.sys
            .endpoints
            .iter()
            .find(|e| Some(e.socket) == self.sys.socket)
            .or_else(|| self.sys.endpoints.first())
            .cloned()
    }
    pub(super) fn configure_login(&mut self, item: Entry, w: &mut Window, cx: &mut Cx) {
        if item.can_edit(self.admin) {
            self.ask(Confirm::Startup(item), w, cx)
        } else {
            self.toast("此项由系统或管理员管理，可从启动应用设置中查看", true, cx)
        }
    }
    fn system_toolbar(&self, cx: &mut Cx) -> Div {
        let mut bar = toolbar();
        match self.page {
            Page::Services => {
                let active = self.prefs.service_active_only;
                let mut fg = caps();
                for (i, (name, which)) in [("全部服务", false), ("运行中", true)]
                    .into_iter()
                    .enumerate()
                {
                    fg = fg.child(chip(("services", i), name, active == which).on_click(
                        cx.listener(move |s, _, _, cx| {
                            s.prefs.service_active_only = which;
                            s.list.reset();
                            s.changed(cx)
                        }),
                    ))
                }
                bar = bar.child(fg).child(space()).child(quiet(if self.admin {
                    "管理员"
                } else {
                    "部分操作需要管理员权限"
                }))
            }
            Page::Startup => {
                let active = self.prefs.startup_active_only;
                let mut fg = caps();
                for (i, (name, which)) in
                    [("全部", false), ("已启用", true)].into_iter().enumerate()
                {
                    fg = fg.child(chip(("startup", i), name, active == which).on_click(
                        cx.listener(move |s, _, _, cx| {
                            s.prefs.startup_active_only = which;
                            s.list.reset();
                            s.changed(cx)
                        }),
                    ))
                }
                let mut locations = caps();
                for (i, (source, name)) in startup::Location::ALL.into_iter().enumerate() {
                    locations = locations.child(
                        chip(
                            ("login-location", i),
                            name,
                            self.prefs.startup_location == source,
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.prefs.startup_location = source;
                            s.list.reset();
                            s.changed(cx)
                        })),
                    );
                }
                bar = bar.child(locations).child(fg).child(space()).child(
                    Button::new(
                        "os-startup",
                        if self.main_width() < 710. {
                            "系统设置"
                        } else {
                            "系统启动应用"
                        },
                    )
                    .icon(Icon::External)
                    .on_click(|_, _, cx| cx.open_url("ms-settings:startupapps")),
                )
            }
            _ => {
                let mut fg = caps();
                for (i, filter) in Filter::ALL.into_iter().enumerate() {
                    fg = fg.child(
                        chip(("filter", i), filter.label(), self.sys.filter == filter).on_click(
                            cx.listener(move |s, _, _, cx| {
                                s.sys.filter = filter;
                                s.list.reset();
                                s.rebuild(cx);
                                cx.notify()
                            }),
                        ),
                    )
                }
                bar = bar
                    .child(fg)
                    .child(space())
                    .child(
                        action(
                            "group",
                            "按应用分组",
                            Icon::Group,
                            self.prefs.grouped_network,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.prefs.grouped_network = !s.prefs.grouped_network;
                            s.list.reset();
                            s.changed(cx)
                        })),
                    )
                    .child(
                        action(
                            "owned",
                            "隐藏无法定位进程的端点",
                            Icon::Filter,
                            self.prefs.owned_network,
                        )
                        .on_click(cx.listener(|s, _, _, cx| {
                            s.prefs.owned_network = !s.prefs.owned_network;
                            s.list.reset();
                            s.changed(cx)
                        })),
                    )
            }
        }
        bar
    }
    fn system_titles(&self) -> Div {
        let wide = self.main_width() > 810.;
        let mut h = row()
            .px(px(11.))
            .gap(px(8.))
            .h(px(31.))
            .w_full()
            .flex_none();
        let fixed = |name: &'static str, width: f32| {
            quiet(name).w(px(width)).flex_none().text_size(px(11.))
        };
        match self.page {
            Page::Services => {
                h = h.child(quiet("名称与描述").flex_1());
                if wide {
                    h = h.child(fixed("服务名称", 148.))
                }
                h = h
                    .child(fixed("PID", 55.))
                    .child(fixed("状态", 77.))
                    .child(fixed("启动方式", 82.))
                    .child(fixed("", 29.))
            }
            Page::Startup => {
                h = h.child(quiet("启动项目").flex_1());
                if wide {
                    h = h.child(fixed("范围", 106.))
                }
                h = h
                    .child(fixed("来源", 123.))
                    .child(fixed("状态", 88.))
                    .child(fixed("", 61.))
            }
            _ => {
                h = h.child(quiet("应用").flex_1());
                if wide {
                    h = h.child(fixed("PID", 55.))
                }
                h = h
                    .child(fixed("协议", 51.))
                    .child(quiet("本地端点").flex_1())
                    .child(quiet("远程端点").flex_1())
                    .child(fixed("状态", 84.))
                    .child(fixed("", 29.))
            }
        }
        h
    }
    fn system_line(&self, i: usize, cx: &mut Cx) -> Div {
        let wide = self.main_width() > 810.;
        let line = self.line_height()
            + if self.page == Page::Connections {
                3.
            } else {
                18.
            };
        let base = |on| tile(("sysrow", i), on, i % 2 == 1, line);
        let string = |v: String, width: f32| label(v).text_size(px(12.)).w(px(width)).flex_none();
        let status = |v: &'static str, on: bool| {
            row()
                .w(px(77.))
                .flex_none()
                .gap(px(5.))
                .child(indicator(if on { accent() } else { t::text_disabled() }))
                .child(label(v).text_size(px(12.)))
        };
        let shell = div().h(px(line)).w_full();
        match self.page {
            Page::Services => {
                let Some(entry) = self
                    .sys
                    .service_rows
                    .get(i)
                    .and_then(|&i| self.sys.services.get(i))
                else {
                    return shell;
                };
                let mut body = base(entry.key == self.sys.service_key).child(
                    column()
                        .flex_1()
                        .gap(px(2.))
                        .child(strong(entry.name.clone()))
                        .child(quiet(if entry.description.is_empty() {
                            entry.key.clone()
                        } else {
                            entry.description.clone()
                        })),
                );
                if wide {
                    body = body.child(string(entry.key.clone(), 148.))
                }
                let (item, open, right) = (entry.clone(), entry.clone(), entry.clone());
                shell.child(
                    body.child(string(
                        if entry.pid == 0 {
                            "—".into()
                        } else {
                            entry.pid.to_string()
                        },
                        55.,
                    ))
                    .child(status(entry.label(), entry.running()))
                    .child(string(entry.startup.label().into(), 82.))
                    .child(
                        action(("svc-edit", i), "服务详情与控制", Icon::Info, false)
                            .w(px(29.))
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.present(Panel::Service(open.clone()), w, cx)
                            })),
                    )
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            s.sys.service_key = item.key.clone();
                            s.focus.focus(w, cx);
                            s.grid.pressed = true;
                            if e.click_count == 2 {
                                s.present(Panel::Service(item.clone()), w, cx)
                            }
                            cx.notify()
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                            s.sys.service_key = right.key.clone();
                            s.popup(Menu::Service(right.clone()), e.position, w, cx)
                        }),
                    ),
                )
            }
            Page::Startup => {
                let Some(entry) = self
                    .sys
                    .start_rows
                    .get(i)
                    .and_then(|&i| self.sys.startup.items.get(i))
                else {
                    return shell;
                };
                let (item, open, right) = (entry.clone(), entry.clone(), entry.clone());
                let tip = if let Some(file) = &entry.target {
                    file.to_string_lossy().into_owned()
                } else {
                    match &entry.source {
                        startup::Source::Package { family, .. } => family.clone(),
                        _ => entry.key.clone(),
                    }
                };
                let enabled = entry.enabled == Some(true);
                let mut body = base(
                    self.sys
                        .start_key
                        .as_ref()
                        .is_some_and(|key| key.matches(entry)),
                )
                .child(
                    column()
                        .flex_1()
                        .gap(px(2.))
                        .child(strong(entry.title.clone()))
                        .child(quiet(tip.clone())),
                );
                if wide {
                    body = body.child(string(entry.scope().into(), 106.))
                }
                let can = entry.can_edit(self.admin);
                let control = if can {
                    Switch::new(("start", i), enabled)
                        .label(entry.title.clone())
                        .on_toggle(toggled(cx, move |s, _, w, cx| {
                            s.configure_login(item.clone(), w, cx)
                        }))
                        .into_any_element()
                } else {
                    action(
                        ("locked", i),
                        if matches!(item.source, startup::Source::Package { .. }) {
                            "由应用包管理，打开启动应用设置"
                        } else {
                            "此项由系统或管理员管理"
                        },
                        Icon::External,
                        false,
                    )
                    .on_click(|_, _, cx| cx.open_url("ms-settings:startupapps"))
                    .into_any_element()
                };
                shell.child(
                    body.child(string(entry.kind().into(), 123.))
                        .child(string(
                            match entry.enabled {
                                Some(true) => "已启用",
                                Some(false) => "已停用",
                                _ => "由系统管理",
                            }
                            .into(),
                            88.,
                        ))
                        .child(row().w(px(61.)).justify_center().child(control))
                        .tooltip(show_tip(tip))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, w, cx| {
                                s.focus.focus(w, cx);
                                s.sys.start_key = Some(open.selection());
                                s.grid.pressed = true;
                                cx.notify()
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.sys.start_key = Some(right.selection());
                                s.popup(Menu::Startup(right.clone()), e.position, w, cx)
                            }),
                        ),
                )
            }
            _ => {
                let Some(ep) = self.sys.endpoints.get(i) else {
                    return shell;
                };
                let sock = ep.socket;
                let (open, right, item) = (ep.clone(), ep.clone(), ep.clone());
                let first = self.prefs.grouped_network
                    && (i == 0 || self.sys.endpoints[i - 1].app != ep.app);
                let mut identity = row().flex_1().min_w_0().gap(px(5.));
                if first {
                    let name = ep.app.clone();
                    let folded = self.sys.collapsed.contains(&name);
                    identity = identity.child(
                        action(
                            ("fold-network", i),
                            if folded { "展开" } else { "折叠" },
                            if folded {
                                Icon::ChevronRight
                            } else {
                                Icon::ChevronDown
                            },
                            false,
                        )
                        .size(px(18.))
                        .on_click(cx.listener(move |s, _, _, cx| {
                            if !s.sys.collapsed.remove(&name) {
                                s.sys.collapsed.insert(name.clone());
                            }
                            s.rebuild(cx);
                            cx.notify()
                        })),
                    )
                } else if self.prefs.grouped_network {
                    identity = identity.child(div().w(px(23.)).flex_none())
                }
                let mut body = base(self.sys.socket == Some(sock)).child(identity.child(
                    label(ep.app.clone()).when(first, |d| d.font_weight(FontWeight::SEMIBOLD)),
                ));
                if wide {
                    body = body.child(string(sock.pid.to_string(), 55.))
                }
                let peer = sock.remote.map_or_else(|| "—".into(), |s| s.to_string());
                shell.child(
                    body.child(string(sock.kind().into(), 51.))
                        .child(quiet(sock.local.to_string()).flex_1())
                        .child(quiet(peer.clone()).flex_1())
                        .child(string(sock.label().into(), 84.))
                        .child(
                            action(("connection", i), "连接详情", Icon::Info, false)
                                .w(px(29.))
                                .on_click(cx.listener(move |s, _, w, cx| {
                                    s.present(Panel::Endpoint(open.clone()), w, cx)
                                })),
                        )
                        .tooltip(show_tip(format!("{}   →   {}", sock.local, peer)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.sys.socket = Some(sock);
                                s.focus.focus(w, cx);
                                s.grid.pressed = true;
                                if e.click_count == 2
                                    && let Some(id) = item.owner
                                {
                                    s.grid.pressed = false;
                                    s.go(Page::Tasks, w, cx);
                                    s.jump(id, cx)
                                }
                                cx.notify()
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.sys.socket = Some(sock);
                                s.popup(Menu::Connection(right.clone()), e.position, w, cx)
                            }),
                        ),
                )
            }
        }
    }
    pub(super) fn system_page(&self, cx: &mut Cx) -> Div {
        let idx = self.page.index();
        let mut page = column().flex_1().child(self.system_toolbar(cx));
        if self.page == Page::Startup && !self.sys.removed.is_empty() {
            page = page.child(
                row()
                    .px(px(16.))
                    .pb(px(8.))
                    .gap(px(10.))
                    .w_full()
                    .child(quiet("退出活动监视器前可恢复移除的启动项"))
                    .child(space())
                    .child(
                        Button::new(
                            "deleted-logins",
                            format!("已移除 ({})", self.sys.removed.len()),
                        )
                        .icon(Icon::Undo)
                        .on_click(
                            cx.listener(|s, _, w, cx| s.present(Panel::RemovedLogins, w, cx)),
                        ),
                    ),
            );
        }
        let (count, note) = match self.page {
            Page::Services => (self.sys.service_rows.len(), None),
            Page::Startup => (self.sys.start_rows.len(), self.sys.startup.warnings.first()),
            _ => (
                self.sys.endpoints.len(),
                self.sys.connections.warnings.first(),
            ),
        };
        if let Some(note) =
            note.or_else(|| (!self.sys.failure[idx].is_empty()).then_some(&self.sys.failure[idx]))
        {
            page = page.child(quiet(note.clone()).text_color(t::danger()).px(px(16.)))
        }
        let mut table = list_base()
            .w_auto()
            .mx(px(10.))
            .child(self.system_titles())
            .child(rule());
        if count == 0 {
            let loading = self.sys.fetching.contains(&idx);
            table = table.child(empty(
                self.page.icon(),
                if loading {
                    "正在读取…"
                } else {
                    "没有匹配的项目"
                },
                if loading {
                    "请稍候"
                } else {
                    "尝试更改筛选条件或重新载入"
                },
            ));
        } else {
            let rows = uniform_list(
                ("system-table", idx),
                count,
                cx.processor(|s, range: std::ops::Range<usize>, _, cx| {
                    range.map(|i| s.system_line(i, cx)).collect::<Vec<_>>()
                }),
            )
            .track_scroll(&self.list.scroll)
            .size_full();
            table = table.child(
                list_base()
                    .child(rows)
                    .child(scrollbar(self.list.base(), self.list.thumb.clone())),
            )
        }
        page.child(table)
    }
}
