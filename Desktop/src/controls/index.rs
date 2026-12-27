use super::*;
use std::{collections::HashMap, sync::OnceLock};
const LIMIT: usize = 28;

#[cfg(test)]
thread_local! {
    pub(crate) static SYSTEM_POINT: Cell<Option<(&'static str, Point<Pixels>)>> = const { Cell::new(None) };
}
#[derive(Default)]
pub struct Browser {
    category: Option<&'static str>,
    filter: u8,
    page: usize,
    pub revision: usize,
    changing: bool,
    reading: bool,
    flags: Option<HashMap<&'static str, bool>>,
}
impl Browser {
    pub fn reset(&mut self) {
        self.category = None;
        self.page = 0;
        self.filter = 0;
        self.revision = self.revision.wrapping_add(1);
    }
    #[cfg(all(test, feature = "visual-tests"))]
    pub(crate) fn loaded_flags(&self) -> Option<usize> {
        self.flags.as_ref().map(HashMap::len)
    }
    #[cfg(test)]
    pub(crate) fn displayed_flag(&self, name: &str) -> Option<bool> {
        if self.changing || self.reading {
            return None;
        }
        self.flags.as_ref()?.get(name).copied()
    }

    pub(super) fn location(&self) -> (Option<&'static str>, u8, usize) {
        (self.category, self.filter, self.page)
    }
    pub(super) fn update(&mut self, category: Option<&'static str>, filter: u8, page: usize) {
        self.category = category;
        self.filter = filter;
        self.page = page;
        self.revision = self.revision.wrapping_add(1);
    }
}
struct Item {
    category: &'static str,
    topic: &'static str,
    name: &'static str,
    id: &'static str,
    route: &'static str,
    action: &'static str,
    search: String,
}
fn items() -> &'static [Item] {
    static ITEMS: OnceLock<Vec<Item>> = OnceLock::new();
    ITEMS.get_or_init(|| {
        include_str!("../settings_index.tsv")
            .lines()
            .map(|line| {
                let mut columns = line.split('\t');
                let [category, topic, name, id, words, route, action] =
                    std::array::from_fn(|_| columns.next().expect("设置索引缺少字段"));
                Item {
                    category,
                    topic,
                    name,
                    id,
                    route,
                    action,
                    search: format!("{category} {topic} {name} {words} {id} {route}")
                        .to_lowercase(),
                }
            })
            .collect()
    })
}
fn read_flags() -> HashMap<&'static str, bool> {
    let mut flags = HashMap::new();
    for id in items()
        .iter()
        .filter_map(|e| e.action.strip_prefix("switch."))
    {
        if !flags.contains_key(id)
            && let Ok(value) = preferences::access(id, None)
        {
            flags.insert(id, value);
        }
    }
    flags
}
fn set_flag(id: &str, expected: bool) -> Result<bool, String> {
    edit_flag(expected, |new| {
        preferences::access(id, new).map_err(|e| e.to_string())
    })
}
fn edit_flag(
    expected: bool,
    mut access: impl FnMut(Option<bool>) -> Result<bool, String>,
) -> Result<bool, String> {
    let current = access(None)?;
    if current != expected {
        return Err("设置已在其他窗口更改，请确认当前状态后重试".into());
    }
    access(Some(!current))?;
    access(None)
}
fn direct_page(name: &str) -> Option<Page> {
    Some(match name {
        "general" => General,
        "display" => Display,
        "sound" => Sound,
        "input" => Input,
        "power" => Power,
        "storage" => Storage,
        "network" => Network,
        "local.focus" => Page::Focus,
        "local.bar" => Page::MenuBar,
        "local.dock" => DeskPage,
        "local.album" => Page::Backdrop,
        "local.look" => Page::Appearance,
        "local.access" => Page::Accessibility,
        _ => return None,
    })
}
impl Item {
    fn status(&self) -> u8 {
        if self.action.starts_with("switch.") {
            4
        } else if self.action != "-" {
            1
        } else if self.route != "-" {
            2
        } else {
            3
        }
    }
    fn matches(&self, keys: &[&str]) -> bool {
        keys.iter().all(|word| self.search.contains(word))
    }
    fn title(&self) -> &'static str {
        match self.action {
            "switch.swap" => "使用右键作为鼠标主按钮",
            "switch.trails" => "显示鼠标指针轨迹",
            "switch.docs" => "显示最近打开的项目",
            "switch.auto" => "为所有媒体和设备使用自动播放",
            "switch.saver" => "启用屏幕保护程序",
            "switch.game" => "启用游戏模式",
            "switch.arrange" => "自动贴靠窗口",
            _ => self.name,
        }
    }
}
pub fn has_match(q: &str) -> bool {
    let input = q.to_lowercase();
    let words = input.split_whitespace().collect::<Vec<_>>();
    detail::ENTRIES
        .iter()
        .any(|e| catalog::matches_query(e.1, q))
        || items().iter().any(|entry| entry.matches(&words))
}
fn change(
    d: &mut Desktop,
    cx: &mut Context<Desktop>,
    cat: Option<&'static str>,
    filter: u8,
    page: usize,
) {
    if d.browser.category != cat {
        d.remember_settings(cx);
    }
    d.browser.update(cat, filter, page);
    cx.notify()
}
impl Desktop {
    // Reading registry and SPI values during scrolling used to block the
    // settings window and sibling surfaces on the same foreground thread.
    pub(crate) fn refresh_catalog(&mut self, cx: &mut Context<Self>) {
        if self.browser.reading || self.browser.changing {
            return;
        }
        self.browser.reading = true;
        cx.spawn(async move |weak, cx| {
            let flags = cx.background_spawn(async { read_flags() }).await;
            let _ = weak.update(cx, |d, cx| {
                d.browser.flags = Some(flags);
                d.browser.reading = false;
                if d.shows_system_switches(cx) {
                    cx.emit(crate::Redraw::Settings)
                }
            });
        })
        .detach();
    }
    pub(crate) fn shows_system_switches(&self, cx: &App) -> bool {
        matches!(
            self.visible_settings_page(cx),
            Some(Page::General | Page::Accessibility | Page::Input | Page::Index)
        )
    }

