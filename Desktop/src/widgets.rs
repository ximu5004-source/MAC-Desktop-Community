use super::*;
mod appearance;
#[derive(Copy, Clone, Debug, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
pub enum Style {
    #[default]
    Automatic,
    Color,
    Glass,
}
impl Style {
    pub const CHOICES: [(Self, &'static str); 3] = [
        (Self::Automatic, "自动"),
        (Self::Color, "全彩"),
        (Self::Glass, "玻璃"),
    ];
}
mod expanded;
use appearance::Tint;
mod cards;
mod placement;
mod weather;
use controls::{cmd, sub};
use placement::{RADIUS, SIDE, WIDE};
use serde_json::{Value, json};
use workspace::Action as A;
pub const KINDS: [(&str, &str); 4] = [
    ("weather", "天气"),
    ("tasks", "待办事项"),
    ("calendar", "日历"),
    ("clock", "时钟"),
];
#[derive(Default)]
pub struct State {
    pub places: Vec<widget_data::Place>,
    ticket: u64,
    transition: Option<expanded::Transition>,
    searching: bool,
    pub updating: bool,
    pub failed: bool,
    pub month: i32,
    second: u64,
    deferred_clock: bool,
    appearance: appearance::Appearance,
    scroll: ScrollHandle,
    pub gallery_source: Option<&'static str>,
}
#[cfg(test)]
mod clock_tests {
    use super::State;
    #[test]
    fn clock_coalesces_covered_frames_without_stalling_on_restore() {
        let mut state = State::default();
        assert!(state.clock_due(true, false));
        for i in 0..720 {
            assert!(!state.clock_due(i % 6 == 0, true));
        }
        assert!(state.clock_due(false, false));
        assert!(!state.clock_due(false, false));
        assert!(!state.clock_due(false, true));
        assert!(!state.clock_due(false, false));
        assert!(state.clock_due(true, false));
    }
}

impl State {
    // Accumulate one pending tick while occluded, then catch up at the first
    // sample after uncovering, even if the current second hasn't changed.
    fn clock_due(&mut self, changed: bool, covered: bool) -> bool {
        let pending = self.deferred_clock || changed;
        self.deferred_clock = pending && covered;
        pending && !covered
    }

