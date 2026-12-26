#[cfg(test)]
mod tests;
use super::*;
use controls::{cmd, sub};
use windows::UI::Notifications::Management::UserNotificationListener;

fn glass_button(id: impl Into<ElementId>) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .h(px(31.))
        .min_w(px(31.))
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1()
        .border_color(if theme::is_dark() {
            rgba(0xffffff29)
        } else {
            rgba(0x1012181c)
        })
        .bg(if theme::is_dark() {
            rgba(0x1516193c)
        } else {
            rgba(0xffffff52)
        })
        .hover(|d| d.bg(theme::wash_strong()))
        .text_size(px(12.))
        .cursor_pointer()
}
fn requested(notices: &[system::Notice], one: Option<u32>) -> Vec<(u32, i64)> {
    notices
        .iter()
        .filter(|n| one.is_none_or(|id| n.id == id))
        .map(|n| (n.id, n.created))
        .collect()
}
fn remaining(entries: &[system::Notice], keys: &[(u32, i64)]) -> usize {
    entries
        .iter()
        .filter(|n| keys.contains(&(n.id, n.created)))
        .count()
}
fn remove_batch(
    keys: &[(u32, i64)],
    mut remove: impl FnMut(u32),
    mut read: impl FnMut() -> Result<Vec<system::Notice>, String>,
) -> Result<Vec<system::Notice>, String> {
    for &(id, _) in keys {
        remove(id)
    }
    let mut current = read()?;
    if remaining(&current, keys) > 0 {
        std::thread::sleep(Duration::from_millis(180));
        current = read()?;
    }
    Ok(current)
}
fn remove_from_windows(keys: &[(u32, i64)]) -> Result<Vec<system::Notice>, String> {
    settings_data::com(|| {
        let listener =
            UserNotificationListener::Current().map_err(|_| "无法连接 Windows 通知服务")?;
        remove_batch(
            keys,
            |id| {
                let _ = listener.RemoveNotification(id);
            },
            system::notifications,
        )
    })
}

