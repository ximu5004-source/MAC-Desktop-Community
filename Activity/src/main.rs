#![windows_subsystem = "windows"]
use desktop_activity::{
    Class, Identity, Metric, Snapshot, Task as Process, bytes,
    connections::{self, Endpoint, Filter},
    elapsed,
    hardware::Devices,
    history::{self, Reading, Span, Timeline},
    inspect, locks, native,
    operate::{self, Operation, Rule, Setting},
    outline::{Layout as ProcessLayout, Row, Sort},
    percent,
    prefs::{self, Preferences},
    rate, ratio,
    services::{self, Service},
    startup::{self, Entry},
    timestamp,
    window_list::{self, Command as WindowCommand, Target},
    worker::{Command, Event, Worker},
};
use desktop_kit::{
    assets::{Assets, Icon},
    components::{Button, ButtonVariant, Switch},
    instance, picture,
    profile::{self, Palette},
    scrollbar::{ScrollbarDrag, scrollbar},
    text_input::{InputEvent, TextInput},
    theme as t,
    ui::{self, *},
};
use gpui::{prelude::*, *};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};
mod chart;
mod copying;
mod design;
mod model;
use design::*;
mod bridge;
mod input;
#[cfg(all(test, feature = "visual-tests"))]
mod live;
mod login;
mod manage;
mod menus;
mod panel;
mod processes;
mod queries;
mod resident;
mod resources;
mod run_task;
mod settings;
mod shortcut;
mod system;
mod widgets;