    pub fn reset_search(&mut self) {
        self.ticket = self.ticket.wrapping_add(1);
        self.searching = false;
        self.places.clear();
    }
}
fn stamp() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
fn weather_name(code: i64) -> &'static str {
    match code {
        0 => "晴",
        1..=3 => "多云",
        45 | 48 => "雾",
        71..=77 | 85 | 86 => "雪",
        95..=99 => "雷雨",
        51..=82 => "雨",
        _ => "天气",
    }
}
impl Desktop {
    pub fn toggle_widget(&mut self, kind: &str, cx: &mut Context<Self>) {
        let widgets = &mut self.layout.organizer.widgets;
        if !widgets.is_object() {
            *widgets = json!({})
        }
        let enabled = !widgets[kind].as_bool().unwrap_or(false);
        widgets[kind] = json!(enabled);
        if enabled {
            self.layout.experience.hide_widgets = false
        }
        if enabled && kind == "weather" {
            self.refresh_weather(false, cx)
        }
        self.save();
        cx.notify()
    }
    pub fn find_city(&mut self, w: &Window, cx: &mut Context<Self>) {
        let query = self.query(cx);
        let Some(handle) = w.window_handle().downcast::<Self>() else {
            return;
        };
        if self.widgets.searching || self.widgets.card_closing() {
            return;
        }
        if !self.widgets.places.is_empty() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |d, w, cx| d.dispatch(A::Place(0), w, cx));
            });
            return;
        }
        self.widgets.reset_search();
        if query.is_empty() {
            self.input_error = Some("请输入城市名称".into());
            cx.notify();
            return;
        }
        self.widgets.searching = true;
        let ticket = self.widgets.ticket;
        self.input_error = Some("正在查询城市…".into());
        cx.notify();
        cx.spawn(async move |_, cx| {
            let data = cx
                .background_spawn(async move { widget_data::search(&query) })
                .await;
            let _ = handle.update(cx, |d, w, cx| {
                if d.widgets.ticket != ticket || d.panel != Panel::City {
                    return;
                }
                d.widgets.searching = false;
                match data {
                    Ok(v) => {
                        d.input_error = v.is_empty().then(|| "没有找到这个城市".into());
                        d.widgets.places = v;
                        if d.widgets.places.len() == 1 {
                            d.dispatch(A::Place(0), w, cx);
                        }
                    }
                    Err(message) => d.input_error = Some(message),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub fn refresh_weather(&mut self, force: bool, cx: &mut Context<Self>) {
        let data = &self.layout.organizer.widgets;
        if self.widgets.updating || data["weather"] != true || self.layout.experience.hide_widgets {
            return;
        }
        let (Some(lat), Some(lon)) = (data["lat"].as_f64(), data["lon"].as_f64()) else {
            return;
        };
        if !force
            && stamp().saturating_sub(data["forecast"]["fetchedUtc"].as_u64().unwrap_or_default())
                < 1800
        {
            return;
        }
        self.widgets.failed = false;
        self.widgets.updating = true;
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { widget_data::forecast(lat, lon) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.widgets.updating = false;
                let data = &mut d.layout.organizer.widgets;
                if data["lat"].as_f64() != Some(lat) || data["lon"].as_f64() != Some(lon) {
                    d.refresh_weather(true, cx);
                    return;
                }
                d.widgets.failed = result.is_err();
                if let Ok(v) = result {
                    data["forecast"] = v;
                    d.save()
                } else {
                    crate::diagnostics::state("weather.refresh", "forecast_unavailable", true);
                }
                cx.notify()
            });
        })
        .detach();
    }
    fn widget_screen(&self) -> [f32; 2] {
        let [width, height] = self.screen;
        [
            width,
            height - self.layout.dock_size.clamp(32, 72) as f32 - 24.,
        ]
    }
    fn editor_anchor(&self, kind: &str) -> [f32; 4] {
        let cards = placement::frames(&self.layout);
        let Some((_, mut rect)) = cards.iter().find(|(name, _)| *name == kind).copied() else {
            return [0., 0., WIDE, SIDE];
        };
        let available = (self.widget_screen()[1] - placement::TOP - placement::GAP).max(SIDE);
        let height = cards.last().map_or(0., |(_, r)| r[1] + SIDE);
        if height > available {
            rect[1] += f32::from(self.widgets.scroll.offset().y).clamp(available - height, 0.);
        }
        rect
    }
    fn task_entry(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let width = 278.;
        let height = if self.input_error.is_some() { 61. } else { 36. };
        let [left, top] = placement::editor_position(
            self.widget_screen(),
            self.editor_anchor("tasks"),
            [width, height],
            true,
        );
        let field = div()
            .flex()
            .items_center()
            .h(px(30.))
            .gap(px(5.))
            .px(px(8.))
            .rounded(px(13.))
            .border_1()
            .border_color(theme::signal().opacity(0.48))
            .bg(if theme::is_dark() {
                rgba(0x1c2028db)
            } else {
                rgba(0xfffffff2)
            })
            .child(
                div()
                    .id("add-reminder")
                    .cursor_pointer()
                    .text_color(theme::signal())
                    .text_size(px(18.))
                    .child("+")
                    .on_click(cx.listener(|d, _, w, cx| d.dispatch(A::Confirm, w, cx))),
            )
            .child(self.input.clone());
        glass::panel(16.)
            .absolute()
            .occlude()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .p(px(3.))
            .shadow_md()
            .flex()
            .flex_col()
            .text_size(px(13.))
            .child(field)
            .when_some(self.input_error.as_ref(), |d, message| {
                d.child(div().px(px(10.)).h(px(25.)).child(sub(message.clone())))
            })
            .map(|d| {
                let t = motion::enter("task-entry", 140, w, cx);
                d.opacity(t).top(px(top - 4. * (1. - t)))
            })
            .into_any_element()
    }
    pub fn widget_panel(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        match self.panel {
            Panel::Task => self.task_entry(w, cx),
            Panel::Widgets => self.gallery(w, cx),
            _ => self.expanded_card(w, cx),
        }
    }
    pub fn widget_gutter(&self) -> f32 {
        placement::frames(&self.layout)
            .iter()
            .map(|(_, r)| placement::EDGE + r[0] + r[2] + placement::GAP)
            .fold(0., f32::max)
    }
    pub fn tick_widget_clock(&mut self, cx: &mut Context<Self>) {
        let changed = self.clock_changed();
        if changed && matches!(self.panel, Panel::Widgets | Panel::Calendar) {
            cx.emit(crate::Redraw::Overlay);
        }
        if changed || self.widgets.deferred_clock {
            let host = crate::display::desktop_monitor(
                &self.monitors,
                self.layout.desktop_display.as_deref(),
            );
            let covered =
                !self.preview && host.is_some_and(|s| crate::native::board_covered(s.handle));
            if self.widgets.clock_due(changed, covered) {
                self.refresh_board(cx);
            }
        }
    }
    fn clock_changed(&mut self) -> bool {
        if (self.layout.organizer.widgets["clock"] != true || self.layout.experience.hide_widgets)
            && self.panel != Panel::Widgets
        {
            return false;
        }
        let second = stamp();
        let changed = self.widgets.second != second;
        self.widgets.second = second;
        changed
    }
    pub fn set_widget_width(&mut self, kind: &'static str, wide: bool, cx: &mut Context<Self>) {
        let data = &mut self.layout.organizer.widgets;
        if !data.is_object() {
            *data = json!({});
        }
        if !data["wide"].is_object() {
            data["wide"] = json!({})
        }
        data["wide"][kind] = json!(wide);
        self.save();
        cx.notify();
    }
    pub(crate) fn widget_wide(&self, kind: &str) -> bool {
        placement::wide(&self.layout.organizer.widgets, kind)
    }
    fn widget_menu(&mut self, kind: &'static str, p: Point<Pixels>, cx: &mut Context<Self>) {
        let wide = placement::wide(&self.layout.organizer.widgets, kind);
        let mut items = vec![];
        match kind {
            "weather" => {
                items.push(("选择城市…".into(), A::Panel(Panel::City)));
                if self.layout.organizer.widgets["lat"].is_number() {
                    items.push(("更新天气".into(), A::UpdateWeather));
                }
            }
            "tasks" => items.push(("添加待办事项…".into(), A::Panel(Panel::Task))),
            "calendar" => items.push(("打开日历".into(), A::Panel(Panel::Calendar))),
            _ => {}
        }
        for (label, value) in [("小号", false), ("中号", true)] {
            items.push((
                format!("{}  {label}", if wide == value { "✓" } else { "　" }),
                A::WidgetWide(kind, value),
            ))
        }
        items.push(("编辑小组件…".into(), A::WidgetGallery(kind)));
        items.push(("移除小组件".into(), A::WidgetVisible(kind)));
        if !self.preview {
            native::popup(self.main_handle, true);
        }
        self.menu = Some(Menu {
            pos: [p.x.into(), p.y.into()],
            items,
        });
        cx.notify()
    }
    fn widget_content(&self, kind: &str, wide: bool, preview: bool, cx: &Context<Self>) -> Div {
        let tint = self
            .widgets
            .tint(preview, self.layout.experience.widget_style);
        match kind {
            "calendar" => cards::month_card(wide, tint),
            "clock" => cards::clock_card(wide, tint),
            "tasks" => cards::tasks(self, wide, preview, tint, cx),
            _ => weather::weather(self, wide, tint),
        }
    }
    fn gallery(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let [sw, sh] = self.widget_screen();
        let cols = if sw >= placement::EDGE * 2. + WIDE + placement::GAP + 774. {
            4
        } else {
            2
        };
        let width = cols as f32 * (SIDE + 18.) + 30.;
        let card = self.editor_anchor(self.widgets.gallery_source.unwrap_or(""));
        let height = if cols == 4 { 356. } else { 628. };
        let [left, top] =
            placement::editor_position(self.widget_screen(), card, [width, height], false);
        let mut previews = div()
            .id("widget-previews")
            .flex()
            .flex_wrap()
            .gap(px(18.))
            .max_h(px((sh - top - 112.).clamp(100., 516.)))
            .overflow_y_scroll();
        for (kind, name) in KINDS {
            let enabled = self.layout.organizer.widgets[kind] == true;
            let wide = placement::wide(&self.layout.organizer.widgets, kind);
            let mut sizes = div()
                .flex()
                .gap(px(2.))
                .p(px(2.))
                .rounded(px(9.))
                .bg(theme::wash_strong());
            for (value, title) in [(false, "小号"), (true, "中号")] {
                sizes = sizes.child(
                    div()
                        .id((kind, value as usize))
                        .px(px(8.))
                        .h(px(24.))
                        .flex()
                        .items_center()
                        .cursor_pointer()
                        .rounded(px(7.))
                        .text_size(px(12.))
                        .when(wide == value, |d| {
                            d.bg(if theme::is_dark() {
                                rgba(0xffffff33)
                            } else {
                                rgba(0xffffffed)
                            })
                        })
                        .on_click(
                            cx.listener(move |d, _, _, cx| d.set_widget_width(kind, value, cx)),
                        )
                        .child(title),
                );
            }
            let thumb = div()
                .id(kind)
                .relative()
                .size(px(SIDE))
                .flex_none()
                .rounded(px(RADIUS))
                .shadow_sm()
                .child(self.widget_content(kind, false, true, cx))
                .child(
                    div()
                        .id(("widget-thumb", 0usize))
                        .absolute()
                        .inset_0()
                        .occlude()
                        .cursor_pointer()
                        .on_click(cx.listener(move |d, _, _, cx| d.toggle_widget(kind, cx))),
                );
            let toggle = div()
                .id((kind, 2usize))
                .h(px(28.))
                .px(px(10.))
                .rounded_full()
                .cursor_pointer()
                .flex()
                .items_center()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .when(enabled, |v| v.bg(theme::wash_strong()))
                .when(!enabled, |v| {
                    v.bg(theme::signal()).text_color(rgb(0xffffff))
                })
                .hover(|s| s.opacity(0.78))
                .on_click(cx.listener(move |d, _, _, cx| d.toggle_widget(kind, cx)))
                .child(if enabled { "移除" } else { "添加" });
            previews = previews.child(
                div()
                    .w(px(SIDE))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(9.))
                    .items_center()
                    .child(thumb)
                    .child(div().font_weight(FontWeight::SEMIBOLD).child(name))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .justify_between()
                            .items_center()
                            .child(sizes)
                            .child(toggle),
                    ),
            );
        }
        glass::popover()
            .absolute()
            .occlude()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(18.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(21.))
                            .font_weight(FontWeight::BOLD)
                            .child("小组件"),
                    )
                    .child(cmd("完成", A::Panel(Panel::Home), cx)),
            )
            .child(previews)
            .map(|d| {
                let t = motion::enter("widget-gallery", 230, w, cx);
                let k = motion::curve(t, 0.2, 0.85, 0.28, 1.);
                d.opacity(k).top(px(top + 18. * (1. - k)))
            })
            .into_any_element()
    }
    pub fn widget_cards(&self, board: Div, cx: &Context<Self>) -> Div {
        let frames = placement::frames(&self.layout);
        let Some((_, last)) = frames.last() else {
            return board;
        };
        let height = last[1] + SIDE;
        let available = (self.widget_screen()[1] - placement::TOP - placement::GAP).max(SIDE);
        let mut grid = div().relative().w(px(WIDE)).h(px(height)).flex_none();
        for (kind, rect) in frames {
            if (self.preview || self.widgets.transition.is_some_and(|m| m.presented))
                && matches!(
                    (kind, self.panel),
                    ("weather", Panel::City) | ("calendar", Panel::Calendar)
                )
            {
                continue;
            }
            let wide = rect[2] > SIDE;
            let card = div()
                .id(SharedString::from(format!("widget:{kind}")))
                .absolute()
                .left(px(rect[0]))
                .top(px(rect[1]))
                .w(px(rect[2]))
                .h(px(rect[3]))
                .rounded(px(RADIUS))
                .shadow_sm()
                .occlude()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|_, _, _, cx| cx.stop_propagation()),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        d.widget_menu(kind, e.position, cx);
                    }),
                )
                .on_click(cx.listener(move |d, e: &ClickEvent, w, cx| {
                    if let ClickEvent::Mouse(m) = e
                        && (m.up.position.x - m.down.position.x).abs()
                            + (m.up.position.y - m.down.position.y).abs()
                            > px(4.)
                    {
                        return;
                    }
                    let action = match kind {
                        "weather" => A::Panel(Panel::City),
                        "calendar" => A::Panel(Panel::Calendar),
                        "tasks" => A::Panel(Panel::Task),
                        _ => return,
                    };
                    d.dispatch(action, w, cx)
                }))
                .child(self.widget_content(kind, wide, false, cx));
            grid = grid.child(card);
        }
        let column = div()
            .absolute()
            .left(px(placement::EDGE))
            .top(px(placement::TOP))
            .w(px(WIDE))
            .h(px(height.min(available)));
        if height > available {
            board.child(
                column
                    .id("left-widgets")
                    .track_scroll(&self.widgets.scroll)
                    .overflow_y_scroll()
                    .child(grid),
            )
        } else {
            board.child(column.child(grid))
        }
    }
}
pub fn new_task(data: &mut Value, text: &str) -> bool {
    let text = text.trim();
    if text.is_empty() || text.chars().count() > 240 {
        return false;
    }
    if !data["items"].is_array() {
        data["items"] = json!([])
    }
    data["items"]
        .as_array_mut()
        .unwrap()
        .push(json!({"text":text,"done":false}));
    true
}

#[cfg(test)]
mod tests {
    use super::new_task;
    use serde_json::json;

    #[test]
    fn reminder_input_appends_one_unfinished_item_and_preserves_existing_data() {
        let mut data = json!({"items":[{"text":"旧任务","done":true}],"city":"金华"});
        assert!(!new_task(&mut data, "    "));
        assert!(!new_task(&mut data, &"字".repeat(241)));
        assert!(new_task(&mut data, "  整理材料  "));
        assert_eq!(
            data,
            json!({"items":[{"text":"旧任务","done":true},{"text":"整理材料","done":false}],"city":"金华"})
        );
    }
}
