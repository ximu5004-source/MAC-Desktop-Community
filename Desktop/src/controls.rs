use super::*;
#[derive(Default)]
pub struct ScrollRegion {
    last: Cell<usize>,
    handle: ScrollHandle,
    drag: desktop_kit::scrollbar::ScrollbarDrag,
}
impl ScrollRegion {
    pub fn wrap(&self, content: Stateful<Div>, key: usize, fill: bool) -> Div {
        if self.last.replace(key) != key {
            self.handle.set_offset(point(px(0.), px(0.)));
        }
        div()
            .relative()
            .flex()
            .flex_col()
            .min_h_0()
            .when(fill, |v| v.flex_1())
            .child(content.track_scroll(&self.handle))
            .child(desktop_kit::scrollbar::scrollbar(
                self.handle.clone(),
                self.drag.clone(),
            ))
    }
}
mod backgrounds_ui;
mod concentrate;
mod hot_corners;
#[cfg(all(test, feature = "visual-tests"))]
pub(crate) use hot_corners::PICK_NOTICE;
pub mod detail;
pub mod index;
mod monitors;
mod popups;
mod presentation;
#[cfg(test)]
pub(crate) use backgrounds_ui::WIDGETS_SETTINGS;
#[cfg(test)]
pub(crate) use concentrate::FOCUS_SETTINGS;
#[cfg(test)]
pub(crate) use presentation::{MESSAGE_SETTINGS, MOTION_SETTINGS, SECONDS_SETTINGS};
mod quick;
mod radios;
pub(crate) use quick::Editor as QuickEditor;
mod readouts;
mod visual;
#[cfg(test)]
thread_local! {
    pub(crate) static FOLDER_COLOR: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static LOGIN_BUTTON: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static GLASS_RAIL: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    pub(crate) static GLASS_TINT_RESET: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static DOCK_RAIL: Cell<Option<Bounds<Pixels>>> = const { Cell::new(None) };
    pub(crate) static DOCK_TINT_RESET: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static MAXIMIZED_MENU_BUTTON: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static FULLSCREEN_BUTTON: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
    pub(crate) static ISLAND_VISIBLE_BUTTON: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
}
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Page {
    General,
    Appearance,
    Desktop,
    MenuBar,
    Backdrop,
    Display,
    Sound,
    Network,
    Input,
    Accessibility,
    Power,
    Storage,
    Apps,
    Notifications,
    Focus,
    Security,
    More,
    Index,
}
use Page::{
    Apps, Desktop as DeskPage, Display, General, Input, More, Network, Power, Security, Sound,
    Storage,
};
pub const DEFAULT_ACCENT: u32 = 0x0878ec;
pub fn sync_appearance(choice: Option<bool>) -> bool {
    let dark = choice.unwrap_or_else(system::dark);
    if dark == theme::is_dark() {
        return false;
    }
    theme::set_dark(dark);
    true
}
pub const PAGES: [(Page, Icon, u32, &str, &str); 18] = [
    (
        General,
        Icon::Settings,
        0x647186,
        "通用",
        "电脑 系统 关于 内存 版本 信息 开机自启动 登录时自动启动 随系统启动 MAC Desktop 诊断 日志 反馈 报错 log 默认工具 Arke 文件管理器 文件资源管理器 Argus 活动监视器 任务管理器 文件管理器设置 活动监视器设置 搜索与索引 文件名索引 搜索索引 监视组件 性能历史 Windows 集成 剪贴板历史记录 贴靠窗口 拖动时显示窗口内容 最近打开的项目",
    ),
    (
        Page::Appearance,
        Icon::Sun,
        0x007aff,
        "外观",
        "主题 透明度 不透明度 玻璃 液态玻璃 面板不透明度 Dock 透明度 Dock 不透明度 Dock透明度 Dock不透明度 程序坞 底栏透明度 Liquid Glass 深色 浅色 自动 强调色 高亮 色调 颜色 文件夹颜色 桌面文件夹颜色 目录颜色 文件夹外观",
    ),
    (
        DeskPage,
        Icon::KfDesktop,
        0x126cfa,
        "桌面与 Dock",
        "触发角 屏幕角 热角 hot corners Windows 任务栏 开始菜单 搜索 Arke 资源管理器 启动台 固定 自动隐藏 图标 大小 放大 顶栏 灵动岛 悬停 弹跳 打开应用时弹跳 指示灯 运行指示 标记 显示桌面项目 隐藏桌面文件 隐藏图标 演示 录屏 macOS 桌面模式 堆叠 整理盒 文件夹 背景 显示窗口数量角标 蓝色角标 窗口数 全屏时隐藏顶栏和 Dock F11 全屏隐藏 底栏 窗口最大化时隐藏 Dock 窗口最大化时隐藏顶栏 最大化隐藏顶栏 窗口最大化时保留灵动岛 全屏隐藏灵动岛 最大化保留灵动岛 中央胶囊",
    ),
    (
        Page::MenuBar,
        Icon::Menu,
        0x16191f,
        "菜单栏",
        "顶栏 时钟 秒钟 时间格式 24 小时 12 小时 星期 日期 动画速度 灵动岛 歌词 播放器 显示窗口标题 输入法 按钮 控制中心",
    ),
    (
        Page::Backdrop,
        Icon::Image,
        0x2395c4,
        "墙纸与小组件",
        "桌面背景 墙纸 壁纸 系统 动态壁纸 轮换 相册 照片 图片 自定义 随机 小组件 日历 天气 待办事项 时钟 widget wallpaper",
    ),
    (
        Display,
        Icon::Sun,
        0x0079ed,
        "显示器",
        "亮度 夜间模式 HDR 分辨率 刷新率 缩放 高级显示 屏幕",
    ),
    (
        Sound,
        Icon::Volume,
        0xe94158,
        "声音",
        "音量 麦克风 静音 扬声器 混音器 耳机 播放 录制 输出 输入",
    ),
    (
        Network,
        Icon::Globe,
        0x147ce8,
        "网络与蓝牙",
        "Wi-Fi wifi 蓝牙 Bluetooth 热点 网络适配器 IP 代理 VPN 以太网",
    ),
    (
        Input,
        Icon::Window,
        0x737c92,
        "鼠标与键盘",
        "光标 指针 滚轮 双击 延迟 触控板 输入法 语言 速度 主按钮 使用右键 增强指针精度 滚动非活动窗口 键入时隐藏指针 截图 Print Screen 访问键 全局快捷键 热键 Win+S Win+空格 Ctrl Alt",
    ),
    (
        Page::Accessibility,
        Icon::Info,
        0x007aff,
        "辅助功能",
        "减弱动态效果 减少动态效果 减少动画 降低透明度 减少透明度 视觉 辅助使用 系统动画 菜单动画 工具提示动画 窗口阴影 始终显示滚动条 粘滞键 筛选键 切换键 鼠标指针轨迹 定位指针",
    ),
    (
        Power,
        Icon::Bolt,
        0x16ab62,
        "电源与睡眠",
        "电池 关屏 节能 休眠 接通电源 电源计划",
    ),
    (
        Storage,
        Icon::Drive,
        0x747c8b,
        "存储空间",
        "硬盘 磁盘 文件 资源管理器 Arke 清理 卷",
    ),
    (
        Apps,
        Icon::ViewGrid,
        0x495773,
        "应用",
        "关闭窗口 资源管理器 内置应用 卸载 程序和功能 默认应用 启动 自启动 应用与通知",
    ),
    (
        Page::Notifications,
        Icon::Tray,
        0xf4444f,
        "通知",
        "显示预览 免打扰 勿扰模式 消息 提醒 灵动岛通知 未读 微信 企业微信 企微 WeChat WeCom 飞书 Feishu Lark 通知中心",
    ),
    (
        Page::Focus,
        Icon::Clock,
        0x6359d4,
        "专注模式",
        "勿扰 时段 免打扰 计划 定时 时间 睡眠 工作日 周末 一小时 控制中心 Focus",
    ),
    (
        Security,
        Icon::Lock,
        0x2575cf,
        "隐私与安全",
        "更新 账户 权限 密码 安全中心 防火墙",
    ),
    (
        More,
        Icon::Menu,
        0x8055d7,
        "更多系统工具",
        "控制面板 日期 时间 字体 设备管理器 打印机 区域 辅助功能 文件夹选项 系统属性 环境变量 管理工具",
    ),
    (
        Page::Index,
        Icon::ViewGrid,
        0x0d91a6,
        "全部设置",
        "所有设置 Windows 控制面板 设置目录",
    ),
];
impl Page {
    pub(crate) fn search_page(query: &str) -> Option<Self> {
        let query = query.trim();
        if query.is_empty() {
            None
        } else {
            Self::matching(query).first().copied()
        }
    }

