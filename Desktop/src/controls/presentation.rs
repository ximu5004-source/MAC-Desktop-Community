//! Controls that affect just the desktop shell. A switch targets a specific
//! surface so changing a clock option does not relayout the desktop.
use super::*;
use crate::experience::Experience;
use std::time::Instant;

macro_rules! choices {
    ($($key:ident : $name:literal, $field:ident, $invert:literal;)+) => {
        #[derive(Clone,Copy,PartialEq,Eq,Debug)]
        enum Choice { $($key),+ }
        impl Choice {
            fn name(self)->&'static str { match self { $(Self::$key=>$name,)+ } }
            fn get(self,x:&Experience)->bool {match self{$(Self::$key=> x.$field ^ $invert,)+}}
            fn set(self,x:&mut Experience,on:bool){match self{$(Self::$key=>x.$field=on ^ $invert,)+}}
            #[cfg(test)]
            const ALL:&'static [Self]=&[$(Self::$key,)+];
        }
    }
}
choices! {
    Date:"显示日期",no_date,true;
    Day:"显示星期",no_weekday,true;
    Seconds:"在时间中显示秒钟",seconds,false;
    Hours:"使用 24 小时制",twelve_hour,true;
    Title:"显示前台窗口标题",no_active_title,true;
    Keyboard:"输入法",no_keyboard,true;
    Radio:"蓝牙",no_bluetooth,true;
    NetworkItem:"网络",no_network,true;
    Audio:"声音",no_audio,true;
    Bell:"通知中心",no_bell,true;
    Bounce:"打开应用时弹跳",no_bounce,true;
    Indicator:"显示已打开应用的指示灯",no_running_dot,true;
    Wechat:"微信",no_wechat,true;
    Wecom:"企业微信",no_wecom,true;
    Feishu:"飞书",no_feishu,true;
    Preview:"在通知中心显示预览",no_preview,true;
    Motion:"减弱动态效果",reduce_motion,false;
    Transparency:"降低透明度",reduce_transparency,false;
}
use Choice::*;
#[cfg(test)]
thread_local! {
    pub(crate) static MESSAGE_SETTINGS: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
    pub(crate) static SECONDS_SETTINGS: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
    pub(crate) static MOTION_SETTINGS: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
}

impl Desktop {
    fn change_option(&mut self, choice: Choice, on: bool, cx: &mut Context<Self>) {
        choice.set(&mut self.layout.experience, on);
        match choice {
            Date | Day | Seconds | Hours => {
                self.clock = self.layout.experience.clock();
                cx.emit(Redraw::Island);
            }
            Motion | Transparency => {
                self.layout.experience.apply();
                glass::refresh_accessibility();
                if self.layout.experience.reduce_motion {
                    self.motion.launch = None;
                }
                cx.refresh_windows();
            }
            Wechat | Wecom | Feishu => {
                self.prune_island_messages(Instant::now(), cx);
                cx.emit(Redraw::Island);
            }
            Bounce | Indicator => cx.emit(Redraw::Dock(None)),
            Preview => cx.emit(Redraw::Overlay),
            _ => cx.emit(Redraw::Menu),
        }
        self.save();
        cx.emit(Redraw::Settings);
    }
    pub(crate) fn quiet_notifications(&mut self, quiet: bool, cx: &mut Context<Self>) {
        self.focus_option(crate::focus::Edit::Manual(quiet), cx);
    }
    pub(crate) fn focus_changed(&mut self, cx: &mut Context<Self>) {
        if self.layout.paused() {
            self.island_messages.clear();
            self.maximized_notices.clear();
        }
        self.save();
        self.refresh_island_messages(cx);
        cx.emit(Redraw::Dock(None));
        self.refresh_feedback(cx);
    }
    fn preference(&self, k: Choice, cx: &Context<Self>) -> Div {
        let label = k.name();
        let weak = cx.weak_entity();
        let control = Switch::new(
            SharedString::from(format!("presentation-{label}")),
            k.get(&self.layout.experience),
        )
        .label(label)
        .on_toggle(move |on, _, cx| {
            let _ = weak.update(cx, |d, cx| d.change_option(k, on, cx));
        });
        let view = row(label, control);
        #[cfg(test)]
        let view = view.on_children_prepainted(move |boxes, _, _| {
            let point = boxes.last().map(|b| b.center());
            match k {
                Wechat => MESSAGE_SETTINGS.set(point),
                Seconds => SECONDS_SETTINGS.set(point),
                Motion => MOTION_SETTINGS.set(point),
                _ => {}
            }
        });
        view
    }