    pub(super) fn system_row(
        &self,
        id: &'static str,
        title: &'static str,
        cx: &Context<Self>,
    ) -> Div {
        let view = row(title, self.flag_control(id, id, title, cx));
        #[cfg(test)]
        let view = view.on_children_prepainted(move |boxes, _, _| {
            if matches!(id, "speedup" | "arrange" | "motion") {
                SYSTEM_POINT.set(boxes.last().map(|b| (id, b.center())));
            }
        });
        view
    }

    fn flag_control(
        &self,
        control: &'static str,
        id: &'static str,
        title: &'static str,
        cx: &Context<Self>,
    ) -> AnyElement {
        if let Some(value) = self
            .browser
            .flags
            .as_ref()
            .and_then(|flags| flags.get(id))
            .copied()
        {
            let weak = cx.weak_entity();
            Switch::new(control, value)
                .label(title)
                .disabled(self.browser.changing || self.browser.reading)
                .key_stop()
                .on_toggle(move |_, _, cx| {
                    let _ = weak.update(cx, |d, cx| {
                        if d.browser.changing || d.browser.reading {
                            return;
                        }
                        d.browser.changing = true;
                        cx.spawn(async move |weak, cx| {
                            let result = cx
                                .background_spawn(async move { set_flag(id, value) })
                                .await;
                            let _ = weak.update(cx, |d, cx| {
                                d.browser.changing = false;
                                match result {
                                    Ok(current) if current == value => d.report("系统未应用此更改"),
                                    Ok(_) => {
                                        if id == "appdark" && super::sync_appearance(d.layout.dark)
                                        {
                                            cx.refresh_windows();
                                        }
                                        if let Some(flags) = &mut d.browser.flags {
                                            flags.insert(id, !value);
                                        }
                                    }
                                    Err(e) => d.report(format!("无法应用设置 · {e}")),
                                }
                                d.refresh_catalog(cx);
                                cx.emit(crate::Redraw::Settings)
                            });
                        })
                        .detach();
                        cx.emit(crate::Redraw::Settings)
                    });
                })
                .into_any_element()
        } else {
            sub(if self.browser.flags.is_none() {
                "读取中…"
            } else {
                "此设备不可用"
            })
            .into_any_element()
        }
    }
    fn index_row(&self, entry: &'static Item, cx: &Context<Self>) -> Div {
        let mut note = entry.topic.to_owned();
        let action = if let Some(pane) = entry
            .action
            .strip_prefix("pane.")
            .and_then(detail::Pane::target)
        {
            Button::new(entry.id, format!("前往{}", pane.title()))
                .on_click(cx.listener(move |d, _, _, cx| d.open_index_pane(pane, entry.route, cx)))
                .into_any_element()
        } else if let Some(page) = direct_page(entry.action) {
            let local = entry.action.starts_with("local.");
            let button = Button::new(entry.id, format!("前往{}", page.name()))
                .on_click(cx.listener(move |d, _, _, cx| d.select_page(page, cx)));
            if local {
                note.push_str("  ·  可单独调整 MAC Desktop");
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(6.))
                    .child(button)
                    .child(
                        Button::new(
                            SharedString::from(format!("system-{}", entry.id)),
                            if super::detail::Pane::target(entry.route).is_some() {
                                "系统选项"
                            } else {
                                "Windows ↗"
                            },
                        )
                        .on_click(cx.listener(move |d, _, w, cx| {
                            if let Some(pane) = super::detail::Pane::target(entry.route) {
                                d.open_index_pane(pane, entry.route, cx)
                            } else {
                                d.dispatch(Action::Open(entry.route.into()), w, cx)
                            }
                        })),
                    )
                    .into_any_element()
            } else {
                button.into_any_element()
            }
        } else if let Some(id) = entry.action.strip_prefix("switch.") {
            self.flag_control(entry.id, id, entry.title(), cx)
        } else if entry.route != "-" {
            note.push_str("  ·  由 Windows 管理");
            Button::new(entry.id, "在 Windows 中打开 ↗")
                .on_click(cx.listener(move |d, _, w, cx| {
                    d.dispatch(Action::Open(entry.route.into()), w, cx)
                }))
                .into_any_element()
        } else {
            note.push_str("  ·  暂无独立入口");
            sub("待接入").into_any_element()
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(10.))
            .px(px(15.))
            .py(px(10.))
            .relative()
            .child(row_separator())
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .flex()
                    .flex_col()
                    .gap(px(3.))
                    .child(entry.title())
                    .child(sub(note)),
            )
            .child(action)
    }
    pub(super) fn browse_index(
        &self,
        mut body: Stateful<Div>,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        let input = self.settings_input.read(cx).text().trim().to_lowercase();
        let keys = input.split_whitespace().collect::<Vec<_>>();
        let cat = self.browser.category;
        let filter = self.browser.filter;
        let raw = items()
            .iter()
            .filter(|i| cat.is_none_or(|c| i.category == c) && i.matches(&keys))
            .collect::<Vec<_>>();
        let pages = detail::ENTRIES
            .iter()
            .filter(|e| cat.is_none() && !keys.is_empty() && catalog::matches_query(e.1, &input))
            .filter(|e| {
                !raw.iter()
                    .any(|r| r.action.strip_prefix("pane.") == Some(e.2))
            })
            .map(|e| e.0)
            .collect::<Vec<_>>();
        let mut tabs = div().flex().flex_wrap().gap(px(6.));
        for (idx, title) in ["全部", "应用内页面", "Windows 管理", "待接入", "直接开关"]
            .into_iter()
            .enumerate()
        {
            let f = idx as u8;
            let count = raw.iter().filter(|i| f == 0 || i.status() == f).count()
                + if f <= 1 { pages.len() } else { 0 };
            tabs = tabs.child(
                Button::new(("catalog-filter", idx), format!("{title}  {count}"))
                    .variant(if f == filter {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Standard
                    })
                    .on_click(cx.listener(move |d, _, _, cx| change(d, cx, cat, f, 0))),
            );
        }
        if let Some(name) = cat {
            body =
                body.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(12.))
                        .child(Button::new("index-back", "‹ 所有类别").on_click(
                            cx.listener(move |d, _, _, cx| change(d, cx, None, filter, 0)),
                        ))
                        .child(visual::category_icon(name))
                        .child(heading(name)),
                );
        }
        body = body.child(tabs);
        let has_direct = !pages.is_empty() && filter <= 1;
        if has_direct {
            body = body.child(section("设置页面")).child(
                settings_group().children(pages.into_iter().map(|p| detail::navigation(p, cx))),
            );
        }
        let mut list = raw
            .into_iter()
            .filter(|i| filter == 0 || filter == i.status())
            .collect::<Vec<_>>();
        if list.is_empty() && has_direct {
            return body;
        }
        if list.is_empty() {
            return body.child(visual::empty_state(
                Icon::Search,
                "没有符合当前条件的设置。",
            ));
        }
        if cat.is_none() && keys.is_empty() && filter == 0 {
            let mut groups = settings_group();
            for (i, entries) in list.chunk_by(|a, b| a.category == b.category).enumerate() {
                let category = entries[0].category;
                let count = entries.len();
                let summary = entries
                    .chunk_by(|a, b| a.topic == b.topic)
                    .take(4)
                    .map(|e| e[0].topic)
                    .collect::<Vec<_>>()
                    .join("、");
                groups = groups.child(
                    div()
                        .id(("settings-category", i))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .px(px(13.))
                        .py(px(10.))
                        .cursor_pointer()
                        .relative()
                        .child(row_separator())
                        .rounded(px(glass::CARD_RADIUS - 1.))
                        .hover(|d| d.bg(theme::wash()))
                        .on_click(
                            cx.listener(move |d, _, _, cx| change(d, cx, Some(category), 0, 0)),
                        )
                        .child(visual::category_icon(category))
                        .child(
                            div()
                                .min_w_0()
                                .flex_1()
                                .flex()
                                .flex_col()
                                .gap(px(3.))
                                .child(category)
                                .child(sub(summary).truncate()),
                        )
                        .child(
                            sub(format!("{count} 项"))
                                .rounded_full()
                                .px(px(9.))
                                .py(px(3.))
                                .bg(theme::wash()),
                        )
                        .child(glyph(Icon::ChevronRight, 14., theme::text_muted())),
                );
            }
            return body.child(groups);
        }
        if !keys.is_empty() {
            list.sort_by_cached_key(|i| {
                let label = i.name.to_lowercase();
                (label != input, !label.contains(&input), i.status())
            })
        }
        let total = list.len().div_ceil(LIMIT);
        let page = self.browser.page.min(total - 1);
        let pager = |prefix: &'static str| {
            let mut nav = div()
                .flex()
                .flex_none()
                .gap(px(9.))
                .justify_center()
                .items_center();
            if page > 0 {
                nav = nav.child(Button::new((prefix, 0usize), "上一页").on_click(
                    cx.listener(move |d, _, _, cx| change(d, cx, cat, filter, page - 1)),
                ));
            }
            nav = nav.child(sub(format!("第 {} 页，共 {total} 页", page + 1)));
            if page + 1 < total {
                nav = nav.child(Button::new((prefix, 1usize), "下一页").on_click(
                    cx.listener(move |d, _, _, cx| change(d, cx, cat, filter, page + 1)),
                ));
            }
            nav
        };
        if total > 1 {
            body = body.child(pager("index-top"));
        }
        let mut rows = settings_group();
        for item in list.into_iter().skip(page * LIMIT).take(LIMIT) {
            rows = rows.child(self.index_row(item, cx));
        }
        body = body.child(rows);
        if total > 1 {
            body = body.child(pager("index-bottom"));
        }
        body
    }
}
#[cfg(test)]
mod tests {
    use super::{direct_page, has_match, items};
    #[test]
    fn unchanged_snapshot_guard_keeps_external_changes() {
        let mut writes = 0;
        let mut current = false;
        let mut fixture = |value: Option<bool>| {
            if let Some(v) = value {
                current = v;
                writes += 1;
            }
            Ok(current)
        };
        assert_eq!(
            super::edit_flag(true, &mut fixture),
            Err("设置已在其他窗口更改，请确认当前状态后重试".into())
        );
        assert_eq!(super::edit_flag(false, &mut fixture), Ok(true));
        assert_eq!(writes, 1);
    }
    #[test]
    fn catalog_records_have_unique_ids_and_known_targets() {
        let mut ids = std::collections::HashSet::new();
        let mut native = 0;
        for item in items() {
            assert!(ids.insert(item.id) && !item.name.is_empty());
            assert!(
                item.route == "-"
                    || item.route.starts_with("ms-settings:")
                    || item.route.starts_with("shell:::{")
                    || item.route.ends_with(".cpl")
                    || item.route.ends_with(".exe")
            );
            if let Some(id) = item.action.strip_prefix("switch.") {
                assert!(crate::preferences::access(id, None).is_ok(), "{id}");
            } else {
                assert!(
                    item.action == "-"
                        || direct_page(item.action).is_some()
                        || item
                            .action
                            .strip_prefix("pane.")
                            .and_then(super::detail::Pane::target)
                            .is_some()
                );
            }
            if item.action == "pane.ms-settings:privacy" && item.route != "ms-settings:privacy" {
                assert!(
                    crate::settings_data::permission_name(item.route).is_some(),
                    "{}",
                    item.route
                );
            }
            if item.action.starts_with("local.") {
                assert_ne!(item.route, "-");
            }
            if matches!(item.status(), 1 | 4) {
                native += 1;
            }
        }
        assert_eq!(ids.len(), 1107);
        assert_eq!(native, 279);
        assert_eq!(items().iter().filter(|e| e.status() == 4).count(), 49);
        assert!(has_match("蓝牙"));
        assert!(has_match("更新历史记录"));
        assert!(has_match("sticky keys"));
    }
}
