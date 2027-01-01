use super::*;
use serde_json::Value;

pub(super) const TAB: usize = 6;
pub(super) const BLUE: u32 = 0x73bdff;

impl State {
    pub(crate) fn showing_tasks(&self) -> bool {
        self.tab == TAB
    }
}

pub(super) fn count_label(count: usize) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

fn items(data: &Value) -> &[Value] {
    data["items"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

// Display in the same order as the widget. Keep the original index even if
// the labels repeat or an item moves across the completion boundary.
fn ordered(data: &[Value]) -> Vec<(usize, &Value)> {
    let mut rows = data.iter().enumerate().collect::<Vec<_>>();
    rows.sort_by_key(|(_, t)| t["done"] == true);
    rows
}

// Widget tasks created before dates were supported stay on today's list
// until they are completed. A dated reminder belongs to its own day.
fn today_titles(data: &Value, today: NaiveDate) -> Vec<&str> {
    items(data)
        .iter()
        .filter(|task| task["done"] != true)
        .filter(|task| {
            ["dueDate", "date", "due"]
                .into_iter()
                .find_map(|key| task[key].as_str()?.get(..10)?.parse::<NaiveDate>().ok())
                .is_none_or(|date| date == today)
        })
        .filter_map(|task| {
            task["text"]
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty())
        })
        .collect()
}
fn set_done(data: &mut Value, index: usize, done: bool) -> bool {
    let Some(task) = data["items"].get_mut(index).filter(|t| t.is_object()) else {
        return false;
    };
    task["done"] = Value::Bool(done);
    true
}

impl Desktop {
    pub(super) fn today_titles(&self, today: NaiveDate) -> Vec<&str> {
        today_titles(&self.layout.organizer.widgets, today)
    }
    pub(super) fn pending_tasks(&self) -> usize {
        items(&self.layout.organizer.widgets)
            .iter()
            .filter(|t| t["done"] != true)
            .count()
    }
    pub(crate) fn add_island_task(&mut self, cx: &mut Context<Self>) {
        if self.panel != Panel::Island || !self.island.showing_tasks() {
            return;
        }
        let text = self.query(cx);
        if widgets::new_task(&mut self.layout.organizer.widgets, &text) {
            self.save();
            self.clear(cx);
            self.input_error = None;
            cx.notify();
        } else {
            self.input_error = Some("请输入 1 至 240 个字符".into());
            cx.emit(Redraw::Overlay);
        }
    }
    pub(super) fn island_tasks_height(&self) -> f32 {
        let count = items(&self.layout.organizer.widgets).len();
        let rows = if count == 0 {
            86.
        } else {
            count.min(7) as f32 * 38.
        };
        194. + rows + if self.input_error.is_some() { 24. } else { 0. }
    }
    pub(super) fn island_tasks(&self, w: &Window, cx: &Context<Self>) -> Div {
        let ready = !self.input.read(cx).text().trim().is_empty();
        let focused = self.input.focus_handle(cx).is_focused(w);
        let data = items(&self.layout.organizer.widgets);
        let pending = self.pending_tasks();
        let header = div()
            .flex()
            .items_center()
            .h(px(29.))
            .flex_none()
            .gap(px(9.))
            .child(
                div()
                    .text_size(px(17.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("待办事项"),
            )
            .child(
                div()
                    .font_family("Segoe UI")
                    .text_color(rgb(BLUE))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(18.))
                    .child(pending.to_string()),
            )
            .child(div().flex_1())
            .when(!data.is_empty(), |v| {
                v.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xa4a5ab))
                        .child(format!("已完成 {} / {}", data.len() - pending, data.len())),
                )
            });
        let input = div()
            .id("island-task-input")
            .h(px(36.))
            .flex_none()
            .flex()
            .gap(px(9.))
            .items_center()
            .pl(px(11.))
            .pr(px(5.))
            .bg(rgb(0x202024))
            .rounded(px(13.))
            .border_1()
            .border_color(if focused {
                rgba(0x58adffbb)
            } else {
                rgba(0xffffff15)
            })
            .on_click(cx.listener(|d, _, w, cx| {
                d.pin_island();
                w.focus(&d.input.focus_handle(cx), cx);
            }))
            .child(glyph(Icon::Plus, 15., rgb(0x9da0a8)))
            .child(self.input.clone())
            .child(
                div()
                    .id("island-save-task")
                    .flex_none()
                    .rounded_full()
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(rgb(if ready { 0x1386ff } else { 0x353539 }))
                    .child(glyph(
                        Icon::ArrowUp,
                        16.,
                        rgb(if ready { 0xffffff } else { 0x929299 }),
                    ))
                    .when(ready, |v| {
                        v.cursor_pointer()
                            .hover(|s| s.bg(rgb(0x379cff)))
                            .on_click(cx.listener(|d, _, w, cx| {
                                cx.stop_propagation();
                                d.add_island_task(cx);
                                w.focus(&d.input.focus_handle(cx), cx);
                            }))
                    }),
            );
        let mut body = div()
            .flex()
            .flex_col()
            .gap(px(9.))
            .px(px(3.))
            .child(header)
            .child(input)
            .when_some(self.input_error.as_ref(), |v, m| {
                v.child(
                    div()
                        .text_size(px(12.))
                        .text_color(rgb(0xff998f))
                        .child(m.clone()),
                )
            });
        if data.is_empty() {
            return body.child(
                div()
                    .h(px(84.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(6.))
                    .items_center()
                    .justify_center()
                    .text_color(rgb(0xb8bac2))
                    .child(glyph(Icon::ViewList, 25., rgb(BLUE)))
                    .child("暂无待办事项"),
            );
        }
        let mut list = div();
        for (i, t) in ordered(data) {
            let done = t["done"] == true;
            let title = t["text"].as_str().unwrap_or_default().to_owned();
            let mark = div()
                .size(px(17.))
                .rounded_full()
                .flex_none()
                .border_1()
                .border_color(rgb(if done { BLUE } else { 0x797981 }))
                .flex()
                .items_center()
                .justify_center()
                .when(done, |v| {
                    v.bg(rgb(BLUE))
                        .child(glyph(Icon::Check, 13., rgb(0x111116)))
                });
            list = list.child(
                div()
                    .id(("island-task", i))
                    .h(px(38.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(6.))
                    .rounded(px(9.))
                    .cursor_pointer()
                    .hover(|s| s.bg(rgba(0xffffff0f)))
                    .on_click(cx.listener(move |d, _, _, cx| {
                        cx.stop_propagation();
                        if set_done(&mut d.layout.organizer.widgets, i, !done) {
                            d.save();
                            cx.notify()
                        }
                    }))
                    .child(mark)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .items_center()
                            .border_b_1()
                            .border_color(rgba(0xffffff12))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_size(px(14.))
                                    .when(done, |v| v.text_color(rgb(0x8b8b91)).line_through())
                                    .child(title),
                            ),
                    ),
            );
        }
        #[cfg(test)]
        let list = list.on_children_prepainted(|rows, _, _| {
            FIRST_TASK.set(rows.first().map(|rect| rect.center()));
        });
        body = body.child(
            list.id("island-tasks")
                .overflow_y_scroll()
                .max_h(px(7. * 38.)),
        );
        body
    }
}

