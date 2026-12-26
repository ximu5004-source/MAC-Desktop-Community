//! Navigation and the layout of directory contents are independent of HWNDs.
//! Paths, not row numbers, own selections, so live re-sorts do not move them.
use crate::{
    Hit, Item, Kind, Scope,
    item::{Order, at, natural, suffix},
    names,
};
use desktop_kit::{
    assets::Icon,
    profile::{self, Look},
};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    collections::{BTreeMap, HashMap, HashSet, VecDeque},
    ops::Range,
    path::{Path, PathBuf},
};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub enum Place {
    #[default]
    Home,
    Folder(PathBuf),
    Computer,
    Recycle,
    Recent,
    Shelf,
    Tag(String),
    Remote {
        key: String,
        sub: String,
    },
    Search {
        root: PathBuf,
        scope: Scope,
        query: String,
    },
    Archive {
        file: PathBuf,
        sub: String,
    },
}
pub fn name(p: &Path) -> String {
    p.file_name()
        .unwrap_or(p.as_os_str())
        .to_string_lossy()
        .to_string()
}
impl Place {
    pub fn label(&self) -> String {
        match self {
            Self::Home => "个人主页".into(),
            Self::Computer => "这台电脑".into(),
            Self::Recycle => "回收站".into(),
            Self::Recent => "最近使用".into(),
            Self::Shelf => "暂存架".into(),
            Self::Tag(s) => s.clone(),
            Self::Remote { key, sub } if key.starts_with("portable://") && sub.is_empty() => {
                crate::remote::portable::title(key)
            }
            Self::Remote { key, sub } => {
                if sub.is_empty() {
                    crate::remote::address(key)
                        .ok()
                        .and_then(|u| u.host_str().map(str::to_owned))
                        .unwrap_or_else(|| "服务器".into())
                } else {
                    sub.rsplit('/').next().unwrap_or(sub).into()
                }
            }
            Self::Folder(p) => name(p),
            Self::Search { query, .. } => format!("搜索 “{query}”"),
            Self::Archive { file, sub } => {
                if sub.is_empty() {
                    name(file)
                } else {
                    sub.rsplit('/').next().unwrap_or_default().into()
                }
            }
        }
    }
    pub fn icon(&self) -> Icon {
        match self {
            Self::Home => Icon::Home,
            Self::Computer => Icon::KfDesktop,
            Self::Recycle => Icon::Trash,
            Self::Recent => Icon::Clock,
            Self::Shelf => Icon::Tray,
            Self::Tag(_) => Icon::Tag,
            Self::Remote { key, .. } if key.starts_with("portable://") => Icon::Drive,
            Self::Remote { .. } => Icon::Network,
            Self::Folder(_) => Icon::Folder,
            Self::Search { .. } => Icon::Search,
            Self::Archive { .. } => Icon::Package,
        }
    }
    pub fn location(&self) -> Option<&Path> {
        match self {
            Self::Folder(dir) => Some(dir),
            Self::Search { root, .. } => Some(root),
            Self::Archive { file, .. } => file.parent(),
            _ => None,
        }
    }
    pub fn writable(&self) -> Option<&Path> {
        if let Self::Folder(dir) = self {
            Some(dir)
        } else {
            None
        }
    }
    pub fn virtual_files(&self) -> bool {
        matches!(
            self,
            Self::Archive { .. } | Self::Recycle | Self::Remote { .. }
        )
    }
    pub fn parent(&self) -> Option<Self> {
        Some(match self {
            Self::Home => return None,
            Self::Folder(p) => p
                .parent()
                .map(|p| Self::Folder(p.to_owned()))
                .unwrap_or(Self::Computer),
            Self::Search { root, .. } => Self::Folder(root.clone()),
            Self::Remote { key, sub } if !sub.is_empty() => Self::Remote {
                key: key.clone(),
                sub: sub.rsplit_once('/').map(|r| r.0).unwrap_or_default().into(),
            },
            Self::Archive { file, sub } if sub.is_empty() => Self::Folder(file.parent()?.into()),
            Self::Archive { file, sub } => Self::Archive {
                file: file.clone(),
                sub: sub.rsplit_once('/').map(|r| r.0).unwrap_or_default().into(),
            },
            _ => Self::Home,
        })
    }
    pub fn key(&self) -> String {
        match self {
            Self::Folder(p) => names::key(p),
            Self::Archive { .. } => "@archive".into(),
            Self::Search { .. } => "@search".into(),
            _ => format!("@{}", self.label()),
        }
    }
}
#[derive(Debug, Clone, Copy, Default, Serialize, Deserialize, PartialEq, Eq)]
pub enum View {
    Icons,
    List,
    #[default]
    Details,
    Columns,
    Photos,
}
impl View {
    pub const ALL: [Self; 5] = [
        Self::Icons,
        Self::List,
        Self::Details,
        Self::Columns,
        Self::Photos,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::Icons => "图标",
            Self::List => "列表",
            Self::Details => "详细信息",
            Self::Columns => "分栏",
            Self::Photos => "照片",
        }
    }
    pub fn icon(self) -> Icon {
        match self {
            Self::Icons => Icon::ViewGrid,
            Self::List => Icon::ViewList,
            Self::Details => Icon::Details,
            Self::Columns => Icon::Columns,
            Self::Photos => Icon::Image,
        }
    }
    pub fn tile(self) -> bool {
        matches!(self, Self::Icons | Self::Photos)
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Sort {
    pub order: Order,
    pub descending: bool,
}
impl Sort {
    pub fn new(order: Order) -> Self {
        Self {
            order,
            descending: matches!(order, Order::Size | Order::Created | Order::Modified),
        }
    }
    pub fn cmp(self, a: &Item, b: &Item) -> Ordering {
        let primary = match self.order {
            Order::Name => natural(&a.folded, &b.folded),
            Order::Modified => a.modified.cmp(&b.modified),
            Order::Created => a.created.cmp(&b.created),
            Order::Kind => a.kind.cmp(&b.kind),
            Order::Size => a.size.cmp(&b.size),
            Order::Extension => a.extension.cmp(&b.extension),
            Order::Location => a.path.parent().cmp(&b.path.parent()),
            key => key.compare_detail(a, b),
        };
        if self.descending {
            primary.reverse()
        } else {
            primary
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Arrangement {
    pub view: View,
    pub size: u16,
    pub sort: Vec<Sort>,
    pub group: Option<Order>,
    pub folders_first: bool,
    pub columns: Vec<Order>,
    pub widths: Vec<u16>,
}
impl Default for Arrangement {
    fn default() -> Self {
        Self {
            view: View::Details,
            size: 72,
            sort: vec![Sort::new(Order::Name)],
            group: None,
            folders_first: true,
            columns: vec![Order::Modified, Order::Size, Order::Kind],
            widths: vec![150, 92, 120],
        }
    }
}
impl Arrangement {
    pub fn normalize(&mut self) {
        self.size = self.size.clamp(32, 256);
        self.sort.truncate(Order::ALL.len());
        if self.sort.is_empty() {
            self.sort.push(Sort::new(Order::Name))
        }

        let mut unique = Vec::new();
        let mut widths = Vec::new();
        for (i, field) in self.columns.iter().copied().enumerate() {
            if field != Order::Name && !unique.contains(&field) {
                unique.push(field);
                widths.push(*self.widths.get(i).unwrap_or(&104));
            }
        }
        self.columns = unique;
        self.widths = widths;

        for w in &mut self.widths {
            *w = (*w).clamp(64, 520)
        }
    }
    pub fn move_column(&mut self, from: usize, to: usize) {
        if from == to || from >= self.columns.len() || to >= self.columns.len() {
            return;
        }
        self.normalize();
        if from >= self.columns.len() || to >= self.columns.len() {
            return;
        }
        let name = self.columns.remove(from);
        let width = self.widths.remove(from);
        self.columns.insert(to, name);
        self.widths.insert(to, width);
    }
    pub fn by(&mut self, order: Order, secondary: bool) {
        let mut current = Sort::new(order);
        if let Some(i) = self.sort.iter().position(|s| s.order == order) {
            let prev = self.sort.remove(i);
            current.descending = !prev.descending;
        }
        if !secondary {
            self.sort.clear();
        }
        self.sort.push(current)
    }
    pub fn sorts_by_details(&self) -> bool {
        self.group.is_some_and(Order::extra) || self.sort.iter().any(|key| key.order.extra())
    }
    pub fn needs_details(&self, f: &Item) -> bool {
        f.details.is_none()
            && (self.group.is_some_and(|o| o.requires(f))
                || self.sort.iter().any(|key| key.order.requires(f)))
    }
    pub fn group(&self, item: &Item) -> String {
        if self.view == View::Photos {
            return if item.is_folder() {
                "文件夹".into()
            } else {
                at(item.modified, "%Y 年 %m 月")
            };
        }
        let Some(field) = self.group else {
            return String::new();
        };
        if self.folders_first && item.is_folder() {
            return "文件夹".into();
        }
        match field {
            Order::Name => item
                .name
                .chars()
                .next()
                .map(|c| c.to_uppercase().to_string())
                .unwrap_or_default(),
            Order::Modified => at(item.modified, "%Y 年 %m 月"),
            Order::Created => at(item.created, "%Y 年 %m 月"),
            Order::Kind => item.kind.name().into(),
            Order::Location => item
                .path
                .parent()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            Order::Size => match item.size {
                0 => "空文件",
                1..=1023 => "不足 1 KB",
                1024..=1048575 => "1 KB 至 1 MB",
                1048576..=104857599 => "1 MB 至 100 MB",
                104857600..=1073741823 => "100 MB 至 1 GB",
                _ => "1 GB 以上",
            }
            .into(),
            Order::Packed | Order::Ratio | Order::Dimensions | Order::Length | Order::Target => {
                field.detail(item).unwrap_or_else(|| "其他".into())
            }
            Order::Extension => {
                if item.extension.is_empty() {
                    "无扩展名".into()
                } else {
                    item.extension.to_uppercase()
                }
            }
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Session {
    pub first: Place,
    pub second: Option<Place>,
    pub title: String,
    pub pinned: bool,
}
#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub path: PathBuf,
    pub title: String,
}
impl Bookmark {
    pub fn new(path: PathBuf) -> Self {
        Self {
            title: name(&path),
            path,
        }
    }
    pub fn icon(&self) -> Icon {
        let label = self.title.as_str();
        match label {
            "桌面" => Icon::KfDesktop,
            "下载" => Icon::Download,
            "文稿" => Icon::FtDoc,
            "图片" => Icon::Image,
            "音乐" => Icon::KfMusic,
            "影片" => Icon::Film,
            "个人文件夹" => Icon::Person,
            _ => Icon::Folder,
        }
    }
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub look: Look,
    pub sidebar: bool,
    pub sidebar_width: u16,
    pub preview: bool,
    pub preview_width: u16,
    pub tabs_side: bool,
    pub show_status: bool,
    pub hidden: bool,
    pub extensions: bool,
    pub open_archives: bool,
    pub thumbnails: bool,
    pub auto_icons: bool,
    pub single_click: bool,
    pub double_close: bool,
    pub reopen: bool,
    pub home: bool,
    pub home_drives: bool,
    pub home_recent: bool,
    pub home_bookmarks: bool,
    pub single_window: bool,
    pub window_api: bool,
    pub remember_recent: bool,
    pub favorites: Vec<Bookmark>,
    pub shelf: Vec<PathBuf>,
    pub recent: Vec<PathBuf>,
    pub recent_dirs: Vec<PathBuf>,
    pub tags: BTreeMap<String, Vec<PathBuf>>,
    pub folders: HashMap<String, Arrangement>,
    pub default: Arrangement,
    pub last: Vec<Session>,
    pub workspaces: BTreeMap<String, Vec<Session>>,
    pub search_scope: Scope,
    pub show_kb: bool,
    pub confirm_trash: bool,
    pub verify_copy: bool,
    pub shortcuts: HashMap<String, String>,
    pub parts: [Option<Vec<String>>; 3],
}
impl Default for Settings {
    fn default() -> Self {
        Self {
            look: Look::default(),
            sidebar: true,
            sidebar_width: 201,
            preview: false,
            preview_width: 268,
            tabs_side: false,
            show_status: true,
            hidden: false,
            extensions: true,
            open_archives: true,
            thumbnails: true,
            auto_icons: true,
            single_click: false,
            double_close: false,
            reopen: false,
            home: true,
            home_drives: true,
            home_recent: true,
            home_bookmarks: true,
            single_window: true,
            window_api: false,
            remember_recent: true,
            favorites: crate::scan::locations()
                .into_iter()
                .take(5)
                .map(|(title, path)| Bookmark {
                    title: title.into(),
                    path,
                })
                .collect(),
            recent: vec![],
            recent_dirs: vec![],
            shelf: vec![],
            tags: BTreeMap::new(),
            folders: HashMap::new(),
            default: Default::default(),
            last: vec![],
            workspaces: BTreeMap::new(),
            search_scope: Scope::Subfolders,
            show_kb: false,
            confirm_trash: true,
            verify_copy: false,
            shortcuts: HashMap::new(),
            parts: Default::default(),
        }
    }
}
impl Settings {
    pub fn file() -> PathBuf {
        profile::directory().join("files-v1.json")
    }
    pub fn load() -> anyhow::Result<Self> {
        let mut v = profile::read::<Self>(&Self::file())?.unwrap_or_default();
        v.normalize();
        Ok(v)
    }
    pub fn normalize(&mut self) {
        let v = self;
        v.default.normalize();
        for a in v.folders.values_mut() {
            a.normalize()
        }
        v.sidebar_width = v.sidebar_width.clamp(150, 320);
        v.preview_width = v.preview_width.clamp(205, 520);
        v.last.truncate(48);
    }
    pub fn write(&self) -> anyhow::Result<()> {
        profile::save(&Self::file(), self)
    }
    pub fn start(&self) -> Place {
        if self.home {
            Place::Home
        } else {
            Place::Folder(crate::scan::home())
        }
    }
    pub fn layout(&self, place: &Place) -> (Arrangement, bool) {
        if let Some(chosen) = self.folders.get(&place.key()) {
            return (chosen.clone(), true);
        }
        if let Place::Folder(path) = place {
            for ancestor in path.ancestors().skip(1) {
                if let Some(above) = self.folders.get(&names::key(ancestor)) {
                    let mut selected = above.clone();
                    selected.group = self.default.group;
                    return (selected, true);
                }
            }
        }
        let mut fallback = self.default.clone();
        match place {
            Place::Archive { file, .. } if crate::archives::editable(file) => {
                fallback.columns = vec![Order::Size, Order::Packed, Order::Ratio, Order::Kind];
                fallback.widths = vec![105, 105, 86, 110];
            }
            Place::Search { .. } => {
                fallback.folders_first = false;
                fallback.columns = vec![Order::Modified, Order::Location, Order::Size];
                fallback.widths = vec![138, 175, 80];
            }
            Place::Recent | Place::Recycle => {
                fallback.folders_first = false;
                fallback.sort = vec![Sort::new(Order::Modified)]
            }
            Place::Home | Place::Computer => {
                fallback.folders_first = false;
                fallback.view = View::Details;
            }
            _ => (),
        }
        (fallback, false)
    }
    pub fn visited(&mut self, p: PathBuf, dir: bool) {
        if !self.remember_recent {
            return;
        }
        let list = if dir {
            &mut self.recent_dirs
        } else {
            &mut self.recent
        };
        list.retain(|v| *v != p);
        list.insert(0, p);
        list.truncate(80);
    }
}
#[derive(Clone, Debug)]
pub struct History {
    pub now: Place,
    pub past: VecDeque<Place>,
    pub future: Vec<Place>,
}
impl History {
    pub fn new(p: Place) -> Self {
        Self {
            now: p,
            past: VecDeque::new(),
            future: vec![],
        }
    }
    pub fn go(&mut self, p: Place) {
        if self.now == p {
            return;
        }
        if !matches!(
            (&self.now, &p),
            (Place::Search { .. }, Place::Search { .. })
        ) {
            self.past.push_back(self.now.clone());
            if self.past.len() > 128 {
                self.past.pop_front();
            }
        }
        self.now = p;
        self.future.clear()
    }
    pub fn back(&mut self) -> bool {
        if let Some(p) = self.past.pop_back() {
            self.future.push(std::mem::replace(&mut self.now, p));
            true
        } else {
            false
        }
    }
    pub fn forward(&mut self) -> bool {
        if let Some(p) = self.future.pop() {
            self.past.push_back(std::mem::replace(&mut self.now, p));
            true
        } else {
            false
        }
    }
}

#[derive(Debug, Clone)]
pub struct Entry {
    pub item: Item,
    pub score: Hit,
    pub family: Option<(u8, String)>,
    pub bin: Option<trash::TrashItem>,
    pub member: Option<String>,
}
impl Entry {
    pub fn file(item: Item) -> Self {
        Self {
            item,
            score: Hit::Exact,
            family: None,
            bin: None,
            member: None,
        }
    }
    pub fn virtual_entry(
        path: PathBuf,
        display: String,
        folder: bool,
        size: u64,
        time: i64,
    ) -> Self {
        let extension = if folder {
            String::new()
        } else {
            suffix(Path::new(&display))
        };
        Self::file(Item {
            kind: Kind::detect(folder, &extension),
            extension,
            path,
            name: display.clone(),
            folded: display.to_lowercase(),
            size,
            modified: time,
            created: time,
            attributes: 0,
            details: None,
        })
    }
    pub fn title(&self, extensions: bool) -> String {
        let item = &self.item;
        if !item.is_folder()
            && (!extensions || matches!(item.extension.as_str(), "lnk" | "url"))
            && let Some(n) = Path::new(&item.name).file_stem()
        {
            n.to_string_lossy().to_string()
        } else {
            item.name.clone()
        }
    }
}
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Line {
    Group { title: String, count: usize },
    Items(Range<usize>),
}
#[derive(Default)]
pub struct Table {
    pub revision: u64,
    pub entries: Vec<Entry>,
    pub visible: Vec<usize>,
    pub rows: Vec<Line>,
    pub collapsed: HashSet<String>,
    pub chosen: HashSet<PathBuf>,
    pub cursor: Option<PathBuf>,
    pub anchor: Option<PathBuf>,
    pub filter: String,
    pub columns: usize,
    pub order: Vec<usize>,
    pub(crate) positions: HashMap<PathBuf, usize>,
    pub(crate) entry_lines: Vec<usize>,
    pub(crate) sum: std::cell::Cell<Option<u64>>,
    pub depth: HashMap<PathBuf, usize>,
}

impl Table {
    pub fn recalc(&mut self, a: &Arrangement, columns: usize) {
        let needle = self.filter.trim().to_lowercase();
        self.order = (0..self.entries.len())
            .filter(|&i| {
                let f = &self.entries[i].item;
                (a.view != View::Photos
                    || matches!(f.kind, Kind::Folder | Kind::Image | Kind::Video))
                    && (needle.is_empty() || f.folded.contains(&needle))
            })
            .collect();
        let entries = &self.entries;
        self.order.sort_unstable_by(|&ai, &bi| {
            let (x, y) = (&entries[ai], &entries[bi]);
            let (left, right) = (&x.item, &y.item);
            let mut result = x.family.cmp(&y.family).then(x.score.cmp(&y.score));
            if a.folders_first {
                result = result.then_with(|| right.is_folder().cmp(&left.is_folder()))
            }
            if a.view == View::Photos {
                result = result.then_with(|| right.modified.cmp(&left.modified))
            }
            for s in &a.sort {
                result = result.then_with(|| s.cmp(left, right))
            }
            result.then_with(|| Order::Name.cmp(left, right))
        });
        if !self.depth.is_empty() {
            let mut groups: HashMap<&Path, Vec<usize>> = HashMap::new();
            let mut roots = Vec::new();
            for &i in &self.order {
                let p = self.entries[i].item.path.as_path();
                if self.depth.contains_key(p)
                    && let Some(parent) = p.parent()
                {
                    groups.entry(parent).or_default().push(i)
                } else {
                    roots.push(i)
                }
            }
            self.order.clear();
            roots.reverse();
            while let Some(i) = roots.pop() {
                self.order.push(i);
                if let Some(children) = groups.remove(self.entries[i].item.path.as_path()) {
                    roots.extend(children.into_iter().rev())
                }
            }
        }
        self.reflow(a, columns)
    }
    pub fn position_of(&self, path: &Path) -> Option<usize> {
        self.positions.get(path).copied()
    }
    pub fn reflow(&mut self, a: &Arrangement, columns: usize) {
        use std::sync::atomic::{AtomicU64, Ordering};
        static VERSION: AtomicU64 = AtomicU64::new(1);
        self.revision = VERSION.fetch_add(1, Ordering::Relaxed);
        self.rebuild_rows(a, columns);
        self.positions.clear();
        self.positions.reserve(self.visible.len());
        for (pos, &i) in self.visible.iter().enumerate() {
            self.positions
                .entry(self.entries[i].item.path.clone())
                .or_insert(pos);
        }
        self.index_rows();
        self.sum.set(None);
    }
    fn index_rows(&mut self) {
        self.entry_lines.clear();
        self.entry_lines.reserve(self.visible.len());
        for (i, row) in self.rows.iter().enumerate() {
            if let Line::Items(slots) = row {
                self.entry_lines.extend(std::iter::repeat_n(i, slots.len()))
            }
        }
    }
    // A resize changes row breaks, not the ordering, classification or
    // lookup by path. Reusing those keeps the UI off the filesystem.
    pub fn resize(&mut self, columns: usize) {
        let columns = columns.max(1);
        if self.columns == columns {
            return;
        }
        self.columns = columns;
        let mut rows = Vec::new();
        let mut start = 0usize;
        let mut end = 0usize;
        for row in &self.rows {
            match row {
                Line::Group { .. } => {
                    push_lines(&mut rows, start, end, columns);
                    rows.push(row.clone());
                    start = end
                }
                Line::Items(r) => end = r.end,
            }
        }
        push_lines(&mut rows, start, end, columns);
        self.rows = rows;
        self.index_rows();
    }
    fn rebuild_rows(&mut self, a: &Arrangement, columns: usize) {
        self.columns = columns.max(1);
        self.visible.clear();
        self.rows.clear();
        if a.group.is_none()
            && a.view != View::Photos
            && self
                .order
                .first()
                .is_none_or(|&i| self.entries[i].family.is_none())
        {
            self.visible.extend_from_slice(&self.order);
            push_lines(&mut self.rows, 0, self.visible.len(), self.columns);
            return;
        }
        // Track each group's first appearance to keep the sort order stable.
        let mut groups: Vec<(String, Vec<usize>)> = Vec::new();
        let mut index = HashMap::new();
        for &i in &self.order {
            let e = &self.entries[i];
            let title = if let Some(f) = &e.family {
                f.1.clone()
            } else {
                a.group(&e.item)
            };
            let n = *index.entry(title.clone()).or_insert_with(|| {
                groups.push((title, Vec::new()));
                groups.len() - 1
            });
            groups[n].1.push(i)
        }
        for (title, entries) in groups {
            if !title.is_empty() {
                self.rows.push(Line::Group {
                    title: title.clone(),
                    count: entries.len(),
                });
                if self.collapsed.contains(&title) {
                    continue;
                }
            }
            let start = self.visible.len();
            self.visible.extend(entries);
            push_lines(&mut self.rows, start, self.visible.len(), self.columns)
        }
    }
    pub fn prune(&mut self) {
        self.sum.set(None);
        let paths = &self.positions;
        self.chosen.retain(|p| paths.contains_key(p));
        if self.anchor.as_ref().is_some_and(|p| !paths.contains_key(p)) {
            self.anchor = None
        }
        if self.cursor.as_ref().is_some_and(|p| !paths.contains_key(p)) {
            self.cursor = None
        }
    }
    pub fn replace_selected(&mut self, paths: HashSet<PathBuf>) {
        self.chosen = paths;
        self.prune();
        self.cursor = self
            .chosen
            .iter()
            .min_by_key(|p| self.positions.get(*p))
            .cloned();
        self.anchor = self.cursor.clone()
    }
    pub fn selected_size(&self) -> u64 {
        if let Some(value) = self.sum.get() {
            return value;
        }
        let total = self
            .chosen
            .iter()
            .filter_map(|p| self.positions.get(p))
            .map(|&i| self.entry(i).item.size)
            .fold(0u64, u64::saturating_add);
        self.sum.set(Some(total));
        total
    }
    pub fn clear(&mut self) {
        self.sum.set(None);
        self.chosen.clear();
        self.cursor = None;
        self.anchor = None
    }
    pub fn cursor_position(&self) -> Option<usize> {
        let path = self.cursor.as_ref()?;
        self.positions.get(path).copied()
    }
    pub fn focused(&self) -> Option<&Entry> {
        self.cursor_position().map(|i| self.entry(i))
    }
    pub fn entry(&self, pos: usize) -> &Entry {
        &self.entries[self.visible[pos]]
    }
    pub fn pick(&mut self, pos: usize, append: bool, range: bool) {
        if pos >= self.visible.len() {
            return;
        }
        self.sum.set(None);
        let dst = self.entry(pos).item.path.clone();
        if !append {
            self.chosen.clear()
        }
        if range {
            let start = self
                .anchor
                .as_ref()
                .and_then(|p| self.positions.get(p).copied())
                .unwrap_or(pos);
            for j in start.min(pos)..=start.max(pos) {
                self.chosen
                    .insert(self.entries[self.visible[j]].item.path.clone());
            }
        } else {
            self.anchor = Some(dst.clone());
            if !self.chosen.remove(&dst) {
                self.chosen.insert(dst.clone());
            }
        }
        self.cursor = if self.chosen.contains(&dst) {
            Some(dst)
        } else {
            self.chosen.iter().next().cloned()
        }
    }
    pub fn select_all(&mut self, invert: bool) {
        self.sum.set(None);
        for &i in &self.visible {
            let path = &self.entries[i].item.path;
            if !invert || !self.chosen.remove(path) {
                self.chosen.insert(path.clone());
            }
        }
        self.cursor = self
            .visible
            .iter()
            .map(|&i| &self.entries[i].item.path)
            .find(|p| self.chosen.contains(*p))
            .cloned();
        self.anchor = self.cursor.clone()
    }
    pub fn selected(&self) -> impl Iterator<Item = &Entry> {
        let sparse = self.chosen.len() * 8 < self.visible.len();
        let mut picks = Vec::new();
        if sparse {
            picks.extend(
                self.chosen
                    .iter()
                    .filter_map(|p| self.positions.get(p).copied()),
            );
            picks.sort_unstable();
        }
        picks.into_iter().map(|i| self.entry(i)).chain(
            self.visible
                .iter()
                .take(if sparse { 0 } else { self.visible.len() })
                .map(|&i| &self.entries[i])
                .filter(|e| self.chosen.contains(&e.item.path)),
        )
    }
    pub fn paths(&self) -> Vec<PathBuf> {
        self.selected()
            .filter(|e| e.member.is_none())
            .map(|e| e.item.path.clone())
            .collect()
    }
    pub fn find_row(&self, cursor: usize) -> Option<usize> {
        self.entry_lines.get(cursor).copied()
    }
    pub fn next(&mut self, delta: isize, extend: bool) -> Option<usize> {
        let start = self
            .cursor_position()
            .map(|i| i.saturating_add_signed(delta))
            .unwrap_or(0);
        let end = start.min(self.visible.len().checked_sub(1)?);
        self.pick(end, false, extend);
        self.find_row(end)
    }
}
fn push_lines(rows: &mut Vec<Line>, start: usize, end: usize, columns: usize) {
    for n in (start..end).step_by(columns) {
        rows.push(Line::Items(n..end.min(n + columns)))
    }
}
pub fn projected(place: &Place, from: &Path, to: &Path) -> Option<Place> {
    let Place::Folder(next) = place else {
        return None;
    };
    if next == from.parent()? {
        return to.parent().map(|p| Place::Folder(p.to_owned()));
    }
    let rel = next.strip_prefix(from).ok()?;
    Some(Place::Folder(to.join(rel)))
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Difference {
    Missing,
    Newer,
    Older,
    Changed,
    Type,
}
impl Difference {
    pub fn text(self) -> &'static str {
        match self {
            Self::Missing => "仅在此处",
            Self::Newer => "较新",
            Self::Older => "较旧",
            Self::Changed => "大小不同",
            Self::Type => "类型不同",
        }
    }
}
pub fn differences(left: &[Entry], right: &[Entry]) -> HashMap<PathBuf, Difference> {
    let index: HashMap<&str, &Item> = right
        .iter()
        .map(|e| (e.item.folded.as_str(), &e.item))
        .collect();
    left.iter()
        .filter_map(|e| {
            let a = &e.item;
            let diff = match index.get(a.folded.as_str()) {
                None => Difference::Missing,
                Some(b) if b.is_folder() != a.is_folder() => Difference::Type,
                Some(_) if a.is_folder() => return None,
                Some(b) if a.modified > b.modified => Difference::Newer,
                Some(b) if a.modified < b.modified => Difference::Older,
                Some(b) if a.size != b.size => Difference::Changed,
                _ => return None,
            };
            Some((a.path.clone(), diff))
        })
        .collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn entry(k: usize) -> Entry {
        let p = format!("文件{k}.jpg");
        Entry::virtual_entry(
            Path::new("C:\\相册").join(&p),
            p,
            false,
            k as u64,
            (k % 99) as i64,
        )
    }
    #[test]
    fn partial_queries_make_one_history_entry() {
        let mut h = History::new(Place::Home);
        for i in 0..50 {
            h.go(Place::Search {
                root: "C:\\".into(),
                scope: Scope::Computer,
                query: i.to_string(),
            })
        }
        assert_eq!(h.past.len(), 1);
        assert!(h.back());
        assert_eq!(h.now, Place::Home);
        assert!(h.forward());
        h.back();
        h.go(Place::Shelf);
        assert!(!h.forward());
    }
    #[test]
    fn grouping_does_not_leak_into_children() {
        let root = PathBuf::from("E:\\工作");
        let mut s = Settings::default();
        s.folders.insert(
            names::key(&root),
            Arrangement {
                view: View::Columns,
                group: Some(Order::Size),
                ..Default::default()
            },
        );
        let (v, remembered) = s.layout(&Place::Folder(root.join("进度/一组")));
        assert!(remembered);
        assert_eq!(v.view, View::Columns);
        assert_eq!(v.group, None);
    }
    #[test]
    fn selection_by_path_after_directory_update_and_collapse() {
        let mut list = Table {
            entries: (1..=55).rev().map(entry).collect(),
            ..Default::default()
        };
        let mut a = Arrangement::default();
        list.recalc(&a, 4);
        list.pick(6, false, false);
        list.pick(10, false, true);
        list.pick(12, true, false);
        assert_eq!(list.chosen.len(), 6);
        let paths = list.paths();
        a.by(Order::Size, false);
        list.recalc(&a, 3);
        assert_eq!(list.paths(), paths.into_iter().rev().collect::<Vec<_>>());
        a.group = Some(Order::Kind);
        list.recalc(&a, 3);
        list.collapsed.insert(a.group(&entry(1).item));
        list.reflow(&a, 4);
        list.prune();
        assert_eq!(list.rows.len(), 1);
        assert!(list.chosen.is_empty());
    }
    #[test]
    fn cached_size_and_row_lookup_survive_filter_resize_and_collapse() {
        let mut t = Table {
            entries: (1..=83).map(entry).collect(),
            ..Default::default()
        };
        for group in [None, Some(Order::Kind), Some(Order::Size)] {
            let a = Arrangement {
                group,
                ..Arrangement::default()
            };
            t.recalc(&a, 1);
            for cols in [5, 2, 11, 1] {
                t.resize(cols);
                for i in 0..t.visible.len() {
                    let at = t.find_row(i).unwrap();
                    assert!(
                        matches!(&t.rows[at],Line::Items(range) if range.contains(&i)&&range.len()<=cols)
                    );
                    t.pick(i, false, false);
                    assert_eq!(t.selected_size(), t.entry(i).item.size);
                }
                t.select_all(false);
                assert_eq!(
                    t.selected_size(),
                    t.entries.iter().map(|e| e.item.size).sum::<u64>()
                );
                t.select_all(true);
                assert_eq!(t.selected_size(), 0);
            }
        }
    }
    #[test]
    fn paired_path_and_diff() {
        let left = Path::new(r"C:\旧\资源");
        let right = Path::new(r"E:\新\资源");
        assert_eq!(
            projected(&Place::Folder(left.join("图片")), left, right),
            Some(Place::Folder(right.join("图片")))
        );
        let mut changed = entry(3);
        changed.item.size = 50;
        let diffs = differences(&[entry(1), entry(2), entry(3)], &[entry(2), changed]);
        assert_eq!(diffs.len(), 2);
        assert_eq!(diffs[&entry(3).item.path], Difference::Changed);
    }
    #[test]
    #[ignore = "large synthetic folder benchmark"]
    fn hundred_thousand() {
        let mut list = Table {
            entries: (0..100000)
                .map(|n| entry(1 + ((n * 57179usize) % 100000)))
                .collect(),
            ..Default::default()
        };
        let now = std::time::Instant::now();
        let mut a = Arrangement::default();
        list.recalc(&a, 1);
        assert_eq!(list.rows.len(), 100000);
        list.pick(99999, false, false);
        let sorted = now.elapsed();
        a.by(Order::Size, false);
        list.recalc(&a, 7);
        assert_eq!(list.cursor_position(), Some(0));
        assert_eq!(list.rows.len(), 14286);
        eprintln!(
            "100k name {:?}, second order {:?}",
            sorted,
            now.elapsed() - sorted
        );
        let started = std::time::Instant::now();
        for i in 0..10000 {
            let pos = i * 7;
            list.pick(pos, false, false);
            assert_eq!(list.cursor_position(), Some(pos));
            assert_eq!(list.find_row(pos), Some(i));
            assert_eq!(list.selected_size(), list.entry(pos).item.size);
        }
        let single = started.elapsed();
        list.select_all(false);
        let expected = list.entries.iter().map(|e| e.item.size).sum::<u64>();
        assert_eq!(list.selected_size(), expected);
        let repaint = std::time::Instant::now();
        for _ in 0..10_000 {
            assert_eq!(std::hint::black_box(&list).selected_size(), expected)
        }
        eprintln!(
            "10k pick + row + stats {:?}, 10k redraw reads {:?}",
            single,
            repaint.elapsed()
        );
    }
}
