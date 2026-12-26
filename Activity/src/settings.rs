use super::*;
#[derive(Clone, Copy)]
enum Flag {
    Compact,
    Top,
    Sticky,
    Motion,
    Glass,
    Pause,
    Slow,
    History,
    Names,
    Sensors,
    Tray,
    Resident,
    Hotkey,
    Floating,
    Hud,
    Stdio,
}
impl Flag {
    fn label(self) -> (&'static str, &'static str) {
        match self {
            Self::Compact => ("紧凑行高", "在同一窗口容纳更多进程"),
            Self::Top => ("顶部导航", "将侧边栏切换为横向标签"),
            Self::Sticky => ("保持主窗口置顶", "只改变活动监视器窗口的层级"),
            Self::Motion => ("减弱动态效果", "同时遵循桌面的辅助功能偏好"),
            Self::Glass => ("降低透明度", "用纯色面板提高文字对比度"),
            Self::Pause => ("按住 Ctrl 暂停刷新", "仅在进程和性能页生效，松开后恢复"),
            Self::Slow => ("隐藏后降低采样频率", "仅在不显示悬浮组件时生效"),
            Self::History => ("保存性能历史", "每分钟在本机记录一次，可随时清除"),
            Self::Names => ("记录进程排行", "记录关注和高占用进程的名称，随历史一同保存"),
            Self::Sensors => (
                "读取 CPU 温度与功耗",
                "仅连接本机已有的硬件监控程序，不安装驱动",
            ),
            Self::Tray => ("在系统托盘显示曲线", "左键打开窗口，右键显示菜单"),
            Self::Resident => ("关闭窗口后继续监测", "从托盘菜单退出程序"),
            Self::Hotkey => ("全局快捷键", "按组合键显示或隐藏主窗口"),
            Self::Floating => ("性能悬浮窗", "单项实时读数和最近一分钟的变化"),
            Self::Hud => ("资源面板", "同时显示处理器、内存、磁盘、网络和显卡"),
            Self::Stdio => (
                "只读助手访问",
                "允许本地 MCP 客户端查看资源读数、应用、服务、启动项与历史",
            ),
        }
    }
}
macro_rules! switches {
    ($($name:ident => $($path:ident).+),+ $(,)?)=>{
        impl Flag {
            fn get(self,p:&Preferences)->bool{match self{$(Self::$name=>p.$($path).+,)+}}
            fn set(self,p:&mut Preferences,value:bool){match self{$(Self::$name=>p.$($path).+ =value,)+}}
        }
    }
}
switches! {
    Compact=>compact,Top=>top_nav,Sticky=>sticky,Motion=>reduce_motion,Glass=>look.opaque,
    Pause=>pause_ctrl,Slow=>background_slow,History=>persist,Names=>processes_in_history,
    Sensors=>sensors,Tray=>tray,Resident=>resident,Hotkey=>hotkey,Floating=>floating,Hud=>hud,Stdio=>stdio,
}
fn pref(
    label_text: impl Into<SharedString>,
    note: impl Into<SharedString>,
    control: impl IntoElement,
) -> Div {
    row()
        .w_full()
        .min_h(px(57.))
        .gap(px(13.))
        .px(px(15.))
        .py(px(8.))
        .flex_none()
        .child(
            column()
                .flex_1()
                .gap(px(2.))
                .child(label(label_text))
                .child(quiet(note).text_size(px(11.))),
        )
        .child(control)
}
fn subheading(name: impl Into<SharedString>, icon: Icon, color: Rgba) -> Div {
    row()
        .flex_none()
        .gap(px(8.))
        .pt(px(6.))
        .child(badge_icon(icon, color, 22.))
        .child(left_title(name))
}
impl Monitor {
    pub(super) fn settings_refresh(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.prefs.resident {
            self.prefs.tray = true
        }
        if !self.prefs.pause_ctrl {
            self.ctrl_hold = false
        }
        self.theme(cx);
        self.overlays(w, cx);
        self.changed(cx);
    }
    fn setting(&self, flag: Flag, cx: &mut Cx) -> Div {
        let (name, note) = flag.label();
        let value = flag.get(&self.prefs);
        pref(
            name,
            note,
            Switch::new(("pref", flag as usize), value)
                .label(name)
                .on_toggle(toggled(cx, move |s, value, w, cx| {
                    if matches!(flag, Flag::Stdio) && value {
                        s.ask(Confirm::Stdio, w, cx);
                        return;
                    }
                    flag.set(&mut s.prefs, value);
                    if matches!(flag, Flag::Tray) && !value {
                        s.prefs.resident = false
                    }
                    s.settings_refresh(w, cx)
                })),
        )
    }
    fn settings_group(&self, items: &[Flag], cx: &mut Cx) -> Div {
        let mut rows = group();
        for (i, &flag) in items.iter().enumerate() {
            if i > 0 {
                rows = rows.child(rule())
            }
            rows = rows.child(self.setting(flag, cx))
        }
        rows
    }
    fn alert_choice(&self, cpu: bool, cx: &mut Cx) -> Div {
        let limit = if cpu {
            self.prefs.cpu_warn
        } else {
            self.prefs.ram_warn
        };
        let mut values = caps();
        for n in [0u8, 70, 80, 90, 95] {
            values = values.child(
                chip(
                    (if cpu { "cpu-limit" } else { "ram-limit" }, n as usize),
                    if n == 0 {
                        "关闭".into()
                    } else {
                        format!("{n}%")
                    },
                    limit == n,
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    if cpu {
                        s.prefs.cpu_warn = n
                    } else {
                        s.prefs.ram_warn = n
                    }
                    s.changed(cx)
                })),
            )
        }
        pref(
            if cpu { "CPU 高负载" } else { "内存压力" },
            "持续超限 6 秒后提醒",
            values,
        )
    }
    fn widgets(&self, cx: &mut Cx) -> Div {
        let mut choices = caps();
        for m in Metric::ALL {
            choices = choices.child(
                chip(("widget", m as usize), m.label(), self.prefs.meter == m).on_click(
                    cx.listener(move |s, _, w, cx| {
                        s.prefs.meter = m;
                        s.settings_refresh(w, cx)
                    }),
                ),
            )
        }
        let metric = self.prefs.meter;
        let tone = chart::tone(metric);
        let mut plot = chart::Plot::recent(self.series(), metric, 60);
        plot.grid = true;
        let single = group()
            .w_auto()
            .flex_1()
            .h(px(153.))
            .p(px(14.))
            .gap(px(8.))
            .child(
                row()
                    .gap(px(8.))
                    .child(mark(chart::symbol(metric), 17., tone))
                    .child(left_title(metric.label()))
                    .child(space())
                    .child(heading(metric.describe(&self.frame.metrics))),
            )
            .child(div().w_full().flex_1().child(plot.show(tone)));
        let mut multi = group().w_auto().flex_1().h(px(153.)).p(px(13.)).gap(px(4.));
        for m in Metric::ALL {
            multi = multi.child(
                row()
                    .gap(px(6.))
                    .flex_1()
                    .child(indicator(chart::tone(m)))
                    .child(quiet(m.label()).w(px(45.)))
                    .child(
                        div()
                            .flex_1()
                            .h(px(18.))
                            .child(chart::Plot::recent(self.series(), m, 60).show(chart::tone(m))),
                    )
                    .child(
                        quiet(m.describe(&self.frame.metrics))
                            .w(px(77.))
                            .text_right(),
                    ),
            )
        }
        let mut tray = group().child(self.setting(Flag::Tray, cx));
        if self.prefs.tray {
            tray = tray.child(rule()).child(self.setting(Flag::Resident, cx))
        }
        column().flex_1().child(
            page_scroll("widget-options")
                .child(subheading("桌面监测", Icon::Pulse, tone))
                .child(
                    row()
                        .flex_none()
                        .w_full()
                        .gap(px(12.))
                        .child(single)
                        .child(multi),
                )
                .child(
                    group()
                        .child(pref("显示指标", "用于托盘与性能悬浮窗", choices))
                        .child(rule())
                        .child(self.setting(Flag::Floating, cx))
                        .child(rule())
                        .child(self.setting(Flag::Hud, cx)),
                )
                .child(subheading(
                    "托盘与快捷键",
                    Icon::Tray,
                    chart::tone(Metric::Memory),
                ))
                .child(
                    tray.child(rule())
                        .child(self.setting(Flag::Hotkey, cx))
                        .child(rule())
                        .child(pref(
                            "快捷键组合",
                            self.prefs.chord.text(),
                            Button::new("custom-shortcut", "更改…")
                                .on_click(cx.listener(|s, _, w, cx| s.start_binding(w, cx))),
                        )),
                )
                .child(subheading(
                    "资源提醒",
                    Icon::Gauge,
                    chart::tone(Metric::Disk),
                ))
                .child(
                    group()
                        .child(self.alert_choice(true, cx))
                        .child(rule())
                        .child(self.alert_choice(false, cx)),
                )
                .child(quiet(
                    "提醒显示在活动监视器中。开启托盘后，还会遵循系统的免打扰设置。",
                )),
        )
    }
    fn appearance(&self, cx: &mut Cx) -> Div {
        let mut sample = row().gap(px(8.));
        let look = self.prefs.look;
        for (i, (name, mode, graphite)) in [
            ("跟随桌面", None, false),
            ("浅色", Some(false), false),
            ("深色", Some(true), false),
            ("石墨", Some(true), true),
        ]
        .into_iter()
        .enumerate()
        {
            let chosen = mode == look.dark && look.graphite == graphite;
            let a = if graphite {
                rgb(0x3b3b3e)
            } else if mode == Some(true) {
                rgb(0x232938)
            } else {
                rgb(0xedf2f8)
            };
            let b = if graphite {
                rgb(0x242426)
            } else if mode == Some(true) {
                rgb(0x161726)
            } else if mode.is_none() {
                rgb(0x222636)
            } else {
                rgb(0xffffff)
            };
            let inner = column()
                .flex_1()
                .py(px(7.))
                .px(px(7.))
                .gap(px(4.))
                .h_full()
                .bg(b)
                .children([0.81, 0.52, 0.65].into_iter().map(|k| {
                    div()
                        .rounded_full()
                        .h(px(3.))
                        .w(relative(k))
                        .bg(if mode == Some(false) {
                            rgb(0xd3d8e1)
                        } else {
                            rgb(0x737882)
                        })
                }));
            sample =
                sample.child(
                    column()
                        .id(("theme", i))
                        .gap(px(4.))
                        .cursor_pointer()
                        .items_center()
                        .child(
                            row()
                                .w(px(76.))
                                .h(px(41.))
                                .rounded(px(9.))
                                .bg(a)
                                .border_2()
                                .border_color(if chosen { t::signal() } else { t::line() })
                                .overflow_hidden()
                                .child(column().w(px(22.)).p(px(3.)).child(
                                    div().mt(px(6.)).h(px(4.)).rounded(px(2.)).bg(t::signal()),
                                ))
                                .child(inner),
                        )
                        .child(
                            quiet(name)
                                .text_size(px(11.))
                                .when(chosen, |d| d.text_color(t::signal())),
                        )
                        .on_click(cx.listener(move |s, _, _, cx| {
                            s.prefs.look.dark = mode;
                            s.prefs.look.graphite = graphite;
                            s.theme(cx);
                            s.changed(cx)
                        })),
                )
        }
        let mut colors = row().gap(px(7.));
        for (i, color) in [
            None,
            Some(0x0878ec),
            Some(0x7c50d7),
            Some(0xd03675),
            Some(0xe5572c),
            Some(0x0e905d),
            Some(0x566478),
        ]
        .into_iter()
        .enumerate()
        {
            let picked = color == look.accent;
            colors = colors.child(
                row()
                    .id(("accent", i))
                    .size(px(24.))
                    .rounded_full()
                    .justify_center()
                    .cursor_pointer()
                    .bg(color.map(rgb).unwrap_or_else(t::wash_strong))
                    .when(picked, |d| {
                        d.child(mark(
                            Icon::Check,
                            13.,
                            if color.is_some() {
                                rgb(0xffffff)
                            } else {
                                t::text()
                            },
                        ))
                    })
                    .when(!picked && color.is_none(), |d| {
                        d.child(mark(Icon::Undo, 13., t::text_muted()))
                    })
                    .tooltip(show_tip(if color.is_none() {
                        "跟随桌面".to_string()
                    } else {
                        format!("#{:06X}", color.unwrap_or_default())
                    }))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.prefs.look.accent = color;
                        s.theme(cx);
                        s.changed(cx)
                    })),
            )
        }
        group()
            .child(pref("外观", "仅用于活动监视器", sample))
            .child(rule())
            .child(pref("强调色", "单击首项恢复跟随桌面", colors))
    }
}

