use super::*;
fn explanatory(text: impl Into<SharedString>) -> Div {
    div()
        .w_full()
        .text_size(px(13.))
        .text_color(t::text_muted())
        .line_height(px(20.))
        .child(text.into())
}
fn sheet_contents(key: &'static str) -> Stateful<Div> {
    column()
        .id(key)
        .overflow_y_scroll()
        .w_full()
        .gap(px(11.))
        .py(px(3.))
        .px(px(1.))
}
impl Monitor {
    fn confirm_text(&self, task: &Confirm) -> (String, String, bool) {
        match task{
            Confirm::CloseWindow(target)=>("关闭此窗口？".into(), format!("将请求应用关闭「{}」。应用可能会提示保存未完成的工作。其他窗口会保留。",target.title().chars().take(90).collect::<String>()),true),
            Confirm::Tasks(ids,op)=>{
                let text=if matches!(op,Operation::End){
                    "应用将立即退出。未保存的更改会丢失。"
                }else{"仅应用到下方所选的运行实例。程序再次启动时将使用默认设置。"};
                (format!("{} · {} 项",op.describe(),ids.len()),text.into(),matches!(op,Operation::End))
            }
            Confirm::Rule(r)=>(r.caption(),format!("监视器运行时会对这个路径下的应用自动应用规则。已有的同类规则会被替换。\n{}",r.exe.display()),false),
            Confirm::Service(item,change)=>{
                let message=if let services::Change::Configure(next)=change{
                    format!("将「{}」的启动方式从「{}」改为「{}」。",item.name,item.startup.label(),next.label())
                }else{format!("{}「{}」可能影响依赖它的其他软件。",change.label(),item.name)};
                ("更改 Windows 服务".into(),message,!matches!(change,services::Change::Start))
            }
            Confirm::Startup(e)=>(format!("{}启动项目",if e.enabled==Some(true){"停用"}else{"启用"}),
                format!("{}  ·  {}\n{}",e.scope(),e.kind(),e.title),false),
            Confirm::RemoveStartup(e)=>("从登录启动项中移除？".into(),format!("「{}」将从当前账户的启动列表移除。应用和文件仍会保留。可在活动监视器退出前从「已移除」中恢复。",e.title),true),
            Confirm::RestoreStartup(i)=>("恢复启动项？".into(),self.sys.removed.get(*i).map(|e|format!("「{}」将恢复到当前账户，状态为{}。同名项目不会被覆盖。",e.name(), if e.enabled(){"已启用"}else{"已停用"})).unwrap_or_else(||"此记录已失效。".into()),false),
            Confirm::Disconnect(e)=>("断开网络连接".into(),format!("{} 的数据传输可能中断，应用可再次建立连接。\n{}   →   {}",e.app,e.socket.local,e.socket.remote.unwrap()),true),
            Confirm::Clear=>("清除历史记录".into(),"清除内存和本机保存的全部性能历史。已导出的表格会保留。采样会继续。".into(),true),
            Confirm::Defaults=>("恢复默认设置".into(),"外观、关注列表、快捷键与应用规则会重置。保留现有历史文件和系统启动项。".into(),true),
            Confirm::Stdio=>("允许本地助手读取性能数据".into(),"本机 MCP 客户端可查询应用名与进程号、资源用量、服务、启动项和已保留的性能历史。不会提供文件路径、命令行或窗口标题。关闭开关即可撤销。".into(),false)
        }
    }
    fn confirm(&self, task: &Confirm, cx: &mut Cx) -> Div {
        let (title, detail, destructive) = self.confirm_text(task);
        let order = task.clone();
        let mut body = column()
            .gap(px(12.))
            .child(left_title(title))
            .child(explanatory(detail));
        if let Confirm::Tasks(ids, _) = task {
            let mut list = sheet_contents("targets").max_h(px(158.)).gap(px(1.));
            for &id in ids {
                let name = self
                    .get(id)
                    .map(|t| t.name.as_str())
                    .unwrap_or("已退出的进程")
                    .to_owned();
                list = list.child(entry(name, format!("PID {}", id.pid)).min_h(px(27.)))
            }
            body = body.child(group().flex_initial().child(list))
        }
        body.child(
            row()
                .flex_none()
                .gap(px(8.))
                .justify_end()
                .child(
                    Button::new("cancel-task", "取消")
                        .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                )
                .child(
                    Button::new(
                        "commit-task",
                        match task {
                            Confirm::CloseWindow(_) => "请求关闭",
                            Confirm::Tasks(_, Operation::End) => "结束进程",
                            Confirm::Clear => "清除",
                            Confirm::RemoveStartup(_) => "移除",
                            Confirm::RestoreStartup(_) => "恢复",
                            Confirm::Stdio => "允许读取",
                            _ => "确认",
                        },
                    )
                    .variant(if destructive {
                        ButtonVariant::Destructive
                    } else {
                        ButtonVariant::Primary
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.apply_change(order.clone(), w, cx))),
                ),
        )
    }
    fn inspect_card(&self, id: Identity, cx: &mut Cx) -> Div {
        let Some(task) = self.get(id) else {
            return explanatory("所选进程已经退出");
        };
        let mut body = column().gap(px(10.)).child(
            row()
                .gap(px(11.))
                .child(self.program_image(task, 36.))
                .child(
                    column()
                        .flex_1()
                        .child(heading(task.name.clone()))
                        .child(quiet(format!(
                            "PID {}   ·   父进程 {}   ·   {}",
                            task.id.pid,
                            task.parent,
                            task.class.label()
                        ))),
                )
                .child(
                    action("reload-inspector", "重新读取", Icon::Refresh, false)
                        .on_click(cx.listener(move |s, _, w, cx| s.inspect(id, w, cx))),
                ),
        );
        let mut tabs = caps();
        for (i, title) in ["概览", "句柄", "模块", "线程"].into_iter().enumerate() {
            tabs = tabs.child(chip(("details", i), title, self.details.tab == i).on_click(
                cx.listener(move |s, _, _, cx| {
                    s.details.tab = i;
                    cx.notify()
                }),
            ))
        }
        body = body.child(row().child(tabs).child(space()).when(
            task.window.is_some() && id.pid != std::process::id() && id.can_address(),
            |d| {
                d.child(
                    Button::new("show-windows", "窗口…")
                        .on_click(cx.listener(move |s, _, w, cx| s.window_list(id, w, cx))),
                )
            },
        ));
        let mut list = sheet_contents("process-details").gap(px(3.));
        if self.details.tab == 0 {
            let u = task.usage;
            list = list.child(
                group()
                    .child(entry("处理器", ratio(id.can_address().then_some(u.cpu))))
                    .child(rule())
                    .child(entry(
                        "内存 / 专用",
                        format!("{}  /  {}", bytes(u.resident), bytes(u.private)),
                    ))
                    .child(rule())
                    .child(entry(
                        "读取 / 写入",
                        format!("{}  /  {}", rate(u.io.input), rate(u.io.output)),
                    ))
                    .when_some(
                        self.frame
                            .video_clients
                            .get(&id.pid)
                            .filter(|_| id.can_address()),
                        |card, m| {
                            let show = |v: Option<u64>| v.map_or_else(|| "—".into(), bytes);
                            card.child(rule()).child(entry(
                                "专用 / 共享显存",
                                format!("{}  /  {}", show(m.dedicated), show(m.shared)),
                            ))
                        },
                    )
                    .child(rule())
                    .child(entry("已用 CPU 时间", elapsed(task.cpu_time / 10_000_000)))
                    .child(rule())
                    .child(entry(
                        "启动时间",
                        id.time()
                            .map(|n| timestamp(n, "%Y/%m/%d  %H:%M:%S"))
                            .unwrap_or_else(|| "—".into()),
                    )),
            );
            if let Some(path) = task.path.clone() {
                list = list.child(
                    row()
                        .gap(px(8.))
                        .flex_none()
                        .child(quiet(path.to_string_lossy().into_owned()).flex_1())
                        .child(
                            action("reveal", "打开文件所在位置", Icon::Folder, false).on_click(
                                cx.listener(move |s, _, _, cx| s.reveal(path.clone(), cx)),
                            ),
                        ),
                )
            }
            if let Some(trend) = task.trend {
                list = list.child(explanatory(format!(
                    "{} 秒内专用内存增长 {}，句柄增加 {}。持续增长不一定意味着泄漏。",
                    trend.seconds,
                    bytes(trend.bytes),
                    trend.handles
                )))
            }
            if let Some((mask, total)) = self.details.info.as_ref().and_then(|d| d.affinity) {
                list = list.child(entry(
                    "允许使用的处理器",
                    format!("{} / {}", mask.count_ones(), total.count_ones()),
                ))
            }
        } else if self.details.pending {
            list = list.child(explanatory("正在读取详情…"))
        } else if let Some(info) = &self.details.info {
            match self.details.tab {
                1 => {
                    list = list.child(
                        group()
                            .child(entry("句柄总数", task.usage.handles.to_string()))
                            .child(rule())
                            .child(entry(
                                "GDI 对象",
                                format!("{}  ·  峰值 {}", info.gdi, info.peak_gdi),
                            ))
                            .child(rule())
                            .child(entry(
                                "USER 对象",
                                format!("{}  ·  峰值 {}", info.user, info.peak_user),
                            )),
                    );
                    if !info.handles.is_empty() {
                        list = list.child(section("对象类型"))
                    }
                    for (kind, n) in &info.handles {
                        list = list.child(entry(kind.clone(), n.to_string()))
                    }
                }
                2 => {
                    list = list.child(section(format!("{} 个已加载模块", info.modules.len())));
                    for (i, file) in info.modules.iter().enumerate() {
                        list = list.child(
                            tile(("module", i), false, i % 2 == 1, 44.)
                                .child(
                                    column()
                                        .flex_1()
                                        .child(label(file.name.clone()))
                                        .child(quiet(file.path.clone())),
                                )
                                .child(quiet(bytes(file.bytes as u64)).flex_none())
                                .tooltip(show_tip(file.path.clone())),
                        )
                    }
                }
                _ => {
                    list = list.child(section(format!("{} 个线程", info.threads.len())));
                    for (i, thread) in info.threads.iter().enumerate() {
                        list = list.child(
                            tile(("thread", i), false, i % 2 == 1, 31.)
                                .child(label(format!("TID {}", thread.id)).flex_1())
                                .child(quiet(format!("基本优先级 {}", thread.priority)).flex_1())
                                .child(quiet(thread.cpu_ms.map_or_else(
                                    || "—".into(),
                                    |v| format!("{:.2} 秒", v as f64 / 1000.),
                                ))),
                        )
                    }
                }
            }
        }
        if !self.details.warnings.is_empty() {
            list = list.child(explanatory(self.details.warnings.clone()).text_color(t::danger()))
        }
        body = body.child(list);
        if id.can_address() && id.pid != std::process::id() && !task.system() {
            body = body.child(
                row()
                    .flex_none()
                    .gap(px(9.))
                    .child(Button::new("adjust", "优先级与核心…").on_click(
                        cx.listener(move |s, _, w, cx| s.present(Panel::Adjust(vec![id]), w, cx)),
                    ))
                    .child(space())
                    .child(
                        Button::new("end", "结束进程…")
                            .variant(ButtonVariant::Destructive)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.ask(Confirm::Tasks(vec![id], Operation::End), w, cx)
                            })),
                    ),
            )
        }
        body
    }
    fn adjust(&self, ids: &[Identity], save: bool, cx: &mut Cx) -> Div {
        let Some(task) = ids.first().and_then(|id| self.get(*id)) else {
            return explanatory("所选进程已经退出");
        };
        let mut body = column().gap(px(8.)).child(heading(if ids.len() == 1 {
            task.name.clone()
        } else {
            format!("已选 {} 个进程", ids.len())
        }));
        let mut choices = group().px(px(6.)).py(px(5.));
        for (i, setting) in Class::SELECTABLE
            .into_iter()
            .map(Setting::Priority)
            .chain([Setting::Efficiency(true), Setting::Efficiency(false)])
            .enumerate()
        {
            let active = !save
                && ids.len() == 1
                && match setting {
                    Setting::Priority(c) => task.class == c,
                    Setting::Efficiency(on) => task.eco == Some(on),
                    _ => false,
                };
            let label = match setting {
                Setting::Priority(c) => format!("{}优先级", c.label()),
                _ => Operation::Adjust(setting).describe(),
            };
            let ids = ids.to_vec();
            let path = task.path.clone();
            if i == 5 {
                choices = choices.child(rule())
            }
            choices = choices.child(
                cell(("adjust", i), label, active.then_some(Icon::Check), active).on_click(
                    cx.listener(move |s, _, w, cx| {
                        let op = if save {
                            let Some(exe) = path.clone() else {
                                s.toast("无法确认应用位置", true, cx);
                                return;
                            };
                            Confirm::Rule(Rule {
                                exe,
                                setting,
                                enabled: true,
                            })
                        } else {
                            Confirm::Tasks(ids.clone(), Operation::Adjust(setting))
                        };
                        s.ask(op, w, cx)
                    }),
                ),
            )
        }
        body = body.child(choices);
        if !save {
            let ids = ids.to_vec();
            body = body.child(
                Button::new("cores", "选择 CPU 核心…")
                    .icon(Icon::Chip)
                    .on_click(cx.listener(move |s, _, w, cx| s.set_cores(ids.clone(), w, cx))),
            )
        }
        body
    }
}

