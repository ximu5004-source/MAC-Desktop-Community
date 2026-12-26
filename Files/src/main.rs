#![windows_subsystem = "windows"]
use desktop_files::model::View;
use desktop_files::{
    Item, Kind, Scope, Summary, archives,
    item::{Order, at, bytes},
    jobs::{Job, Progress, Transfer, Undo},
    listing::{self, Message, Request, Worker},
    model::*,
    names::{self, Naming},
    native,
    player::Player,
    preferences::Section,
    preview::{self, Preview},
    scan,
};
use desktop_kit::ui::Surface;
use desktop_kit::{
    assets::{Assets, Icon},
    profile::Palette,
    scrollbar::{ScrollbarDrag, scrollbar},
    text_input::{InputEvent, TextInput},
    theme as t,
    ui::{self, *},
};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet, VecDeque},
    ffi::OsString,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
mod archive_ui;
mod backup;
mod bridge;
mod browser;
mod commands;
mod config;
mod customize;
mod drops;
mod facts;
mod feedback;
mod flow;
mod inspect;
mod integration;
mod interactions;
mod items;
#[cfg(all(test, feature = "visual-tests"))]
mod live;
mod menus;
mod operations;
mod palette;
mod reading;
mod render;
mod search_options;
mod servers;

#[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
struct Start {
    place: Option<Place>,
    select: Option<PathBuf>,
    properties: bool,
    new_window: bool,
    #[serde(default)]
    settings: Option<Section>,
}
impl Start {
    fn path(value: OsString) -> PathBuf {
        let p = PathBuf::from(value);
        std::path::absolute(&p).unwrap_or(p)
    }
    fn arguments(values: Vec<OsString>) -> Self {
        let mut s = Self::default();
        let mut args = values.into_iter();
        while let Some(arg) = args.next() {
            let raw = arg.to_string_lossy();
            match raw.to_ascii_lowercase().as_str() {
                "--settings" => {
                    s.settings = Some(
                        args.next()
                            .and_then(|arg| Section::parse(arg.to_str()?))
                            .unwrap_or(Section::General),
                    );
                }
                "--folder" => {
                    if let Some(raw) = args.next() {
                        s.place = Some(Place::Folder(Self::path(raw)))
                    }
                }
                "--new-window" | "-n" => s.new_window = true,
                "--properties" | "--select" | "/select," => {
                    if let Some(v) = args.next() {
                        let p = Self::path(v);
                        s.properties = raw == "--properties";
                        s.place = Some(Place::Folder(p.parent().unwrap_or(&p).to_owned()));
                        s.select = Some(p);
                    }
                }
                "--search" | "-s" => {
                    if let Some(v) = args.next() {
                        let root = s
                            .place
                            .as_ref()
                            .and_then(Place::location)
                            .map(PathBuf::from);
                        let scope = if root.is_some() {
                            Scope::Subfolders
                        } else {
                            Scope::Computer
                        };
                        s.place = Some(Place::Search {
                            root: root.unwrap_or_else(scan::home),
                            scope,
                            query: v.to_string_lossy().into_owned(),
                        })
                    }
                }
                "shell:recyclebinfolder" | "shell:::{645ff040-5081-101b-9f08-00aa002f954e}" => {
                    s.place = Some(Place::Recycle)
                }
                "shell:mycomputerfolder" | "shell:::{20d04fe0-3aea-1069-a2d8-08002b30309d}" => {
                    s.place = Some(Place::Computer)
                }
                "shell:downloads" => {
                    s.place = scan::locations()
                        .into_iter()
                        .find(|v| v.0 == "下载")
                        .map(|v| Place::Folder(v.1))
                }
                "--home" | "shell:homefolder" => s.place = Some(Place::Home),
                "shell:recent" => s.place = Some(Place::Recent),
                "--tab" | "-t" => (),
                _ if !raw.starts_with('-') => {
                    let p = Self::path(arg);
                    if scan::network_location(&p) {
                        s.place = Some(if archives::supported(&p) {
                            Place::Archive {
                                file: p,
                                sub: String::new(),
                            }
                        } else {
                            Place::Folder(p)
                        });
                    } else if archives::supported(&p) && !p.is_dir() {
                        s.place = Some(Place::Archive {
                            file: p,
                            sub: String::new(),
                        })
                    } else if p.is_file() {
                        s.place = p.parent().map(|p| Place::Folder(p.into()));
                        s.select = Some(p)
                    } else {
                        s.place = Some(Place::Folder(p))
                    }
                }
                _ => (),
            }
        }
        if s.place.is_some() {
            s.settings = None;
        }
        s
    }
}
fn main() {
    let args = std::env::args_os().skip(1).collect::<Vec<_>>();
    if args
        .first()
        .is_some_and(|a| a == desktop_files::menu_host::HOST)
    {
        std::process::exit(desktop_files::menu_host::host())
    }
    if args.first().is_some_and(|a| a == "--remove-folder-menu") {
        if integration::uninstall().is_err() {
            std::process::exit(1)
        }
        return;
    }
    if args.first().is_some_and(|a| a == "--api") {
        if bridge::api(args.get(1)).is_err() {
            std::process::exit(1)
        }
        return;
    }
    let start = Start::arguments(args);
    let inbox = match desktop_kit::instance::listen(bridge::ENDPOINT) {
        Ok(rx) => Some(rx),
        Err(_) => {
            if bridge::forward(&start) {
                return;
            }
            None
        }
    };
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx| {
            ui::setup(cx);
            search_options::start();
            open_window(start, cx);
            if let Some(rx) = inbox {
                bridge::serve(rx, cx)
            }
            cx.activate(true);
        });
}
fn open_window(start: Start, cx: &mut App) -> Option<WindowHandle<Browser>> {
    let options = ui::options("文件", (1148., 742.), (690., 455.), cx);
    let opened = cx.open_window(options, move |w, cx| {
        cx.new(|cx| Browser::new(start, w, cx))
    });
    match opened {
        Ok(h) => Some(h),
        Err(e) => {
            eprintln!("文件窗口未能打开 {e}");
            if cx.windows().is_empty() {
                cx.quit()
            }
            None
        }
    }
}
type Cx<'a> = Context<'a, Browser>;
type PaneId = u64;
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Field {
    None,
    Path,
    Search,
    Filter,
    Prompt,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum MenuKind {
    Files,
    Background,
    Sort,
    Group,
    Section,
    Drop(drops::Allowed),
    View,
    More,
    Tab(usize),
    Favorite(usize),
    History,
    Spaces,
    Filter,
    Column(usize),
    Tag,
}
#[derive(Clone, Debug)]
struct Menu {
    files: Option<std::sync::Arc<drops::Offer>>,
    kind: MenuKind,
    at: Point<Pixels>,
    selection: usize,
}
#[derive(Clone, Debug)]
enum Prompt {
    Palette,
    New(bool),
    Collect(PathBuf, Vec<PathBuf>),
    Paste(PathBuf, desktop_files::paste::Paste),
    Rename(Vec<PathBuf>),
    Archive(Vec<PathBuf>),
    ArchiveKey(PathBuf),
    ModifyZip(PathBuf, archives::Change),
    Trash(Vec<PathBuf>),
    OpenIn(native::Program, Vec<PathBuf>),
    Workspace,
    TabName(usize),
    Favorite(usize),
    Tag(Vec<PathBuf>),
    RenameFormat(Vec<PathBuf>),
    Shortcut(String),
}
#[derive(Clone, Debug)]
enum Drag {
    Files {
        pos: Point<Pixels>,
        pane: PaneId,
        row: usize,
    },
    Resize {
        start: f32,
        width: f32,
        which: Width,
    },
    Selection {
        start: Point<Pixels>,
        current: Point<Pixels>,
        pane: PaneId,
        base: HashSet<PathBuf>,
    },
}
#[derive(Clone, Copy, Debug)]
enum Width {
    Sidebar,
    Inspector,
    Split,
    Column(PaneId, usize),
}

struct Pane {
    id: PaneId,
    history: History,
    layout: Arrangement,
    explicit: bool,
    table: Table,
    expanded: HashSet<PathBuf>,
    scroll: UniformListScrollHandle,
    thumb: ScrollbarDrag,
    worker: Option<Worker>,
    details_in_flight: Option<u64>,
    epoch: u64,
    loading: bool,
    summary: Summary,
    notice: String,
    fail: bool,
    reveal: Option<PathBuf>,
    reveal_also: HashSet<String>,
    diff: HashMap<PathBuf, Difference>,
    width: f32,
    height: f32,
    ancestor: Vec<(PathBuf, Vec<PathBuf>)>,
    column_scroll: ScrollHandle,
    flow: flow::Flow,
}
impl Pane {
    fn new(place: Place, prefs: &Settings) -> Self {
        use std::sync::atomic::{AtomicU64, Ordering};
        static KEY: AtomicU64 = AtomicU64::new(1);
        let (layout, explicit) = prefs.layout(&place);
        Self {
            id: KEY.fetch_add(1, Ordering::Relaxed),
            history: History::new(place),
            layout,
            explicit,
            table: Default::default(),
            expanded: Default::default(),
            scroll: UniformListScrollHandle::new(),
            thumb: Default::default(),
            worker: None,
            details_in_flight: None,
            epoch: 0,
            loading: false,
            summary: Default::default(),
            notice: String::new(),
            fail: false,
            reveal: None,
            reveal_also: HashSet::new(),
            diff: HashMap::new(),
            width: 760.,
            height: 480.,
            ancestor: vec![],
            column_scroll: Default::default(),
            flow: Default::default(),
        }
    }
    fn place(&self) -> &Place {
        &self.history.now
    }
    fn handle(&self) -> ScrollHandle {
        self.scroll.0.borrow().base_handle.clone()
    }
    fn columns(&self) -> usize {
        let width = (self.width - 24.).max(64.);
        match self.layout.view {
            View::Icons => {
                ((width / (self.layout.size as f32 + 49.).max(94.)).floor() as usize).max(1)
            }
            View::Photos => {
                ((width / (self.layout.size as f32 * 1.56 + 17.).max(92.)).floor() as usize).max(1)
            }
            View::List => ((width / 205.).floor() as usize).max(1),
            _ => 1,
        }
    }
    fn row_height(&self) -> f32 {
        match self.layout.view {
            View::Icons => self.layout.size as f32 + 54.,
            View::Photos => self.layout.size as f32 * 1.25 + 14.,
            View::List => 26.,
            View::Columns => 29.,
            View::Details => 30.,
        }
    }
    fn focus_selection(&mut self) {
        if self.use_flow() {
            self.flow.reveal = self.table.cursor_position();
            return;
        }
        if let Some(index) = self
            .table
            .cursor_position()
            .and_then(|p| self.table.find_row(p))
        {
            self.scroll.scroll_to_item(index, ScrollStrategy::Top)
        }
    }
}
struct Tab {
    panes: Vec<Pane>,
    side: usize,
    title: String,
    pinned: bool,
    paired: bool,
    compare: bool,
    ratio: f32,
}
impl Tab {
    fn from_session(s: Session, prefs: &Settings) -> Self {
        let mut panes = vec![Pane::new(s.first, prefs)];
        if let Some(second) = s.second {
            panes.push(Pane::new(second, prefs))
        }
        Self {
            panes,
            side: 0,
            title: s.title,
            pinned: s.pinned,
            paired: false,
            compare: false,
            ratio: 0.5,
        }
    }
    fn snapshot(&self) -> Session {
        Session {
            first: self.panes[0].place().clone(),
            second: self.panes.get(1).map(|v| v.place().clone()),
            title: self.title.clone(),
            pinned: self.pinned,
        }
    }
    fn label(&self) -> String {
        if self.title.trim().is_empty() {
            self.panes
                .iter()
                .map(|p| p.place().label())
                .collect::<Vec<_>>()
                .join("  ·  ")
        } else {
            self.title.clone()
        }
    }
}
struct Work {
    id: u64,
    title: String,
    control: Progress,
    done: bool,
    err: Option<String>,
    outputs: Vec<PathBuf>,
    inspectable: Vec<PathBuf>,
    started: Instant,
}
#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    New,
    Undo,
    Redo,
}
#[derive(Default)]
struct Operations {
    queue: VecDeque<(u64, Job, Direction)>,
    history: VecDeque<Work>,
    active: usize,
    serial: u64,
    undo: VecDeque<Undo>,
    redo: VecDeque<Undo>,
}
#[derive(Clone, Debug, Hash, PartialEq, Eq)]
struct ImageKey(PathBuf, i64, u64, u16);
#[derive(Default)]
struct Pictures {
    requested: HashSet<ImageKey>,
    images: HashMap<ImageKey, Option<Arc<RenderImage>>>,
    order: VecDeque<ImageKey>,
    cost: usize,
}
#[derive(Default)]
struct Inspector {
    generation: u64,
    source: Option<Item>,
    preview: Preview,
    control: Progress,
    busy: bool,
    quick: bool,
    info: bool,
    scroll: ScrollHandle,
    thumb: ScrollbarDrag,
    zoom: i16,
    player: Option<Player>,
    detail: facts::Detail,
    selection: reading::Span,
}
struct Browser {
    shell: Surface,
    prefs: Settings,
    palette: Palette,
    focus: FocusHandle,
    text: Entity<TextInput>,
    find: Entity<TextInput>,
    replace: Entity<TextInput>,
    field: Field,
    search_gen: u64,
    tabs: Vec<Tab>,
    current: usize,
    closed: Vec<Session>,
    devices: Vec<(scan::Drive, PathBuf)>,
    popup: Option<Menu>,
    prompt: Option<Prompt>,
    command_index: usize,
    server: Option<servers::Form>,
    err: String,
    config: Option<Section>,
    custom_area: usize,
    transfer: backup::TransferPanel,
    integration: integration::Options,
    index: search_options::Options,
    progress: bool,
    inspector: Inspector,
    shelf_height: bool,
    drag: Option<Drag>,
    exports: archive_ui::Exports,
    ops: Operations,
    feedback: feedback::Feedback,
    pictures: Pictures,
    status: String,
    toast: u64,
    safe_write: bool,
    window_size: (f32, f32),
    side_scroll: ScrollHandle,
    side_thumb: ScrollbarDrag,
    tabs_scroll: ScrollHandle,
    location_cut: HashSet<PathBuf>,
    naming: Naming,
    typeahead: String,
    last_typed: Instant,
    panel_scroll: ScrollHandle,
    panel_thumb: ScrollbarDrag,
    preferences_notice: String,
}