#[cfg(test)]
mod tests {
    use super::{Value, count_label, items, ordered, set_done, widgets};
    use serde_json::json;
    #[test]
    fn today_badge_skips_completed_and_other_dates_but_preserves_legacy_tasks() {
        let tasks = json!({"items":[{"text":"已完成","done":true},{"text":"收件箱"},{"text":"今天","date":"2026-12-30"},{"text":"之后","dueDate":"2027-01-01T12:00:00"}]});
        assert_eq!(
            super::today_titles(&tasks, "2026-12-30".parse().unwrap()),
            ["收件箱", "今天"]
        );
        assert_eq!(
            super::today_titles(&tasks, "2027-01-01".parse().unwrap()),
            ["收件箱", "之后"]
        );
    }
    #[test]
    fn island_and_widget_share_order_and_toggle_the_same_item() {
        let mut data = json!({"items":[{"text":"一样","done":true},{"text":"一样","done":false}],"clock":true});
        assert!(widgets::new_task(&mut data, "新任务"));
        let order = |v: &Value| {
            ordered(items(v))
                .into_iter()
                .map(|(i, _)| i)
                .collect::<Vec<_>>()
        };
        assert_eq!(order(&data), [1, 2, 0]);
        assert!(set_done(&mut data, 1, true));
        assert_eq!(order(&data), [2, 0, 1]);
        assert!(set_done(&mut data, 0, false));
        assert_eq!(order(&data), [0, 2, 1]);
        assert!(!set_done(&mut data, 10, false));
        assert!(data["clock"] == true);
        assert_eq!(count_label(99), "99");
        assert_eq!(count_label(100), "99+");
    }
}
