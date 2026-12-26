use super::*;
use commands::{Act, keys};
#[derive(Clone)]
struct OptionRow {
    title: String,
    sym: Option<Icon>,
    act: Option<Act>,
    menu: Option<MenuKind>,
    check: bool,
    destructive: bool,
}
#[derive(Default)]
struct List(Vec<OptionRow>);
impl List {
    fn act(&mut self, title: impl Into<String>, sym: Icon, do_it: Act) {
        let destructive = matches!(do_it, Act::Trash);
        self.0.push(OptionRow {
            title: title.into(),
            sym: Some(sym),
            act: Some(do_it),
            menu: None,
            check: false,
            destructive,
        });
    }
    fn check(&mut self, title: impl Into<String>, yes: bool, do_it: Act) {
        self.0.push(OptionRow {
            title: title.into(),
            sym: None,
            act: Some(do_it),
            menu: None,
            check: yes,
            destructive: false,
        });
    }
    fn sub(&mut self, title: impl Into<String>, sym: Icon, menu: MenuKind) {
        self.0.push(OptionRow {
            title: title.into(),
            sym: Some(sym),
            act: None,
            menu: Some(menu),
            check: false,
            destructive: false,
        });
    }
    fn rule(&mut self) {
        if !self.0.is_empty() {
            self.0.push(OptionRow {
                title: String::new(),
                sym: None,
                act: None,
                menu: None,
                check: false,
                destructive: false,
            })
        }
    }
}
impl Browser {
    pub(super) fn menu(
        &mut self,
        kind: MenuKind,
        position: Point<Pixels>,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        self.drag = None;
        w.focus(&self.focus, cx);
        let mut list = self.options(kind);
        list.retain(|it| it.act.is_some() || it.menu.is_some());
        if list.is_empty() {
            self.popup = None;
            return;
        }
        self.popup = Some(Menu {
            files: None,
            kind,
            at: position,
            selection: usize::MAX,
        });
        self.panel_scroll = Default::default();
        cx.notify();
    }
    fn options(&self, kind: MenuKind) -> Vec<OptionRow> {
        let p = self.pane();
        let t = &p.table;
        let place = p.place();
        let mut list = List::default();
        let n = t.chosen.len();
        let focus = t.focused();
        let chosen = focus.map(|i| &i.item);
        match kind {
            MenuKind::Files
                if matches!(place, Place::Computer)
                    && focus.is_some_and(|e| e.member.is_some()) =>
            {
                list.act("打开", Icon::Drive, Act::Open);
                list.act("在新标签页中打开", Icon::Plus, Act::OpenTab)
            }
            MenuKind::Files | MenuKind::Background if matches!(place, Place::Remote { .. }) => {
                if n > 0 {
                    list.act("打开", Icon::Folder, Act::Open);
                    list.act("下载所选…", Icon::Download, Act::Download);
                    list.act("显示简介", Icon::Info, Act::Info);
                    list.rule();
                }
                list.act("上传文件…", Icon::Upload, Act::Upload);
                list.act("新建文件夹", Icon::FolderPlus, Act::NewFolder);
                list.act("刷新", Icon::Refresh, Act::Refresh);
                list.act("断开连接", Icon::Stop, Act::Disconnect);
            }
            MenuKind::Files if *place == Place::Recycle => {
                list.act("还原", Icon::Undo, Act::Restore);
                list.act("显示简介", Icon::Info, Act::Info);
            }
            MenuKind::Files | MenuKind::Background if matches!(place, Place::Archive { .. }) => {
                if chosen.is_some_and(|i| i.is_folder()) {
                    list.act("进入文件夹", Icon::Folder, Act::Open)
                }
                list.act(
                    if n > 0 {
                        "解压所选项目"
                    } else {
                        "解压全部"
                    },
                    Icon::Package,
                    Act::Extract,
                );
                if n > 0 {
                    list.act("复制副本", Icon::Copy, Act::Copy)
                }
                if let Place::Archive { file, .. } = place {
                    if archives::editable(file) {
                        list.act("添加文件到此处…", Icon::Plus, Act::ZipAdd);
                        list.act("粘贴副本", Icon::Paste, Act::Paste);
                        list.act("新建文件夹", Icon::FolderPlus, Act::NewFolder);
                        list.act("新建文件", Icon::Plus, Act::NewFile);
                        if n == 1 {
                            list.act("重命名…", Icon::Edit, Act::Rename)
                        }
                        if n > 0 {
                            list.act("从 ZIP 中移除…", Icon::Trash, Act::Trash)
                        }
                    }
                    if archives::can_unlock(file) {
                        list.act("输入密码…", Icon::Lock, Act::ArchiveUnlock)
                    }
                }
                if n == 1 {
                    list.act("快速查看", Icon::Inspector, Act::Preview);
                    list.act("显示简介", Icon::Info, Act::Info);
                }
                list.act("显示压缩包所在位置", Icon::ArrowUp, Act::MoveUp);
                list.sub("显示方式", Icon::ViewGrid, MenuKind::View);
            }
            MenuKind::Files => {
                let folder = chosen.is_some_and(Item::is_folder);
                list.act(
                    "打开",
                    if folder { Icon::Folder } else { Icon::External },
                    Act::Open,
                );
                if folder {
                    list.act("在新标签页中打开", Icon::Plus, Act::OpenTab);
                    list.act("在另一栏打开", Icon::Split, Act::OpenSplit);
                    list.act("在新窗口中打开", Icon::Window, Act::OpenWindow);
                } else if n == 1 {
                    list.act("打开方式…", Icon::FtApp, Act::OpenWith);
                }
                if n == 1 {
                    list.act("快速查看", Icon::Eye, Act::Preview);
                    list.act("显示简介", Icon::Info, Act::Info);
                    if !matches!(place, Place::Folder(_)) {
                        list.act("在文件夹中显示", Icon::Folder, Act::ShowFolder)
                    }
                }
                list.rule();
                list.act("复制", Icon::Copy, Act::Copy);
                list.act("剪切", Icon::Cut, Act::Cut);
                list.act(
                    if n > 1 {
                        "批量重命名…"
                    } else {
                        "重命名…"
                    },
                    Icon::Edit,
                    Act::Rename,
                );
                if place.writable().is_some() {
                    list.act("移入新文件夹…", Icon::FolderPlus, Act::Collect);
                    list.act("制作副本", Icon::Stack, Act::Duplicate)
                }
                if n == 1 && chosen.is_some_and(|p| archives::supported(&p.path)) {
                    list.act("解压到当前目录", Icon::Package, Act::Extract)
                }
                list.act("压缩…", Icon::Package, Act::Archive);
                if self.opposite().and_then(|p| p.place().writable()).is_some() {
                    list.act("复制到另一栏", Icon::Split, Act::CopyOther);
                    list.act("移到另一栏", Icon::Forward, Act::MoveOther)
                }
                if *place == Place::Shelf {
                    list.act("从暂存架移除", Icon::Tray, Act::Unstage)
                } else {
                    list.act("添加到暂存架", Icon::Tray, Act::Stage)
                }
                if n == 1 {
                    list.act("加入个人收藏", Icon::Star, Act::Favorite)
                }
                list.sub("标签", Icon::Tag, MenuKind::Tag);
                list.rule();
                list.act("复制路径", Icon::Link, Act::CopyPath);
                if n == 1 {
                    list.act("创建快捷方式", Icon::External, Act::Shortcut)
                }
                if n > 0 && n <= 64 && !place.virtual_files() {
                    list.act("查看文件占用…", Icon::Gauge, Act::Locks);
                }
                list.act("Windows 属性…", Icon::Info, Act::Properties);
                list.act("更多系统操作…", Icon::More, Act::Native);
                if *place != Place::Shelf {
                    list.rule();
                    list.act("移到回收站", Icon::Trash, Act::Trash)
                }
            }
            MenuKind::Background => {
                if place.writable().is_some() {
                    list.act("新建文件夹", Icon::FolderPlus, Act::NewFolder);
                    list.act("新建文稿", Icon::FtText, Act::NewFile);
                    list.act("粘贴", Icon::Paste, Act::Paste);
                    list.rule()
                }
                list.sub("显示方式", Icon::ViewGrid, MenuKind::View);
                list.sub("排序方式", Icon::Sort, MenuKind::Sort);
                list.sub("分组依据", Icon::Group, MenuKind::Group);
                list.act("刷新", Icon::Refresh, Act::Refresh);
                list.rule();
                if place.writable().is_some() {
                    list.act("复制路径", Icon::Link, Act::CopyPath);
                    list.act("加入个人收藏", Icon::Star, Act::Favorite);
                    list.act("更多系统操作…", Icon::More, Act::Native)
                }
                list.act("文件设置…", Icon::Settings, Act::Settings);
            }
            MenuKind::View => {
                for v in View::ALL {
                    list.check(v.label(), v == p.layout.view, Act::View(v))
                }
                list.rule();
                list.check("显示预览栏", self.prefs.preview, Act::Inspector);
                list.check("显示侧边栏", self.prefs.sidebar, Act::Sidebar);
                list.check("显示文件扩展名", self.prefs.extensions, Act::ShowExtensions);
                list.check("显示隐藏项目", self.prefs.hidden, Act::ShowHidden);
                list.sub("显示的列", Icon::Columns, MenuKind::Column(usize::MAX));
                list.act("恢复默认视图", Icon::Undo, Act::ClearView)
            }
            MenuKind::Drop(a) => {
                use gpui_windows::DropEffect::*;
                if a.copy {
                    list.act("复制到这里", Icon::Copy, Act::DropHere(Some(Copy)))
                }
                if a.move_files {
                    list.act("移动到这里", Icon::Cut, Act::DropHere(Some(Move)))
                }
                if a.link {
                    list.act("在此创建快捷方式", Icon::Link, Act::DropHere(Some(Link)))
                }
                list.rule();
                list.act("取消", Icon::Close, Act::DropHere(None))
            }
            MenuKind::Section => {
                list.act(
                    "折叠所有分组",
                    Icon::ChevronRight,
                    Act::CollapseGroups(true),
                );
                list.act(
                    "展开所有分组",
                    Icon::ChevronDown,
                    Act::CollapseGroups(false),
                );
                list.rule();
                list.sub("分组依据", Icon::Group, MenuKind::Group);
            }
            MenuKind::Column(index) => {
                if index < p.layout.columns.len() && p.layout.columns.len() > 1 {
                    if index > 0 {
                        list.act(
                            "向左移动一列",
                            Icon::ChevronLeft,
                            Act::MoveColumn(index, index - 1),
                        )
                    }
                    if index + 1 < p.layout.columns.len() {
                        list.act(
                            "向右移动一列",
                            Icon::ChevronRight,
                            Act::MoveColumn(index, index + 1),
                        )
                    }
                    list.rule()
                }
                for key in Order::ALL
                    .into_iter()
                    .skip(1)
                    .filter(|k| k.available(place))
                {
                    list.check(
                        key.name(),
                        p.layout.columns.contains(&key),
                        Act::ToggleColumn(key),
                    )
                }
            }
            MenuKind::Sort => {
                for key in Order::ALL.into_iter().filter(|k| k.available(place)) {
                    list.check(
                        key.name(),
                        p.layout.sort.iter().any(|v| v.order == key),
                        Act::Sort(key),
                    )
                }
                list.rule();
                list.check("降序", p.layout.sort[0].descending, Act::Desc);
                list.check("文件夹置顶", p.layout.folders_first, Act::FoldersFirst);
                list.sub("分组依据", Icon::Group, MenuKind::Group)
            }
            MenuKind::Group => {
                list.check("不分组", p.layout.group.is_none(), Act::Group(None));
                for key in Order::ALL.into_iter().filter(|k| k.available(place)) {
                    list.check(
                        key.name(),
                        p.layout.group == Some(key),
                        Act::Group(Some(key)),
                    )
                }
            }
            MenuKind::More => {
                list.act("连接服务器…", Icon::Network, Act::Connect);
                if place.writable().is_some() {
                    list.act("新建文件夹", Icon::FolderPlus, Act::NewFolder);
                    list.act("新建文稿", Icon::FtText, Act::NewFile)
                }
                list.act("新建标签页", Icon::Plus, Act::NewTab);
                list.act("文件操作", Icon::Tray, Act::Progress);
                if !self.ops.undo.is_empty() {
                    list.act("撤销", Icon::Undo, Act::Undo)
                }
                if !self.ops.redo.is_empty() {
                    list.act("重做", Icon::Redo, Act::Redo)
                }
                list.rule();
                list.act("前往文件夹…", Icon::Folder, Act::Path);
                list.sub("访问记录", Icon::Clock, MenuKind::History);
                list.sub("工作区", Icon::Stack, MenuKind::Spaces);
                list.sub("显示", Icon::ViewGrid, MenuKind::View);
                list.check("拆分窗口", self.tab().panes.len() == 2, Act::Split);
                if self.tab().panes.len() == 2 {
                    list.check("同步浏览", self.tab().paired, Act::Sync);
                    list.check("比较文件夹", self.tab().compare, Act::Compare)
                }
                list.sub("搜索与筛选", Icon::Filter, MenuKind::Filter);
                if !self.prefs.shelf.is_empty() {
                    list.act("清空暂存架", Icon::Tray, Act::ClearShelf)
                }
                list.rule();
                list.act("搜索命令…", Icon::Search, Act::Commands);
                list.act("键盘快捷键", Icon::Details, Act::ShortcutHelp);
                list.act("文件设置…", Icon::Settings, Act::Settings)
            }
            MenuKind::Tab(i) => {
                if let Some(tab) = self.tabs.get(i) {
                    list.act(
                        if tab.pinned {
                            "取消固定"
                        } else {
                            "固定标签页"
                        },
                        Icon::Pin,
                        Act::Pin(i),
                    );
                    list.act("重命名…", Icon::Edit, Act::SaveTab(i));
                    list.act("复制标签页", Icon::Copy, Act::DuplicateTab(i));
                    list.act("移到新窗口", Icon::Window, Act::Detach(i));
                    list.rule();
                    list.act("关闭其他标签页", Icon::Close, Act::CloseOther(i));
                    if !tab.pinned {
                        list.act("关闭标签页", Icon::Close, Act::Close(i))
                    }
                }
            }
            MenuKind::Spaces => {
                list.act("存储当前工作区…", Icon::Plus, Act::SaveSpace);
                for (index, label) in self.prefs.workspaces.keys().enumerate() {
                    list.act(label, Icon::Stack, Act::Workspace(index))
                }
            }
            MenuKind::Favorite(i) => {
                list.act("编辑名称…", Icon::Edit, Act::EditBookmark(i));
                if i > 0 {
                    list.act("上移", Icon::ArrowUp, Act::Promote(i))
                }
                if i + 1 < self.prefs.favorites.len() {
                    list.act("下移", Icon::ChevronDown, Act::Demote(i))
                }
                list.act("从收藏中移除", Icon::Close, Act::RemoveBookmark(i));
            }
            MenuKind::Tag => {
                list.act("新标签…", Icon::Tag, Act::Tag);
                for (i, (name, files)) in self.prefs.tags.iter().enumerate() {
                    list.check(
                        name,
                        t.chosen.iter().all(|p| files.contains(p)),
                        Act::ChooseTag(i),
                    )
                }
            }
            MenuKind::History => {
                list.act("个人主页", Icon::Home, Act::Home);
                list.act("桌面", Icon::KfDesktop, Act::Desktop);
                list.act("下载", Icon::Download, Act::Downloads);
                list.act("这台电脑", Icon::Drive, Act::Computer);
                list.act("最近使用", Icon::Clock, Act::Recent);
                list.act("回收站", Icon::Trash, Act::Recycle);
                if !self.prefs.recent_dirs.is_empty() {
                    list.rule()
                }
                for (i, dir) in self.prefs.recent_dirs.iter().take(12).enumerate() {
                    list.act(dir.display().to_string(), Icon::Folder, Act::LastPath(i))
                }
            }
            MenuKind::Filter => {
                list.act("在文件夹中查找", Icon::Search, Act::Search);
                list.act("筛选当前列表", Icon::Filter, Act::Filter)
            }
        }
        if matches!(kind, MenuKind::Files | MenuKind::Background)
            && self.prefs.parts[2].is_some()
            && !p.place().virtual_files()
        {
            let known = customize::available(2);
            let shown = customize::chosen(&self.prefs, 2);
            let mut customized = Vec::new();
            let mut others = Vec::new();
            for row in list.0 {
                if row.title.is_empty() {
                    continue;
                }
                if row.act.is_some() && known.iter().any(|item| item.act == row.act) {
                    if let Some(rank) = shown.iter().position(|item| item.act == row.act) {
                        customized.push((rank, row))
                    }
                } else {
                    others.push(row)
                }
            }
            customized.sort_by_key(|(rank, _)| *rank);
            list = List(customized.into_iter().map(|(_, row)| row).collect());
            if !others.is_empty() {
                list.rule();
                list.0.extend(others)
            }
        }
        list.0
    }
    fn choose(&mut self, item: &OptionRow, at: Point<Pixels>, w: &mut Window, cx: &mut Cx) {
        if let Some(command) = item.act {
            self.perform(command, w, cx)
        } else if let Some(sub) = item.menu {
            self.menu(sub, at, w, cx)
        }
    }
    pub(super) fn menu_keys(&mut self, key: &str, w: &mut Window, cx: &mut Cx) {
        let Some(current) = self.popup.clone() else {
            return;
        };
        let list = self.options(current.kind);
        let enabled = list
            .iter()
            .enumerate()
            .filter(|(_, v)| v.act.is_some() || v.menu.is_some())
            .map(|v| v.0)
            .collect::<Vec<_>>();
        let n = enabled.len();
        if n == 0 {
            self.popup = None;
            return;
        }
        match key {
            "escape" | "left" => self.popup = None,
            "up" | "down" => {
                let pos = enabled.iter().position(|v| *v == current.selection);
                let next = if key == "down" {
                    pos.map_or(0, |v| (v + 1) % n)
                } else {
                    pos.map_or(n - 1, |v| (v + n - 1) % n)
                };
                if let Some(m) = &mut self.popup {
                    m.selection = enabled[next];
                    self.panel_scroll.scroll_to_item(m.selection)
                }
            }
            "enter" | "right" | "space" => {
                if let Some(item) = list.get(current.selection) {
                    self.choose(item, current.at, w, cx)
                }
            }
            _ => (),
        }
        cx.notify()
    }
    pub(super) fn context(&self, menu: &Menu, cx: &mut Cx) -> Stateful<Div> {
        let opts = self.options(menu.kind);
        let hotkeys = keys();
        let size: f32 = opts
            .iter()
            .map(|v| if v.title.is_empty() { 9. } else { 29. })
            .sum();
        let (ww, wh) = self.window_size;
        let width = if menu.kind == MenuKind::History {
            355.
        } else {
            242.
        };
        let height = (size + 14.).min(wh - 18.);
        let left = f32::from(menu.at.x).min(ww - width - 8.).max(7.);
        let top = f32::from(menu.at.y).min(wh - height - 8.).max(7.);
        let at = point(px(left), px(top));
        let mut list = div()
            .id("menu-scroll")
            .w_full()
            .max_h(px(height - 14.))
            .overflow_y_scroll()
            .track_scroll(&self.panel_scroll);
        for (i, item) in opts.into_iter().enumerate() {
            if item.title.is_empty() {
                list = list.child(div().w_full().py(px(4.)).px(px(8.)).child(rule()));
                continue;
            }
            let key = hotkeys
                .iter()
                .find(|v| Some(v.2) == item.act)
                .map(|(id, default, _)| {
                    self.prefs
                        .shortcuts
                        .get(*id)
                        .map(String::as_str)
                        .unwrap_or(default)
                        .to_string()
                });
            let active = menu.selection == i;
            let entry = cell(
                ("command", i),
                item.title.clone(),
                if item.check {
                    Some(Icon::Check)
                } else {
                    item.sym
                },
                active,
            )
            .when(item.destructive, |d| d.text_color(t::danger()))
            .when_some(key, |d, key| {
                d.child(
                    div()
                        .text_size(px(10.))
                        .opacity(0.64)
                        .child(key.replace("ctrl", "Ctrl").replace("shift", "Shift")),
                )
            })
            .when(item.menu.is_some(), |d| {
                d.child(mark(Icon::ChevronRight, 12., t::text_muted()))
            })
            .on_click(cx.listener(move |s, _, w, cx| {
                cx.stop_propagation();
                s.choose(&item, at, w, cx)
            }));
            list = list.child(entry)
        }
        popover()
            .id("menu-container")
            .role(Role::Menu)
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(width))
            .max_h(px(height))
            .on_mouse_down_out(cx.listener(|s, _, _, cx| {
                s.popup = None;
                cx.notify()
            }))
            .child(list)
            .child(scrollbar(
                self.panel_scroll.clone(),
                self.panel_thumb.clone(),
            ))
    }
    pub(super) fn sheet(&self, title: &str, width: f32, height: f32, cx: &mut Cx) -> Div {
        let (ww, wh) = self.window_size;
        let (width, height) = (width.min(ww - 66.), height.min(wh - 58.));
        column()
            .rounded(px(18.))
            .border_1()
            .border_color(t::line_strong())
            .bg(layer())
            .p(px(16.))
            .gap(px(10.))
            .shadow_lg()
            .overflow_hidden()
            .w(px(width))
            .h(px(height))
            .occlude()
            .child(
                row()
                    .h(px(28.))
                    .flex_none()
                    .child(heading(title.to_owned()).flex_1())
                    .child(
                        action("dismiss", "关闭", Icon::Close, false)
                            .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                    ),
            )
    }
}