impl Monitor {
    fn affinity_controls(&self, ids: &Ids, mask: usize, allowed: usize, cx: &mut Cx) -> Div {
        let mut tiles = row().w_full().gap(px(5.)).flex_wrap();
        for bit in 0..usize::BITS as usize {
            let flag = 1usize << bit;
            if allowed & flag == 0 {
                continue;
            }
            let on = mask & flag != 0;
            tiles = tiles.child(
                row()
                    .id(("cpu", bit))
                    .rounded(px(7.))
                    .w(px(71.))
                    .h(px(28.))
                    .justify_center()
                    .gap(px(4.))
                    .cursor_pointer()
                    .bg(if on { t::signal_wash() } else { t::wash() })
                    .when(on, |d| d.child(mark(Icon::Check, 12., t::signal())))
                    .child(label(format!("CPU {bit}")).text_size(px(12.)))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        if let Some(Panel::Affinity(_, bits, _)) = &mut s.panel {
                            *bits ^= flag;
                            cx.notify()
                        }
                    })),
            )
        }
        let items = ids.clone();
        column()
            .gap(px(10.))
            .child(explanatory(format!(
                "选择可供 {} 个进程使用的逻辑处理器",
                ids.len()
            )))
            .child(sheet_contents("cores").child(tiles))
            .child(
                row()
                    .flex_none()
                    .child(Button::new("all-cores", "全部").on_click(cx.listener(
                        move |s, _, _, cx| {
                            if let Some(Panel::Affinity(_, bits, all)) = &mut s.panel {
                                *bits = *all;
                                cx.notify()
                            }
                        },
                    )))
                    .child(space())
                    .child(
                        Button::new("use-cores", format!("选用 {} 个核心", mask.count_ones()))
                            .disabled(mask == 0)
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(move |s, _, w, cx| {
                                s.ask(
                                    Confirm::Tasks(
                                        items.clone(),
                                        Operation::Adjust(Setting::Affinity(mask)),
                                    ),
                                    w,
                                    cx,
                                )
                            })),
                    ),
            )
    }
    fn file_locks(&self, title: &str, cx: &mut Cx) -> Div {
        let mut view = sheet_contents("file-owners").child(heading(title.to_owned()));
        if self.details.pending {
            view = view.child(quiet("正在查找占用进程…"))
        }
        if !self.details.warnings.is_empty() {
            view = view.child(explanatory(self.details.warnings.clone()).text_color(t::danger()))
        }
        if let Some(result) = &self.details.locks {
            view = view.child(explanatory(format!(
                "检查了 {} 个文件，找到 {} 个占用进程。{}",
                result.checked,
                result.owners.len(),
                if result.partial {
                    "仅检查了部分文件，已跳过链接、无法读取的项目或超过上限的部分。"
                } else {
                    ""
                }
            )));
            for (i, (id, name)) in result.owners.iter().enumerate() {
                let id = *id;
                let mut line = space_row()
                    .child(label(name.clone()).flex_1())
                    .child(quiet(format!("PID {}", id.pid)));
                if self.frame.task(id).is_some() {
                    line = line.child(
                        Button::new(("owner", i), "详情")
                            .on_click(cx.listener(move |s, _, w, cx| s.inspect(id, w, cx))),
                    )
                }
                if id.can_address() && id.pid != std::process::id() {
                    line = line.child(Button::new(("stop-owner", i), "结束…").on_click(
                        cx.listener(move |s, _, w, cx| {
                            s.ask(Confirm::Tasks(vec![id], Operation::End), w, cx)
                        }),
                    ))
                }
                view = view.child(group().child(line))
            }
        }
        column().child(view)
    }
    fn service_controls(&self, item: &Service, cx: &mut Cx) -> Div {
        let mut buttons = row().gap(px(8.));
        for (i, action) in [
            services::Change::Start,
            services::Change::Stop,
            services::Change::Restart,
        ]
        .into_iter()
        .enumerate()
        {
            let current = item.clone();
            buttons = buttons.child(
                Button::new(("sc", i), action.label())
                    .disabled(!item.permits(action))
                    .on_click(cx.listener(move |s, _, w, cx| {
                        s.ask(Confirm::Service(current.clone(), action), w, cx)
                    })),
            )
        }
        let mut modes = caps();
        for (i, start) in services::Startup::ALL.into_iter().enumerate() {
            let current = item.clone();
            let change = services::Change::Configure(start);
            modes = modes.child(
                chip(("auto", i), start.label(), item.startup == start).when(
                    item.permits(change),
                    |d| {
                        d.on_click(cx.listener(move |s, _, w, cx| {
                            s.ask(Confirm::Service(current.clone(), change), w, cx)
                        }))
                    },
                ),
            )
        }
        let mut body = sheet_contents("service-info")
            .child(heading(item.name.clone()))
            .child(explanatory(item.description.clone()))
            .child(
                group()
                    .child(entry("服务名称", item.key.clone()))
                    .child(rule())
                    .child(entry("状态", item.label()))
                    .child(rule())
                    .child(entry(
                        "进程编号",
                        if item.pid > 0 {
                            item.pid.to_string()
                        } else {
                            "—".into()
                        },
                    )),
            )
            .child(buttons)
            .child(left_title("启动方式"));
        body = if item.startup == services::Startup::Unavailable {
            body.child(quiet("无法读取当前配置"))
        } else {
            body.child(modes)
        };
        if !self.admin {
            body = body.child(explanatory("部分服务仅允许管理员更改。"))
        }
        column().child(body)
    }
    fn connection_controls(&self, e: &Endpoint, cx: &mut Cx) -> Div {
        let socket = e.socket;
        let mut body = column().gap(px(12.)).child(heading(e.app.clone())).child(
            group()
                .child(entry("进程编号", socket.pid.to_string()))
                .child(rule())
                .child(entry(
                    "状态",
                    format!("{}  ·  {}", socket.kind(), socket.label()),
                ))
                .child(rule())
                .child(entry("本地端点", socket.local.to_string()))
                .child(rule())
                .child(entry(
                    "远程端点",
                    socket.remote.map_or_else(|| "—".into(), |a| a.to_string()),
                )),
        );
        if let Some(id) = e.owner {
            let mut buttons = row()
                .gap(px(9.))
                .child(Button::new("goto-task", "转到进程").on_click(cx.listener(
                    move |s, _, w, cx| {
                        s.panel = None;
                        s.go(Page::Tasks, w, cx);
                        s.jump(id, cx)
                    },
                )))
                .child(space());
            if socket.can_disconnect() {
                let current = e.clone();
                buttons = buttons.child(
                    Button::new("disconnect", "断开连接…")
                        .disabled(!self.admin)
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.ask(Confirm::Disconnect(current.clone()), w, cx)
                        })),
                );
                if !self.admin {
                    body = body.child(quiet("断开连接需要管理员权限"))
                }
            }
            body = body.child(buttons)
        }
        body
    }
    fn columns(&self, cx: &mut Cx) -> Div {
        let cols = &self.prefs.columns;
        let mut all = cols.clone();
        all.extend(
            Sort::ALL
                .into_iter()
                .filter(|k| *k != Sort::Name && !cols.contains(k)),
        );
        let mut list = sheet_contents("columns-list")
            .gap(px(4.))
            .child(explanatory(
                "名称始终显示。窗口变窄时，优先保留排在前面的列。",
            ));
        for (i, key) in all.into_iter().enumerate() {
            let active = i < cols.len();
            let mut line = space_row()
                .min_h(px(33.))
                .child(label(key.title()).flex_1());
            if active {
                for (dir, icon, hint) in [
                    (false, Icon::ArrowUp, "向前"),
                    (true, Icon::ChevronDown, "向后"),
                ] {
                    let other = if dir { i + 1 } else { i.saturating_sub(1) };
                    let valid = other != i && other < cols.len();
                    line = line.child(
                        action(("shift", i * 2 + dir as usize), hint, icon, false)
                            .when(!valid, |d| d.opacity(0.25))
                            .when(valid, |d| {
                                d.on_click(cx.listener(move |s, _, _, cx| {
                                    if s.prefs.columns.get(i) == Some(&key)
                                        && other < s.prefs.columns.len()
                                    {
                                        s.prefs.columns.swap(i, other);
                                        s.changed(cx)
                                    }
                                }))
                            }),
                    )
                }
            }
            line = line.child(
                Switch::new(("enabled", i), active)
                    .label(key.title())
                    .disabled(active && cols.len() == 1)
                    .on_toggle(toggled(cx, move |s, next, _, cx| {
                        s.prefs.columns.retain(|v| *v != key);
                        if next {
                            s.prefs.columns.push(key)
                        }
                        if s.prefs.columns.is_empty() {
                            s.prefs.columns.push(Sort::Cpu)
                        }
                        s.changed(cx)
                    })),
            );
            list = list.child(line)
        }
        column().child(list)
    }
    pub(super) fn sheet(&self, panel: &Panel, w: &Window, cx: &mut Cx) -> AnyElement {
        let (title, content) = match panel {
            Panel::Copy(ids) => ("复制进程", self.copy_card(ids, cx)),
            Panel::Windows(id, windows) => ("应用窗口", self.window_card(*id, windows, cx)),
            Panel::Inspect(id) => ("进程信息", self.inspect_card(*id, cx)),
            Panel::Confirm(c) => ("确认操作", self.confirm(c, cx)),
            Panel::Adjust(ids) => ("当前运行的进程", self.adjust(ids, false, cx)),
            Panel::Rule(id) => ("每次启动时应用", self.adjust(&[*id], true, cx)),
            Panel::Affinity(ids, bits, allow) => {
                ("处理器关系", self.affinity_controls(ids, *bits, *allow, cx))
            }
            Panel::Service(s) => ("服务", self.service_controls(s, cx)),
            Panel::Endpoint(e) => ("连接", self.connection_controls(e, cx)),
            Panel::Locks(name) => ("文件占用", self.file_locks(name, cx)),
            Panel::Columns => ("进程列", self.columns(cx)),
            Panel::RemovedLogins => {
                let mut list = sheet_contents("recent-logins").gap(px(5.));
                for (i, item) in self.sys.removed.iter().enumerate().rev() {
                    list = list.child(
                        row()
                            .w_full()
                            .flex_none()
                            .py(px(5.))
                            .gap(px(12.))
                            .child(
                                strong(item.name().to_string())
                                    .flex_1()
                                    .min_w_0()
                                    .truncate(),
                            )
                            .child(quiet(if item.enabled() {
                                "已启用"
                            } else {
                                "已停用"
                            }))
                            .child(Button::new(("restore-login", i), "恢复…").on_click(
                                cx.listener(move |s, _, w, cx| {
                                    s.ask(Confirm::RestoreStartup(i), w, cx)
                                }),
                            )),
                    );
                }
                (
                    "已移除的启动项",
                    column()
                        .gap(px(9.))
                        .min_h_0()
                        .child(explanatory(
                            "仅保留当前会话最近移除的 20 项。退出活动监视器后无法在这里恢复。",
                        ))
                        .child(list.max_h(px(200.))),
                )
            }
            Panel::Run => ("运行新任务", self.run_card(w, cx)),
            Panel::Bind { key, error, .. } => {
                ("更改全局快捷键", self.binding_card(*key, *error, cx))
            }
            Panel::Shortcuts => {
                let chord = self.prefs.chord.text();
                let mut commands = sheet_contents("shortcuts").gap(px(1.));
                for (name, keys) in [
                    ("前往页面", "Ctrl + 1 … 9"),
                    ("上一页或下一页", "Ctrl + Shift + Tab / Ctrl + Tab"),
                    ("搜索", "Ctrl + F"),
                    ("选择全部进程", "Ctrl + A"),
                    ("复制进程表格", "Ctrl + C"),
                    ("选择复制内容", "Ctrl + Shift + C"),
                    ("临时暂停刷新", "按住 Ctrl"),
                    ("恢复或暂停刷新", "空格"),
                    ("重新读取", "F5"),
                    ("详情", "Enter"),
                    ("展开或折叠", "← / →"),
                    ("结束进程", "Alt + E / Delete"),
                    ("打开文件占用", "Ctrl + O"),
                    ("运行新任务", "Ctrl + N"),
                    ("切换主窗口 · 可选", chord.as_str()),
                    ("关闭窗口", "Ctrl + W"),
                ] {
                    commands = commands.child(entry(name, keys).min_h(px(31.)))
                }
                ("快捷键", column().child(commands))
            }
        };
        let frame = column()
            .w(px(530.))
            .max_h(px((self.height - 54.).min(650.)))
            .p(px(20.))
            .gap(px(13.))
            .rounded(px(20.))
            .bg(paper())
            .border_1()
            .border_color(t::line_strong())
            .shadow_lg()
            .occlude()
            .child(
                row()
                    .flex_none()
                    .child(heading(title).text_size(px(17.)))
                    .child(space())
                    .child(
                        action("dismiss", "关闭   Esc", Icon::Close, false)
                            .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                    ),
            )
            .child(content);
        let layer = row()
            .absolute()
            .inset_0()
            .justify_center()
            .occlude()
            .bg(rgba(0x0713234d))
            .child(div().absolute().inset_0().on_mouse_down(
                MouseButton::Left,
                cx.listener(|s, _, w, cx| {
                    cx.stop_propagation();
                    s.escape(w, cx)
                }),
            ))
            .child(frame);
        if self.palette.motion {
            layer
                .with_animation(
                    "sheet-enter",
                    Animation::new(Duration::from_millis(140)),
                    |d, t| d.opacity(1. - (1. - t).powi(3)),
                )
                .into_any_element()
        } else {
            layer.into_any_element()
        }
    }
}

