use super::*;
use crate::settings_data::{self as data, Entry as Item, Op, Sheet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pane {
    Scale,
    Refresh,
    Graphics,
    Color,
    Wireless,
    Pair,
    Adapters,
    Proxy,
    Vpn,
    Installed,
    Programs,
    Defaults,
    Startup,
    Notifications,
    Account,
    SignIn,
    Privacy,
    Health,
    Firewall,
    Update,
    Devices,
    Printers,
    Time,
    Region,
    Fonts,
    Access,
    Environment,
    Processes,
    Control,
}
use Pane::*;
pub const ENTRIES: &[(Pane, &str, &str)] = &[
    (Scale, "分辨率、方向与缩放", "ms-settings:display"),
    (Refresh, "显示器与刷新率", "ms-settings:display-advanced"),
    (
        Graphics,
        "图形首选项",
        "ms-settings:display-advancedgraphics",
    ),
    (Color, "色彩管理", "colorcpl.exe"),
    (Wireless, "无线网络列表", "ms-settings:network-wifi"),
    (Pair, "蓝牙配对", "ms-settings:bluetooth"),
    (Adapters, "网络适配器", "ncpa.cpl"),
    (Proxy, "代理服务器", "ms-settings:network-proxy"),
    (Vpn, "VPN", "ms-settings:network-vpn"),
    (Installed, "已安装的应用", "ms-settings:appsfeatures"),
    (Programs, "程序和功能", "appwiz.cpl"),
    (Defaults, "默认应用", "ms-settings:defaultapps"),
    (Startup, "启动应用", "ms-settings:startupapps"),
    (Notifications, "通知权限", "ms-settings:notifications"),
    (Account, "账户信息", "ms-settings:yourinfo"),
    (SignIn, "登录选项", "ms-settings:signinoptions"),
    (Privacy, "隐私权限", "ms-settings:privacy"),
    (Health, "Windows 安全中心", "windowsdefender:"),
    (Firewall, "防火墙", "firewall.cpl"),
    (Update, "Windows 更新", "ms-settings:windowsupdate"),
    (Devices, "设备管理器", "devmgmt.msc"),
    (Printers, "打印机和扫描仪", "ms-settings:printers"),
    (Time, "日期和时间", "timedate.cpl"),
    (Region, "区域", "intl.cpl"),
    (Fonts, "字体", "ms-settings:fonts"),
    (Access, "辅助功能", "ms-settings:easeofaccess"),
    (
        Environment,
        "系统属性和环境变量",
        "SystemPropertiesAdvanced.exe",
    ),
    (Processes, "任务管理器", "taskmgr.exe"),
    (Control, "控制面板", "control.exe"),
];
impl Pane {
    pub(super) fn symbol(self, size: f32) -> AnyElement {
        let (code, color) = match self {
            Scale => ("\u{e7f4}", 0x287ce8),
            Refresh => ("\u{e895}", 0x2280de),
            Graphics => ("\u{e950}", 0x7961d6),
            Color => ("\u{e790}", 0xd4539a),
            Wireless => ("\u{e701}", 0x057cf3),
            Pair => ("\u{e702}", 0x127dea),
            Adapters => ("\u{e839}", 0x357fce),
            Proxy => ("\u{e774}", 0x5f6f86),
            Vpn => ("\u{e705}", 0x287be7),
            Installed => ("\u{e71d}", 0x3274ec),
            Programs => ("\u{e8fd}", 0x727785),
            Defaults => ("\u{e73e}", 0x168cdb),
            Startup => ("\u{e768}", 0x22a761),
            Notifications => ("\u{ea8f}", 0xe7394c),
            Account => ("\u{e77b}", 0x287dda),
            SignIn => ("\u{e72e}", 0x737688),
            Privacy => ("\u{e890}", 0x346bdc),
            Health => ("\u{ea18}", 0x208ce0),
            Firewall => ("\u{e814}", 0xe86535),
            Update => ("\u{e895}", 0x207dde),
            Devices => ("\u{e772}", 0x616c7f),
            Printers => ("\u{e749}", 0x787a87),
            Time => ("\u{e823}", 0x242735),
            Region => ("\u{e774}", 0x247fde),
            Fonts => ("\u{e8d2}", 0x505768),
            Access => ("\u{e776}", 0x197eec),
            Environment => ("\u{e713}", 0x6b7280),
            Processes => ("\u{e9d9}", 0x249d65),
            Control => ("\u{e90f}", 0x3876d1),
        };
        visual::system_symbol(code, size, color)
    }
    pub(super) fn summary(self) -> &'static str {
        match self {
            Scale => "屏幕方向、显示比例和推荐值",
            Refresh => "显示模式与硬件信息",
            Graphics => "为应用选择图形处理器",
            Color => "显示器的 ICC 配置文件",
            Wireless => "查找附近的 Wi-Fi 网络",
            Pair => "查找设备、配对和查看连接状态",
            Adapters => "连接状态、传输速率和 IP 地址",
            Proxy => "手动代理和例外地址",
            Vpn => "虚拟专用网络连接",
            Installed => "桌面应用和 Microsoft Store 应用",
            Programs => "版本、发布者与应用维护",
            Defaults => "文件类型和协议关联",
            Startup => "登录时自动运行的应用",
            Notifications => "系统通知与各应用的发送权限",
            Account => "当前用户、账户域和个人文件夹",
            SignIn => "Windows Hello 和身份验证",
            Privacy => "相机、麦克风、位置等访问权限",
            Health => "查看各项保护功能的状态",
            Firewall => "域网络、专用网络和公用网络",
            Update => "检查更新和查看安装历史",
            Devices => "已连接的硬件与驱动程序",
            Printers => "打印队列和扫描设备",
            Time => "本地时间和时区",
            Region => "区域、日期和时间格式",
            Fonts => "查看本机字体并预览字形",
            Access => "键盘、鼠标和视觉效果",
            Environment => "计算机信息与用户变量",
            Processes => "进程与内存使用情况",
            Control => "按功能查找系统管理工具",
        }
    }

    pub fn target(route: &str) -> Option<Self> {
        ENTRIES.iter().find(|e| e.2 == route).map(|e| e.0)
    }
    pub fn title(self) -> &'static str {
        ENTRIES[self as usize].1
    }
    pub fn route(self) -> &'static str {
        ENTRIES[self as usize].2
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Location {
    page: Page,
    search: String,
    catalog: (Option<&'static str>, u8, usize),
    pane: Option<Pane>,
    filter: String,
    offset: usize,
}
#[derive(Default)]
struct Navigation {
    back: Vec<Location>,
    forward: Vec<Location>,
}
impl Navigation {
    fn visit(&mut self, from: Location) {
        self.forward.clear();
        if self.back.last() != Some(&from) {
            if self.back.len() == 64 {
                self.back.remove(0);
            }
            self.back.push(from)
        }
    }
    fn step(&mut self, now: Location, forward: bool) -> Option<Location> {
        let (src, dest) = if forward {
            (&mut self.forward, &mut self.back)
        } else {
            (&mut self.back, &mut self.forward)
        };
        let to = src.pop()?;
        dest.push(now);
        Some(to)
    }
}
pub struct Details {
    pub pane: Option<Pane>,
    history: Navigation,
    sheet: Sheet,
    pub revision: usize,
    seq: usize,
    loading: bool,
    pub(super) applying: bool,
    message: String,
    page: usize,
    filter: Entity<TextInput>,
    inputs: [Entity<TextInput>; 2],
    draft: Option<Op>,
    sample: Option<String>,
}
impl Details {
    pub fn new(cx: &mut Context<Desktop>) -> Self {
        let filter = cx.new(|cx| TextInput::new("筛选当前列表", cx));
        cx.subscribe(&filter, |d, _, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Cancel) && d.details.pane.is_some() {
                d.detail_back(cx);
                return;
            }
            if matches!(e, InputEvent::Changed) {
                d.details.page = 0;
                d.details.revision = d.details.revision.wrapping_add(1);
                cx.emit(crate::Redraw::Settings);
            }
        })
        .detach();
        let inputs = std::array::from_fn(|_| cx.new(|cx| TextInput::new("", cx)));
        for input in &inputs {
            cx.subscribe(input, |d, _, e: &InputEvent, cx| {
                if matches!(e, InputEvent::Cancel)
                    && d.details.draft.is_some()
                    && !d.details.applying
                {
                    d.detail_back(cx)
                }
            })
            .detach();
        }
        Self {
            pane: None,
            history: Navigation::default(),
            sheet: Default::default(),
            revision: 0,
            seq: 0,
            loading: false,
            applying: false,
            message: String::new(),
            page: 0,
            filter,
            inputs,
            draft: None,
            sample: None,
        }
    }
    pub fn tick_clock(&mut self) -> bool {
        if self.pane != Some(Time) {
            return false;
        }
        let Some(entry) = self.sheet.top.first_mut() else {
            return false;
        };
        let time = data::local_time();
        if entry.value == time {
            return false;
        }
        entry.value = time;
        true
    }
    pub fn can_filter(&self, cx: &App) -> bool {
        self.pane.is_some()
            && self.draft.is_none()
            && (self.sheet.rows.len() > 8 || !self.filter.read(cx).text().trim().is_empty())
    }
    pub fn focus_filter(&self, w: &mut Window, cx: &mut Context<Desktop>) {
        w.focus(&self.filter.focus_handle(cx), cx)
    }
    pub fn input_focused(&self, w: &Window, cx: &App) -> bool {
        (self.can_filter(cx) && self.filter.focus_handle(cx).is_focused(w))
            || (self.draft.is_some()
                && self.inputs.iter().any(|i| i.focus_handle(cx).is_focused(w)))
    }
    pub fn reset(&mut self) {
        self.pane = None;

        self.sheet = Default::default();
        self.seq = self.seq.wrapping_add(1);
        self.loading = false;
        self.message.clear();
        self.draft = None;
        self.sample = None;
        self.page = 0;
    }
}
fn field(input: &Entity<TextInput>, is_search: bool, w: &Window, cx: &Context<Desktop>) -> Div {
    desktop_kit::components::search_frame(
        input.focus_handle(cx).is_focused(w),
        !input.read(cx).text().is_empty(),
    )
    .h(px(32.))
    .rounded(px(9.))
    .when(is_search, |d| {
        d.child(glyph(Icon::Search, 15., theme::text_muted()))
    })
    .child(input.clone())
}