    fn choices(&self, options: &[Choice], cx: &Context<Self>) -> Div {
        settings_group().children(options.iter().map(|&k| self.preference(k, cx)))
    }

    pub(super) fn dock_preferences(&self, cx: &Context<Self>) -> Div {
        div()
            .flex_none()
            .flex()
            .flex_col()
            .child(self.preference(Bounce, cx))
            .child(self.preference(Indicator, cx))
    }

    pub(super) fn menu_bar_page(&self, body: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let cap = div()
            .rounded_full()
            .bg(rgb(0x050506))
            .px(px(14.))
            .py(px(5.))
            .text_color(rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .child(self.clock.trim().to_owned());
        body.child(section("时钟"))
            .child(settings_group().child(row("时间格式",cap)).children([Date,Day,Hours,Seconds].map(|k|self.preference(k,cx))))
            .child(section("在菜单栏中显示"))
            .child(self.choices(&[Title,Keyboard,Radio,NetworkItem,Audio,Bell],cx))
            .child(sub("控制中心始终可用。隐藏图标不会关闭对应的设备或服务。"))
            .child(section("灵动岛"))
            .child(settings_group()
                .child(self.toggle_row(HoverIsland,cx))
                .child(self.toggle_row(SpringIsland,cx))
                .child(row("动画速度",self.segments("island-speed",[("关闭",0),("快速",190),("标准",320),("缓慢",470)],self.original.island_duration,cx)))
                .child(row("消息提醒",cmd("通知…",Action::Page(Page::Notifications),cx)))
                .child(row("窗口最大化和全屏",cmd("桌面与 Dock…",Action::Page(Page::Desktop),cx))))
            .child(section("正在播放"))
            .child(settings_group().child(self.toggle_row(PlayerLyrics,cx)).child(self.toggle_row(OnlineLyrics,cx)))
            .child(sub("优先读取本地 LRC。允许在线查询时，歌名和歌手会发送给对应的音乐平台，启用补充歌词后也可能发送给 LRCLIB。"))
    }
    pub(super) fn notifications_page(
        &self,
        body: Stateful<Div>,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let quiet = self.layout.paused();
        let weak = cx.weak_entity();
        let mode = Switch::new("presentation-dnd", quiet)
            .label("勿扰模式")
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| d.quiet_notifications(on, cx));
            });
        let x = &self.layout.experience;
        let clients = x.island_clients([true; 3]);
        let demo = if quiet {
            None
        } else {
            native::demo_frame(w, cx, self.demo_generation, clients)
        };
        let can_play = !quiet && clients.contains(&true);
        let button = if quiet {
            "勿扰模式"
        } else if !can_play {
            "提醒已关闭"
        } else {
            "预览提醒"
        };
        let compact = w.viewport_size().width < px(980.);
        let example = div()
            .flex_none()
            .rounded(px(16.))
            .h(px(92.))
            .relative()
            .bg(linear_gradient(
                128.,
                linear_color_stop(rgb(0x234982), 0.),
                linear_color_stop(rgb(0x899cc4), 1.),
            ))
            .flex()
            .items_center()
            .justify_center()
            .when(compact, |d| d.flex_col().gap(px(10.)))
            .child(self.readout_with_message(demo))
            .child(
                div().when(!compact, |d| d.absolute().right(px(14.))).child(
                    Button::new("demo-island", button)
                        .disabled(!can_play)
                        .on_click(cx.listener(|d, _, _, cx| {
                            d.demo_generation = d.demo_generation.wrapping_add(1);
                            cx.emit(Redraw::Settings);
                        })),
                ),
            );
        body.child(example)
            .child(
                settings_group()
                    .child(row_with_label(
                        visual::captions("勿扰模式", "暂停桌面提醒、图标闪烁和角标"),
                        mode,
                    ))
                    .child(self.preference(Preview, cx))
                    .child(row(
                        "设置勿扰时段",
                        cmd("专注模式…", Action::Page(Page::Focus), cx),
                    )),
            )
            .child(section("最大化时在灵动岛提醒"))
            .child(self.choices(&[Wechat, Wecom, Feishu], cx))
            .child(sub(
                "每个应用的提示停留 5 秒。点按名称可打开应用。全屏或无边框游戏时隐藏。",
            ))
            .child(section("通知中心"))
            .child(
                settings_group()
                    .child(row(
                        "已收到的通知",
                        cmd("打开通知中心", Action::Panel(Panel::Notices), cx),
                    ))
                    .child(row(
                        "Windows 通知权限",
                        Button::new("notice-permissions", "管理…").on_click(cx.listener(
                            |d, _, _, cx| d.open_detail(detail::Pane::Notifications, cx),
                        )),
                    )),
            )
    }
    pub(super) fn accessibility_page(
        &self,
        body: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        body.child(section("视觉"))
            .child(self.choices(&[Motion,Transparency],cx))
            .child(sub("减弱动态效果可减少位移、缩放和闪烁。降低透明度会将玻璃面板改为实色。Windows 的辅助功能设置优先。"))
            .child(section("操作"))
            .child(settings_group()
                .child(row("键盘、指针和滚动速度",cmd("鼠标与键盘…",Action::Page(Page::Input),cx)))
                .child(row("图标大小和放大",cmd("桌面与 Dock…",Action::Page(Page::Desktop),cx)))
                .child(row("颜色和主题",cmd("外观…",Action::Page(Page::Appearance),cx))))
            .child(section("Windows 视觉效果"))
            .child(settings_group()
                .child(self.system_row("motion", "系统动画", cx))
                .child(self.system_row("menumotion", "菜单动画", cx))
                .child(self.system_row("tipmotion", "工具提示动画", cx))
                .child(self.system_row("shadow", "窗口阴影", cx))
                .child(self.system_row("scrollbar", "始终显示滚动条", cx))
                .child(detail::navigation(detail::Pane::Effects,cx)))
            .child(section("指针与键盘"))
            .child(settings_group()
                .child(self.system_row("sonar", "按 Ctrl 定位指针", cx))
                .child(self.system_row("trails", "显示鼠标指针轨迹", cx))
                .child(self.system_row("sticky", "粘滞键", cx))
                .child(self.system_row("filter", "筛选键", cx))
                .child(self.system_row("toggle", "切换键提示音", cx))
                .child(detail::navigation(detail::Pane::Pointer,cx))
                .child(detail::navigation(detail::Pane::Typing,cx)))
            .child(section("系统辅助功能"))
            .child(settings_group()
                .child(detail::navigation(detail::Pane::Assist,cx))
                .child(link("颜色滤镜","ms-settings:easeofaccess-colorfilter",cx)))
    }
}
#[cfg(test)]
mod tests {
    use super::{Choice, Experience, Page};
    #[test]
    fn every_control_has_an_independent_persistent_value() {
        let defaults = Experience::default();
        for &k in Choice::ALL {
            let mut sample = defaults.clone();
            k.set(&mut sample, !k.get(&defaults));
            let copy: Experience =
                serde_json::from_str(&serde_json::to_string(&sample).unwrap()).unwrap();
            for &other in Choice::ALL {
                assert_eq!(
                    other.get(&copy) != other.get(&defaults),
                    other == k,
                    "{k:?} changed {other:?}"
                );
            }
            k.set(&mut sample, k.get(&defaults));
            assert_eq!(sample, defaults);
        }
    }
    #[test]
    fn local_sections_win_exact_matches() {
        for (q, p) in [
            ("通知", Page::Notifications),
            ("秒钟", Page::MenuBar),
            ("辅助功能", Page::Accessibility),
            ("降低透明度", Page::Accessibility),
            ("菜单栏", Page::MenuBar),
            ("企微", Page::Notifications),
        ] {
            assert_eq!(Page::search_page(q), Some(p), "{q}");
        }
    }
}