impl Monitor {
    pub(super) fn window_list(&mut self, id: Identity, w: &mut Window, cx: &mut Cx) {
        match window_list::list(id) {
            Ok(rows) => self.present(Panel::Windows(id, rows), w, cx),
            Err(e) => self.error(e, cx),
        }
    }
    fn control_window(&mut self, target: &Target, op: WindowCommand, w: &mut Window, cx: &mut Cx) {
        if op == WindowCommand::Close {
            self.ask(Confirm::CloseWindow(target.clone()), w, cx);
        } else if let Err(e) = target.apply(op) {
            self.error(e, cx)
        } else if op == WindowCommand::Activate {
            self.escape(w, cx)
        } else {
            let id = target.process;
            cx.spawn_in(w, async move |weak, cx| {
                cx.background_executor()
                    .timer(Duration::from_millis(280))
                    .await;
                let _ = weak.update_in(cx, |s, w, cx| {
                    if matches!(s.panel,Some(Panel::Windows(key,_)) if key==id) {
                        s.window_list(id, w, cx);
                    }
                });
            })
            .detach()
        }
    }
    fn window_card(&self, id: Identity, targets: &[Target], cx: &mut Cx) -> Div {
        use window_list::State;
        let task = self.get(id).map(|p| p.name.as_str()).unwrap_or("应用");
        let mut list = sheet_contents("documents").gap(px(7.));
        if targets.is_empty() {
            list = list.child(explanatory("此应用没有可见或最小化的窗口。"))
        }
        for (i, doc) in targets.iter().enumerate() {
            let target = doc.clone();
            let title = target.caption.clone();
            let mut group_row = row()
                .px(px(11.))
                .py(px(9.))
                .gap(px(3.))
                .flex_none()
                .child(
                    column()
                        .id(("front", i))
                        .flex_1()
                        .min_w_0()
                        .cursor_pointer()
                        .child(strong(doc.title().to_owned()).truncate())
                        .child(quiet(doc.state.label()))
                        .tooltip(show_tip(doc.title().chars().take(140).collect::<String>()))
                        .on_click(cx.listener(move |s, _, w, cx| {
                            s.control_window(&target, WindowCommand::Activate, w, cx)
                        })),
                )
                .when(!title.is_empty(), |view| {
                    view.child(
                        action(("title", i), "复制标题", Icon::Copy, false).on_click(cx.listener(
                            move |s, _, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(title.clone()));
                                s.toast("已复制窗口标题", false, cx);
                            },
                        )),
                    )
                });
            for (j, (cmd, tip, icon, visible)) in [
                (WindowCommand::Activate, "切换到窗口", Icon::Window, true),
                (
                    WindowCommand::Minimize,
                    "最小化",
                    Icon::WinMin,
                    doc.state != State::Minimized && doc.can_minimize,
                ),
                (
                    WindowCommand::Maximize,
                    "最大化",
                    Icon::WinMax,
                    doc.state != State::Maximized && doc.can_maximize,
                ),
                (
                    WindowCommand::Restore,
                    "还原",
                    Icon::Stack,
                    doc.state != State::Standard,
                ),
                (WindowCommand::Close, "关闭此窗口…", Icon::WinClose, true),
            ]
            .into_iter()
            .enumerate()
            {
                if visible {
                    let target = doc.clone();
                    group_row =
                        group_row.child(action(("doc-cmd", i * 5 + j), tip, icon, false).on_click(
                            cx.listener(move |s, _, w, cx| s.control_window(&target, cmd, w, cx)),
                        ))
                }
            }
            list = list.child(group().child(group_row))
        }
        column()
            .gap(px(10.))
            .child(
                row()
                    .child(left_title(format!("{}  ·  {} 个窗口", task, targets.len())))
                    .child(space())
                    .child(
                        action("reload-list", "刷新窗口", Icon::Refresh, false)
                            .on_click(cx.listener(move |s, _, w, cx| s.window_list(id, w, cx))),
                    ),
            )
            .child(list)
            .child(quiet("点按标题切换到对应窗口。窗口标题仅在此处读取。"))
    }
}
