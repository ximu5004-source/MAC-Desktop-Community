//! Stable IDs keep the layout independent of translated titles.
use super::*;
use commands::Act;
use desktop_kit::components::Button;

#[derive(Clone, Copy)]
pub(super) struct Part {
    pub id: &'static str,
    pub title: &'static str,
    pub icon: Icon,
    pub act: Option<Act>,
}
macro_rules! part {
    ($id:literal,$title:literal,$sym:ident,$act:ident) => {
        Part {
            id: $id,
            title: $title,
            icon: Icon::$sym,
            act: Some(Act::$act),
        }
    };
    ($id:literal,$title:literal,$sym:ident) => {
        Part {
            id: $id,
            title: $title,
            icon: Icon::$sym,
            act: None,
        }
    };
}
const TOOLS: &[Part] = &[
    part!("new-folder", "新建文件夹", FolderPlus, NewFolder),
    part!("jobs", "文件操作", Tray, Progress),
    part!("split", "拆分窗口", Split, Split),
    part!("preview", "预览栏", Inspector, Inspector),
    part!("refresh-main", "刷新", Refresh, Refresh),
    part!("commands", "搜索命令", Search, Commands),
    part!("archive", "压缩", Package, Archive),
    part!("connect", "连接服务器", Network, Connect),
    part!("collect", "添加到暂存架", Stack, Stage),
    part!("space", "保存工作区", Book, SaveSpace),
    part!("properties", "显示简介", Info, Info),
    part!("favorite", "添加到个人收藏", Star, Favorite),
    part!("show", "显示隐藏文件", Eye, ShowHidden),
    part!("pref", "设置", Settings, Settings),
];
const PANELS: &[Part] = &[
    part!("places", "常用位置", Home),
    part!("tabs", "标签页", Window),
    part!("favorites", "个人收藏", Star),
    part!("devices", "磁盘与回收站", Drive),
    part!("servers", "服务器", Network),
    part!("workspaces", "工作区", Stack),
    part!("tags", "标签", Tag),
];
const CONTEXT: &[Part] = &[
    part!("open", "打开", Folder, Open),
    part!("app", "打开方式", External, OpenWith),
    part!("tab", "新标签页", Window, OpenTab),
    part!("split", "分屏", Split, OpenSplit),
    part!("get", "简介", Info, Info),
    part!("quick", "快速查看", Eye, Preview),
    part!("cut", "剪切", Cut, Cut),
    part!("copy", "复制", Copy, Copy),
    part!("paste", "粘贴", Paste, Paste),
    part!("duplicate", "制作副本", Copy, Duplicate),
    part!("rename", "重命名", Edit, Rename),
    part!("archive", "压缩", Package, Archive),
    part!("extract", "解压缩", Package, Extract),
    part!("shelf", "暂存架", Stack, Stage),
    part!("fav", "收藏", Star, Favorite),
    part!("copy-path", "复制路径", Link, CopyPath),
    part!("shortcut", "快捷方式", External, Shortcut),
    part!("properties", "Windows 属性", Info, Properties),
    part!("native", "更多系统操作", More, Native),
    part!("bin", "移到回收站", Trash, Trash),
];
pub(super) fn available(n: usize) -> &'static [Part] {
    match n {
        0 => TOOLS,
        1 => PANELS,
        _ => CONTEXT,
    }
}
pub(super) fn chosen(p: &Settings, n: usize) -> Vec<Part> {
    let items = available(n);
    let Some(order) = &p.parts[n] else {
        return items
            .iter()
            .copied()
            .take(if n == 0 { 4 } else { items.len() })
            .collect();
    };
    let mut shown = HashSet::new();
    order
        .iter()
        .filter(|id| shown.insert(id.as_str()))
        .filter_map(|id| items.iter().find(|part| part.id == id))
        .copied()
        .collect()
}
fn edit(p: &mut Settings, n: usize, id: &str, slot: Option<usize>) {
    if !available(n).iter().any(|item| item.id == id) {
        return;
    }
    let mut order = chosen(p, n)
        .iter()
        .filter(|part| part.id != id)
        .map(|part| part.id.to_owned())
        .collect::<Vec<_>>();
    if let Some(index) = slot {
        order.insert(index.min(order.len()), id.into())
    }
    p.parts[n] = Some(order)
}
#[derive(Clone, Copy)]
struct Badge {
    area: usize,
    part: Part,
}
impl Render for Badge {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .w(px(182.))
            .h(px(37.))
            .gap(px(9.))
            .px(px(10.))
            .rounded(px(11.))
            .bg(layer())
            .border_1()
            .border_color(t::signal_line())
            .shadow_lg()
            .child(mark(self.part.icon, 16., t::signal()))
            .child(label(self.part.title))
    }
}
impl Browser {
    fn move_part(&mut self, badge: Badge, to: Option<usize>, cx: &mut Cx) {
        if badge.area != self.custom_area {
            return;
        }
        edit(&mut self.prefs, badge.area, badge.part.id, to);
        self.save(cx)
    }
    pub(super) fn customize(&self, cx: &mut Cx) -> Div {
        let n = self.custom_area;
        let mut tabs = row().gap(px(5.)).h(px(40.)).flex_none();
        for (index, title) in ["工具栏", "侧边栏", "右键菜单"].into_iter().enumerate() {
            tabs = tabs.child(
                row()
                    .id(("layout-tabs", index))
                    .h(px(29.))
                    .justify_center()
                    .px(px(11.))
                    .rounded_full()
                    .bg(if index == n { t::signal() } else { t::wash() })
                    .text_color(if index == n {
                        t::on_signal()
                    } else {
                        t::text()
                    })
                    .cursor_pointer()
                    .child(label(title))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.custom_area = index;
                        cx.notify()
                    })),
            )
        }
        tabs = tabs
            .child(space())
            .child(Button::new("reset-parts", "恢复默认").on_click(cx.listener(
                move |s, _, _, cx| {
                    s.prefs.parts[n] = None;
                    s.save(cx)
                },
            )));
        let shown = chosen(&self.prefs, n);
        let mut column_rows = column()
            .gap(px(3.))
            .flex_none()
            .child(tabs)
            .child(quiet(match n {
                0 => "拖动按钮调整顺序。窗口放不下时，从右端开始折叠。",
                1 => "拖动分区调整顺序。没有内容的分区会自动隐藏。",
                _ => "文件和空白处菜单共用顺序。仅在适用时显示对应命令。",
            }))
            .child(section("已显示"));
        for (i, &part) in shown.iter().enumerate() {
            let badge = Badge { part, area: n };
            let mut item = row()
                .id(("part", i))
                .flex_none()
                .w_full()
                .h(px(39.))
                .px(px(8.))
                .gap(px(8.))
                .bg(t::wash())
                .rounded(px(9.))
                .cursor_grab()
                .on_drag(badge, |v, _, _, cx| cx.new(|_| *v))
                .drag_over::<Badge>(|d, _, _, _| {
                    d.bg(t::signal_wash())
                        .border_1()
                        .border_color(t::signal_line())
                })
                .on_drop(cx.listener(move |s, b: &Badge, _, cx| s.move_part(*b, Some(i), cx)))
                .child(mark(Icon::Menu, 14., t::text_disabled()))
                .child(mark(part.icon, 16., t::signal()))
                .child(label(part.title).flex_1());
            if i > 0 {
                item = item.child(
                    action(("earlier", i), "向前移动", Icon::ArrowUp, false).on_click(
                        cx.listener(move |s, _, _, cx| s.move_part(badge, Some(i - 1), cx)),
                    ),
                )
            }
            if i + 1 < shown.len() {
                item = item.child(
                    action(("later", i), "向后移动", Icon::ChevronDown, false).on_click(
                        cx.listener(move |s, _, _, cx| s.move_part(badge, Some(i + 1), cx)),
                    ),
                )
            }
            column_rows = column_rows.child(
                item.child(
                    action(("hide", i), "隐藏", Icon::Close, false)
                        .on_click(cx.listener(move |s, _, _, cx| s.move_part(badge, None, cx))),
                ),
            )
        }
        if shown.is_empty() {
            column_rows = column_rows.child(quiet("从下方添加项目，或恢复默认布局。"))
        }
        column_rows = column_rows.child(
            row()
                .id("hide-area")
                .h(px(41.))
                .flex_none()
                .rounded(px(9.))
                .justify_center()
                .gap(px(6.))
                .child(mark(Icon::Tray, 15., t::text_muted()))
                .child(quiet("拖到这里隐藏"))
                .drag_over::<Badge>(|d, _, _, _| d.bg(t::signal_wash()))
                .on_drop(cx.listener(|s, b: &Badge, _, cx| s.move_part(*b, None, cx))),
        );
        let mut hidden = row().flex_wrap().gap(px(6.)).w_full();
        for (i, &part) in available(n)
            .iter()
            .enumerate()
            .filter(|(_, p)| !shown.iter().any(|it| it.id == p.id))
        {
            let badge = Badge { area: n, part };
            hidden = hidden.child(
                row()
                    .id(("add-part", i))
                    .gap(px(7.))
                    .rounded_full()
                    .h(px(31.))
                    .px(px(11.))
                    .bg(t::wash())
                    .hover(|d| d.bg(t::signal_wash()))
                    .cursor_pointer()
                    .on_drag(badge, |v, _, _, cx| cx.new(|_| *v))
                    .child(mark(part.icon, 15., t::signal()))
                    .child(label(part.title))
                    .child(mark(Icon::Plus, 12., t::text_muted()))
                    .on_click(
                        cx.listener(move |s, _, _, cx| s.move_part(badge, Some(usize::MAX), cx)),
                    ),
            )
        }
        column_rows.child(hidden)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn layout_filters_duplicates_and_keeps_the_other_groups() {
        let mut p = Settings::default();
        p.parts[0] = Some(vec!["oops".into(), "jobs".into(), "jobs".into()]);
        assert_eq!(chosen(&p, 0).len(), 1);
        edit(&mut p, 0, "new-folder", Some(0));
        assert_eq!(chosen(&p, 0)[0].id, "new-folder");
        edit(&mut p, 0, "new-folder", Some(1));
        assert_eq!(chosen(&p, 0)[1].id, "new-folder");
        edit(&mut p, 0, "jobs", None);
        assert_eq!(chosen(&p, 0).len(), 1);
        assert_eq!(chosen(&p, 1).len(), PANELS.len());
    }
}