pub(super) fn links(first: Pane, last: Pane, cx: &Context<Desktop>) -> Div {
    settings_group().children(
        ENTRIES[first as usize..=last as usize]
            .iter()
            .map(|&(pane, _, _)| navigation(pane, cx)),
    )
}

pub(super) fn navigation(pane: Pane, cx: &Context<Desktop>) -> AnyElement {
    div()
        .id(("details", pane as usize))
        .flex()
        .h(px(57.))
        .gap(px(11.))
        .flex_none()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .px(px(14.))
        .relative()
        .child(row_separator())
        .rounded(px(glass::CARD_RADIUS - 1.))
        .hover(|s| s.bg(theme::wash()))
        .on_click(cx.listener(move |d, _, _, cx| d.open_detail(pane, cx)))
        .child(pane.symbol(29.))
        .child(visual::captions(pane.title(), pane.summary()))
        .child(glyph(Icon::ChevronRight, 15., theme::text_muted()))
        .into_any_element()
}
impl Desktop {
    fn settings_location(&self, cx: &App) -> Location {
        Location {
            page: self.page,
            search: self.settings_input.read(cx).text().to_string(),
            catalog: self.browser.location(),
            pane: self.details.pane,
            filter: if self.details.pane.is_some() {
                self.details.filter.read(cx).text().to_string()
            } else {
                String::new()
            },
            offset: self.details.page,
        }
    }
    pub(crate) fn remember_settings(&mut self, cx: &App) {
        let from = self.settings_location(cx);
        self.details.history.visit(from);
    }
    pub(crate) fn navigate_settings(&mut self, forward: bool, cx: &mut Context<Self>) {
        if self.details.applying {
            return;
        }
        if !forward && self.details.draft.is_some() {
            self.detail_back(cx);
            return;
        }
        if self.trial.is_some() {
            self.end_trial(false, cx);
        }
        let current = self.settings_location(cx);
        let Some(to) = self.details.history.step(current, forward) else {
            return;
        };
        self.restore_search(to.page, to.search, cx);
        self.browser
            .update(to.catalog.0, to.catalog.1, to.catalog.2);
        if let Some(pane) = to.pane {
            self.enter_detail(pane, cx);
            self.details
                .filter
                .update(cx, |q, cx| q.set_text(to.filter, cx));
            self.details.page = to.offset;
        }
        cx.emit(crate::Redraw::Settings);
    }
    pub(super) fn navigation_buttons(&self, cx: &Context<Self>) -> Div {
        let history = &self.details.history;
        let back =
            (!history.back.is_empty() || self.details.draft.is_some()) && !self.details.applying;
        let next =
            !history.forward.is_empty() && self.details.draft.is_none() && !self.details.applying;
        let arrow = |forward: bool, enabled: bool| {
            div()
                .id(("nav", forward as usize))
                .flex()
                .items_center()
                .justify_center()
                .size(px(32.))
                .rounded_full()
                .when(enabled, |d| {
                    d.cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .on_click(cx.listener(move |d, _, _, cx| d.navigate_settings(forward, cx)))
                })
                .child(
                    div()
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(14.))
                        .text_color(if enabled {
                            theme::text()
                        } else {
                            theme::text_disabled()
                        })
                        .child(if forward { "\u{e76c}" } else { "\u{e76b}" }),
                )
        };
        div()
            .flex()
            .items_center()
            .flex_none()
            .rounded_full()
            .border_1()
            .border_color(theme::line())
            .bg(theme::wash())
            .child(arrow(false, back))
            .child(div().w(px(1.)).h(px(15.)).bg(theme::line_strong()))
            .child(arrow(true, next))
    }
    pub fn open_detail(&mut self, pane: Pane, cx: &mut Context<Self>) {
        if self.trial.is_some() {
            return;
        }
        if self.details.pane != Some(pane) {
            self.remember_settings(cx);
        }
        self.enter_detail(pane, cx)
    }
    fn enter_detail(&mut self, pane: Pane, cx: &mut Context<Self>) {
        self.cancel_settings_password();
        self.dragging_slider.reset();
        let s = &mut self.details;
        s.pane = Some(pane);
        s.revision = s.revision.wrapping_add(1);
        s.sheet = Default::default();
        s.page = 0;
        s.draft = None;
        s.sample = None;
        s.message.clear();
        s.filter.update(cx, |input, cx| input.set_text("", cx));
        if matches!(pane, Scale | Refresh | Color) && self.trial.is_none() {
            self.sync_monitor(cx);
        }
        self.load_detail(cx);
    }
    pub fn detail_back(&mut self, cx: &mut Context<Self>) {
        if self.cancel_settings_password() {
            cx.emit(crate::Redraw::Settings);
            return;
        }
        if self.trial.is_some() {
            self.end_trial(false, cx);
        }
        if self.details.draft.take().is_some() {
            self.details.message.clear();
            self.clear_detail_inputs(cx);
        } else if !self.details.history.back.is_empty() {
            self.navigate_settings(false, cx);
        } else {
            self.details.reset();
        }
        cx.emit(crate::Redraw::Settings);
    }
    pub fn reload_settings(&mut self, cx: &mut Context<Self>) {
        if self.details.applying {
            return;
        }
        if self.details.pane == Some(Wireless) {
            self.scan_wifi(true, cx);
        }
        self.refresh_devices(cx);
        self.refresh_tasks(cx);
        if self.details.pane.is_some() {
            if matches!(self.details.pane, Some(Scale | Refresh | Color)) && self.trial.is_none() {
                self.sync_monitor(cx)
            }
            self.details.message.clear();
            self.load_detail(cx);
        } else if self.visible_settings_page(cx) == Some(Display) && self.trial.is_none() {
            self.sync_monitor(cx);
        }
        cx.emit(crate::Redraw::Settings);
    }
    pub fn load_detail(&mut self, cx: &mut Context<Self>) {
        let Some(pane) = self.details.pane else {
            return;
        };
        let s = &mut self.details;
        s.seq = s.seq.wrapping_add(1);
        let seq = s.seq;
        s.loading = true;
        if matches!(pane, Wireless | Pair) {
            self.refresh_wireless(cx);
        }
        let monitor = self.chosen.map(|m| m.device);
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { data::read(pane, monitor) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.details.seq != seq || d.details.pane != Some(pane) {
                    return;
                }
                d.details.loading = false;
                match result {
                    Ok(sheet) => {
                        d.details.sheet = sheet;
                    }
                    Err(e) => {
                        d.details.sheet = Default::default();
                        d.details.message = format!("读取失败 · {e}");
                    }
                }
                cx.emit(crate::Redraw::Settings);
            });
        })
        .detach();
        cx.emit(crate::Redraw::Settings)
    }
    fn detail_action(&mut self, op: Op, w: &mut Window, cx: &mut Context<Self>) {
        if self.details.applying || self.trial.is_some() {
            return;
        }
        match op {
            Op::Page(page) => self.select_page(page, cx),
            Op::Pane(p) => self.open_detail(p, cx),
            Op::Monitor(mode) => {
                self.select_monitor(mode.device, cx);
            }
            Op::Activity(view) => {
                if let Err(e) = view.open(0) {
                    self.details.message = e;
                }
                cx.notify();
            }
            Op::External(path) => {
                if let Err(e) = shell::open(&path) {
                    self.details.message = e;
                }
                cx.notify();
            }
            Op::FontSample(name) => {
                self.details.sample = (self.details.sample.as_ref() != Some(&name)).then_some(name);
                cx.notify();
            }
            Op::Clipboard(text) => {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
                self.details.message = "已复制".into();
                cx.notify();
            }

            Op::SelectExe => {
                if let Some(path) = data::choose_exe(w) {
                    self.detail_action(Op::Gpu(path, 0), w, cx)
                }
            }
            other => {
                self.details.message.clear();
                if let Some(form) = other.form() {
                    for (i, (_, value)) in form.fields.iter().enumerate() {
                        self.details.inputs[i].update(cx, |input, cx| input.set_text(value, cx));
                    }
                    self.details.draft = Some(other);
                    if !form.fields.is_empty() {
                        w.focus(&self.details.inputs[0].focus_handle(cx), cx);
                    }
                    self.details.revision = self.details.revision.wrapping_add(1);
                    cx.notify()
                } else {
                    self.apply_detail(other, cx)
                }
            }
        }
    }
    fn clear_detail_inputs(&mut self, cx: &mut Context<Self>) {
        for input in &self.details.inputs {
            input.update(cx, |v, cx| v.set_text("", cx));
        }
    }
    fn apply_detail(&mut self, op: Op, cx: &mut Context<Self>) {
        if self.details.applying || self.trial.is_some() {
            return;
        }
        let values = std::array::from_fn(|i| self.details.inputs[i].read(cx).text().to_string());
        let pane = self.details.pane;
        let version = self.details.seq;
        let toggle = matches!(
            &op,
            Op::Access(..) | Op::Startup(..) | Op::Notify(..) | Op::Toast(..)
        );
        self.details.applying = true;
        self.details.message.clear();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { data::run(op, values) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.details.applying = false;
                if pane == d.details.pane && version == d.details.seq {
                    match result {
                        Ok(note) => {
                            d.clear_detail_inputs(cx);
                            d.details.draft = None;
                            if toggle {
                                d.report(note);
                            } else {
                                d.details.message = note;
                            }
                            d.load_detail(cx);
                        }
                        Err(e) => d.details.message = format!("未能完成操作 · {e}"),
                    }
                } else if let Err(e) = result {
                    d.report(e)
                }
                cx.notify()
            });
        })
        .detach();
        cx.notify();
    }
    fn item_view(&self, item: &Item, idx: usize, cx: &Context<Self>) -> Div {
        if self.details.pane == Some(Control) && item.actions.len() == 1 {
            let op = item.actions[0].1.clone();
            let art = match op {
                Op::Pane(p) => Some(p.symbol(28.)),
                Op::Page(p) => {
                    let (_, icon, color, _, _) = PAGES[p as usize];
                    Some(visual::page_icon(p, icon, color, 28.))
                }
                _ => None,
            };
            if let Some(art) = art {
                return div().relative().flex_none().child(row_separator()).child(
                    div()
                        .id(("control-entry", idx))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash()))
                        .flex()
                        .items_center()
                        .h(px(54.))
                        .px(px(14.))
                        .gap(px(11.))
                        .child(art)
                        .child(if item.value.is_empty() {
                            div().min_w_0().flex_1().truncate().child(item.name.clone())
                        } else {
                            visual::captions(item.name.clone(), item.value.clone())
                        })
                        .child(glyph(Icon::ChevronRight, 15., theme::text_muted()))
                        .on_click(
                            cx.listener(move |d, _, w, cx| d.detail_action(op.clone(), w, cx)),
                        ),
                );
            }
        }
        let preview =
            self.details.pane == Some(Fonts) && self.details.sample.as_ref() == Some(&item.name);
        let mut line = div()
            .relative()
            .flex()
            .flex_none()
            .min_h(px(47.))
            .items_center()
            .gap(px(8.))
            .px(px(14.))
            .py(px(9.))
            .child(row_separator())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(div().truncate().child(item.name.clone()))
                    .when(!item.value.is_empty(), |d| {
                        d.child(sub(item.value.clone()).truncate())
                    })
                    .when(preview, |d| {
                        let face = item
                            .name
                            .split(" (")
                            .next()
                            .unwrap_or(&item.name)
                            .split(" & ")
                            .next()
                            .unwrap_or(&item.name);
                        let family = face.trim_end_matches(" Italic").trim_end_matches(" Bold");
                        d.child(
                            div()
                                .pt(px(6.))
                                .pb(px(5.))
                                .truncate()
                                .text_size(px(26.))
                                .font_family(family.to_owned())
                                .when(face.contains(" Bold"), |v| v.font_weight(FontWeight::BOLD))
                                .when(face.ends_with(" Italic"), |v| v.italic())
                                .child("Aa Bb Cc  0123456789  春江花月夜"),
                        )
                    }),
            );
        if let Some(state) = item.indicator {
            use data::Indicator::*;
            line = match state {
                Fraction(n) => line.child(
                    div()
                        .w(px(115.))
                        .flex_none()
                        .child(visual::meter(n, theme::signal())),
                ),
                _ => line.child(
                    div()
                        .size(px(9.))
                        .mx(px(6.))
                        .rounded_full()
                        .bg(match state {
                            Active => rgb(0x2bb56d),
                            Attention => rgb(0xf18b28),
                            _ => theme::text_muted(),
                        }),
                ),
            };
        }
        for (j, (label, op)) in item.actions.iter().enumerate() {
            let op = op.clone();
            if let Op::Access(_, next)
            | Op::Startup(_, _, next)
            | Op::Notify(_, next)
            | Op::Toast(next) = &op
            {
                let weak = cx.weak_entity();
                line = line.child(
                    Switch::new(("setting-switch", idx * 10 + j), !*next)
                        .label(item.name.clone())
                        .key_stop()
                        .disabled(self.details.applying || self.details.loading)
                        .on_toggle(move |_, _, cx| {
                            let _ = weak.update(cx, |d, cx| d.apply_detail(op.clone(), cx));
                        }),
                );
                continue;
            }
            line = line.child(
                Button::new(
                    ("setting-op", idx * 10 + j),
                    if preview && matches!(op, Op::FontSample(_)) {
                        "收起"
                    } else {
                        *label
                    },
                )
                .disabled(self.details.applying || self.details.loading)
                .on_click(cx.listener(move |d, _, w, cx| d.detail_action(op.clone(), w, cx))),
            );
        }
        line
    }
    pub(super) fn detail_body(
        &self,
        pane: Pane,
        w: &Window,
        mut body: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let s = &self.details;
        if !s.message.is_empty() {
            body = body.child(settings_group().child(div().p(px(13.)).child(s.message.clone())));
        }
        if s.applying {
            body = body.child(sub("正在处理，请稍候…"));
        }
        if let Some(op) = &s.draft
            && let Some(form) = op.form()
        {
            let mut card = settings_group()
                .p(px(16.))
                .gap(px(10.))
                .child(heading(form.title))
                .child(sub(form.note));
            for (i, (label, _)) in form.fields.iter().enumerate() {
                card = card.child(*label).child(field(&s.inputs[i], false, w, cx));
            }
            let action = op.clone();
            let buttons = div()
                .flex()
                .gap(px(8.))
                .justify_end()
                .child(
                    Button::new("cancel-edit", "取消")
                        .disabled(s.applying)
                        .on_click(cx.listener(|d, _, _, cx| d.detail_back(cx))),
                )
                .child(
                    Button::new("apply-edit", form.submit)
                        .variant(ButtonVariant::Primary)
                        .disabled(s.applying)
                        .on_click(
                            cx.listener(move |d, _, _, cx| d.apply_detail(action.clone(), cx)),
                        ),
                );
            card = card.child(buttons);
            if let Op::Gpu(path, _) = op {
                card = card.child(
                    div().flex().gap(px(9.)).justify_end().children(
                        [(1, "节能"), (2, "高性能")]
                            .into_iter()
                            .map(|(mode, name)| {
                                let action = Op::Gpu(path.clone(), mode);
                                Button::new(("gpu-choice", mode as usize), name)
                                    .disabled(s.applying)
                                    .on_click(cx.listener(move |d, _, _, cx| {
                                        d.apply_detail(action.clone(), cx)
                                    }))
                            }),
                    ),
                );
            }
            return body.child(card);
        }
        if matches!(pane, Scale | Refresh) {
            body = body.child(self.monitor_preview(cx));
        }
        if pane == Wireless {
            body = body
                .child(settings_group().child(self.toggle_row(Wifi, cx)))
                .child(self.network_panel(radios::Place::Settings, w, cx));
        }
        if pane == Pair {
            body = body
                .child(settings_group().child(self.toggle_row(Bluetooth, cx)))
                .child(self.bluetooth_panel(cx));
        }
        let sheet = &s.sheet;
        if !sheet.note.is_empty() {
            body = body.child(sub(sheet.note.clone()))
        }
        if !sheet.top.is_empty() {
            body = body.child(
                settings_group().children(
                    sheet
                        .top
                        .iter()
                        .enumerate()
                        .map(|(i, item)| self.item_view(item, i, cx)),
                ),
            )
        }
        if s.loading {
            body = body.child(sub("正在读取本机设置…"));
        }
        let q = s.filter.read(cx).text().trim().to_lowercase();
        let rows = sheet
            .rows
            .iter()
            .filter(|r| {
                q.is_empty()
                    || r.name.to_lowercase().contains(&q)
                    || r.value.to_lowercase().contains(&q)
            })
            .collect::<Vec<_>>();
        const LIMIT: usize = 24;
        let pages = rows.len().div_ceil(LIMIT).max(1);
        let page = s.page.min(pages - 1);
        if s.can_filter(cx) {
            let mut nav = div()
                .flex()
                .items_center()
                .gap(px(10.))
                .flex_none()
                .child(field(&s.filter, true, w, cx).flex_1().min_w_0())
                .child(sub(format!("{} 项", rows.len())));
            if pages > 1 {
                nav = nav.child(sub(format!("{} / {pages}", page + 1)));
                for (i, (name, to)) in [
                    ("上一页", page.saturating_sub(1)),
                    ("下一页", (page + 1).min(pages - 1)),
                ]
                .into_iter()
                .enumerate()
                {
                    nav = nav.child(
                        Button::new(("detail-page", i), name)
                            .disabled(to == page)
                            .on_click(cx.listener(move |d, _, _, cx| {
                                d.details.page = to;
                                d.details.revision = d.details.revision.wrapping_add(1);
                                cx.notify();
                            })),
                    );
                }
            }
            body = body.child(nav);
        }
        if !rows.is_empty() {
            body = body.child(
                settings_group().children(
                    rows.into_iter()
                        .enumerate()
                        .skip(page * LIMIT)
                        .take(LIMIT)
                        .map(|(i, item)| self.item_view(item, sheet.top.len() + i, cx)),
                ),
            );
        } else if !q.is_empty() {
            body = body.child(visual::empty_state(Icon::Search, "没有匹配的项目"))
        } else if !s.loading && !sheet.empty.is_empty() {
            body = body.child(visual::empty_state(Icon::Info, sheet.empty))
        }
        if let Some(item) = &sheet.footer {
            body = body.child(settings_group().child(self.item_view(
                item,
                sheet.top.len() + sheet.rows.len(),
                cx,
            )))
        }
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{ENTRIES, Location, Navigation, Page, Pane};
    use std::collections::HashSet;
    #[test]
    fn navigation_preserves_search_filter_and_pagination() {
        let mut history = Navigation::default();
        let origin = Location {
            page: Page::Index,
            search: "设备".into(),
            catalog: (Some("系统"), 1, 2),
            pane: None,
            filter: String::new(),
            offset: 0,
        };
        let first = Location {
            pane: Some(Pane::Devices),
            filter: "USB".into(),
            offset: 2,
            ..origin.clone()
        };
        let nested = Location {
            pane: Some(Pane::Printers),
            filter: String::new(),
            offset: 0,
            ..origin.clone()
        };
        history.visit(origin.clone());
        history.visit(first.clone());
        assert_eq!(history.step(nested.clone(), false), Some(first.clone()));
        assert_eq!(history.step(first.clone(), false), Some(origin.clone()));
        assert_eq!(history.step(origin, true), Some(first.clone()));
        history.visit(first.clone());
        assert!(history.step(nested, true).is_none());
    }
    #[test]
    fn every_settings_row_has_its_own_destination() {
        let mut routes = HashSet::new();
        for (i, &(pane, title, route)) in ENTRIES.iter().enumerate() {
            assert_eq!(pane as usize, i);
            assert!(routes.insert(route));
            assert_eq!(Pane::target(route), Some(pane));
            assert_eq!(pane.title(), title);
            assert!(!pane.summary().is_empty());
        }
        assert_eq!(routes.len(), 29);
    }
}