    pub fn matching(q: &str) -> Vec<Self> {
        let mut pages: Vec<_> = PAGES
            .iter()
            .filter(|(_, _, _, name, keys)| {
                q.is_empty() || catalog::matches_query(&format!("{name} {keys}"), q)
            })
            .map(|p| p.0)
            .collect();
        // Specific local controls take precedence over generic Windows
        // catalogue matches. Exact section names always lead the results.
        let term = q.trim();
        let preferred = PAGES
            .iter()
            .find(|p| p.3.eq_ignore_ascii_case(term))
            .map(|p| p.0)
            .or_else(
                || match term.to_ascii_lowercase().replace(' ', "").as_str() {
                    "dock" | "程序坞" => Some(Page::Desktop),
                    "dock不透明度" | "dock透明度" | "底栏透明度" | "程序坞透明度"
                    | "面板不透明度" | "玻璃不透明度" | "液态玻璃" => {
                        Some(Page::Appearance)
                    }
                    _ => None,
                },
            )
            .or(match term {
                "文件管理器设置"
                | "活动监视器设置"
                | "搜索与索引"
                | "文件名索引"
                | "搜索索引"
                | "监视组件"
                | "性能历史"
                | "Windows 集成" => Some(Page::General),
                "触发角" | "热角" | "屏幕角" => Some(Page::Desktop),
                "灵动岛通知" | "通知预览" | "消息提醒" | "显示预览" => {
                    Some(Page::Notifications)
                }
                "墙纸" | "壁纸" | "背景" | "桌面背景" | "小组件" | "天气" | "日历" | "相册" => {
                    Some(Page::Backdrop)
                }
                "勿扰" | "勿扰模式" | "免打扰" | "专注" | "定时" => Some(Page::Focus),
                "动画速度" | "日期" | "时钟" | "星期" | "歌词" | "秒钟" => {
                    Some(Page::MenuBar)
                }
                "降低透明度" | "减弱动态效果" | "减少动态效果" | "减少透明度" => {
                    Some(Page::Accessibility)
                }
                _ => None,
            });
        if let Some(page) = preferred {
            pages.retain(|p| *p != page);
            pages.insert(0, page);
        }
        if !term.is_empty() && index::has_match(q) && preferred != Some(Page::Index) {
            pages.retain(|p| *p != Page::Index);
            // Keep bar visibility controls ahead of matching Windows settings.
            let local = preferred.is_some()
                || matches!(
                    pages.first(),
                    Some(
                        Page::MenuBar
                            | Page::Accessibility
                            | Page::Notifications
                            | Page::Focus
                            | Page::Backdrop
                    )
                )
                || (pages.first() == Some(&Page::General)
                    && matches!(
                        q.trim().to_ascii_lowercase().as_str(),
                        "arke"
                            | "argus"
                            | "任务管理器"
                            | "活动监视器"
                            | "文件管理器"
                            | "文件资源管理器"
                    ))
                || pages.first() == Some(&Page::Desktop)
                    && (q.contains("最大化")
                        || q.contains("顶栏")
                        || q.contains("灵动岛")
                        || q.trim() == "全屏");
            pages.insert(usize::from(local), Page::Index);
        }
        pages
    }
    pub fn name(self) -> &'static str {
        PAGES[self as usize].3
    }
}

#[cfg(test)]
mod navigation_tests {
    use super::{PAGES, Page};

    #[test]
    fn settings_categories_resolve_to_their_own_names_and_search_terms() {
        for (index, &(page, _, _, title, _)) in PAGES.iter().enumerate() {
            assert_eq!(page as usize, index);
            assert_eq!(page.name(), title);
            assert!(Page::matching(title).contains(&page));
        }
        for term in ["液态玻璃", "不透明度", "Liquid Glass", "强调色", "主题"] {
            assert!(Page::matching(term).contains(&Page::Appearance));
        }
        assert_eq!(Page::search_page("开机自启动"), Some(Page::General));
        for term in ["Arke", "Argus", "文件管理器", "任务管理器", "活动监视器"] {
            assert_eq!(Page::search_page(term), Some(Page::General));
        }
        for term in [
            "显示窗口数量",
            "窗口数",
            "蓝色角标",
            "最大化",
            "最大化隐藏顶栏",
            "窗口最大化时隐藏顶栏",
            "窗口最大化时隐藏 Dock",
            "隐藏顶栏",
            "全屏",
            "F11",
            "全屏时隐藏顶栏和 Dock",
            "灵动岛",
            "窗口最大化时保留灵动岛",
            "全屏隐藏灵动岛",
            "最大化保留灵动岛",
        ] {
            assert_eq!(Page::search_page(term), Some(Page::Desktop), "{term}");
        }
        assert!(Page::matching("全屏").contains(&Page::Index));
        assert_eq!(Page::search_page("全屏放大镜"), Some(Page::Index));
    }
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Toggle {
    BuiltInFiles,
    BuiltInTasks,
    Taskbar,
    GlobalShortcuts,
    RegisteredHotkeysOnly,
    Start,
    Search,
    InputSwitcher,
    CloseExplorerOnStart,
    Snap,
    LockLayout,
    Dark,
    Night,
    Hdr,
    Wifi,
    Bluetooth,
    Hotspot,
    Mute,
    Mic,
    Group,
    DesktopItems,
    Stacked,
    HoverIsland,
    PlayerLyrics,
    OnlineLyrics,
    SpringIsland,
    Magnify,
    AutoHide,
    HideWhenMaximized,
    HideMenuWhenMaximized,
    HideBarsInFullscreen,
    KeepIslandVisible,
    ShowWindowCount,
    Quiet,
}
use Toggle::*;
impl Toggle {
    pub fn name(self) -> &'static str {
        match self {
            Taskbar => "隐藏 Windows 任务栏",
            BuiltInFiles => "使用内置文件管理器",
            BuiltInTasks => "使用 Argus 任务管理器",
            GlobalShortcuts => "全局快捷键",
            RegisteredHotkeysOnly => "仅使用 Ctrl + Alt 快捷键",
            Start => "按 Win 键打开启动台",
            Search => "按 Win + S 搜索文件",
            InputSwitcher => "按 Win + 空格直接切换输入法",
            CloseExplorerOnStart => "启动桌面时关闭资源管理器窗口",
            Snap => "整理盒吸附网格",
            LockLayout => "锁定桌面布局",
            Dark => "系统深色模式",
            Night => "夜间模式",
            Hdr => "HDR",
            Wifi => "Wi-Fi",
            Bluetooth => "蓝牙",
            Hotspot => "移动热点",
            Mute => "扬声器静音",
            Mic => "麦克风静音",
            Group => "按类型整理桌面",
            DesktopItems => "显示桌面项目",
            Stacked => "启用堆叠",
            HoverIsland => "悬停展开灵动岛",
            PlayerLyrics => "使用 QQ 音乐和网易云音乐的同步歌词",
            OnlineLyrics => "使用 LRCLIB 补充歌词",
            SpringIsland => "灵动岛弹性动画",
            Magnify => "悬停放大图标",
            AutoHide => "始终自动隐藏 Dock",
            HideWhenMaximized => "窗口最大化时隐藏 Dock",
            HideMenuWhenMaximized => "窗口最大化时隐藏顶栏",
            HideBarsInFullscreen => "全屏时隐藏顶栏和 Dock",
            KeepIslandVisible => "窗口最大化时保留灵动岛",
            ShowWindowCount => "显示窗口数量",
            Quiet => "勿扰模式",
        }
    }
    fn run(self, on: bool, device: Option<display::Device>) -> Result<(), String> {
        let result = match self {
            Dark => system::set_dark(on),
            Night => night::set_enabled(on),
            Hdr => system::hdr(device, Some(on)).map(drop),
            Wifi | Bluetooth => system::radio(self == Wifi, Some(on)).map(drop),
            Hotspot => system::hotspot(Some(on)).map(drop),
            Mute | Mic => system::audio(self == Mic, None, Some(on)).map(drop),
            _ => Ok(()),
        };
        result.map_err(|e| e.to_string())
    }
    pub fn target(self) -> &'static str {
        match self {
            Dark => "ms-settings:colors",
            Night => "ms-settings:nightlight",
            Hdr => "ms-settings:display",
            Wifi => "ms-settings:network-wifi",
            Bluetooth => "ms-settings:bluetooth",
            Hotspot => "ms-settings:network-mobilehotspot",
            _ => "ms-settings:sound",
        }
    }
}
mod sliders;
pub use sliders::SliderStates;
#[cfg(test)]
pub(crate) use sliders::dispatch_test::exercise_sliders;
#[cfg(test)]
pub(crate) use sliders::glass_test::exercise_glass_settings;

