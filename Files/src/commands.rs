use super::*;
use desktop_kit::components::{Button, ButtonVariant};
use std::path::PathBuf;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Act {
    Open,
    OpenWith,
    Locks,
    Preview,
    Info,
    Properties,
    ShowFolder,
    ShowLink,
    Native,
    OpenTab,
    OpenWindow,
    OpenSplit,
    Path,
    Search,
    Filter,
    SelectAll,
    Invert,
    NewFolder,
    Collect,
    NewFile,
    Rename,
    Trash,
    Restore,
    Copy,
    Cut,
    Paste,
    CopyPath,
    Duplicate,
    Shortcut,
    DropHere(Option<gpui_windows::DropEffect>),
    Archive,
    Extract,
    ZipAdd,
    ArchiveUnlock,
    Favorite,
    Stage,
    Unstage,
    Tag,
    ClearShelf,
    CopyOther,
    MoveOther,
    Split,
    Sync,
    Compare,
    Inspector,
    Settings,
    Progress,
    Connect,
    Disconnect,
    Upload,
    Download,
    Refresh,
    Undo,
    Redo,
    ShowHidden,
    ShowExtensions,
    SaveSpace,
    MoveUp,
    Back,
    Forward,
    NewTab,
    CloseTab,
    Reopen,
    FocusOther,
    Sidebar,
    CloseWindow,
    Home,
    Recycle,
    Desktop,
    Downloads,
    Computer,
    Recent,
    View(View),
    Sort(Order),
    Desc,
    Group(Option<Order>),
    CollapseGroups(bool),
    MoveColumn(usize, usize),
    FoldersFirst,
    Columns,
    ToggleColumn(Order),
    ClearView,
    Pin(usize),
    Close(usize),
    SaveTab(usize),
    DuplicateTab(usize),
    Detach(usize),
    CloseOther(usize),
    EditBookmark(usize),
    RemoveBookmark(usize),
    Promote(usize),
    Demote(usize),
    Workspace(usize),
    LastPath(usize),
    ChooseTag(usize),
    ShortcutHelp,
    Commands,
}
pub(super) fn binding_warning(code: &str) -> Option<&'static str> {
    if code == "ctrl+space" {
        Some("可能与输入法冲突")
    } else if code == "ctrl+alt+escape" {
        Some("可能与活动监视器冲突")
    } else if code.strip_prefix("ctrl+alt+").is_some_and(|s| {
        s.len() == 1 && desktop_kit::DESKTOP_HOTKEYS.contains(&s.as_bytes()[0].to_ascii_uppercase())
    }) {
        Some("可能与桌面快捷键冲突")
    } else {
        None
    }
}
pub(super) fn keys() -> Vec<(&'static str, &'static str, Act)> {
    use Act::*;
    vec![
        ("新建标签页", "ctrl+t", NewTab),
        ("关闭标签页", "ctrl+w", CloseTab),
        ("重新打开标签页", "ctrl+shift+t", Reopen),
        ("打开新窗口", "ctrl+n", OpenWindow),
        ("前往文件夹", "ctrl+l", Path),
        ("搜索", "ctrl+f", Search),
        ("筛选", "ctrl+shift+f", Filter),
        ("上一级", "alt+up", MoveUp),
        ("返回", "alt+left", Back),
        ("前进", "alt+right", Forward),
        ("刷新", "f5", Refresh),
        ("查看简介", "alt+enter", Info),
        ("快速查看", "space", Preview),
        ("预览栏", "alt+p", Inspector),
        ("分屏", "f6", Split),
        ("切换窗格", "tab", FocusOther),
        ("侧边栏", "ctrl+b", Sidebar),
        ("新建文件夹", "ctrl+shift+n", NewFolder),
        ("移入新文件夹", "ctrl+shift+g", Collect),
        ("新建文本文件", "ctrl+shift+m", NewFile),
        ("重命名", "f2", Rename),
        ("剪切", "ctrl+x", Cut),
        ("复制", "ctrl+c", Copy),
        ("粘贴", "ctrl+v", Paste),
        ("复制路径", "ctrl+shift+c", CopyPath),
        ("制作副本", "ctrl+d", Duplicate),
        ("移到回收站", "delete", Trash),
        ("撤销", "ctrl+z", Undo),
        ("重做", "ctrl+y", Redo),
        ("全选", "ctrl+a", SelectAll),
        ("反选", "ctrl+i", Invert),
        ("显示隐藏文件", "ctrl+h", ShowHidden),
        ("添加到暂存架", "ctrl+shift+b", Stage),
        ("添加到收藏", "ctrl+shift+d", Favorite),
        ("文件操作", "ctrl+j", Progress),
        ("主页", "alt+home", Home),
        ("连接服务器", "ctrl+k", Connect),
        ("设置", "ctrl+,", Settings),
        ("关闭窗口", "ctrl+shift+w", CloseWindow),
        ("显示的列", "ctrl+shift+l", Columns),
        ("图标", "ctrl+shift+2", View(super::View::Icons)),
        ("列表", "ctrl+shift+5", View(super::View::List)),
        ("详细信息", "ctrl+shift+6", View(super::View::Details)),
        ("分栏", "ctrl+shift+8", View(super::View::Columns)),
        ("照片", "ctrl+shift+9", View(super::View::Photos)),
        ("搜索命令", "ctrl+shift+p", Commands),
        ("在新标签页中打开", "ctrl+enter", OpenTab),
        ("显示文件扩展名", "", ShowExtensions),
        ("工作区另存为", "", SaveSpace),
        ("用其他应用打开", "", OpenWith),
        ("在活动监视器中查看占用", "", Locks),
        ("文件所在位置", "", ShowFolder),
        ("快捷方式目标", "", ShowLink),
        ("Windows 属性", "", Properties),
        ("Windows 菜单", "shift+f10", Native),
        ("在另一窗格中打开", "", OpenSplit),
        ("同步浏览", "", Sync),
        ("比较两个文件夹", "", Compare),
        ("复制到另一侧", "", CopyOther),
        ("移动到另一侧", "", MoveOther),
        ("在此创建快捷方式", "", Shortcut),
        ("从回收站还原", "", Restore),
        ("打包压缩", "", Archive),
        ("解压文件", "", Extract),
        ("向 ZIP 添加文件", "", ZipAdd),
        ("输入压缩包密码", "", ArchiveUnlock),
        ("添加标签", "", Tag),
        ("从暂存架移除", "", Unstage),
        ("清空暂存架", "", ClearShelf),
        ("中断服务器连接", "", Disconnect),
        ("上传文件", "", Upload),
        ("下载文件", "", Download),
        ("最近使用", "", Recent),
        ("桌面", "", Desktop),
        ("下载", "", Downloads),
        ("这台电脑", "", Computer),
        ("回收站", "", Recycle),
        ("切换升序与降序", "", Desc),
        ("优先显示文件夹", "", FoldersFirst),
        ("取消分组", "", Group(None)),
        ("恢复文件夹默认视图", "", ClearView),
        ("键盘快捷键", "", ShortcutHelp),
    ]
}
impl Browser {
    pub(super) fn open_external(&mut self, path: PathBuf, cx: &mut Cx) {
        cx.spawn(async move |weak, cx| {
            let (r, path) = cx
                .background_spawn(async move { (native::open(&path), path) })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.report(r, cx).is_some() {
                    s.prefs.visited(path, false);
                    s.save(cx)
                }
            });
        })
        .detach()
    }
    pub(super) fn open_entry(&mut self, pos: usize, tab: bool, w: &mut Window, cx: &mut Cx) {
        if pos >= self.pane().table.visible.len() {
            return;
        }
        let e = self.pane().table.entry(pos).clone();
        if matches!(self.pane().place(), Place::Computer)
            && let Some(key) = e.member.as_deref().filter(|m| m.starts_with("portable://"))
        {
            let to = Place::Remote {
                key: key.to_string(),
                sub: String::new(),
            };
            if tab {
                self.new_tab(to, true, w, cx)
            } else {
                self.navigate(to, w, cx)
            }
            return;
        }
        if let Place::Remote { key, .. } = self.pane().place() {
            if e.item.is_folder() {
                let to = Place::Remote {
                    key: key.clone(),
                    sub: e.member.unwrap_or_default(),
                };
                if tab {
                    self.new_tab(to, true, w, cx)
                } else {
                    self.navigate(to, w, cx)
                }
            } else {
                self.pane_mut().table.pick(pos, false, false);
                self.transfer_server(false, cx)
            }
            return;
        }
        if let Place::Archive { file, .. } = self.pane().place() {
            if e.item.is_folder() {
                let v = Place::Archive {
                    file: file.clone(),
                    sub: e.member.unwrap_or_default(),
                };
                if tab {
                    self.new_tab(v, true, w, cx)
                } else {
                    self.navigate(v, w, cx)
                }
            } else if e.item.size <= 32 << 20
                && matches!(e.item.kind, Kind::Code | Kind::Document | Kind::Image)
            {
                self.pane_mut().table.pick(pos, false, false);
                self.info(true, w, cx);
            } else {
                self.perform(Act::Extract, w, cx)
            }
            return;
        }
        if e.bin.is_some() {
            self.info(false, w, cx);
            return;
        }
        let path = e.item.path;
        let place = if e.item.kind == Kind::Folder {
            Place::Folder(path)
        } else if self.prefs.open_archives && archives::supported(&path) {
            Place::Archive {
                file: path,
                sub: String::new(),
            }
        } else {
            self.open_external(path, cx);
            return;
        };
        if tab {
            self.new_tab(place, true, w, cx)
        } else {
            self.navigate(place, w, cx)
        }
    }
    pub(super) fn reveal(&mut self, path: &Path, w: &mut Window, cx: &mut Cx) {
        if let Some(parent) = path.parent() {
            self.go(
                Place::Folder(parent.into()),
                Some(path.into()),
                false,
                w,
                cx,
            )
        } else {
            self.navigate(Place::Folder(path.into()), w, cx)
        }
    }
    pub(super) fn show_field(&mut self, field: Field, w: &mut Window, cx: &mut Cx) {
        self.popup = None;
        let value = match field {
            Field::Path => self
                .pane()
                .place()
                .location()
                .map(|v| v.display().to_string())
                .unwrap_or_default(),
            Field::Search => {
                if let Place::Search { query, .. } = self.pane().place() {
                    query.clone()
                } else {
                    String::new()
                }
            }
            Field::Filter => self.pane().table.filter.clone(),
            _ => String::new(),
        };
        self.set_text(field, &value, cx);
        self.text.update(cx, |t, cx| t.select_all_text(cx));
        w.focus(&self.text.focus_handle(cx), cx);
        cx.notify()
    }
    pub(super) fn dismiss(&mut self, w: &mut Window, cx: &mut Cx) {
        self.server = None;
        self.inspector.player = None;
        self.inspector.quick = false;
        self.inspector.info = false;
        self.inspector.detail.cancel();
        self.inspector.selection = Default::default();
        self.popup = None;
        self.config = None;
        self.progress = false;
        self.prompt = None;
        self.err.clear();
        self.drag = None;
        self.reset_field(w, cx);
        self.ensure_preview(cx);
        cx.notify()
    }
    pub(super) fn escape(&mut self, w: &mut Window, cx: &mut Cx) {
        self.search_gen += 1;
        if self.exports.cancel(false) {
            self.message("已取消复制", cx);
            return;
        }
        if self.popup.take().is_some() {
            cx.notify();
            return;
        }
        if self.prompt.is_some() && self.config.is_some() {
            self.prompt = None;
            self.reset_field(w, cx);
            cx.notify();
            return;
        }
        if self.modal() {
            self.dismiss(w, cx);
            return;
        }
        if self.field == Field::Filter {
            self.set_text(Field::None, "", cx);
            self.filter_now(cx);
            self.reset_field(w, cx)
        } else if self.field == Field::Search && matches!(self.pane().place(), Place::Search { .. })
        {
            self.set_text(Field::None, "", cx);
            if self.pane().history.past.is_empty() {
                let to = self.pane().place().parent().unwrap_or_default();
                self.navigate(to, w, cx)
            } else {
                self.travel(true, w, cx)
            }
        } else if self.field != Field::None {
            self.reset_field(w, cx);
        } else {
            self.pane_mut().table.clear();
            self.ensure_preview(cx)
        }
        cx.notify()
    }
    pub(super) fn modal(&self) -> bool {
        self.prompt.is_some()
            || self.server.is_some()
            || self.inspector.info
            || self.inspector.quick
            || self.progress
            || self.config.is_some()
    }
    pub(super) fn perform(&mut self, act: Act, w: &mut Window, cx: &mut Cx) {
        let offer = self.popup.take().and_then(|menu| menu.files);
        self.drag = None;
        w.focus(&self.focus, cx);
        let pane = self.pane();
        let id = pane.id;
        let place = pane.place().clone();
        let path = pane.table.focused().map(|r| r.item.path.clone());
        let parent = place.writable().map(PathBuf::from);
        let virtual_files = place.virtual_files();
        let local = matches!(
            act,
            Act::Rename
                | Act::Trash
                | Act::Cut
                | Act::Copy
                | Act::CopyPath
                | Act::Duplicate
                | Act::Collect
                | Act::Shortcut
                | Act::Archive
                | Act::Tag
                | Act::Favorite
                | Act::Stage
                | Act::Locks
                | Act::OpenWith
                | Act::OpenWindow
                | Act::OpenSplit
                | Act::Native
                | Act::Properties
                | Act::CopyOther
                | Act::MoveOther
        );
        if matches!(place, Place::Computer)
            && pane.table.focused().is_some_and(|e| e.member.is_some())
        {
            if act == Act::OpenTab {
                if let Some(i) = pane.table.cursor_position() {
                    self.open_entry(i, true, w, cx)
                }
                return;
            }
            if local {
                return;
            }
        }
        if matches!(place, Place::Remote { .. }) {
            match act {
                Act::OpenTab => {
                    if let Some(pos) = self.pane().table.cursor_position() {
                        self.open_entry(pos, true, w, cx)
                    }
                    return;
                }
                Act::Copy | Act::CopyOther => {
                    self.transfer_server(false, cx);
                    return;
                }
                Act::Paste => {
                    self.transfer_server(true, cx);
                    return;
                }
                Act::Search => {
                    self.show_field(Field::Filter, w, cx);
                    return;
                }
                _ if local => {
                    self.message("请先将项目下载到本地", cx);
                    return;
                }
                _ => (),
            }
        }
        if let Place::Archive { file, sub } = &place
            && matches!(
                act,
                Act::NewFolder | Act::NewFile | Act::Rename | Act::Trash
            )
        {
            if !archives::editable(file) {
                self.message("只有普通 ZIP 支持包内编辑", cx);
                return;
            }
            let values = self
                .pane()
                .table
                .selected()
                .filter_map(|e| e.member.clone())
                .collect::<Vec<_>>();
            let change = match act {
                Act::NewFolder | Act::NewFile => archives::Change::Create {
                    parent: sub.clone(),
                    name: if act == Act::NewFolder {
                        "未命名文件夹".to_owned()
                    } else {
                        "文稿.txt".to_owned()
                    },
                    folder: act == Act::NewFolder,
                },
                Act::Trash if !values.is_empty() => archives::Change::Remove(values),
                Act::Rename if values.len() == 1 => archives::Change::Rename {
                    name: values[0].rsplit('/').next().unwrap_or_default().to_owned(),
                    member: values[0].clone(),
                },
                _ => {
                    self.message("请先选择要操作的项目，每次只可重命名一项", cx);
                    return;
                }
            };
            self.ask(Prompt::ModifyZip(file.clone(), change), w, cx);
            return;
        }
        if let Place::Archive { .. } = place
            && act == Act::Copy
        {
            self.export_archive(false, w, cx);
            return;
        }
        if virtual_files && local {
            self.message("请先解压或还原所选项目", cx);
            return;
        }
        use Act::*;
        match act {
            Open => {
                if let Some(pos) = self.pane().table.cursor_position() {
                    self.open_entry(pos, false, w, cx)
                }
            }
            Locks => self.inspect_locks(self.pane().table.paths(), cx),
            OpenWith => {
                if let Some(p) = path {
                    self.report(native::chooser(ui::hwnd(w), &p), cx);
                }
            }
            Info => self.info(false, w, cx),
            Preview => {
                if self.inspector.quick {
                    self.dismiss(w, cx)
                } else {
                    self.info(true, w, cx)
                }
            }
            Properties => {
                let files = self.pane().table.paths();
                self.report(native::properties(ui::hwnd(w), &files), cx);
            }
            Native => {
                let mut files = self.pane().table.paths();
                if files.is_empty() {
                    files.extend(parent)
                }
                if !files.is_empty()
                    && let Some(hwnd) = ui::hwnd(w)
                {
                    let request = desktop_files::menu_host::Request::capture(hwnd, files);
                    cx.spawn(async move |weak, cx| {
                        let r = match request {
                            Ok(req) => req.open().await,
                            Err(e) => Err(e),
                        };
                        let _ = weak.update(cx, |s, cx| {
                            if s.report(r, cx) == Some(true) {
                                s.refresh(cx)
                            }
                        });
                    })
                    .detach();
                }
            }
            ShowFolder => {
                if let Some(p) = path {
                    self.reveal(&p, w, cx)
                }
            }
            ShowLink => {
                if let Some(p) = self
                    .inspector
                    .preview
                    .link
                    .as_ref()
                    .map(|s| s.target.clone())
                {
                    self.dismiss(w, cx);
                    self.reveal(&p, w, cx)
                }
            }
            OpenTab => {
                let files = self
                    .pane()
                    .table
                    .selected()
                    .filter(|e| e.item.is_folder())
                    .take(8)
                    .map(|e| e.item.path.clone())
                    .collect::<Vec<_>>();
                for p in files {
                    self.new_tab(Place::Folder(p), false, w, cx)
                }
            }
            OpenWindow => {
                let p = self
                    .pane()
                    .table
                    .focused()
                    .filter(|e| e.item.is_folder())
                    .map(|e| Place::Folder(e.item.path.clone()))
                    .unwrap_or(place);
                self.window_for(p, cx)
            }
            OpenSplit => {
                if let Some(p) = path {
                    self.split(Some(Place::Folder(p)), w, cx)
                }
            }
            Connect => self.connect_form(w, cx),
            Disconnect => self.disconnect(w, cx),
            Upload | Download => self.transfer_server(act == Upload, cx),
            Path => self.show_field(Field::Path, w, cx),
            Search => self.show_field(Field::Search, w, cx),
            Filter => self.show_field(Field::Filter, w, cx),
            SelectAll | Invert => {
                self.pane_mut().table.select_all(act == Invert);
                self.ensure_preview(cx)
            }
            Collect => {
                let paths = pane.table.paths();
                if let Some(parent) = parent
                    && !paths.is_empty()
                {
                    self.ask(Prompt::Collect(parent, paths), w, cx)
                } else {
                    self.message("请在同一文件夹中选择要移动的项目", cx)
                }
            }
            NewFolder | NewFile => {
                if parent.is_some() || act == NewFolder && matches!(place, Place::Remote { .. }) {
                    self.ask(Prompt::New(act == NewFolder), w, cx)
                } else {
                    self.message("请先进入目标文件夹", cx)
                }
            }
            Rename => {
                let paths = self.pane().table.paths();
                if !paths.is_empty() {
                    self.ask(
                        if paths.len() == 1 {
                            Prompt::Rename(paths)
                        } else {
                            Prompt::RenameFormat(paths)
                        },
                        w,
                        cx,
                    )
                }
            }
            Trash if place == Place::Shelf => self.perform(Unstage, w, cx),
            Trash => {
                let files = self.pane().table.paths();
                if files.is_empty() {
                    return;
                }
                if self.prefs.confirm_trash {
                    self.ask(Prompt::Trash(files), w, cx)
                } else {
                    self.submit(Job::Trash(files), cx)
                }
            }
            Restore => {
                let items = self
                    .pane()
                    .table
                    .selected()
                    .filter_map(|i| i.bin.clone())
                    .collect::<Vec<_>>();
                if !items.is_empty() {
                    self.submit(Job::Restore(items), cx)
                }
            }
            Copy | Cut => self.copy_selected(
                if act == Copy {
                    Transfer::Copy
                } else {
                    Transfer::Move
                },
                cx,
            ),
            Paste => self.paste_to(None, w, cx),
            CopyPath => {
                let mut files = self.pane().table.paths();
                if files.is_empty() {
                    files.extend(parent)
                }
                if !files.is_empty() {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        files
                            .iter()
                            .map(|p| p.display().to_string())
                            .collect::<Vec<_>>()
                            .join("\r\n"),
                    ));
                    self.message("路径已复制", cx)
                }
            }
            Duplicate => {
                if let Some(dir) = parent {
                    self.submit(
                        Job::Send(self.pane().table.paths(), dir, Transfer::Copy),
                        cx,
                    )
                }
            }
            DropHere(mode) => {
                if let Some(offer) = offer {
                    self.accept_files(std::sync::Arc::unwrap_or_clone(offer), mode, cx)
                }
            }
            Shortcut => {
                if let Some(p) = path
                    && let Some(dir) = p.parent()
                {
                    self.submit(Job::Links(self.pane().table.paths(), dir.to_owned()), cx)
                }
            }
            Archive => {
                let files = self.pane().table.paths();
                if !files.is_empty() {
                    self.ask(Prompt::Archive(files), w, cx)
                }
            }
            ArchiveUnlock => {
                if let Place::Archive { file, .. } = place
                    && archives::can_unlock(&file)
                {
                    self.ask(Prompt::ArchiveKey(file), w, cx);
                }
            }
            ZipAdd => self.pick_archive_files(cx),
            Extract => {
                let (file, selection) = if let Place::Archive { file, .. } = place {
                    let selected = self
                        .pane()
                        .table
                        .selected()
                        .filter_map(|e| e.member.clone())
                        .collect::<Vec<_>>();
                    (file, (!selected.is_empty()).then_some(selected))
                } else if let Some(path) = path {
                    (path, None)
                } else {
                    return;
                };
                if let Some(dest) = self.report(archives::dest(&file), cx) {
                    self.submit(Job::Expand(file, dest, selection), cx)
                }
            }
            Favorite => {
                if let Some(p) = path.or(parent) {
                    self.add_bookmark(p, cx)
                }
            }
            Stage => {
                let paths = self.pane().table.paths();
                if !paths.is_empty() {
                    self.collect_shelf(paths, cx)
                }
            }
            Unstage => {
                let selected = self.pane().table.paths();
                self.prefs.shelf.retain(|p| !selected.contains(p));
                if place == Place::Shelf {
                    self.refresh(cx)
                }
                self.save(cx)
            }
            ClearShelf => {
                self.prefs.shelf.clear();
                self.shelf_height = false;
                if place == Place::Shelf {
                    self.refresh(cx)
                }
                self.save(cx)
            }
            Tag => {
                let paths = self.pane().table.paths();
                if !paths.is_empty() {
                    self.ask(Prompt::Tag(paths), w, cx)
                }
            }
            ChooseTag(index) => {
                if let Some(label) = self.prefs.tags.keys().nth(index).cloned() {
                    let paths = self.pane().table.paths();
                    if let Some(list) = self.prefs.tags.get_mut(&label) {
                        for p in paths {
                            if list.contains(&p) {
                                list.retain(|x| *x != p)
                            } else {
                                list.push(p)
                            }
                        }
                        if list.is_empty() {
                            self.prefs.tags.remove(&label);
                        }
                        if matches!(place, Place::Tag(_)) {
                            self.refresh(cx)
                        }
                        self.save(cx)
                    }
                }
            }
            CopyOther | MoveOther => {
                if let Some(dest) = self.opposite().and_then(|p| p.place().writable()) {
                    self.submit(
                        Job::Send(
                            self.pane().table.paths(),
                            dest.into(),
                            if act == CopyOther {
                                Transfer::Copy
                            } else {
                                Transfer::Move
                            },
                        ),
                        cx,
                    )
                }
            }
            Split => self.split(None, w, cx),
            Sync => self.tab_mut().paired = !self.tab().paired,
            Compare => {
                self.tab_mut().compare = !self.tab().compare;
                self.compare(cx)
            }
            Inspector => {
                self.prefs.preview = !self.prefs.preview;
                self.ensure_preview(cx);
                self.save(cx)
            }
            Commands => self.ask(Prompt::Palette, w, cx),
            Settings | ShortcutHelp => {
                self.show_config(
                    if act == ShortcutHelp {
                        Section::Shortcuts
                    } else {
                        Section::General
                    },
                    w,
                    cx,
                );
                self.refresh_theme(cx)
            }
            Progress => self.progress = true,
            Refresh => {
                self.refresh(cx);
                self.refresh_devices(cx)
            }
            Undo | Redo => self.reverse(act == Undo, cx),
            ShowHidden => {
                self.prefs.hidden = !self.prefs.hidden;
                self.refresh(cx);
                self.save(cx)
            }
            ShowExtensions => {
                self.prefs.extensions = !self.prefs.extensions;
                self.save(cx)
            }
            SaveSpace => self.ask(Prompt::Workspace, w, cx),
            MoveUp => {
                if let Some(up) = place.parent() {
                    self.go(up, parent, true, w, cx)
                }
            }
            Back | Forward => self.travel(act == Back, w, cx),
            NewTab => self.new_tab(self.prefs.start(), true, w, cx),
            CloseTab => self.close_tab(self.current, w, cx),
            Reopen => self.restore_tab(w, cx),
            FocusOther => {
                if let Some(other) = self.opposite() {
                    self.focus_pane(other.id, w, cx)
                }
            }
            Sidebar => {
                self.prefs.sidebar = !self.prefs.sidebar;
                self.save(cx)
            }
            CloseWindow => self.close(w, cx),
            Home => self.navigate(self.prefs.start(), w, cx),
            Recycle => self.navigate(Place::Recycle, w, cx),
            Computer => self.navigate(Place::Computer, w, cx),
            Recent => self.navigate(Place::Recent, w, cx),
            Desktop | Downloads => {
                if let Some((_, p)) = scan::locations()
                    .into_iter()
                    .find(|x| x.0 == if act == Desktop { "桌面" } else { "下载" })
                {
                    self.navigate(Place::Folder(p), w, cx)
                }
            }
            View(view) => self.change_layout(id, |a| a.view = view, cx),
            Sort(key) => self.change_layout(id, |a| a.by(key, false), cx),
            Desc => self.change_layout(id, |a| a.sort[0].descending = !a.sort[0].descending, cx),
            Group(field) => self.change_layout(id, |a| a.group = field, cx),
            CollapseGroups(collapse) => {
                let p = self.pane_mut();
                p.table.collapsed.clear();
                if collapse {
                    p.table
                        .collapsed
                        .extend(p.table.rows.iter().filter_map(|row| match row {
                            Line::Group { title, .. } => Some(title.clone()),
                            Line::Items(_) => None,
                        }))
                }
                p.table.reflow(&p.layout, p.columns());
                p.table.prune();
                self.ensure_preview(cx);
                cx.notify();
            }
            MoveColumn(from, to) => self.change_layout(id, |a| a.move_column(from, to), cx),
            FoldersFirst => self.change_layout(id, |a| a.folders_first = !a.folders_first, cx),
            Columns => self.menu(
                MenuKind::Column(usize::MAX),
                point(px(335.), px(98.)),
                w,
                cx,
            ),
            ToggleColumn(o) => self.change_layout(
                id,
                |a| {
                    if let Some(i) = a.columns.iter().position(|v| *v == o) {
                        a.columns.remove(i);
                        a.widths.remove(i);
                    } else {
                        a.columns.insert(0, o);
                        a.widths.insert(
                            0,
                            match o {
                                Order::Target | Order::Location => 228,
                                Order::Length | Order::Size => 94,
                                Order::Created | Order::Modified => 150,
                                _ => 120,
                            },
                        )
                    }
                },
                cx,
            ),
            ClearView => {
                self.prefs.folders.remove(&place.key());
                self.load(id, true, cx);
                self.save(cx)
            }
            Pin(i) => {
                if let Some(tab) = self.tabs.get_mut(i) {
                    tab.pinned = !tab.pinned;
                    self.save(cx)
                }
            }
            Close(i) => self.close_tab(i, w, cx),
            SaveTab(i) => self.ask(Prompt::TabName(i), w, cx),
            DuplicateTab(i) => {
                if let Some(t) = self.tabs.get(i) {
                    self.tabs.push(Tab::from_session(t.snapshot(), &self.prefs));
                    self.activate_tab(self.tabs.len() - 1, w, cx)
                }
            }
            Detach(i) => {
                if let Some(t) = self.tabs.get(i) {
                    let p = t.panes[t.side].place().clone();
                    self.window_for(p, cx);
                    if self.tabs.len() > 1 {
                        self.close_tab(i, w, cx)
                    }
                }
            }
            CloseOther(i) => {
                if i < self.tabs.len() {
                    let chosen = self.tabs[i].panes[0].id;
                    self.tabs
                        .retain(|tab| tab.pinned || tab.panes[0].id == chosen);
                    let at = self
                        .tabs
                        .iter()
                        .position(|tab| tab.panes[0].id == chosen)
                        .unwrap_or_default();
                    self.activate_tab(at, w, cx);
                    self.save(cx)
                }
            }
            EditBookmark(i) => self.ask(Prompt::Favorite(i), w, cx),
            RemoveBookmark(i) | Promote(i) | Demote(i) => {
                if i < self.prefs.favorites.len() {
                    let list = &mut self.prefs.favorites;
                    match act {
                        RemoveBookmark(_) => {
                            list.remove(i);
                        }
                        Promote(_) if i > 0 => list.swap(i, i - 1),
                        Demote(_) if i + 1 < list.len() => list.swap(i, i + 1),
                        _ => (),
                    }
                    self.save(cx);
                    if place == Place::Home {
                        self.refresh(cx)
                    }
                }
            }
            Workspace(i) => {
                if let Some(tabs) = self.prefs.workspaces.values().nth(i).cloned() {
                    let index = self.tabs.len();
                    for mut tab in tabs {
                        tab.pinned = false;
                        self.tabs.push(Tab::from_session(tab, &self.prefs))
                    }
                    self.activate_tab(index, w, cx)
                }
            }
            LastPath(i) => {
                if let Some(p) = self.prefs.recent_dirs.get(i).cloned() {
                    self.navigate(Place::Folder(p), w, cx)
                }
            }
        }
        cx.notify()
    }
    fn window_for(&mut self, p: Place, cx: &mut Cx) {
        cx.defer(move |cx| {
            open_window(
                Start {
                    place: Some(p),
                    new_window: true,
                    ..Default::default()
                },
                cx,
            );
        })
    }

    pub(super) fn ask(&mut self, prompt: Prompt, w: &mut Window, cx: &mut Cx) {
        self.err.clear();
        self.naming = Naming::default();
        self.popup = None;
        self.find.update(cx, |v, cx| v.set_text("", cx));
        self.replace.update(cx, |v, cx| v.set_text("", cx));
        let value = match &prompt {
            Prompt::Palette | Prompt::Trash(_) | Prompt::OpenIn(..) | Prompt::ArchiveKey(_) => {
                String::new()
            }
            Prompt::ModifyZip(_, change) => match change {
                archives::Change::Create { name, .. } | archives::Change::Rename { name, .. } => {
                    name.clone()
                }
                archives::Change::Remove(_) => String::new(),
            },
            Prompt::Paste(_, contents) => contents.default_name(),
            Prompt::Collect(..) => "未命名文件夹".into(),
            Prompt::New(dir) => {
                if *dir {
                    "未命名文件夹".into()
                } else {
                    "文稿.txt".into()
                }
            }
            Prompt::Rename(files) => name(&files[0]),
            Prompt::RenameFormat(_) => self.naming.template.clone(),
            Prompt::Archive(files) => format!(
                "{}.zip",
                if files.len() > 1 {
                    "存档".into()
                } else {
                    name(&files[0])
                }
            ),
            Prompt::Workspace => "工作区".into(),
            Prompt::Favorite(i) => self
                .prefs
                .favorites
                .get(*i)
                .map(|v| v.title.clone())
                .unwrap_or_default(),
            Prompt::TabName(i) => self.tabs.get(*i).map(|t| t.label()).unwrap_or_default(),
            Prompt::Tag(_) => String::new(),
            Prompt::Shortcut(s) => self
                .prefs
                .shortcuts
                .get(s)
                .cloned()
                .or_else(|| keys().into_iter().find(|p| p.0 == s).map(|p| p.1.into()))
                .unwrap_or_default(),
        };
        self.set_text(Field::Prompt, &value, cx);
        if matches!(prompt, Prompt::Palette) {
            self.panel_scroll = Default::default();
            self.command_index = 0;
            self.text.update(cx, |v, cx| {
                v.set_placeholder("输入命令、快捷键或标签页名称", cx)
            });
        }
        if matches!(prompt, Prompt::ArchiveKey(_)) {
            self.text.update(cx, |v, cx| {
                v.set_masked(true, cx);
                v.set_placeholder("输入压缩包密码", cx)
            });
        }
        if !matches!(
            prompt,
            Prompt::Trash(_)
                | Prompt::ModifyZip(_, archives::Change::Remove(_))
                | Prompt::OpenIn(..)
                | Prompt::Shortcut(_)
        ) {
            self.text.update(cx, |v, cx| v.select_all_text(cx));
            w.focus(&self.text.focus_handle(cx), cx)
        } else {
            w.focus(&self.focus, cx)
        }
        self.prompt = Some(prompt);
        cx.notify()
    }
    fn naming_plan(&self, cx: &App) -> Naming {
        Naming {
            template: self.text.read(cx).committed_text(),
            replace: self.find.read(cx).committed_text(),
            with: self.replace.read(cx).committed_text(),
            ..self.naming.clone()
        }
    }
    pub(super) fn confirm(&mut self, w: &mut Window, cx: &mut Cx) {
        self.search_gen += 1;
        if let Err(e) = self.apply(w, cx) {
            if self.prompt.is_some() {
                self.err = e.to_string()
            } else {
                self.message(e.to_string(), cx)
            }
        }
        cx.notify()
    }
    fn apply(&mut self, w: &mut Window, cx: &mut Cx) -> anyhow::Result<()> {
        use anyhow::{Context as _, ensure};
        let raw = self.text.read(cx).committed_text();
        let v = raw.trim();
        match self.field {
            Field::Path => {
                ensure!(!v.is_empty(), "请输入位置");
                let raw = v.trim_matches('"');
                let mut p = PathBuf::from(raw);
                if raw == "~" {
                    p = scan::home()
                } else if let Some(tail) =
                    raw.strip_prefix("~/").or_else(|| raw.strip_prefix(r"~\"))
                {
                    p = scan::home().join(tail)
                } else if !p.is_absolute() {
                    let root = self
                        .pane()
                        .place()
                        .location()
                        .map(PathBuf::from)
                        .unwrap_or_else(scan::home);
                    p = std::path::absolute(root.join(p))?;
                }
                self.go(Place::Folder(p), None, false, w, cx)
            }
            Field::Search => {
                self.run_query(w, cx);
                let p = self.pane_mut();
                if !p.table.visible.is_empty() && p.table.cursor.is_none() {
                    p.table.pick(0, false, false)
                }
                w.focus(&self.focus, cx);
                self.ensure_preview(cx)
            }
            Field::Filter => {
                self.filter_now(cx);
                w.focus(&self.focus, cx)
            }
            Field::None => self.perform(Act::Open, w, cx),
            Field::Prompt => {
                let Some(prompt) = self.prompt.clone() else {
                    return Ok(());
                };
                if !matches!(
                    prompt,
                    Prompt::Trash(_)
                        | Prompt::ModifyZip(_, archives::Change::Remove(_))
                        | Prompt::OpenIn(..)
                        | Prompt::ArchiveKey(_)
                        | Prompt::Palette
                        | Prompt::Shortcut(_)
                ) {
                    ensure!(
                        !v.is_empty() && v.chars().count() <= 255,
                        "请输入 1 到 255 个字符"
                    )
                }
                match prompt {
                    Prompt::Palette => {
                        self.run_command(self.command_index, w, cx);
                        return Ok(());
                    }
                    Prompt::ModifyZip(file, mut change) => {
                        ensure!(
                            matches!(self.pane().place(),Place::Archive{file:current,..} if current==&file),
                            "压缩包位置已变化"
                        );
                        if let archives::Change::Create { name, .. }
                        | archives::Change::Rename { name, .. } = &mut change
                        {
                            names::validate(&raw)?;
                            *name = raw
                        }
                        self.submit(Job::EditZip(file, change), cx)
                    }
                    Prompt::Paste(dir, contents) => {
                        let path = contents.destination(&dir, &raw)?;
                        self.submit(Job::Paste(path, contents), cx);
                    }
                    Prompt::Collect(folder, files) => {
                        names::validate(&raw)?;
                        self.submit(Job::Group(files, folder.join(raw)), cx);
                    }
                    Prompt::New(folder) => {
                        names::validate(&raw)?;
                        if let Place::Remote { key, sub } = self.pane().place().clone() {
                            self.submit(
                                Job::Remote(desktop_files::remote::Transfer::NewFolder {
                                    key,
                                    sub,
                                    name: raw,
                                }),
                                cx,
                            );
                            self.dismiss(w, cx);
                            return Ok(());
                        }
                        let p = self
                            .pane()
                            .place()
                            .writable()
                            .context("请先进入目标文件夹")?
                            .join(raw);
                        self.submit(Job::Create(p, folder), cx)
                    }
                    Prompt::Rename(paths) => {
                        names::validate(&raw)?;
                        let p = &paths[0];
                        self.submit(Job::Rename(vec![(p.clone(), p.with_file_name(raw))]), cx)
                    }
                    Prompt::RenameFormat(paths) => {
                        let naming = self.naming_plan(cx);
                        self.submit(Job::Rename(naming.preview(&paths)?), cx)
                    }
                    Prompt::Archive(paths) => {
                        names::validate(v)?;
                        let target = paths[0].parent().context("没有上一级文件夹")?.join(v);
                        self.submit(Job::Archive(paths, target), cx)
                    }
                    Prompt::ArchiveKey(file) => {
                        archives::set_password(&file, zeroize::Zeroizing::new(raw));
                        self.stop_preview(cx);
                        if let Place::Archive { file: current, .. } = self.pane().place()
                            && current == &file
                        {
                            self.refresh(cx)
                        }
                    }
                    Prompt::OpenIn(program, items) => program.open(&items)?,
                    Prompt::Trash(paths) => self.submit(Job::Trash(paths), cx),
                    Prompt::TabName(i) => {
                        if let Some(t) = self.tabs.get_mut(i) {
                            t.title = v.to_string()
                        }
                    }
                    Prompt::Favorite(i) => {
                        if let Some(b) = self.prefs.favorites.get_mut(i) {
                            b.title = v.to_string()
                        }
                    }
                    Prompt::Workspace => {
                        ensure!(!self.prefs.workspaces.contains_key(v), "工作区名称已被使用");
                        self.prefs.workspaces.insert(v.into(), self.snapshots());
                    }
                    Prompt::Tag(files) => {
                        let list = self.prefs.tags.entry(v.to_string()).or_default();
                        for p in files {
                            if !list.contains(&p) {
                                list.push(p)
                            }
                        }
                    }
                    Prompt::Shortcut(key) if v.is_empty() => {
                        self.prefs.shortcuts.insert(key, String::new());
                    }
                    Prompt::Shortcut(key) => {
                        let shortcut = v.replace(' ', "").to_ascii_lowercase();
                        let parts = shortcut.split('+').collect::<Vec<_>>();
                        let Some((last, modifiers)) = parts.split_last() else {
                            anyhow::bail!("格式示例为 ctrl+shift+f")
                        };
                        ensure!(
                            !last.is_empty()
                                && modifiers
                                    .iter()
                                    .all(|k| matches!(*k, "ctrl" | "shift" | "alt")),
                            "使用 ctrl、alt、shift 和一个按键名"
                        );
                        let mut canonical = String::new();
                        for m in ["ctrl", "alt", "shift"] {
                            if modifiers.contains(&m) {
                                canonical.push_str(m);
                                canonical.push('+')
                            }
                        }
                        canonical.push_str(last);
                        ensure!(
                            !matches!(
                                canonical.as_str(),
                                "escape" | "enter" | "left" | "right" | "up" | "down" | "alt+f4"
                            ),
                            "该按键用于基本操作"
                        );
                        for (label, orig, _) in keys() {
                            if label != key
                                && self
                                    .prefs
                                    .shortcuts
                                    .get(label)
                                    .map(String::as_str)
                                    .unwrap_or(orig)
                                    == canonical
                            {
                                anyhow::bail!("“{label}”已使用此快捷键")
                            }
                        }
                        self.prefs.shortcuts.insert(key, canonical);
                    }
                }
                self.prompt = None;
                self.err.clear();
                self.reset_field(w, cx);
                self.save(cx)
            }
        }
        Ok(())
    }
    pub(super) fn edit_panel(&self, prompt: &Prompt, w: &Window, cx: &mut Cx) -> Div {
        let (title, ok) = match prompt {
            Prompt::Palette => return self.command_sheet(w, cx),
            Prompt::Paste(..) => ("将剪贴板内容存为文件", "存储"),
            Prompt::Collect(..) => ("移入新文件夹", "新建并移动"),
            Prompt::New(true) => ("新建文件夹", "创建"),
            Prompt::New(false) => ("新建文件", "创建"),
            Prompt::Rename(_) => ("重命名", "完成"),
            Prompt::RenameFormat(_) => ("批量重命名", "应用"),
            Prompt::ArchiveKey(_) => ("输入压缩包密码", "应用"),
            Prompt::Archive(_) => ("压缩所选项目", "压缩"),
            Prompt::ModifyZip(_, change) => (
                change.title(),
                match change {
                    archives::Change::Rename { .. } => "完成",
                    archives::Change::Create { .. } => "创建",
                    archives::Change::Remove(_) => "移除",
                },
            ),
            Prompt::OpenIn(..) => ("使用应用打开", "打开"),
            Prompt::Trash(_) => ("移到回收站", "移到回收站"),
            Prompt::TabName(_) => ("标签页名称", "完成"),
            Prompt::Workspace => ("存储当前工作区", "存储"),
            Prompt::Favorite(_) => ("编辑收藏名称", "完成"),
            Prompt::Tag(_) => ("添加标签", "添加"),
            Prompt::Shortcut(_) => ("更改快捷键", "存储"),
        };
        let danger = matches!(
            prompt,
            Prompt::Trash(_) | Prompt::ModifyZip(_, archives::Change::Remove(_))
        );
        let mut panel = self.sheet(
            title,
            446.,
            if matches!(prompt, Prompt::RenameFormat(_)) {
                410.
            } else {
                198.
            },
            cx,
        );
        if let Prompt::ModifyZip(file, archives::Change::Remove(items)) = prompt {
            let label_text = if items.len() == 1 {
                format!("“{}”", items[0])
            } else {
                format!("选中的 {} 个项目", items.len())
            };
            panel = panel
                .child(label(format!("从“{}”中移除{}？", name(file), label_text)).truncate())
                .child(quiet("这会更新压缩包，关闭窗口前可以撤销。"));
        } else if let Prompt::OpenIn(app, files) = prompt {
            let what = if files.len() == 1 {
                format!("“{}”", name(&files[0]))
            } else {
                format!("这 {} 个项目", files.len())
            };
            panel = panel
                .child(label(format!("使用“{}”打开{}？", name(&app.path), what)).truncate())
                .child(quiet(app.path.display().to_string()).truncate());
        } else if let Prompt::Trash(files) = prompt {
            let desc = if files.len() == 1 {
                format!("将“{}”移到回收站？", name(&files[0]))
            } else {
                format!("将选中的 {} 个项目移到回收站？", files.len())
            };
            panel = panel
                .child(div().text_size(px(14.)).child(desc))
                .child(quiet("可在“回收站”里还原。"));
        } else {
            panel = panel.child(field("prompt-input", &self.text, None, w, cx).w_full());
        }
        match prompt {
            Prompt::RenameFormat(files) => {
                let plan = self.naming_plan(cx);
                panel = panel
                    .child(quiet(
                        "{name} 原名   {n:02} 两位序号   {date} 修改日期   {parent} 文件夹",
                    ))
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                field("find-text", &self.find, Some(Icon::Search), w, cx).flex_1(),
                            )
                            .child(mark(Icon::Forward, 14., t::text_disabled()))
                            .child(field("replace-text", &self.replace, None, w, cx).flex_1()),
                    )
                    .child(
                        row()
                            .gap(px(8.))
                            .child(
                                Button::new(
                                    "match-regex",
                                    if plan.regex {
                                        "已用正则表达式"
                                    } else {
                                        "正则表达式"
                                    },
                                )
                                .on_click(cx.listener(
                                    |s, _, _, cx| {
                                        s.naming.regex = !s.naming.regex;
                                        cx.notify()
                                    },
                                )),
                            )
                            .child(
                                Button::new(
                                    "case",
                                    match plan.format {
                                        names::Format::Keep => "保留大小写",
                                        names::Format::Upper => "大写",
                                        names::Format::Lower => "小写",
                                        names::Format::Title => "首字母大写",
                                    },
                                )
                                .on_click(cx.listener(
                                    |s, _, _, cx| {
                                        use names::Format::*;
                                        s.naming.format = match s.naming.format {
                                            Keep => Upper,
                                            Upper => Lower,
                                            Lower => Title,
                                            Title => Keep,
                                        };
                                        cx.notify()
                                    },
                                )),
                            )
                            .child(
                                Button::new(
                                    "match-ext",
                                    if plan.include_extension {
                                        "含扩展名"
                                    } else {
                                        "保留扩展名"
                                    },
                                )
                                .on_click(cx.listener(
                                    |s, _, _, cx| {
                                        s.naming.include_extension = !s.naming.include_extension;
                                        cx.notify()
                                    },
                                )),
                            ),
                    );
                match plan.preview(&files[..files.len().min(4)]) {
                    Ok(items) => {
                        for (a, b) in items {
                            panel = panel.child(
                                row()
                                    .gap(px(8.))
                                    .child(quiet(name(&a)).flex_1())
                                    .child(mark(Icon::Forward, 14., t::text_disabled()))
                                    .child(label(name(&b)).flex_1()),
                            )
                        }
                    }
                    Err(e) => panel = panel.child(quiet(e.to_string()).text_color(t::danger())),
                }
            }
            Prompt::Paste(dir, contents) => {
                panel = panel.child(
                    quiet(format!(
                        "{} · {}  ·  {}",
                        contents.kind(),
                        bytes(contents.size()),
                        dir.display()
                    ))
                    .truncate()
                    .id("paste-dir")
                    .tooltip(show_tip(dir.display().to_string())),
                )
            }
            Prompt::ArchiveKey(_) => {
                panel = panel.child(quiet("密码仅用于本次会话。留空后点“应用”可清除。"))
            }
            Prompt::Collect(parent, files) => {
                panel = panel.child(
                    quiet(format!(
                        "移动 {} 个项目 · {}",
                        files.len(),
                        parent.display()
                    ))
                    .truncate(),
                )
            }
            Prompt::ModifyZip(
                file,
                archives::Change::Create { .. } | archives::Change::Rename { .. },
            ) => panel = panel.child(quiet(format!("存储在 {}", name(file))).truncate()),
            Prompt::Archive(_) => panel = panel.child(quiet("支持 .zip、.7z、.tar 和 .tar.gz")),
            Prompt::Shortcut(label) => {
                panel = panel.child(quiet(format!("{label} · 按下新组合键，退格清除，回车存储")))
            }
            Prompt::Favorite(_) => panel = panel.child(quiet("更改这里显示的名称，保留原文件名。")),
            _ => (),
        }
        panel
            .child(space())
            .when(!self.err.is_empty(), |d| {
                d.child(quiet(self.err.clone()).text_color(t::danger()))
            })
            .child(
                row()
                    .justify_end()
                    .gap(px(9.))
                    .child(
                        Button::new("cancel", "取消")
                            .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                    )
                    .child(
                        Button::new("apply", ok)
                            .variant(if danger {
                                ButtonVariant::Destructive
                            } else {
                                ButtonVariant::Primary
                            })
                            .on_click(cx.listener(|s, _, w, cx| s.confirm(w, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod key_tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn default_keys_are_distinct_and_avoid_desktop_and_ime_chords() {
        let mut seen = std::collections::HashSet::new();
        for (title, key, _) in keys() {
            if key.is_empty() {
                continue;
            }
            assert!(seen.insert(key), "{title} {key}");
            assert_eq!(binding_warning(key), None, "{title}");
        }
        for combo in ["ctrl+alt+c", "ctrl+alt+n", "ctrl+space", "ctrl+alt+escape"] {
            assert!(binding_warning(combo).is_some());
        }
        assert_eq!(binding_warning("ctrl+alt+u"), None);
    }
}
