use super::*;
use crate::focus::{Edit, Sample};

#[cfg(test)]
thread_local! {
    pub(crate) static FOCUS_SETTINGS: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
}

impl Desktop {
    pub(super) fn focus_option(&mut self, edit: Edit, cx: &mut Context<Self>) {
        let before = self.layout.paused();
        self.layout.focus_edit(edit, Sample::now());
        if self.layout.paused() != before {
            self.focus_changed(cx)
        } else {
            self.save();
            cx.emit(Redraw::Settings);
        }
    }
    fn focus_stepper(&self, end: bool, cx: &Context<Self>) -> Div {
        let plan = &self.layout.focus;
        let minute = if end { plan.end } else { plan.start } % 1440;
        let number = |hours: bool| {
            let n = if hours { minute / 60 } else { minute % 60 };
            let part = usize::from(end) * 4 + usize::from(hours) * 2;
            div()
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .pl(px(9.))
                .h(px(32.))
                .rounded(px(9.))
                .bg(theme::wash())
                .border_1()
                .border_color(theme::wash_strong())
                .child(
                    div()
                        .text_size(px(14.))
                        .min_w(px(19.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(format!("{n:02}")),
                )
                .child(div().flex().flex_col().children([true, false].map(|up| {
                    div()
                        .id(("adjust-focus", part + usize::from(up)))
                        .cursor_pointer()
                        .h(px(15.))
                        .w(px(24.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family("Segoe Fluent Icons")
                        .text_size(px(9.))
                        .rounded(px(6.))
                        .hover(|h| h.bg(theme::wash_strong()))
                        .active(|a| a.bg(theme::signal()).text_color(theme::on_signal()))
                        .child(if up { "\u{e70e}" } else { "\u{e70d}" })
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.focus_option(Edit::Step { end, hours, up }, cx)
                        }))
                })))
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .child(number(true))
            .child("∶")
            .child(number(false))
    }

    fn focus_track(&self) -> Div {
        let f = &self.layout.focus;
        let start = f.start % 1440;
        let end = f.end % 1440;
        let segment = |a: u16, b: u16| {
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(relative(f32::from(a) / 1440.))
                .w(relative(f32::from(b - a) / 1440.))
                .rounded_full()
                .bg(linear_gradient(
                    92.,
                    linear_color_stop(rgb(0x6756d7), 0.),
                    linear_color_stop(rgb(0x9a7df5), 1.),
                ))
        };
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.))
            .px(px(16.))
            .pt(px(14.))
            .pb(px(9.))
            .child(
                div()
                    .relative()
                    .h(px(9.))
                    .rounded_full()
                    .bg(theme::wash_strong())
                    .overflow_hidden()
                    .when(start < end, |v| v.child(segment(start, end)))
                    .when(start > end, |v| {
                        v.child(segment(0, end)).child(segment(start, 1440))
                    })
                    .when(start == end, |v| v.child(segment(0, 1440))),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .children(["0", "6", "12", "18", "24"].map(sub)),
            )
    }

    pub(super) fn focus_page(&self, body: Stateful<Div>, cx: &Context<Self>) -> Stateful<Div> {
        let paused = self.layout.paused();
        let plan = &self.layout.focus;
        let weak = cx.weak_entity();
        let manual = Switch::new("focus-now", paused)
            .label("勿扰模式")
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| d.quiet_notifications(on, cx));
            });
        let weak = cx.weak_entity();
        let scheduler = Switch::new("focus-period", plan.enabled)
            .label("按时间自动开启")
            .on_toggle(move |on, _, cx| {
                let _ = weak.update(cx, |d, cx| d.focus_option(Edit::Schedule(on), cx));
            });
        let row_plan = row("按时间自动开启", scheduler);
        #[cfg(test)]
        let row_plan = row_plan.on_children_prepainted(move |r, _, _| {
            FOCUS_SETTINGS.set(r.last().map(|b| b.center()))
        });
        let title = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .min_w_0()
            .child(
                div()
                    .size(px(37.))
                    .rounded_full()
                    .flex_none()
                    .bg(rgb(0x6955d5))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(20.))
                    .text_color(rgb(0xffffff))
                    .child("\u{e708}"),
            )
            .child(visual::captions(
                "勿扰模式",
                plan.status(self.layout.quiet_badges),
            ));
        let days = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(5.))
            .children(
                ["一", "二", "三", "四", "五", "六", "日"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, name)| {
                        let selected = plan.days & (1 << i) != 0;
                        div()
                            .id(("focus-day", i))
                            .rounded_full()
                            .size(px(28.))
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(12.))
                            .bg(theme::wash_strong())
                            .when(selected, |v| v.bg(rgb(0x6756d7)).text_color(rgb(0xffffff)))
                            .when(!selected || plan.days.count_ones() > 1, |v| {
                                v.cursor_pointer().hover(|h| h.opacity(0.78)).on_click(
                                    cx.listener(move |d, _, _, cx| {
                                        d.focus_option(Edit::Day(i), cx)
                                    }),
                                )
                            })
                            .child(name)
                    }),
            );
        let presets = div().flex().flex_none().gap(px(6.)).children(
            [("每天", 127u8), ("工作日", 31), ("周末", 96)].map(|(name, bits)| {
                Button::new(("focus-week", bits as usize), name)
                    .disabled(plan.days == bits)
                    .on_click(cx.listener(move |d, _, _, cx| d.focus_option(Edit::Week(bits), cx)))
            }),
        );
        body.child(
            settings_group()
                .child(row_with_label(title, manual))
                .child(row(
                    "临时开启",
                    Button::new(
                        "focus-hour",
                        if plan.until.is_some() {
                            "重新计时 1 小时"
                        } else {
                            "开启 1 小时"
                        },
                    )
                    .on_click(cx.listener(|d, _, _, cx| d.focus_option(Edit::Hour, cx))),
                )),
        )
        .child(sub(
            "暂停本桌面的灵动岛提醒、通知角标和图标闪烁。按住 Alt 点按顶栏时间可切换。",
        ))
        .child(section("定时"))
        .child(
            settings_group()
                .child(row_plan)
                .child(self.focus_track())
                .child(row("开始", self.focus_stepper(false, cx)))
                .child(row(
                    if plan.start == plan.end {
                        "结束 · 持续 24 小时"
                    } else if plan.start > plan.end {
                        "结束 · 次日"
                    } else {
                        "结束"
                    },
                    self.focus_stepper(true, cx),
                ))
                .child(row("重复", days))
                .child(row("快速选择", presets)),
        )
        .child(sub(
            "跨夜时按开始当天计算。手动关闭会跳过当前时段，下次仍按计划开启。",
        ))
        .child(settings_group().child(row(
            "灵动岛和通知预览",
            cmd("通知…", Action::Page(Page::Notifications), cx),
        )))
    }
}