#[derive(Default)]
pub struct Hardware {
    corner: usize,
    login: Option<Result<settings_data::login::State, String>>,
    login_error: Option<String>,
    drives: Option<Vec<native::DriveSpace>>,
    audio_poll: readouts::Poll,
    outputs: HashMap<display::Device, readouts::Output>,
    mode_poll: readouts::Poll,
    active_mode: Option<display::Mode>,
    pub(crate) screen_plan: Option<display::Arrangement>,
    reference_screen: Option<display::Device>,
    pub audio: Option<(u32, bool)>,
    pub(super) mic: Option<(u32, bool)>,
    wifi: Option<bool>,
    bt: Option<bool>,
    hotspot: Option<bool>,
    night: Option<bool>,
    pub network: String,
    wireless_profile: bool,
    radios: radios::State,
    ip: String,
    devices: [Vec<(String, String, bool)>; 2],
    slider_generation: u64,
    drive_generation: u64,
    network_generation: u64,
    night_generation: u64,
    pub(crate) search_page: Option<Page>,
    busy: Option<Toggle>,
}
impl Desktop {
    pub(crate) fn visible_settings_page(&self, cx: &App) -> Option<Page> {
        settings_window::handle(cx).map(|_| self.hardware.search_page.unwrap_or(self.page))
    }

    pub(crate) fn settings_query_changed(&mut self, query: &str, cx: &mut Context<Self>) {
        let before = self.hardware.search_page.unwrap_or(self.page);
        self.hardware.search_page = Page::search_page(query);
        let after = self.hardware.search_page.unwrap_or(self.page);
        if after != before {
            if after == Display && self.trial.is_none() {
                self.sync_monitor(cx);
            }
            self.refresh_devices(cx);
        }
    }

    pub(crate) fn refresh_login(&mut self) {
        self.hardware.login = Some(settings_data::login::read());
        self.hardware.login_error = None;
    }