impl Desktop {
    pub fn dismiss_notices(
        &mut self,
        one: Option<u32>,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let keys = requested(&self.notices, one);
        if self.dismissing || keys.is_empty() {
            return Ok(());
        }
        self.dismissing = true;
        self.dismiss_issue = None;
        self.notice_epoch = self.notice_epoch.wrapping_add(1);
        let before = self.notices.clone();
        self.notices.retain(|n| !keys.contains(&(n.id, n.created)));
        self.notice_counts.refresh(&self.notices);
        if one.is_none() {
            self.notice_scroll = Default::default();
        }
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let batch = keys.clone();
            let result = cx
                .background_spawn(async move { remove_from_windows(&batch) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.dismissing = false;
                match result {
                    Ok(current) => {
                        let count = remaining(&current, &keys);
                        if count > 0 {
                            d.dismiss_issue = Some(format!("有 {count} 条通知未能清除，请重试"));
                        }
                        d.attention.notices(&current);
                        d.notices = current;
                        d.notice_issue = None;
                    }
                    Err(message) => {
                        crate::diagnostics::error("notifications.dismiss", "verification_failed");
                        d.notices = before;
                        d.dismiss_issue = Some(format!("无法确认清除结果，请刷新。{message}"));
                    }
                }
                d.notice_counts.refresh(&d.notices);
                cx.notify()
            });
        })
        .detach();
        Ok(())
    }
    fn show_notice_preferences(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.select_page(Page::Apps, cx);
        self.show(Panel::Settings, w, cx);
        let weak = cx.weak_entity();
        cx.defer(move |cx| {
            let _ = weak.update(cx, |d, cx| {
                if settings_window::handle(cx).is_some() && d.page == Page::Apps {
                    d.open_detail(controls::detail::Pane::Notifications, cx);
                }
            });
        });
    }
    fn notice_card(&mut self, n: &system::Notice, now: i64, cx: &Context<Self>) -> Div {
        let id = n.id;
        let target = self
            .apps
            .iter()
            .find(|a| {
                n.target
                    .as_ref()
                    .is_some_and(|p| p.eq_ignore_ascii_case(&a.path))
            })
            .or_else(|| {
                self.apps
                    .iter()
                    .find(|a| a.name.eq_ignore_ascii_case(&n.name))
            })
            .map(|a| a.path.clone())
            .or_else(|| n.target.clone());
        let art = if let Some(path) = target.as_deref() {
            self.plain_art(path, 19.)
        } else {
            tile(Icon::Tray, 19., 0x7c8496)
        };
        let mut card = div()
            .flex()
            .flex_none()
            .flex_col()
            .gap(px(9.))
            .p(px(12.))
            .rounded(px(18.))
            .border_1()
            .border_color(if theme::is_dark() {
                rgba(0xffffff25)
            } else {
                rgba(0xffffff95)
            })
            .bg(if theme::is_dark() {
                rgba(0x0a0b104d)
            } else {
                rgba(0xffffff75)
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(art)
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .truncate()
                            .text_size(px(12.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(n.name.clone()),
                    )
                    .child(sub(n.elapsed(now)).text_size(px(11.)))
                    .child(
                        div()
                            .id(("close-notice", id as usize))
                            .size(px(24.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|d| d.bg(theme::wash_strong()))
                            .child(glyph(Icon::Close, 13., theme::text()))
                            .on_click(cx.listener(move |d, _, w, cx| {
                                d.dispatch(Action::Dismiss(id), w, cx)
                            })),
                    ),
            )
            .child(div().font_weight(FontWeight::SEMIBOLD).child(
                if self.layout.experience.no_preview {
                    "新通知".to_string()
                } else {
                    n.title.clone()
                },
            ))
            .when(
                !self.layout.experience.no_preview && !n.text.is_empty(),
                |d| d.child(div().line_height(px(20.)).child(n.text.clone())),
            );
        if let Some(path) = target {
            card = card.child(
                div().flex().child(
                    div()
                        .id(("open-notice", id as usize))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .h(px(27.))
                        .rounded(px(7.))
                        .px(px(5.))
                        .cursor_pointer()
                        .hover(|d| d.bg(theme::wash_strong()))
                        .text_size(px(12.))
                        .child(div().truncate().child(format!("打开{}", n.name)))
                        .child(glyph(Icon::External, 12., theme::text()))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            d.dispatch(Action::Open(path.clone()), w, cx)
                        })),
                ),
            );
        }
        card
    }
    pub fn notifications(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let quiet = self.layout.quiet_badges;
        let can_clear = !self.dismissing && !self.notices.is_empty();
        let mut node =
            glass::popover()
                .absolute()
                .right(px(10.))
                .top(px(41.))
                .w(px(380.))
                .max_h(px((self.screen[1] - 115.).clamp(230., 720.)))
                .flex()
                .flex_col()
                .p(px(12.))
                .gap(px(12.))
                .text_size(px(13.))
                .text_color(theme::text())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .flex_none()
                        .gap(px(7.))
                        .px(px(3.))
                        .child(
                            div()
                                .flex_1()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(15.))
                                .child("通知"),
                        )
                        .child(
                            glass_button("refresh-notices")
                                .child(glyph(Icon::Refresh, 14., theme::text()))
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.dismiss_issue = None;
                                    d.read_notices(false, cx)
                                })),
                        )
                        .child(
                            glass_button("quiet-badges")
                                .when(quiet, |b| b.bg(theme::signal()).text_color(rgb(0xffffff)))
                                .child(
                                    div()
                                        .font_family("Segoe Fluent Icons")
                                        .text_size(px(15.))
                                        .child("\u{e708}"),
                                )
                                .on_click(cx.listener(|d, _, _, cx| {
                                    d.quiet_notifications(!d.layout.quiet_badges, cx);
                                    d.report(if d.layout.quiet_badges {
                                        "已隐藏灵动岛提醒和通知角标"
                                    } else {
                                        "已显示灵动岛提醒和通知角标"
                                    });
                                    cx.notify();
                                })),
                        )
                        .child(
                            glass_button("clear-notices")
                                .px(px(10.))
                                .child(if self.dismissing {
                                    "正在清除…"
                                } else {
                                    "全部清除"
                                })
                                .when(!can_clear, |d| d.opacity(0.5).cursor_default())
                                .when(can_clear, |d| {
                                    d.on_click(cx.listener(|d, _, w, cx| {
                                        d.dispatch(Action::DismissAll, w, cx)
                                    }))
                                }),
                        ),
                )
                .when(quiet, |d| d.child(sub("已隐藏灵动岛提醒和通知角标")))
                .map(|s| motion::popover(self.panel, 41., w, cx, s))
                .when_some(self.dismiss_issue.clone(), |d, msg| d.child(sub(msg)));
        let now = chrono::Utc::now().timestamp();
        if let Some(issue) = &self.notice_issue {
            node = node.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(12.))
                    .py(px(25.))
                    .child(glyph(Icon::Tray, 26., theme::text_muted()))
                    .child(sub(issue.clone()))
                    .child(cmd("请求通知权限", Action::Access, cx)),
            );
        } else if self.notices.is_empty() {
            node = node.child(
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(11.))
                    .py(px(30.))
                    .child(glyph(Icon::Tray, 26., theme::text_muted()))
                    .child(sub(if self.dismissing {
                        "正在更新通知…"
                    } else {
                        "暂无新通知"
                    })),
            );
        } else {
            let mut list = div()
                .id("notices")
                .min_h_0()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .gap(px(9.))
                .pr(px(8.));
            for i in 0..self.notices.len() {
                let n = self.notices[i].clone();
                list = list.child(self.notice_card(&n, now, cx));
            }
            node = node.child(self.notice_scroll.wrap(list, 0, false));
        }
        node.child(
            div()
                .border_t_1()
                .border_color(theme::line())
                .pt(px(9.))
                .flex()
                .items_center()
                .justify_between()
                .flex_none()
                .child(
                    div()
                        .id("notice-preferences")
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .hover(|d| d.bg(theme::wash()))
                        .cursor_pointer()
                        .child("更多通知设置")
                        .on_click(cx.listener(|d, _, w, cx| d.show_notice_preferences(w, cx))),
                )
                .child(
                    div()
                        .id("system-notices")
                        .px(px(8.))
                        .py(px(6.))
                        .rounded(px(8.))
                        .hover(|d| d.bg(theme::wash()))
                        .cursor_pointer()
                        .child(sub("Windows 通知中心 ↗"))
                        .on_click(cx.listener(|d, _, w, cx| {
                            d.dispatch(Action::WindowsNotifications, w, cx)
                        })),
                ),
        )
        .into_any_element()
    }
}