impl Monitor {
    fn startup_settings(&self, cx: &mut Cx) -> Div {
        let (info, expected) = match self.sys.login.as_ref() {
            Some(Ok(state)) => (
                match state {
                    login::State::Disabled => "Windows 已停用此登录项，打开后将恢复",
                    _ if self.prefs.tray => "登录当前账户时在托盘中启动，可从托盘唤回窗口",
                    _ => "登录当前账户时打开主窗口。启用托盘后在后台启动。",
                },
                Some(*state),
            ),
            Some(Err(error)) => (error.as_str(), None),
            None => ("正在读取登录项…", None),
        };
        let login = Switch::new("activity-login", expected == Some(login::State::Active))
            .label("登录时启动活动监视器")
            .disabled(expected.is_none() || self.working)
            .on_toggle(toggled(cx, move |s, on, _, cx| {
                if let Some(old) = expected {
                    s.background(
                        move || {
                            login::set(old, on)?;
                            Ok(if on {
                                "已开启登录启动"
                            } else {
                                "已关闭登录启动"
                            }
                            .into())
                        },
                        cx,
                    )
                }
            }));
        let mut pages = caps();
        for (i, page) in Page::ALL.into_iter().take(6).enumerate() {
            let title = if page == Page::Connections {
                "连接"
            } else {
                page.label()
            };
            pages = pages.child(
                chip(("first-view", i), title, self.prefs.first_page == i).on_click(cx.listener(
                    move |s, _, _, cx| {
                        s.prefs.first_page = i;
                        s.changed(cx)
                    },
                )),
            )
        }
        group()
            .child(pref("登录时启动活动监视器", info.to_owned(), login))
            .child(rule())
            .child(pref("默认页面", "下次启动时生效", pages))
            .child(rule())
            .child(pref(
                "托盘与悬浮窗",
                "关闭窗口后继续监测资源",
                Button::new("open-widgets", "组件…")
                    .on_click(cx.listener(|s, _, w, cx| s.go(Page::Widgets, w, cx))),
            ))
    }
    fn settings(&self, cx: &mut Cx) -> Div {
        let mut page = page_scroll("preferences")
            .child(subheading("外观", Icon::Sun, chart::tone(Metric::Cpu)))
            .child(self.appearance(cx))
            .child(self.settings_group(
                &[
                    Flag::Compact,
                    Flag::Top,
                    Flag::Sticky,
                    Flag::Motion,
                    Flag::Glass,
                ],
                cx,
            ))
            .child(subheading(
                "启动与后台",
                Icon::Bolt,
                chart::tone(Metric::Network),
            ))
            .child(self.startup_settings(cx))
            .child(subheading(
                "采样与历史",
                Icon::Clock,
                chart::tone(Metric::Memory),
            ));
        let mut retention = caps();
        for n in prefs::RETENTION {
            retention = retention.child(
                chip(
                    ("retain", n as usize),
                    format!("{n} 天"),
                    self.prefs.history_days == n,
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.prefs.history_days = n;
                    s.changed(cx)
                })),
            );
        }
        let mut times = caps();
        for n in prefs::INTERVALS {
            times = times.child(
                chip(
                    ("time", n as usize),
                    format!("{} 秒", n as f32 / 1000.),
                    self.prefs.interval_ms == n,
                )
                .on_click(cx.listener(move |s, _, _, cx| {
                    s.prefs.interval_ms = n;
                    s.changed(cx)
                })),
            )
        }
        page = page
            .child(
                group()
                    .child(pref("刷新间隔", "进程与性能图表", times))
                    .child(rule())
                    .child(self.setting(Flag::Pause, cx))
                    .child(rule())
                    .child(self.setting(Flag::Slow, cx))
                    .child(rule())
                    .child(self.setting(Flag::Sensors, cx)),
            )
            .child(
                group()
                    .child(self.setting(Flag::History, cx))
                    .child(rule())
                    .child(pref(
                        "保留时长",
                        "开启保存后，自动清理超过期限的记录",
                        retention,
                    ))
                    .child(rule())
                    .child(self.setting(Flag::Names, cx))
                    .child(rule())
                    .child(pref(
                        "清除记录",
                        "包括内存和本机历史文件",
                        Button::new("remove", "清除…")
                            .on_click(cx.listener(|s, _, w, cx| s.ask(Confirm::Clear, w, cx))),
                    )),
            )
            .child(subheading(
                "应用规则",
                Icon::Sliders,
                chart::tone(Metric::Network),
            ));
        let mut rules = group();
        if self.prefs.rules.is_empty() {
            rules = rules.child(pref(
                "尚未添加规则",
                "在进程页右键单击应用，可以为它设置优先级或效率模式。",
                Button::new("goto-jobs", "查看进程")
                    .on_click(cx.listener(|s, _, w, cx| s.go(Page::Tasks, w, cx))),
            ))
        }
        for (i, r) in self.prefs.rules.iter().enumerate() {
            if i > 0 {
                rules = rules.child(rule())
            }
            rules = rules.child(pref(
                r.caption(),
                r.exe.to_string_lossy().into_owned(),
                row()
                    .gap(px(6.))
                    .child(
                        Switch::new(("rule-enabled", i), r.enabled).on_toggle(toggled(
                            cx,
                            move |s, v, _, cx| {
                                if let Some(item) = s.prefs.rules.get_mut(i) {
                                    item.enabled = v;
                                    s.changed(cx)
                                }
                            },
                        )),
                    )
                    .child(
                        action(("delete-rule", i), "移除此规则", Icon::Trash, false).on_click(
                            cx.listener(move |s, _, _, cx| {
                                if i < s.prefs.rules.len() {
                                    s.prefs.rules.remove(i);
                                    s.changed(cx)
                                }
                            }),
                        ),
                    ),
            ))
        }
        page = page.child(rules).child(subheading(
            "快捷键与数据",
            Icon::Lock,
            chart::tone(Metric::Disk),
        ));
        let mut privacy = group()
            .child(pref(
                "快捷键",
                "窗口内操作与可选的全局按键",
                Button::new("show-bindings", "查看…")
                    .on_click(cx.listener(|s, _, w, cx| s.present(Panel::Shortcuts, w, cx))),
            ))
            .child(rule())
            .child(self.setting(Flag::Stdio, cx));
        if self.prefs.stdio {
            let recent = self
                .access
                .last
                .as_ref()
                .map(|(t, name)| format!("{}   ·   {name}", timestamp(*t, "%m/%d %H:%M:%S")))
                .unwrap_or_else(|| "本次运行中尚未收到查询".into());
            privacy = privacy
                .child(rule())
                .child(entry("最近一次只读查询", recent));
            privacy = privacy.child(rule()).child(pref(
                "标准输入输出",
                "desktop-activity.exe --mcp",
                Button::new("copy-command", "复制命令").on_click(cx.listener(|s, _, _, cx| {
                    if let Ok(exe) = std::env::current_exe() {
                        cx.write_to_clipboard(ClipboardItem::new_string(format!(
                            "\"{}\" --mcp",
                            exe.display()
                        )));
                        s.toast("已复制本地命令", false, cx)
                    }
                })),
            ))
        }
        page = page.child(privacy).child(
            group()
                .child(pref(
                    "迁移偏好",
                    "只包含界面与采样偏好，保留本机的应用规则和授权",
                    row()
                        .gap(px(8.))
                        .child(
                            Button::new("import", "导入…")
                                .on_click(cx.listener(|s, _, w, cx| s.import_options(w, cx))),
                        )
                        .child(Button::new("export", "导出…").on_click(cx.listener(
                            move |s, _, _, cx| {
                                let copy = s.prefs.clone();
                                s.save_file(
                                    "活动监视器设置.json",
                                    move |path| copy.export(&path),
                                    cx,
                                )
                            },
                        ))),
                ))
                .child(rule())
                .child(pref(
                    "恢复默认",
                    "不会清除历史记录",
                    Button::new("reset", "恢复…")
                        .on_click(cx.listener(|s, _, w, cx| s.ask(Confirm::Defaults, w, cx))),
                )),
        );
        column().flex_1().child(page)
    }
    fn about(&self, cx: &mut Cx) -> Div {
        let mut sheet=page_scroll("about").child(column().py(px(22.)).gap(px(11.)).items_center()
            .child(badge_icon(Icon::Pulse,t::signal(),69.)).child(heading("活动监视器").text_size(px(22.)).line_height(px(31.)))
            .child(quiet(format!("MAC Desktop  ·  {}  ·  {}",env!("CARGO_PKG_VERSION"),std::env::consts::ARCH))))
            .child(group().child(entry("运行权限",if self.admin{"管理员"}else{"当前用户"})).child(rule())
                .child(entry("采样状态",format!("{} 个进程   ·   {} ms",self.frame.tasks.len(),self.frame.cycle_ms)))
                .child(rule()).child(entry("Windows",sysinfo::System::long_os_version().unwrap_or_default()))
                .child(rule()).child(entry("数据位置",profile::directory().to_string_lossy().into_owned())))
            .child(group().child(pref("源代码和许可","MITNC-1.0 · 依赖项使用各自许可",Button::new("source","项目主页").icon(Icon::External)
                .on_click(|_,_,cx|cx.open_url("https://github.com/ximu5004-source/MAC-Desktop-Community/tree/next/desktop-native"))))
                .child(rule()).child(pref("诊断摘要","只复制版本、计数、采样耗时和权限状态",
                    Button::new("diagnostics","复制").on_click(cx.listener(|s,_,_,cx|{
                        let f=&s.data.latest;
                        cx.write_to_clipboard(ClipboardItem::new_string(format!("MAC Desktop Activity {}\nadmin={} logical={} processes={} threads={} sample={}ms interval={}ms network_adapters={} gpu_engines={} services={} startup={}",
                            env!("CARGO_PKG_VERSION"),s.admin,f.cpu.logical.len(),f.tasks.len(),f.total_threads,f.cycle_ms,s.prefs.interval_ms,f.net.len(),f.engines.len(),s.sys.services.len(),s.sys.startup.items.len())));
                        s.toast("已复制诊断摘要",false,cx)
                    })))));
        for warning in self
            .frame
            .errors
            .iter()
            .chain(self.sys.failure.iter())
            .filter(|s| !s.is_empty())
        {
            sheet = sheet.child(quiet(warning.clone()).text_color(t::danger()))
        }
        column().flex_1().child(sheet)
    }
    pub(super) fn options_page(&self, cx: &mut Cx) -> Div {
        match self.page {
            Page::Widgets => self.widgets(cx),
            Page::Settings => self.settings(cx),
            _ => self.about(cx),
        }
    }
    pub(super) fn save_file(
        &mut self,
        name: &'static str,
        save: impl FnOnce(PathBuf) -> anyhow::Result<()> + Send + 'static,
        cx: &mut Cx,
    ) {
        if self.working {
            return;
        }
        let home = std::env::var_os("USERPROFILE")
            .map(PathBuf::from)
            .unwrap_or_else(profile::directory);
        let target = cx.prompt_for_new_path(&home, Some(name));
        self.working = true;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = match target.await {
                Ok(Ok(Some(path))) => {
                    cx.background_spawn(async move { save(path).map(|_| true) })
                        .await
                }
                Ok(Err(e)) => Err(e),
                _ => Ok(false),
            };
            let _ = weak.update(cx, |s, cx| {
                s.working = false;
                cx.notify();
                match result {
                    Ok(true) => s.toast("已导出到所选位置", false, cx),
                    Err(e) => s.error(e, cx),
                    _ => (),
                }
            });
        })
        .detach()
    }
    fn import_options(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.working {
            return;
        }
        let target = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("导入偏好".into()),
        });
        self.working = true;
        cx.notify();
        let current = self.prefs.clone();
        cx.spawn_in(w, async move |weak, cx| {
            let result = match target.await {
                Ok(Ok(Some(names))) if !names.is_empty() => {
                    cx.background_spawn(async move { current.import(&names[0]).map(Some) })
                        .await
                }
                Ok(Err(e)) => Err(e),
                _ => Ok(None),
            };
            let _ = weak.update_in(cx, |s, w, cx| {
                s.working = false;
                match result {
                    Ok(Some(next)) => {
                        s.prefs = next;
                        s.settings_refresh(w, cx);
                        s.toast("偏好已导入", false, cx)
                    }
                    Err(e) => s.error(e, cx),
                    _ => cx.notify(),
                }
            });
        })
        .detach()
    }
}