    pub fn refresh_devices(&mut self, cx: &mut Context<Self>) {
        self.refresh_wireless(cx);
        let page = self.visible_settings_page(cx);
        if self.shows_system_switches(cx) {
            self.refresh_catalog(cx);
        }
        if page == Some(Page::General) {
            self.refresh_login();
        }
        let needs = readouts::Needs::for_view(page, self.panel);
        if needs.sliders {
            self.refresh_slider_values(cx);
        }
        if needs.storage {
            self.hardware.drive_generation = self.hardware.drive_generation.wrapping_add(1);
            let generation = self.hardware.drive_generation;
            cx.spawn(async move |weak, cx| {
                let drives = cx.background_spawn(async { native::drives() }).await;
                let _ = weak.update(cx, |d, cx| {
                    if d.hardware.drive_generation == generation {
                        d.hardware.drives = Some(drives);
                        cx.emit(crate::Redraw::Settings);
                    }
                });
            })
            .detach();
        }
        if needs.audio || self.hardware.audio.is_none() {
            self.refresh_audio(true, cx);
        }
        if needs.display {
            self.refresh_display_controls(cx);
            self.refresh_night_mode(cx);
        }
        if needs.network || self.hardware.network_generation == 0 {
            self.refresh_network_state(cx);
        }
    }
    fn refresh_night_mode(&mut self, cx: &mut Context<Self>) {
        self.hardware.night_generation = self.hardware.night_generation.wrapping_add(1);
        let generation = self.hardware.night_generation;
        cx.spawn(async move |weak, cx| {
            let night = cx
                .background_spawn(async { night::get_enabled().ok() })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.hardware.night_generation == generation && d.hardware.night != night {
                    d.hardware.night = night;
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }
    fn refresh_network_state(&mut self, cx: &mut Context<Self>) {
        self.hardware.network_generation = self.hardware.network_generation.wrapping_add(1);
        let generation = self.hardware.network_generation;
        cx.spawn(async move |weak, cx| {
            let states = cx
                .background_spawn(async move {
                    settings_data::com(|| {
                        let (name, wifi_profile) = system::network_profile();
                        Ok((
                            name,
                            wifi_profile,
                            system::ipv4(),
                            system::radio(true, None).ok(),
                            system::radio(false, None).ok(),
                            system::hotspot(None).ok(),
                        ))
                    })
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.hardware.network_generation == generation {
                    let Ok(states) = states else {
                        diagnostics::error("network.read", "com_unavailable");
                        return;
                    };
                    (
                        d.hardware.network,
                        d.hardware.wireless_profile,
                        d.hardware.ip,
                        d.hardware.wifi,
                        d.hardware.bt,
                        d.hardware.hotspot,
                    ) = states;
                    if d.hardware.wifi == Some(false) {
                        d.cancel_settings_password();
                        d.cancel_popup_password();
                    }
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }
    pub fn read_notices(&mut self, request: bool, cx: &mut Context<Self>) {
        // The isolated render fixture supplies its own notifications. Never
        // let a Windows notification or access request into the reference.
        #[cfg(all(test, feature = "visual-tests"))]
        if self.preview && crate::shell::DESKTOP_FIXTURE.get().is_some() {
            return;
        }
        if self.dismissing {
            return;
        }
        self.notice_epoch = self.notice_epoch.wrapping_add(1);
        let epoch = self.notice_epoch;
        if request {
            use windows::UI::Notifications::Management::UserNotificationListener;
            if let Ok(job) =
                UserNotificationListener::Current().and_then(|l| l.RequestAccessAsync())
            {
                cx.spawn(async move |weak, cx| {
                    let _ = job.await;
                    let _ = weak.update(cx, |d, cx| d.read_notices(false, cx));
                })
                .detach();
                return;
            }
        }
        cx.spawn(async move |weak, cx| {
            let data = cx
                .background_spawn(async move { system::notifications() })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.notice_epoch != epoch {
                    return;
                }
                match data {
                    Ok(v) => {
                        // The initial empty snapshot is still a baseline. Otherwise
                        // the first arriving message looks like startup history.
                        d.attention.notices(&v);
                        if d.notices == v && d.notice_issue.is_none() {
                            return;
                        }
                        d.notice_counts.refresh(&v);
                        d.notices = v;
                        d.notice_issue = None;
                    }
                    Err(message) => {
                        diagnostics::state(
                            "notifications.read",
                            if message.contains("权限") {
                                "permission_required"
                            } else {
                                "unavailable"
                            },
                            true,
                        );
                        d.notices.clear();
                        d.notice_counts.refresh(&[]);
                        d.notice_issue = Some(message);
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub fn state(&self, t: Toggle) -> Option<bool> {
        self.state_at(t, self.display_binding(readouts::Scope::Settings))
    }
    fn state_at(&self, t: Toggle, binding: Option<readouts::Binding>) -> Option<bool> {
        match t {
            Taskbar => Some(!self.layout.keep_taskbar),
            BuiltInFiles => Some(!self.layout.windows_files),
            BuiltInTasks => Some(!self.layout.windows_task_manager),
            GlobalShortcuts => Some(!self.layout.disable_global_shortcuts),
            RegisteredHotkeysOnly => Some(self.layout.registered_hotkeys_only),
            Start => Some(!self.layout.keep_start),
            Search => Some(!self.layout.keep_search),
            InputSwitcher => Some(!self.layout.keep_input_switcher),
            CloseExplorerOnStart => Some(self.layout.close_explorer_on_start),
            Snap => Some(self.layout.organizer.snap),
            LockLayout => Some(self.layout.organizer.locked),
            Dark => Some(system::dark()),
            Night => self.hardware.night,
            Hdr => self.hardware.outputs.get(&binding?.device)?.hdr,
            Wifi => self.hardware.wifi,
            Bluetooth => self.hardware.bt,
            Hotspot => self.hardware.hotspot,
            Mute => self.hardware.audio.map(|a| a.1),
            Mic => self.hardware.mic.map(|a| a.1),
            Group => Some(self.layout.grouped),
            DesktopItems => Some(!self.layout.experience.hide_desktop_items),
            Stacked => Some(self.layout.stacked),
            HoverIsland => self.layout.island_hover,
            PlayerLyrics => Some(self.layout.player_lyrics),
            OnlineLyrics => Some(self.layout.online_lyrics),
            SpringIsland => Some(self.original.spring),
            Magnify => Some(self.layout.magnify),
            AutoHide => Some(self.layout.auto_hide),
            HideWhenMaximized => Some(self.layout.hide_dock_on_maximize()),
            HideMenuWhenMaximized => Some(!self.layout.keep_menu_when_maximized),
            HideBarsInFullscreen => Some(!self.layout.keep_bars_in_fullscreen),
            KeepIslandVisible => Some(!self.layout.hide_island_with_menu),
            ShowWindowCount => Some(!self.layout.hide_dock_window_count),
            Quiet => Some(self.layout.paused()),
        }
    }
    pub fn toggle(&mut self, t: Toggle, cx: &mut Context<Self>) {
        self.toggle_at(t, self.display_binding(readouts::Scope::Settings), cx);
    }
    fn toggle_at(&mut self, t: Toggle, binding: Option<readouts::Binding>, cx: &mut Context<Self>) {
        if self.radio_locked(t) {
            return;
        }
        if t == Hdr && !binding.is_some_and(|b| b.current(self)) {
            self.refresh_device_views(cx);
            return;
        }
        let Some(old) = self.state_at(t, binding) else {
            if self.panel == Panel::Home {
                Self::shell_dialog(cx, move || shell::open(t.target()));
            } else {
                self.refresh_devices(cx);
                self.report(format!("{}暂不可用", t.name()));
            }
            return;
        };
        match t {
            Taskbar => {
                self.layout.keep_taskbar = old;
                if !self.preview {
                    native::taskbar(old)
                }
            }
            BuiltInFiles | BuiltInTasks => {
                if t == BuiltInFiles {
                    self.layout.windows_files = old;
                    self.search_generation += 1;
                    self.hits.clear();
                    self.search_status.clear();
                } else {
                    self.layout.windows_task_manager = old;
                }
                shell::configure_tools(&self.layout);
                if t == BuiltInFiles && !self.preview {
                    native::routing(&self.layout);
                }
                cx.emit(Redraw::Menu);
                cx.emit(Redraw::Dock(None));
                cx.emit(Redraw::Overlay);
                cx.emit(Redraw::Settings);
            }
            GlobalShortcuts | RegisteredHotkeysOnly | Start | Search | InputSwitcher => {
                if t == GlobalShortcuts {
                    self.layout.disable_global_shortcuts = old
                } else if t == RegisteredHotkeysOnly {
                    self.layout.registered_hotkeys_only = !old
                } else if t == InputSwitcher {
                    self.layout.keep_input_switcher = old
                } else if t == Start {
                    self.layout.keep_start = old
                } else {
                    self.layout.keep_search = old
                }
                if !self.preview {
                    native::routing(&self.layout)
                }
            }
            CloseExplorerOnStart => self.layout.close_explorer_on_start = !old,
            Snap => self.layout.organizer.snap = !old,
            LockLayout => self.layout.organizer.locked = !old,
            Group => self.layout.grouped = !old,
            DesktopItems => {
                self.layout.experience.hide_desktop_items = old;
                self.selection.hide_items();
                self.refresh_board(cx);
            }
            HoverIsland => self.layout.island_hover = Some(!old),
            PlayerLyrics => {
                self.layout.player_lyrics = !old;
                self.load_lyrics(cx);
            }
            OnlineLyrics => {
                self.layout.online_lyrics = !old;
                self.load_lyrics(cx);
            }
            SpringIsland => {
                self.layout.island_spring = Some(!old);
                self.original.spring = !old;
            }
            Stacked => {
                self.layout.stacked = !old;
                self.selection = selection::State::default();
            }
            Magnify => self.layout.magnify = !old,
            AutoHide => self.layout.auto_hide = !old,
            HideWhenMaximized => self.layout.hide_when_maximized = Some(!old),
            HideMenuWhenMaximized => {
                self.layout.keep_menu_when_maximized = old;
                self.check_modes(true, false, cx);
            }
            HideBarsInFullscreen => {
                self.layout.keep_bars_in_fullscreen = old;
                self.check_modes(true, false, cx);
            }
            KeepIslandVisible => {
                self.layout.hide_island_with_menu = old;
                cx.emit(Redraw::IslandVisibility);
            }
            ShowWindowCount => self.layout.hide_dock_window_count = old,
            Quiet => return self.quiet_notifications(!old, cx),
            _ => {
                if self.hardware.busy.is_some() {
                    return;
                }
                self.hardware.busy = Some(t);
                self.prepare_radio_toggle(t);
                let device = binding.map(|b| b.device);
                cx.spawn(async move |weak, cx| {
                    let result = async {
                        if matches!(t, Wifi | Bluetooth) {
                            system::request_radio_access().await?;
                        }
                        cx.background_spawn(
                            async move { settings_data::com(|| t.run(!old, device)) },
                        )
                        .await
                    }
                    .await;
                    let _ = weak.update(cx, |d, cx| {
                        d.hardware.busy = None;
                        d.finish_radio_toggle(t, !old, &result);
                        if let Err(e) = result {
                            diagnostics::error("settings.apply", format_args!("toggle={t:?}"));
                            d.report(format!("{}  {e}", t.name()))
                        }
                        if t == Dark && sync_appearance(d.layout.dark) {
                            cx.refresh_windows();
                        }
                        d.refresh_devices(cx);
                        cx.notify();
                    });
                })
                .detach();
                cx.notify();
                return;
            }
        }
        if matches!(
            t,
            Taskbar
                | BuiltInFiles
                | BuiltInTasks
                | AutoHide
                | HideWhenMaximized
                | HideMenuWhenMaximized
                | HideBarsInFullscreen
                | KeepIslandVisible
                | ShowWindowCount
        ) {
            diagnostics::info(
                "settings.change",
                format_args!("toggle={t:?} enabled={}", !old),
            );
        }
        self.save();
        if matches!(
            t,
            HideMenuWhenMaximized | HideBarsInFullscreen | KeepIslandVisible
        ) {
            self.refresh_feedback(cx);
        } else if t == ShowWindowCount {
            cx.emit(Redraw::Dock(None));
            self.refresh_feedback(cx);
        } else {
            cx.notify();
        }
    }
    fn toggle_row(&self, t: Toggle, cx: &Context<Self>) -> AnyElement {
        let binding = self.display_binding(readouts::Scope::Settings);
        let Some(value) = self.state_at(t, binding) else {
            return if self.panel == Panel::Quick || self.details.pane.is_some() {
                row(t.name(), sub("不可用")).into_any_element()
            } else {
                unavailable(t.name(), t.target(), cx)
            };
        };
        let weak = cx.weak_entity();
        let switch = Switch::new(t.name(), value)
            .label(t.name())
            .disabled(
                self.radio_locked(t)
                    || self.hardware.busy.is_some()
                        && matches!(
                            t,
                            Dark | Night | Hdr | Wifi | Bluetooth | Hotspot | Mute | Mic
                        ),
            )
            .on_toggle(move |_, _, cx| {
                let _ = weak.update(cx, |d, cx| d.toggle_at(t, binding, cx));
            });
        let caption = match t {
            BuiltInFiles if value => "用内置文件管理器打开文件夹、回收站、文件位置和属性。",
            BuiltInFiles => "使用 Windows 资源管理器，Win + S 交给 Windows。",
            BuiltInTasks if value => "从顶栏、灵动岛和设置打开 Argus，保留系统快捷键。",
            BuiltInTasks => "从顶栏、灵动岛和设置打开 Windows 任务管理器。",
            DesktopItems => "隐藏文件、文件夹和整理盒，保留小组件与原有布局。",
            HideMenuWhenMaximized => "仅隐藏窗口所在显示器的顶栏，窗口还原后重新显示。",
            HideBarsInFullscreen => "全屏和无边框游戏中同时隐藏灵动岛和桌面提醒，触碰边缘不唤出。",
            KeepIslandVisible => "仅在窗口最大化并隐藏顶栏时生效。",
            _ => return row(t.name(), switch).into_any_element(),
        };
        let row = row_with_label(visual::captions(t.name(), caption), switch);
        #[cfg(test)]
        let row = row.on_children_prepainted(move |children, _, _| {
            let button = children.last().map(|b| b.center());
            match t {
                HideMenuWhenMaximized => MAXIMIZED_MENU_BUTTON.set(button),
                HideBarsInFullscreen => FULLSCREEN_BUTTON.set(button),
                KeepIslandVisible => ISLAND_VISIBLE_BUTTON.set(button),
                _ => {}
            }
        });
        row.into_any_element()
    }
    fn shortcuts_group(&self, cx: &Context<Self>) -> Div {
        let issue = if self.preview {
            None
        } else {
            native::shortcut_issue()
        };
        settings_group()
            .child(self.toggle_row(GlobalShortcuts, cx))
            .when(!self.layout.disable_global_shortcuts, |group| {
                group
                    .child(self.toggle_row(RegisteredHotkeysOnly, cx))
                    .when(!self.layout.registered_hotkeys_only, |group| {
                        group
                            .child(self.toggle_row(Start, cx))
                            .when(!self.layout.windows_files, |g| {
                                g.child(self.toggle_row(Search, cx))
                            })
                            .child(self.toggle_row(InputSwitcher, cx))
                    })
            })
            .child(
                div()
                    .px(px(15.))
                    .py(px(10.))
                    .child(sub(if let Some(message) = issue.as_deref() {
                    message
                } else if self.layout.disable_global_shortcuts {
                    "已释放所有全局快捷键。可从顶栏或 Dock 的右键菜单打开设置。"
                } else if self.layout.registered_hotkeys_only {
                    "Win 键及其组合键由 Windows 处理。MAC Desktop 不再安装键盘钩子。"
                } else {
                    "若打字或输入法切换异常，可只保留 Ctrl + Alt 快捷键。切换模式会保留原有选择。"
                }
                .to_owned())),
            )
    }

    pub fn settings(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let q = self.settings_input.read(cx).text().trim().to_owned();
        let pages = Page::matching(&q);
        let page = if q.is_empty() {
            self.page
        } else {
            pages.first().copied().unwrap_or(self.page)
        };
        let expansion = settings_window::sidebar_expansion(!self.layout.sidebar_collapsed, w, cx);
        let sidebar_width = 90. + ((width * 0.25).clamp(222., 254.) - 90.) * expansion;
        let collapsed = self.layout.sidebar_collapsed
            || (sidebar_width < 198. && !self.settings_input.focus_handle(cx).is_focused(w));
        let radius = glass::window_radius(w);
        let active = w.is_window_active();
        let brand = div()
            .flex()
            .flex_none()
            .h(theme::h_bar() - px(20.))
            .items_center()
            .child(self.lights(w, cx))
            .child(
                div()
                    .id("settings-sidebar-drag")
                    .flex_1()
                    .h_full()
                    .window_control_area(WindowControlArea::Drag),
            );
        let mut side = div()
            .w(px(sidebar_width))
            .overflow_hidden()
            .flex_none()
            .rounded_l(px(radius))
            .border_r(px(1. / w.scale_factor()))
            .border_color(if theme::is_dark() {
                rgba(0xffffff16)
            } else {
                rgba(0x00000018)
            })
            .bg(if theme::is_dark() {
                rgba(0x4b50601c)
            } else {
                rgba(0xf4f7ff86)
            })
            .py(px(12.))
            .px(px(10.))
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(brand);
        if !collapsed {
            side = side
                .child(self.search_field(w, cx))
                .when(height >= 680. && q.is_empty(), |d| {
                    d.child(self.account_link(cx))
                })
        }
        // A deep link or a related pane can originate in another section.
        // Preserve the original path in Back without highlighting the wrong section.
        let selected_page = self
            .details
            .pane
            .filter(|_| q.is_empty())
            .map_or(page, detail::Pane::section);
        let links = PAGES.into_iter().filter(|(p, ..)| pages.contains(p));
        let mut rows = vec![];
        let mut selected = None;
        let mut y = 0.;
        let mut list = div()
            .id("categories")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .pr(px(11.))
            .gap(px(2.));
        for (p, icon, color, title, _) in links {
            if q.is_empty() && matches!(p, Display | Apps | Page::Index) {
                list = list.child(div().flex_none().h(px(9.)));
                y += 11.;
            }
            if p == selected_page {
                selected = Some(rows.len());
            }
            rows.push(y);
            y += 40.;
            list = list.child(
                div()
                    .id(("page", p as usize))
                    .cursor_pointer()
                    .h(px(38.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(11.))
                    .px(px(10.))
                    .rounded(px(11.))
                    .text_size(px(14.))
                    .when(collapsed, |d| {
                        d.justify_center()
                            .tooltip(move |_, cx| cx.new(|_| glass::Tip(title.to_owned())).into())
                    })
                    .when(selected_page == p, |d| {
                        d.font_weight(FontWeight::SEMIBOLD)
                            .when(active, |s| {
                                s.bg(theme::signal()).text_color(theme::on_signal())
                            })
                            .when(!active, |s| s.bg(theme::wash_strong()))
                    })
                    .when(selected_page != p, |d| d.hover(|s| s.bg(theme::wash())))
                    .on_click(cx.listener(move |d, _, w, cx| d.dispatch(Action::Page(p), w, cx)))
                    .child(visual::page_icon(p, icon, color, 23.))
                    .when(!collapsed, |d| d.child(div().truncate().child(title))),
            );
        }
        let account_visible = !collapsed && height >= 680. && q.is_empty();
        let available = height
            - if collapsed {
                68.
            } else if account_visible {
                229.
            } else {
                162.
            };
        let (scroll, drag) = settings_window::sidebar_scroll(&rows, selected, available, w);
        side = side
            .child(
                div()
                    .flex()
                    .flex_col()
                    .relative()
                    .min_h_0()
                    .flex_1()
                    .child(list.track_scroll(&scroll))
                    .child(desktop_kit::scrollbar::scrollbar(scroll, drag)),
            )
            .when(!collapsed, |d| {
                d.child(
                    div()
                        .flex()
                        .flex_none()
                        .h(px(40.))
                        .items_center()
                        .gap(px(9.))
                        .px(px(7.))
                        .child(picture(self.logo.clone(), 28.))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD)
                                .child("MAC Desktop"),
                        )
                        .child(cmd("退出", Action::Quit, cx)),
                )
            });
        let mut content = div()
            .rounded_r(px(radius))
            .bg(if theme::is_dark() {
                rgba(0x1e1e20f2)
            } else {
                rgba(0xfffffff6)
            })
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .px(px(22.))
            .pb(px(15.))
            .gap(px(8.));
        let bar = div()
            .flex()
            .flex_none()
            .h(px(56.))
            .items_center()
            .gap(px(12.))
            .child(
                div()
                    .id("sidebar-collapse")
                    .size(px(30.))
                    .rounded(px(8.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .hover(|d| d.bg(theme::wash_strong()))
                    .cursor_pointer()
                    .on_click(cx.listener(|d, _, _, cx| {
                        d.layout.sidebar_collapsed = !d.layout.sidebar_collapsed;
                        d.save();
                        cx.notify()
                    }))
                    .child(glyph(Icon::Sidebar, 19., theme::text())),
            )
            .child(self.navigation_buttons(cx))
            .child(
                div()
                    .id("settings-title-drag")
                    .window_control_area(WindowControlArea::Drag)
                    .h_full()
                    .flex_1()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .when_some(self.details.pane, |d, p| d.child(p.symbol(26.)))
                    .child(heading(if let Some(pane) = self.details.pane {
                        pane.title()
                    } else if pages.is_empty() {
                        "搜索设置"
                    } else {
                        page.name()
                    })),
            )
            .child(
                Button::new("reload-page", "刷新")
                    .icon(Icon::Refresh)
                    .on_click(cx.listener(|d, _, _, cx| d.reload_settings(cx))),
            );
        content = content.child(bar);
        let key = if let Some(pane) = self.details.pane {
            PAGES.len() + pane as usize + self.details.revision.wrapping_mul(128)
        } else if page == Page::Index {
            page as usize + self.browser.revision.wrapping_mul(128)
        } else {
            page as usize
        };
        let body = div()
            .id(("settings-content", key))
            .flex()
            .flex_col()
            .min_h_0()
            .flex_1()
            .w_full()
            .max_w(px(845.))
            .mx_auto()
            .overflow_y_scroll()
            .gap(px(13.))
            .pr(px(12.))
            .pb(px(12.));
        let body = if let Some(pane) = self.details.pane {
            self.detail_body(pane, w, body, cx)
        } else if pages.is_empty() {
            body.child(visual::empty_state(
                Icon::Search,
                "未找到匹配的设置，请尝试其他关键词。",
            ))
        } else {
            self.page_content(page, body, w, cx)
        };
        let body = self.settings_scroll.wrap(body, key, true);
        content = content.child(settings_window::animate_pane(
            body,
            page as usize,
            self.details.pane.map(|p| p as usize),
            w,
            cx,
        ));
        glass::window_surface(radius, active)
            .size_full()
            .flex()
            .relative()
            .child(side)
            .child(content)
            .child(glass::window_rim(radius, active))
            .into_any_element()
    }
    fn page_content(
        &self,
        page: Page,
        mut body: Stateful<Div>,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        use Setting::*;
        match page {
            Page::Index => return self.browse_index(body, cx),
            General => return self.general_page(body, cx),
            Page::Appearance => return self.appearance_page(body, cx),
            Page::MenuBar => return self.menu_bar_page(body, cx),
            Page::Notifications => return self.notifications_page(body, w, cx),
            Page::Focus => return self.focus_page(body, cx),
            Page::Backdrop => return self.backdrop_page(body, cx),
            Page::Accessibility => return self.accessibility_page(body, cx),
            DeskPage => {
                let corners_first = matches!(
                    self.settings_input
                        .read(cx)
                        .text()
                        .trim()
                        .to_ascii_lowercase()
                        .as_str(),
                    "触发角" | "热角" | "屏幕角" | "hot corners"
                );
                let sizes = self.segments(
                    "dock-size",
                    [("小", 36), ("标准", 45), ("大", 56), ("特大", 64)],
                    self.layout.dock_size,
                    cx,
                );
                body = body
                    .when(corners_first,|body|body.child(self.hot_corners(cx)))
                    .child(section("桌面模式"))
                    .child(self.layout_samples(cx))
                    .child(
                        settings_group()
                            .child(self.toggle_row(DesktopItems, cx))
                            .when(!self.layout.experience.hide_desktop_items && self.layout.mac_mode, |g| {
                                g.child(self.toggle_row(Stacked, cx)).child(row(
                                    "从右上角按列排列",
                                    cmd("重新排列", Action::Arrange, cx),
                                ))
                            })
                            .when(!self.layout.experience.hide_desktop_items && !self.layout.mac_mode, |g| {
                                g.child(self.toggle_row(Group, cx))
                            }),
                    )
                    .child(section("顶栏与 Dock"))
                    .child(
                        settings_group()
                            .child(self.toggle_row(HideMenuWhenMaximized, cx))
                            .when(!self.layout.auto_hide, |group| group.child(self.toggle_row(HideWhenMaximized, cx)))
                            .child(self.toggle_row(HideBarsInFullscreen, cx))
                            .child(self.toggle_row(KeepIslandVisible, cx))
                            .child(self.toggle_row(AutoHide, cx)),
                    )
                    .child(
                        settings_group()
                            .child(row("Dock 图标大小", sizes))
                            .child(self.glass_tint_slider(sliders::GlassTarget::Dock, cx))
                            .child(self.toggle_row(ShowWindowCount, cx))
                            .child(self.dock_preferences(cx))
                            .child(row(
                                "文件夹堆栈",
                                cmd("映射文件夹…", Action::MapFolder(None), cx),
                            ))
                            .child(self.toggle_row(Magnify, cx))
                            .when(self.layout.magnify, |group| group.child(self.magnification_slider(cx))),
                    )
                    .children(
                        self.layout
                            .pinned
                            .iter()
                            .filter(|p| self.layout.stacks.contains_key(*p))
                            .enumerate()
                            .map(|(i, path)| {
                                let last = path.clone();
                                let remove = path.clone();
                                let open = path.clone();
                                settings_group().child(row(
                                    path.clone(),
                                    div()
                                        .flex()
                                        .gap(px(6.))
                                        .child(Button::new(("open-mapping", i), "打开").on_click(
                                            cx.listener(move |d, _, w, cx| {
                                                d.dispatch(Action::Open(open.clone()), w, cx)
                                            }),
                                        ))
                                        .child(Button::new(("edit-mapping", i), "更换…").on_click(
                                            cx.listener(move |d, _, w, cx| {
                                                d.dispatch(
                                                    Action::MapFolder(Some(last.clone())),
                                                    w,
                                                    cx,
                                                )
                                            }),
                                        ))
                                        .child(
                                            Button::new(("remove-mapping", i), "取消映射")
                                                .on_click(cx.listener(move |d, _, w, cx| {
                                                    d.dispatch(Action::Unpin(remove.clone()), w, cx)
                                                })),
                                        ),
                                ))
                            }),
                    )
                    .child(
                        settings_group()
                            .child(row("时钟和灵动岛",cmd("菜单栏…",Action::Page(Page::MenuBar),cx)))
                            .child(row("最大化时的消息提醒",cmd("通知…",Action::Page(Page::Notifications),cx))),
                    )
                    .when(!corners_first,|body|body.child(self.hot_corners(cx)))
                    .child(section("全局快捷键"))
                    .child(self.shortcuts_group(cx))
                    .child(section("Windows 桌面"))
                    .child(
                        settings_group()
                            .child(self.toggle_row(Taskbar, cx))
                            .when(!self.layout.windows_files, |g| g.child(self.toggle_row(CloseExplorerOnStart, cx)))
                            .child(row(
                                "资源管理器窗口",
                                cmd("关闭已打开的窗口", Action::CloseExplorer, cx),
                            ))
                            .child(row(
                                "Windows 内置应用",
                                cmd("选择要关闭的窗口…", Action::Page(Apps), cx),
                            )),
                    )
                    .child(sub(
                        "关闭窗口会同时关闭其中的标签页。系统外壳和托盘服务继续运行。",
                    ))
                    .child(section("桌面布局"))
                    .child(
                        settings_group()
                            .child(row(
                                "天气、待办事项、日历和时钟",
                                cmd("桌面小组件", Action::Panel(Panel::Widgets), cx),
                            ))
                            .when(!self.layout.mac_mode, |g| {
                                g.child(self.toggle_row(Snap, cx))
                                    .child(self.toggle_row(LockLayout, cx))
                                    .child(row(
                                        "整理盒",
                                        cmd("新建整理盒", Action::MakeBox(None), cx),
                                    ))
                                    .child(row("图标位置", cmd("重新排列", Action::Arrange, cx)))
                            })
                            .child(row(
                                "桌面背景",
                                div().flex().items_center().gap(px(8.)).child(sub(
                                    if self.wallpaper_load.custom { "自定义" }
                                    else if self.layout.wallpaper.is_some() { "自定义图片未载入，暂时跟随系统" }
                                    else { "跟随系统与动态壁纸" }
                                ))
                                    .child(cmd("墙纸与小组件…",Action::Page(Page::Backdrop),cx)),
                            )),
                    )
                    .child(sub(
                        "默认显示每块屏幕的实时背景，支持 Wallpaper Engine。右击桌面图片可改用自定义背景。",
                    ))
                    .when(!self.layout.disable_global_shortcuts, |body| body
                    .child(section("快捷键一览"))
                    .child(
                        settings_group()
                            .child(row("启动台   /   文件搜索", sub("Ctrl + Alt + L   /   F")))
                            .child(row(
                                "控制中心   /   系统设置",
                                sub("Ctrl + Alt + C   /   S"),
                            ))
                            .child(row("通知中心", sub("Ctrl + Alt + N")))
                            .child(row("退出桌面", sub("Ctrl + Alt + Q"))),
                    ));
            }
            Display => {
                body = body
                    .child(self.monitor_preview(cx))
                    .child(
                        settings_group()
                            .child(self.display_level(cx))
                            .child(self.toggle_row(Hdr, cx))
                            .child(self.toggle_row(Night, cx)),
                    )
                    .child(section("高级选项"))
                    .child(detail::links(detail::Pane::Scale, detail::Pane::Color, cx));
            }
            Sound => {
                for (idx, (title, val, mute)) in
                    [("声音输出", Volume, Mute), ("声音输入", Microphone, Mic)]
                        .into_iter()
                        .enumerate()
                {
                    let mut card = settings_group()
                        .child(self.audio_status(idx, title))
                        .child(self.slider("音量", val, cx))
                        .child(self.toggle_row(mute, cx));
                    for (name, id, current) in &self.hardware.devices[idx] {
                        let name = name.clone();
                        card = card.child(row(
                            name,
                            if *current {
                                visual::status("当前设备", rgb(0x32ba71)).into_any_element()
                            } else {
                                cmd("设为默认", Action::Device(id.clone()), cx).into_any_element()
                            },
                        ));
                    }
                    body = body.child(card);
                }
                body = body.child(detail::links(
                    detail::Pane::Mixer,
                    detail::Pane::AudioDevices,
                    cx,
                ));
            }
            Network => {
                body = body
                    .child(
                        settings_group()
                            .child(self.connection_status())
                            .child(self.toggle_row(Wifi, cx))
                            .child(self.toggle_row(Bluetooth, cx))
                            .child(self.toggle_row(Hotspot, cx)),
                    )
                    .child(section("连接与配置"))
                    .child(detail::links(detail::Pane::Wireless, detail::Pane::Vpn, cx));
            }
            Input => {
                body = body
                    .child(visual::input_heading(false))
                    .child(
                        settings_group()
                            .child(self.slider("指针速度", Mouse, cx))
                            .child(self.slider("滚轮行数", Wheel, cx))
                            .child(self.slider("双击间隔", Double, cx))
                            .child(self.system_row("swap", "使用右键作为主按钮", cx))
                            .child(self.system_row("speedup", "增强指针精度", cx))
                            .child(self.system_row("wheel", "滚动指针下方的非活动窗口", cx))
                            .child(self.system_row("vanish", "键入时隐藏指针", cx))
                            .child(detail::navigation(detail::Pane::Pointer, cx))
                            .child(detail::navigation(detail::Pane::Touchpad, cx)),
                    )
                    .child(visual::input_heading(true))
                    .child(
                        settings_group()
                            .child(self.slider("重复速度", Speed, cx))
                            .child(self.slider("重复延迟", Delay, cx))
                            .child(self.system_row("cues", "给菜单访问键加下划线", cx))
                            .child(self.system_row("print", "按 Print Screen 打开截图工具", cx))
                            .child(detail::navigation(detail::Pane::Typing, cx))
                            .child(detail::navigation(detail::Pane::Languages, cx)),
                    )
                    .child(section("全局快捷键"))
                    .child(self.shortcuts_group(cx));
            }
            Power => {
                body = body
                    .child(visual::power_view())
                    .child(section("接通电源后"))
                    .child(
                        settings_group()
                            .child(self.slider("关闭屏幕", ScreenOff, cx))
                            .child(self.slider("进入睡眠", Sleep, cx))
                            .child(self.slider("进入休眠", Hibernate, cx)),
                    )
                    .child(section("使用电池时"))
                    .child(
                        settings_group()
                            .child(self.slider("关闭屏幕", BatteryScreenOff, cx))
                            .child(self.slider("进入睡眠", BatterySleep, cx))
                            .child(self.slider("进入休眠", BatteryHibernate, cx)),
                    )
                    .child(settings_group().child(detail::navigation(detail::Pane::Plans, cx)));
            }
            Storage => {
                body = body
                    .child(section("磁盘与容量"))
                    .child(self.storage_view(cx))
                    .child(section("存储管理"))
                    .child(
                        settings_group()
                            .child(detail::navigation(detail::Pane::Volumes, cx))
                            .child(detail::navigation(detail::Pane::Explorer, cx))
                            .child(link("存储感知", "ms-settings:storagepolicies", cx)),
                    );
            }
            Apps => {
                let mut windows = settings_group();
                let mut count = 0;
                for task in &self.tasks {
                    let Some(app) = shell::built_in_app(task) else {
                        continue;
                    };
                    let title = format!("{app}   ·   {}", task.title);
                    windows =
                        windows.child(div().id(("native-app", task.handle as usize)).child(row(
                            title,
                            cmd("关闭窗口", Action::CloseWindow(task.clone()), cx),
                        )));
                    count += 1;
                }
                body = body
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .gap(px(10.))
                            .child(visual::quick_link(
                                "settings-launch",
                                "启动台",
                                Icon::ViewGrid,
                                0x616b8e,
                                Action::Panel(Panel::Launch),
                                cx,
                            ))
                            .child(visual::quick_link(
                                "settings-notices",
                                "通知中心",
                                Icon::Tray,
                                0xe84b58,
                                Action::Panel(Panel::Notices),
                                cx,
                            )),
                    )
                    .child(section("Windows 内置应用"))
                    .child(if count == 0 {
                        windows.child(visual::empty_state(
                            Icon::Window,
                            "当前没有可关闭的内置应用窗口",
                        ))
                    } else {
                        windows
                    })
                    .when(count > 0, |v| {
                        v.child(sub("每次关闭一个窗口。应用会自行提示保存尚未保存的内容。"))
                    })
                    .child(section("应用管理"))
                    .child(detail::links(
                        detail::Pane::Installed,
                        detail::Pane::Notifications,
                        cx,
                    ))
            }
            Security => {
                use detail::Pane as P;
                body = body
                    .child(section("账户与权限"))
                    .child(detail::links(P::Account, P::Privacy, cx))
                    .child(section("安全与更新"))
                    .child(detail::links(P::Health, P::Update, cx))
            }
            More => {
                use detail::Pane as P;
                body = body
                    .child(section("硬件设备"))
                    .child(detail::links(P::Devices, P::Printers, cx))
                    .child(section("时间、语言与辅助功能"))
                    .child(detail::links(P::Time, P::Access, cx))
                    .child(section("系统管理"))
                    .child(detail::links(P::Environment, P::Control, cx))
            }
        }
        body
    }
}
// The group clips its children at the inside of its border. Only draw a hairline
// when there is another row below this one inside that clip.
fn row_separator() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |b, _, w, _| {
            let scale = w.scale_factor();
            if b.bottom() + px(0.5 / scale) < w.content_mask().bounds.bottom() {
                let y = (f32::from(b.bottom()) * scale).round() / scale;
                let line = Bounds::new(
                    point(b.left(), px(y - 1. / scale)),
                    size(b.size.width, px(1. / scale)),
                );
                w.paint_quad(fill(
                    line,
                    if theme::is_dark() {
                        rgba(0xffffff16)
                    } else {
                        rgba(0x00000016)
                    },
                ));
            }
        },
    )
    .absolute()
    .bottom_0()
    .left(px(14.))
    .right(px(14.))
    .h(px(1.))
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

pub fn row(title: impl Into<SharedString>, item: impl IntoElement) -> Div {
    row_with_label(
        div().min_w_0().flex_1().truncate().child(title.into()),
        item,
    )
}
fn row_with_label(label: Div, item: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_none()
        .min_h(px(47.))
        .items_center()
        .justify_between()
        .gap(px(10.))
        .px(px(14.))
        .py(px(6.))
        .relative()
        .child(row_separator())
        .child(label)
        .child(item)
}
fn unavailable(title: &'static str, target: &'static str, cx: &Context<Desktop>) -> AnyElement {
    row(
        title,
        div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(sub("暂不可用"))
            .child(
                Button::new(
                    SharedString::from(format!("system-{title}")),
                    "在 Windows 中查看",
                )
                .icon(Icon::External)
                .on_click(
                    cx.listener(move |d, _, w, cx| d.dispatch(Action::Open(target.into()), w, cx)),
                ),
            ),
    )
    .into_any_element()
}
fn link(name: &'static str, target: &'static str, cx: &Context<Desktop>) -> AnyElement {
    div()
        .id(SharedString::from(format!("external-{name}")))
        .flex()
        .h(px(46.))
        .flex_none()
        .items_center()
        .justify_between()
        .cursor_pointer()
        .px(px(14.))
        .relative()
        .child(row_separator())
        .rounded(px(glass::CARD_RADIUS - 1.))
        .hover(|d| d.bg(theme::wash()))
        .on_click(cx.listener(move |d, _, w, cx| d.dispatch(Action::Open(target.into()), w, cx)))
        .child(name)
        .child(glyph(Icon::External, 15., theme::text_muted()))
        .into_any_element()
}
fn settings_group() -> Div {
    group()
        .bg(if theme::is_dark() {
            rgba(0x323235ef)
        } else {
            rgba(0xf4f4f6f5)
        })
        .border_color(if theme::is_dark() {
            rgba(0xffffff0a)
        } else {
            rgba(0x14142005)
        })
}
pub fn group() -> Div {
    div()
        .flex()
        .flex_none()
        .flex_col()
        .rounded(px(glass::CARD_RADIUS))
        .overflow_hidden()
        .bg(if theme::is_dark() {
            rgba(0x38383bc0)
        } else {
            rgba(0xffffffdb)
        })
        .border_1()
        .border_color(if theme::is_dark() {
            rgba(0xffffff0f)
        } else {
            rgba(0x0000000d)
        })
}
pub fn section(title: &'static str) -> Div {
    div()
        .font_weight(FontWeight::SEMIBOLD)
        .mt(px(5.))
        .pl(px(3.))
        .child(title)
}
pub fn heading(title: impl Into<SharedString>) -> Div {
    div()
        .text_size(px(19.))
        .font_weight(FontWeight::SEMIBOLD)
        .child(title.into())
}
pub fn sub(s: impl Into<SharedString>) -> Div {
    div()
        .text_color(theme::text_muted())
        .text_size(px(12.))
        .child(s.into())
}
pub fn cmd(name: impl Into<SharedString>, action: Action, cx: &Context<Desktop>) -> Button {
    let name = name.into();
    Button::new(name.clone(), name)
        .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
}