const NAME: &str = "活动监视器";
const ID: &str = "Desktop.Activity.1";
type Cx<'a> = Context<'a, Monitor>;
type Ids = Vec<Identity>;
fn main() {
    let args: Vec<_> = std::env::args_os().skip(1).collect();
    if args.first().is_some_and(|s| s == "--mcp") {
        if let Err(e) = bridge::stdio() {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    if args.first().is_some_and(|s| s == "--remove-login") {
        if let Err(e) = login::uninstall() {
            eprintln!("{e}");
            std::process::exit(1)
        }
        return;
    }
    let at_login = args.first().is_some_and(|s| s == "--login");
    let start = bridge::Open::args(&args);
    let inbox = match instance::listen(ID) {
        Ok(ch) => Some(ch),
        Err(_) => {
            if at_login || bridge::forward(&start) {
                return;
            }
            None
        }
    };
    gpui_platform::application()
        .with_assets(Assets)
        .run(move |cx| {
            ui::setup(cx);
            let background = at_login && Preferences::read().is_ok_and(|p| p.tray);
            match open(cx, background) {
                Ok(handle) => {
                    let _ = handle.update(cx, |s, w, cx| s.route(start, w, cx));
                    if let Some(rx) = inbox {
                        bridge::serve(rx, handle, cx)
                    }
                    if !background {
                        cx.activate(true)
                    }
                }
                Err(e) => {
                    eprintln!("{e}");
                    cx.quit()
                }
            }
        })
}
fn open(cx: &mut App, background: bool) -> anyhow::Result<WindowHandle<Monitor>> {
    let mut opts = ui::options(NAME, (1140., 748.), (720., 485.), cx);
    if background {
        opts.show = false;
        opts.focus = false
    }
    let h = cx.open_window(opts, |w, cx| cx.new(|cx| Monitor::new(w, cx)))?;
    h.update(cx, |s, w, cx| {
        let p = Page::ALL
            .get(s.prefs.first_page)
            .copied()
            .unwrap_or_default();
        if p != Page::Tasks {
            s.go(p, w, cx);
        }
        if background {
            if s.prefs.tray && !s.no_save && s.worker.is_some() {
                s.hide(w, cx);
                s.overlays(w, cx);
            } else {
                s.show(w, cx)
            }
        }
    })?;
    Ok(h)
}
#[derive(Default, Clone, Copy, PartialEq, Eq, Debug)]
enum Page {
    #[default]
    Tasks,
    Performance,
    Services,
    Startup,
    Connections,
    History,
    Widgets,
    Settings,
    About,
}
impl Page {
    const ALL: [Self; 9] = [
        Self::Tasks,
        Self::Performance,
        Self::Services,
        Self::Startup,
        Self::Connections,
        Self::History,
        Self::Widgets,
        Self::Settings,
        Self::About,
    ];
    fn label(self) -> &'static str {
        match self {
            Self::Tasks => "进程",
            Self::Performance => "性能",
            Self::Services => "服务",
            Self::Startup => "启动项",
            Self::Connections => "网络连接",
            Self::History => "历史",
            Self::Widgets => "组件",
            Self::Settings => "设置",
            Self::About => "关于",
        }
    }
    fn icon(self) -> Icon {
        match self {
            Self::Tasks => Icon::Stack,
            Self::Performance => Icon::Pulse,
            Self::Services => Icon::Sliders,
            Self::Startup => Icon::Bolt,
            Self::Connections => Icon::Globe,
            Self::History => Icon::Clock,
            Self::Widgets => Icon::ViewGrid,
            Self::Settings => Icon::Settings,
            Self::About => Icon::Info,
        }
    }
    fn searchable(self) -> bool {
        matches!(
            self,
            Self::Tasks | Self::Services | Self::Connections | Self::Startup | Self::History
        )
    }
    fn index(self) -> usize {
        self as usize
    }
}
#[derive(Clone, Debug)]
enum Confirm {
    CloseWindow(Target),
    Tasks(Ids, Operation),
    Rule(Rule),
    Service(Service, services::Change),
    Startup(Entry),
    RemoveStartup(Entry),
    RestoreStartup(usize),
    Disconnect(Endpoint),
    Clear,
    Defaults,
    Stdio,
}
#[derive(Clone, Debug)]
enum Panel {
    Windows(Identity, Vec<Target>),
    Copy(Ids),
    Inspect(Identity),
    Affinity(Ids, usize, usize),
    Confirm(Confirm),
    Locks(String),
    Service(Service),
    Columns,
    RemovedLogins,
    Shortcuts,
    Bind {
        began: Instant,
        key: Option<prefs::Binding>,
        error: bool,
    },
    Run,
    Adjust(Ids),
    Rule(Identity),
    Endpoint(Endpoint),
}
#[derive(Clone, Debug)]
enum Menu {
    Process(Identity, Ids),
    Sort,
    Service(Service),
    Startup(Entry),
    Connection(Endpoint),
    More,
    Interval,
}
struct Popup {
    target: Menu,
    at: Point<Pixels>,
}
#[derive(Default)]
struct ListView {
    scroll: UniformListScrollHandle,
    thumb: ScrollbarDrag,
}
impl ListView {
    fn base(&self) -> ScrollHandle {
        self.scroll.0.borrow().base_handle.clone()
    }
    fn reset(&self) {
        self.base().set_offset(point(px(0.), px(0.)))
    }
}
struct Alert {
    until: Instant,
    text: String,
    error: bool,
}
#[derive(Default)]
struct SystemPages {
    services: Vec<Service>,
    service_rows: Vec<usize>,
    startup: startup::Catalog,
    login: Option<Result<login::State, String>>,
    start_rows: Vec<usize>,
    connections: connections::Table,
    endpoints: Vec<Endpoint>,
    filter: Filter,
    collapsed: HashSet<String>,
    service_key: String,
    start_key: Option<startup::Selection>,
    removed: Vec<Arc<startup::Removed>>,
    socket: Option<connections::Socket>,
    fetching: HashSet<usize>,
    refreshed: [Option<Instant>; 9],
    failure: [String; 9],
}
#[derive(Default)]
struct Diagnostics {
    info: Option<inspect::Inspector>,
    tab: usize,
    warnings: String,
    locks: Option<locks::Report>,
    pending: bool,
    read_id: u64,
}
#[derive(Default)]
struct Workbench {
    selected: HashSet<Identity>,
    cursor: Option<usize>,
    anchor: Option<(Identity, usize)>,
    rows: Vec<Row>,
    pid: HashMap<u32, usize>,
    follow: Option<Identity>,
    direct: Option<Identity>,
    pressed: bool,
    icons: HashMap<PathBuf, Option<Arc<RenderImage>>>,
    pending: HashSet<PathBuf>,
}
#[derive(Default)]
struct Telemetry {
    devices: Option<Devices>,
    metric: Metric,
    span: Span,
    at: Option<i64>,
    hover: Option<i64>,
    timeline: Timeline,
    latest: Arc<Snapshot>,
    held: Option<Timeline>,
}
struct Monitor {
    shell: ui::Surface,
    prefs: Preferences,
    palette: Palette,
    focus: FocusHandle,
    find: Entity<TextInput>,
    draft: run_task::Draft,
    worker: Option<Worker>,
    page: Page,
    paused: bool,
    ctrl_hold: bool,
    picking: bool,
    hidden: bool,
    frame: Arc<Snapshot>,
    data: Telemetry,
    grid: Workbench,
    sys: SystemPages,
    details: Diagnostics,
    list: ListView,
    panel: Option<Panel>,
    menu: Option<Popup>,
    search: String,
    alert: Option<Alert>,
    working: bool,
    no_save: bool,
    dirty: bool,
    entered: Instant,
    admin: bool,
    width: f32,
    height: f32,
    platform: resident::Host,
    access: queries::Access,
    meter: Option<WindowHandle<widgets::Meter>>,
    hud: Option<WindowHandle<widgets::Meter>>,
    chart_bounds: std::rc::Rc<std::cell::Cell<Bounds<Pixels>>>,
    active: bool,
}
