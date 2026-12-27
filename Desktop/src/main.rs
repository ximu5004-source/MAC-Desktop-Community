#![windows_subsystem = "windows"]
mod app_inventory;
mod art;
mod backgrounds;
mod bin_state;
mod catalog;
mod connections;
mod controls;
mod corners;
mod desktop;
mod diagnostics;
mod display;
mod dock_apps;
mod dock_slide;
mod favorites;
mod focus;
use desktop_kit::chrome as frame;
mod frost;
mod glass;
use desktop_kit::gpu;
mod audio_policy;
mod experience;
#[cfg(test)]
mod icon_checks;
mod input;
mod inventory;
mod island;
mod launch;
mod layout;
mod legacy;
mod menu_host;
mod motion;
mod native;
mod night;
mod notices;
mod organizer;
mod panels;
mod power;
mod preferences;
mod previews;
mod profile;
mod quick_look;
mod redraw;
#[cfg(test)]
mod render_stress;
mod selection;
mod settings_data;
mod settings_window;
mod shell;
mod stacks;
mod startup;
mod system;
#[cfg(test)]
mod test_input;
mod tray;
mod widget_data;
mod widgets;
mod wireless;
mod workspace;

use art::*;
use catalog::Entry;
use controls::{Hardware, Page, Toggle};
use desktop_kit::{
    assets::{Assets, Icon},
    components::{Button, ButtonVariant, Switch},
    text_input::{self, InputEvent, TextInput},
    theme,
};
use gpui::{prelude::*, *};
use layout::Layout;
use redraw::Redraw;
use std::{
    cell::Cell,
    collections::{HashMap, HashSet},
    fs,
    path::{Path, PathBuf},
    rc::Rc,
    time::{Duration, Instant},
};
use system::Setting;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use workspace::{Action, Menu};

#[derive(PartialEq, Eq, Clone, Copy, Debug)]
enum Panel {
    Home,
    Widgets,
    Task,
    Calendar,
    Island,
    PowerMenu,
    City,
    LaunchName,
    Tray,
    TrayManager,
    Bluetooth,
    Network,
    Audio,
    Settings,
    Quick,
    Launch,
    Search,
    Folder,
    Notices,
    NewBox,
    ConfirmClear,
}
struct Desktop {
    events: Option<native::OverlayEvents>,
    panel: Panel,
    page: Page,
    layout: Layout,
    profile: profile::State,
    preview: bool,
    preview_wallpaper: bool,
    logo: Picture,
    wallpaper: Picture,
    wallpaper_load: workspace::WallpaperLoad,
    mac: Picture,
    manager_icon: Picture,
    grid: Picture,
    folder_icon: Picture,
    trash: [Picture; 2],
    bin: bin_state::BinState,
    original: legacy::Original,
    motion: motion::Motion,
    keyboard: input::Indicator,
    focus: FocusHandle,
    input: Entity<TextInput>,
    apps: Vec<Entry>,
    files: shell::Listing,
    mapped_boxes: HashMap<String, desktop::Folder>,
    reread_files: bool,
    reading_files: bool,
    folder: Vec<Entry>,
    folder_path: String,
    folder_name: String,
    tasks: Vec<shell::Task>,
    inventory: dock_apps::Inventory,
    dock_order: Vec<String>,
    window_requests: dock_apps::Requests,
    background: Vec<dock_apps::Background>,
    loading_background: bool,
    icons: IconCache,
    bundled_manager: Option<PathBuf>,
    targets: HashMap<String, String>,
    queue: art::Queue,
    images: art::ResultQueue,
    hardware: Hardware,
    menu: Option<Menu>,
    status: Option<(String, Instant)>,
    exporting_logs: bool,
    log_status: Option<&'static str>,
    clock: String,
    island: island::State,
    power_choice: Option<power::Command>,
    power_modes: power::Modes,
    screen: [f32; 2],
    monitors: Vec<display::Monitor>,
    dock_windows: native::DockWindows,
    quick_display: Option<display::Device>,
    quick_editor: Option<controls::QuickEditor>,
    brightness_epoch: u64,
    launch_page: usize,
    selected: usize,
    favorites: bool,
    backup: Option<Vec<String>>,
    pending_box: Option<String>,
    hovered: Option<(String, f32)>,
    file_keys: FocusHandle,
    selection: selection::State,
    move_card: Option<desktop::Move>,
    dragging: Option<(String, Point<Pixels>, [f32; 2])>,
    moving: bool,
    dragging_slider: controls::SliderStates,
    dock_shown: bool,
    notices: Vec<system::Notice>,
    notice_counts: panels::NoticeCounts,
    notice_epoch: usize,
    dismissing: bool,
    dismiss_issue: Option<String>,
    notice_scroll: controls::ScrollRegion,
    settings_scroll: controls::ScrollRegion,
    notice_issue: Option<String>,
    widgets: widgets::State,
    launch: launch::State,
    app_names: HashMap<String, String>,
    last_app_scan: Option<Instant>,
    scanning_apps: bool,
    tray: Vec<tray::Item>,
    tray_missing: Vec<tray::Item>,
    tray_incomplete: bool,
    tray_reloading: bool,
    attention: tray::Attention,
    maximized_notices: HashMap<isize, Task<()>>,
    island_messages: HashMap<isize, native::IslandMessage>,
    demo_generation: u32,
    tray_press: Option<tray::Press>,
    tray_context: Option<Task<()>>,
    loading_tray: bool,
    previews: Option<previews::Preview>,
    stack: stacks::Stack,
    main_handle: isize,
    hits: Vec<Entry>,
    search_status: String,
    search_generation: u64,
    search_control: shell::SearchControl,
    modes: Vec<display::Mode>,
    chosen: Option<display::Mode>,
    trial: Option<display::Trial>,
    input_error: Option<String>,
    settings_input: Entity<TextInput>,
    browser: controls::index::Browser,
    details: controls::detail::Details,
}
fn config() -> PathBuf {
    std::env::var_os("MAC_DESKTOP_PROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("LOCALAPPDATA").unwrap_or_default()).join("MAC Desktop")
        })
        .join("desktop.json")
}
fn load_layout(original: &legacy::Original) -> (Layout, profile::State) {
    profile::State::read(&config(), || initial_layout(original))
}
fn initial_layout(original: &legacy::Original) -> Layout {
    let mut l = Layout {
        dock_size: original.size.clamp(32, 72),
        auto_hide: original.always_hide,
        magnify: original.magnify > 100,
        grouped: true,
        pinned: original.pinned.clone(),
        ..Layout::default()
    };
    if l.pinned.is_empty() {
        let sys = PathBuf::from(std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into()))
            .join("System32");
        for exe in ["notepad.exe", "calc.exe", "mspaint.exe"] {
            let path = sys.join(exe);
            if path.is_file() {
                l.pin(&path.to_string_lossy());
            }
        }
        l.pin(&shell::downloads());
    }
    l.tray_pins = Some(tray::pins());
    (l.favorites, l.launch_folders) = favorites::read();
    l.organizer = organizer::read(&shell::desktop_entries());
    l.positions = std::mem::take(&mut l.organizer.loose);
    for g in &mut l.organizer.groups {
        if !g.name.is_empty() {
            l.boxes.push(layout::Folder {
                name: g.name.clone(),
                paths: std::mem::take(&mut g.paths),
                collapsed: g.collapsed,
            });
        }
    }
    l
}
impl Desktop {
    fn new(
        window: &mut Window,
        cx: &mut Context<Self>,
        preview: bool,
        initial: Panel,
        boot: startup::Startup,
    ) -> Self {
        use diagnostics::Timing;
        let startup::Startup {
            mut original,
            mut layout,
            profile,
            mut wallpaper,
            apps,
        } = boot;
        Self::scan_apps(apps, cx);
        Self::observe_redraw(window, cx);
        if let Some(speed @ (0 | 190 | 320 | 470)) = layout.island_speed {
            original.island_duration = speed;
        }
        if let Some(spring) = layout.island_spring {
            original.spring = spring;
        }
        if layout.island_hover.is_none() {
            layout.island_hover = Some(original.island_hover);
            layout.countdown = original.countdown.clone();
        }
        let icon_paths = std::mem::take(&mut original.icons);
        theme::set_dark(layout.dark.unwrap_or_else(system::dark));
        theme::set_accent(Some(layout.accent.unwrap_or(controls::DEFAULT_ACCENT)));
        layout.album.clean();
        layout.focus_tick(focus::Sample::now());
        layout.experience.apply();
        let clock = layout.experience.clock();
        glass::set_tint(layout.glass_tint);
        glass::refresh_accessibility();
        cx.observe_window_activation(window, |d, w, cx| {
            if d.preview
                && d.widgets
                    .focus(shell::application_in_front(d.main_handle, true))
            {
                cx.notify();
            }
            if w.is_window_active() {
                return;
            }
            if matches!(d.panel, Panel::Tray | Panel::TrayManager) {
                if d.tray_context.is_none() {
                    d.on_tray_blur(w, cx);
                }
                return;
            }
            if !d.preview
                && !(d.panel == Panel::Island && (d.island.picking() || d.island.passive()))
                && (d.menu.is_some()
                    || matches!(
                        d.panel,
                        Panel::Bluetooth
                            | Panel::Network
                            | Panel::Audio
                            | Panel::Quick
                            | Panel::Notices
                            | Panel::Calendar
                            | Panel::Task
                            | Panel::City
                            | Panel::Widgets
                            | Panel::Island
                            | Panel::PowerMenu
                            | Panel::Folder
                    ))
            {
                if d.panel == Panel::Island {
                    d.on_island_blur(cx);
                } else {
                    d.show(Panel::Home, w, cx);
                }
            }
        })
        .detach();
        let search = cx.new(|cx| TextInput::new("搜索", cx));
        let settings_input = cx.new(|cx| TextInput::new("搜索设置", cx));
        cx.subscribe(&settings_input, |d, input, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Changed) {
                d.dragging_slider.reset();
                d.browser.reset();
                d.cancel_settings_password();
                d.details.reset();
                let query = input.read(cx).text().trim().to_owned();
                d.settings_query_changed(&query, cx);
            }
            if matches!(event, InputEvent::Confirm) {
                let query = input.read(cx).text().trim();
                if let Some(&(pane, _, _)) = controls::detail::ENTRIES
                    .iter()
                    .find(|e| e.1.eq_ignore_ascii_case(query))
                {
                    d.open_detail(pane, cx);
                } else if let Some(&(page, _, _, _, _)) = controls::PAGES
                    .iter()
                    .find(|p| p.3.eq_ignore_ascii_case(query))
                {
                    d.select_page(page, cx);
                } else if let Some(page) = Page::matching(query).first()
                    && *page != Page::Index
                {
                    d.select_page(*page, cx);
                }
            }
            if matches!(event, InputEvent::Cancel) {
                if d.details.pane.is_some() {
                    d.detail_back(cx)
                } else {
                    d.clear_settings_search(cx);
                }
            }
            cx.emit(Redraw::Settings);
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The model is also rendered by every board, menu and Dock. An
        // entity-scoped callback follows whichever surface drew it last.
        // Input must retain the overlay's window, including for IME confirm.
        let owner = cx.weak_entity();
        window
            .subscribe(&search, cx, move |_, ev: &InputEvent, window, cx| {
                let _ = owner.update(cx, |this, cx| match ev {
                    InputEvent::Changed => {
                        if this.panel == Panel::City {
                            this.widgets.reset_search();
                        }
                        if this.panel == Panel::Launch {
                            this.reset_launch_input(cx);
                        } else {
                            this.launch_page = 0;
                            this.selected = 0;
                        }
                        this.input_error = None;
                        if this.panel == Panel::Search {
                            this.preview_search(cx);
                        }
                        // The field and its results belong to the overlay.
                        // Notifying the whole model here invalidates every
                        // monitor's wallpaper, status bar and Dock per character.
                        window.refresh();
                    }
                    InputEvent::Confirm => this.confirm(window, cx),
                    InputEvent::Cancel => this.back(window, cx),
                });
            })
            .detach();
        let (queue, images) = art::Queue::start(icon_paths);
        let preview_wallpaper = preview && !std::env::args().any(|a| a == "--backdrop");
        let mut this = Self {
            events: None,
            wallpaper: art::wallpaper_placeholder(),
            wallpaper_load: Default::default(),
            layout,
            status: profile.notice(),
            profile,
            preview,
            preview_wallpaper,
            panel: Panel::Home,
            page: Page::General,
            logo: png(include_bytes!(
                "../../MAC-UI/src/static/icons/mac-ui/128x128.png"
            ))
            .unwrap(),
            mac: Timing::startup("avatar", art::avatar).unwrap_or_else(|| {
                png(include_bytes!(
                    "../../MAC-UI/src/static/icons/mac-ui/128x128.png"
                ))
                .unwrap()
            }),
            original,
            motion: motion::Motion::default(),
            keyboard: input::Indicator::default(),
            grid: art::vector(include_bytes!(
                "../../MAC-UI/src/static/icons/launchpad.svg"
            )),
            folder_icon: art::vector(include_bytes!("../../MAC-UI/src/static/icons/folder.svg")),
            trash: [
                png(include_bytes!(
                    "../../MAC-UI/src/static/icons/trash_bin_empty.png"
                ))
                .unwrap(),
                png(include_bytes!(
                    "../../MAC-UI/src/static/icons/trash_bin_full.png"
                ))
                .unwrap(),
            ],
            bin: Default::default(),
            manager_icon: art::vector(include_bytes!(
                "../../Arke-Tahoe-Glass/Arke/crates/app/assets/brand/arke.svg"
            )),
            focus,
            input: search,
            apps: vec![],
            files: Timing::startup("desktop_files", shell::desktop_listing),
            mapped_boxes: HashMap::new(),
            reread_files: false,
            folder: vec![],
            folder_name: String::new(),
            folder_path: String::new(),
            tasks: Timing::startup("tasks", shell::tasks),
            inventory: Default::default(),
            dock_order: Vec::new(),
            window_requests: Default::default(),
            background: Vec::new(),
            loading_background: false,
            icons: IconCache::default(),
            bundled_manager: shell::manager_exe(),
            targets: HashMap::new(),
            queue,
            images,
            hardware: Hardware::default(),
            menu: None,
            exporting_logs: false,
            log_status: None,
            clock,
            island: island::State::default(),
            power_choice: None,
            power_modes: power::Modes::default(),
            screen: [1100., 720.],
            monitors: Timing::startup("screens", || display::monitors(&display::screens())),
            dock_windows: Default::default(),
            quick_display: None,
            quick_editor: None,
            brightness_epoch: 0,
            launch_page: 0,
            selected: 0,
            favorites: false,
            backup: None,
            pending_box: None,
            hovered: None,
            file_keys: cx.focus_handle(),
            selection: selection::State::default(),
            move_card: None,
            dragging: None,
            moving: false,
            dragging_slider: Default::default(),
            dock_shown: false,
            notices: vec![],
            notice_counts: Default::default(),
            notice_epoch: 0,
            dismissing: false,
            dismiss_issue: None,
            notice_scroll: Default::default(),
            settings_scroll: Default::default(),
            notice_issue: None,
            widgets: widgets::State::default(),
            launch: launch::State::default(),
            app_names: HashMap::new(),
            last_app_scan: None,
            scanning_apps: true,
            tray: vec![],
            tray_missing: Vec::new(),
            tray_incomplete: false,
            tray_reloading: false,
            attention: Default::default(),
            maximized_notices: HashMap::new(),
            island_messages: HashMap::new(),
            demo_generation: 0,
            tray_press: None,
            tray_context: None,
            loading_tray: false,
            reading_files: false,
            previews: None,
            stack: stacks::Stack::default(),
            main_handle: shell::hwnd(window).map_or(0, |v| v.0 as isize),
            hits: Vec::new(),
            search_status: String::new(),
            search_generation: 0,
            search_control: Default::default(),
            modes: vec![],
            chosen: None,
            trial: None,
            input_error: None,
            settings_input,
            browser: Default::default(),
            details: controls::detail::Details::new(cx),
        };
        cx.spawn(async move |weak, cx| {
            loop {
                if weak.update(cx, |d, cx| d.refresh_bin(cx)).is_err() {
                    break;
                }
                cx.background_executor()
                    .timer(Duration::from_secs(12))
                    .await;
            }
        })
        .detach();
        // Check after loading the shell assets. A fast decode can then reach
        // the first frame without blocking it for slow or unavailable files.
        match wallpaper.try_recv() {
            Ok(Some(bg)) => {
                this.wallpaper_load.custom = bg.custom;
                this.wallpaper = bg.image;
            }
            Ok(None) => Self::await_background(wallpaper, cx),
            Err(_) => diagnostics::info("wallpaper.fallback", "worker_cancelled"),
        }
        this.sync_dock_order();
        this.island.restore_timer(
            this.layout.island_timer.as_ref(),
            chrono::Local::now().timestamp_millis(),
        );
        if preview {
            native::watch_preview(window);
        } else {
            this.attention.start();
        }
        this.read_notices(false, cx);
        this.refresh_weather(false, cx);
        this.refresh_background(cx);
        this.update_tray(cx);
        this.refresh_stacks(cx);
        this.refresh_boxes(false, cx);
        this.keyboard.watch();
        this.refresh_devices(cx);
        Timing::startup("panel", || this.show(initial, window, cx));
        this.launch.direct_preview = preview_wallpaper && initial == Panel::Launch;
        let mut files = native::changes::DesktopFiles::listen();
        let mut geometry = native::changes::Geometry::listen();
        cx.spawn(async move |weak, cx| {
            let mut ticks = 0u32;
            let mut last_tick = Instant::now();
            let mut max_gap_ms = 0;
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(180))
                    .await;
                ticks = ticks.wrapping_add(1);
                if weak
                    .update(cx, |d, cx| {
                        let now = Instant::now();
                        max_gap_ms = max_gap_ms.max(now.duration_since(last_tick).as_millis());
                        last_tick = now;
                        if d.preview {
                            native::preview_focus(d.main_handle, now);
                        }
                        let mut changed = false;
                        if d.tick_widget_clock() {
                            d.refresh_board(cx);
                            if matches!(d.panel, Panel::Widgets | Panel::Calendar) {
                                cx.emit(Redraw::Overlay);
                            }
                        }
                        if ticks.is_multiple_of(32) {
                            let material_changed = glass::refresh_accessibility();
                            let theme_changed = controls::sync_appearance(d.layout.dark);
                            if material_changed || theme_changed {
                                changed = true;
                                cx.refresh_windows();
                            }
                        }
                        if !d.input_menu_open() && d.keyboard.apply_pending() {
                            cx.emit(Redraw::Menu);
                        }
                        let attention = d.attention.tick();
                        if (attention.changed || attention.dock_settled) && !d.layout.paused() {
                            cx.emit(Redraw::Dock(None));
                        }
                        if attention.changed && !d.layout.paused() {
                            cx.emit(Redraw::Menu);
                            if matches!(d.panel, Panel::Tray | Panel::TrayManager) {
                                cx.emit(Redraw::Overlay);
                            }
                        }
                        if d.tick_lyrics() {
                            d.refresh_media(cx);
                        }
                        if ticks.is_multiple_of(2){d.check_transfers(cx)}
                        let sliding = d.dragging_slider.active();
                        let display_event = !sliding && native::display_changed();
                        let fallback = d.events.is_none() || !geometry.reliable();
                        let task_event = !sliding && (native::take_task_change() || ticks == 1
                            || (fallback && ticks.is_multiple_of(16)));
                        let moved = !sliding && geometry.take(&d.tasks) != 0;
                        if task_event || display_event {
                            d.refresh_tasks(cx);
                            d.update_widget_focus(shell::application_in_front(d.main_handle, d.preview), cx);
                        }
                        if display_event {
                            d.refresh_monitors(cx);
                        }
                        // A single trailing check catches transitions completed after the
                        // event. No task enumeration or fullscreen scan on idle ticks.
                        d.check_modes(false, moved, cx);
                        if !d.island_messages.is_empty() {
                            d.prune_island_messages(now, cx);
                        }
                        if let Some(event) = attention.announcement {
                            d.announce_maximized(event, cx);
                        }
                        if !d.preview && d.events.is_none() {
                            native::replace_system_panel(d.main_handle);
                        }
                        if let Some(trial) = d.trial.as_ref() {
                            if trial.remaining() == 0 {
                                d.end_trial(false,cx)
                            }
                            d.refresh_feedback(cx);
                        }
                        d.collect_icons(56,cx);
                        if !sliding {d.icons.prefetch(&d.queue);}
                        if d.status
                            .as_ref()
                            .is_some_and(|s| s.1.elapsed() > Duration::from_secs(4))
                        {
                            d.status = None;
                            d.refresh_feedback(cx);
                        }
                        d.check_island_hover(cx);
                        if ticks.is_multiple_of(5) {
                            if (d.layout.focus.enabled || d.layout.focus.until.is_some())
                                && d.layout.focus_tick(focus::Sample::now()) {
                                d.focus_changed(cx);
                            }
                            d.rotate_background(now,cx);
                            changed |= d.update_island(cx);
                            if d.details.tick_clock() {
                                cx.emit(Redraw::Settings);
                            }
                        }
                        if !sliding && ticks.is_multiple_of(30) {
                            d.refresh_background(cx);
                        }
                        if !sliding && ticks.is_multiple_of(3) {
                            d.refresh_boxes(false,cx);
                            if files.changed(ticks.is_multiple_of(90)) {
                                d.refresh_desktop_files(cx);
                                d.refresh_bin(cx);
                            }
                        }
                        if (d.layout.experience.seconds || ticks.is_multiple_of(5)) && !sliding {
                            let now = d.layout.experience.clock();
                            if d.clock != now {
                                d.clock = now;
                                cx.emit(Redraw::Island);
                                if d.visible_settings_page(cx)==Some(Page::MenuBar){cx.emit(Redraw::Settings);}
                            }
                        }
                        if ticks.is_multiple_of(10) && !sliding
                            && (matches!(d.panel, Panel::Quick | Panel::Audio)
                                || d.visible_settings_page(cx) == Some(Page::Sound))
                        {
                            d.refresh_audio(false,cx);
                        }
                        if (d.attention.notifications_changed()
                            || ticks.is_multiple_of(if d.panel == Panel::Notices {
                                15
                            } else {
                                120
                            }))
                            && d.notice_issue.is_none()
                        {
                            d.read_notices(false, cx)
                        }
                        if ticks.is_multiple_of(33) {
                            diagnostics::View::report();
                        }
                        if ticks == 1 || ticks.is_multiple_of(333) {
                            d.log_state();
                            let ime_reads = d.keyboard.take_probes();
                            let (window_events, frame_changes) = geometry.take_counts();
                            let (task_reads, mode_checks, task_read_max_us) = d.inventory.take_counts();
                            diagnostics::info("watch.activity", format_args!("task_reads={task_reads} task_read_max_us={task_read_max_us} mode_checks={mode_checks} fallback={fallback} window_events={window_events} frame_changes={frame_changes} ime_reads={ime_reads} max_tick_gap_ms={max_gap_ms}"));
                            max_gap_ms = 0;
                        }
                        if ticks.is_multiple_of(1667) {
                            d.refresh_weather(false, cx)
                        }
                        let tray_open = matches!(d.panel, Panel::Tray | Panel::TrayManager);
                        let chat_poll = ticks.is_multiple_of(16) && d.tray.iter().any(tray::Item::messenger);
                        if !sliding && (attention.changed || chat_poll
                            || ticks.is_multiple_of(if tray_open { 16 } else { 64 })) {
                            d.update_tray(cx);
                        }
                        if changed {
                            cx.notify();
                        }
                    })
                    .is_err()
                {
                    break;
                }
            }
        })
        .detach();
        this
    }
    fn refresh_desktop_files(&mut self, cx: &mut Context<Self>) {
        if self.reading_files {
            self.reread_files = true;
            return;
        }
        self.reading_files = true;
        cx.spawn(async move |weak, cx| {
            let files = cx
                .background_spawn(async {
                    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                    let files = shell::desktop_listing();
                    if com {
                        unsafe { CoUninitialize() };
                    }
                    files
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.reading_files = false;
                if std::mem::take(&mut d.reread_files) {
                    d.refresh_desktop_files(cx);
                } else if files != d.files {
                    d.files = files;
                    d.refresh_board(cx);
                }
            });
        })
        .detach();
    }
    fn reload_apps(&mut self, cx: &mut Context<Self>) {
        if self.scanning_apps {
            return;
        }
        self.scanning_apps = true;
        Self::scan_apps(
            startup::AppScan::start(&self.layout, cx.background_executor()),
            cx,
        );
    }
    fn scan_apps(scan: startup::AppScan, cx: &mut Context<Self>) {
        let start = scan.start;
        cx.spawn(async move |weak, cx| {
            let result = scan.result.await;
            let _ = weak.update(cx, |d, cx| {
                d.scanning_apps = false;
                let Ok(startup::Catalog {
                    items,
                    names,
                    games,
                    links,
                }) = result
                else {
                    diagnostics::error("launch.catalog", "worker_unavailable");
                    if d.panel == Panel::Launch {
                        d.report("暂时无法读取应用列表，请重新打开启动台");
                        cx.emit(Redraw::Overlay);
                    }
                    return;
                };
                let first = d.last_app_scan.is_none();
                diagnostics::info(
                    "launch.catalog",
                    format_args!(
                        "count={} cold={first} elapsed_ms={}",
                        items.len(),
                        start.elapsed().as_millis()
                    ),
                );
                d.last_app_scan = Some(Instant::now());
                d.targets.extend(links);
                d.app_names = names;
                d.apps = items;
                d.invalidate_launch_list();
                if d.layout.import_games(games) {
                    d.save();
                }
                d.preload_launch_icons();
                if first && d.panel == Panel::Launch {
                    // Batch uploads during the initial transition instead of
                    // waiting for the 180 ms idle tick or invalidating per icon.
                    cx.spawn(async move |weak, cx| {
                        for _ in 0..8 {
                            cx.background_executor()
                                .timer(Duration::from_millis(32))
                                .await;
                            let live = weak.update(cx, |d, cx| {
                                if d.panel != Panel::Launch {
                                    return false;
                                }
                                d.collect_icons(48, cx);
                                true
                            });
                            if !matches!(live, Ok(true)) {
                                break;
                            }
                        }
                    })
                    .detach();
                }
                cx.notify()
            });
        })
        .detach();
    }
    #[track_caller]
    fn report(&mut self, message: impl Into<String>) {
        let message = message.into();
        diagnostics::reported(&message, std::panic::Location::caller());
        self.status = Some((message, Instant::now()));
    }
    fn save(&mut self) {
        self.invalidate_launch_list();
        if let Err(e) = self.profile.write(&config(), &self.layout) {
            diagnostics::io_error("config.save", &e);
            self.report(format!("无法保存布局  {e}"));
        }
    }
    fn plain_art(&mut self, path: &str, size: f32) -> AnyElement {
        self.art(&format!("plain:{path}"), size)
    }
    fn refresh_bin(&mut self, cx: &mut Context<Self>) {
        if !self.bin.start() {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let full = cx.background_spawn(async { native::full_bin() }).await;
            let _ = weak.update(cx, |d, cx| {
                let (changed, repeat) = d.bin.finish(full.ok());
                if changed {
                    cx.notify();
                }
                if repeat {
                    d.refresh_bin(cx);
                }
            });
        })
        .detach();
    }
    fn collect_icons(&mut self, limit: usize, cx: &mut Context<Self>) {
        let mut windows = HashSet::new();
        let mut dock_target_changed = false;
        for (path, icon, target) in self.images.try_iter().take(limit) {
            if let Some(t) = target {
                dock_target_changed |=
                    self.layout.pinned.contains(&path) && self.targets.get(&path) != Some(&t);
                self.targets.insert(path.clone(), t);
            }
            windows.extend(self.icons.loaded(path, icon));
        }
        if dock_target_changed {
            cx.emit(Redraw::Dock(None));
        }
        if !windows.is_empty() {
            cx.defer(move |cx| {
                for handle in windows {
                    let _ = handle.update(cx, |_, w, _| w.refresh());
                }
            });
        }
    }
    fn art(&mut self, path: &str, s: f32) -> AnyElement {
        if shell::is_recycle_bin(path) {
            return picture(self.trash[self.bin.icon()].clone(), s);
        }
        if let Some(icon) = self.icons.request(path, &self.queue) {
            return picture(icon, s);
        }
        let plain = path.starts_with("plain:");
        // A temporary tile should not block rendering to stat a network path.
        let (symbol, color) = if !plain
            && !desktop_kit::application::is_app(path)
            && Path::new(path).extension().is_none()
        {
            (Icon::Folder, 0x128cef)
        } else {
            match Layout::category(path) {
                0 => (Icon::FtApp, 0x5266dc),
                1 => (Icon::Image, 0x0ca698),
                2 => (Icon::FtDoc, 0x338ce0),
                _ => (Icon::FtText, 0x6583a9),
            }
        };
        tile(symbol, s, color)
    }
    fn query(&self, cx: &App) -> String {
        self.input.read(cx).text().trim().to_string()
    }
    fn clear(&self, cx: &mut Context<Self>) {
        self.input.update(cx, |t, cx| t.set_text("", cx));
    }
    fn show(&mut self, panel: Panel, window: &mut Window, cx: &mut Context<Self>) {
        if !self.preview && panel == Panel::Island && self.island_screen().is_none() {
            self.island.reset_open_mode();
            return;
        }
        if !self.preview && window.window_handle().downcast::<Self>().is_none() {
            native::forward(Action::Panel(panel), cx);
            return;
        }
        if self.panel == Panel::Home && panel != Panel::Home {
            self.follow_pointer();
        }
        if self.panel != panel {
            self.cancel_popup_password();
            self.quick_editor = None;
            self.tray_context = None;
            self.tray_press = None;
            self.dragging_slider.reset();
        }
        if panel == Panel::Settings {
            self.show(Panel::Home, window, cx);
            self.present_settings(cx);
            return;
        }
        if panel == Panel::Home
            && self.panel == Panel::Launch
            && self.menu.is_none()
            && self.close_launch(window, cx)
        {
            return;
        }
        if panel == Panel::Home
            && matches!(self.panel, Panel::City | Panel::Calendar)
            && self.close_card(window, cx)
        {
            return;
        }
        if self.panel != panel {
            self.widgets.begin_card(panel);
        }
        if panel == Panel::City || self.panel == Panel::City {
            self.widgets.reset_search()
        }
        if self.panel == Panel::Island
            && panel == Panel::Home
            && self.menu.is_none()
            && self.close_island(window, cx)
        {
            return;
        }
        if panel != Panel::Island {
            if self.island.passive() && !self.preview {
                native::release_hover_clip(self.main_handle);
            }
            self.island.reset_open_mode();
        }
        self.island.dismiss();
        self.power_choice = None;
        if panel == Panel::PowerMenu {
            self.power_modes = power::Modes::read();
        }
        if panel == Panel::Island {
            self.island.set_speed(self.original.island_duration);
            self.island.open();
        }
        if matches!(panel, Panel::Calendar | Panel::Island) {
            self.widgets.month = 0;
        }
        if panel == Panel::Launch {
            if self
                .last_app_scan
                .is_none_or(|last| last.elapsed() >= Duration::from_secs(30))
            {
                self.reload_apps(cx);
            }
            self.favorites = self.layout.launch_personal;
            self.launch = launch::State::default();
        }
        self.search_control.cancel();
        self.search_generation += 1;
        self.hits.clear();
        self.search_status.clear();
        self.menu = None;
        self.leave_dock();
        self.previews = None;
        if panel == Panel::Quick {
            self.quick_display = native::cursor_screen(&self.monitors).map(|s| s.device);
        } else {
            self.quick_display = None;
        }
        self.widgets.gallery_source = None;
        self.panel = panel;
        self.launch_page = 0;
        self.selected = 0;
        self.input_error = None;
        self.clear(cx);
        let placeholder = match panel {
            Panel::Island if self.island.showing_tasks() => "添加待办事项，回车保存",
            Panel::Island => "搜索剪贴板",
            Panel::Task => "添加待办事项，回车保存",
            Panel::City => "城市名称",
            Panel::LaunchName => "文件夹名称",
            Panel::Folder => "在此文件夹中搜索",
            Panel::NewBox => "输入整理盒名称",
            Panel::Search if self.layout.windows_files => "在文件资源管理器中搜索",
            Panel::Search => "搜索电脑中的文件",
            Panel::Launch => "",
            _ => "搜索设置",
        };
        self.input
            .update(cx, |t, cx| t.set_placeholder(placeholder, cx));
        if matches!(
            panel,
            Panel::Search
                | Panel::Launch
                | Panel::NewBox
                | Panel::LaunchName
                | Panel::Task
                | Panel::City
        ) {
            window.focus(&self.input.focus_handle(cx), cx)
        } else {
            window.focus(&self.focus, cx)
        }
        if matches!(
            panel,
            Panel::Quick | Panel::Audio | Panel::Bluetooth | Panel::Network
        ) {
            self.refresh_devices(cx);
        }
        if matches!(panel, Panel::Tray | Panel::TrayManager) {
            diagnostics::info(
                "tray.open",
                format_args!(
                    "panel={panel:?} cached={} pending={} scanning={} {}",
                    self.tray.len(),
                    self.tray_missing.len(),
                    self.loading_tray,
                    self.tray_summary()
                ),
            );
            self.update_tray(cx);
        }
        if panel == Panel::Notices {
            self.read_notices(false, cx)
        }
        self.sync_layer();
        cx.notify()
    }
    fn on_island_blur(&self, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.panel == Panel::Island
                    && !d.island.picking()
                    && !d.island.passive()
                    && unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() }.0
                        as isize
                        != d.main_handle
                {
                    native::forward(Action::Panel(Panel::Home), cx);
                }
            });
        })
        .detach();
    }
    fn is_status_panel(panel: Panel) -> bool {
        matches!(
            panel,
            Panel::Tray
                | Panel::TrayManager
                | Panel::Network
                | Panel::Audio
                | Panel::Bluetooth
                | Panel::Quick
                | Panel::Notices
        )
    }
    fn status_open(&self) -> bool {
        Self::is_status_panel(self.panel) || self.input_menu_open()
    }
    fn clear_status(&mut self) {
        self.cancel_popup_password();
        self.dragging_slider.reset();
        self.quick_editor = None;
        self.quick_display = None;
        self.tray_context = None;
        self.tray_press = None;
        self.panel = Panel::Home;
        self.menu = None;
    }
    fn input_menu_open(&self) -> bool {
        self.menu
            .as_ref()
            .is_some_and(|m| matches!(m.items.last(), Some((_, Action::Page(Page::Input)))))
    }
    fn sync_layer(&self) {
        if self.preview {
            return;
        }
        if self.panel == Panel::Island && self.island.passive() {
            native::passive_popup(self.main_handle, self.island_height())
        } else if self.status_open() {
            native::status_popup(self.main_handle);
        } else if self.menu.is_some() || self.panel == Panel::Island {
            native::popup(self.main_handle, true)
        } else if matches!(
            self.panel,
            Panel::Folder
                | Panel::Calendar
                | Panel::PowerMenu
                | Panel::Task
                | Panel::City
                | Panel::Widgets
        ) {
            native::popup(self.main_handle, false)
        } else {
            native::layer(self.main_handle, self.panel == Panel::Home)
        }
    }
    fn back(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Panel::Quick && self.quick_editor.take().is_some() {
            w.refresh();
            return;
        }
        if self.panel == Panel::Island && self.island.cancel_action() {
            cx.notify();
            return;
        }
        if self.power_choice.take().is_some() {
            cx.notify();
            return;
        }
        if self.trial.is_some() {
            self.end_trial(false, cx);
            cx.notify();
            return;
        }
        if self.menu.take().is_some() {
            self.sync_layer();
            cx.notify();
            return;
        }
        if self.panel == Panel::Launch {
            if self.finish_folder_title(false, cx) {
                return;
            }
            if self.launch.folder.is_some() {
                self.leave_launch_folder();
                cx.notify();
            } else if self.launch.edit {
                self.dispatch(Action::AllApps(true), w, cx);
            } else {
                self.show(Panel::Home, w, cx);
            }
            return;
        }
        if self.panel == Panel::Folder && self.stack.search {
            self.stack.search = false;
            self.clear(cx);
            w.focus(&self.focus, cx);
            cx.notify();
            return;
        }
        if matches!(self.panel, Panel::Task | Panel::City) {
            self.show(Panel::Home, w, cx);
            return;
        }
        if !self.query(cx).is_empty() {
            self.clear(cx);
            self.launch_page = 0;
            self.selected = 0;
            cx.notify();
            return;
        }
        let to = match self.panel {
            Panel::ConfirmClear | Panel::LaunchName => Panel::Launch,
            _ => Panel::Home,
        };
        self.show(to, w, cx)
    }
    fn confirm(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let q = self.query(cx);
        match self.panel {
            Panel::Search => {
                if q.is_empty() {
                    self.dispatch(Action::FileManager, w, cx)
                } else {
                    self.dispatch(Action::Search(q), w, cx)
                }
            }
            Panel::Launch => {
                if self.finish_folder_title(true, cx) {
                    return;
                }
                if let Some(entry) = self.filtered(cx).get(self.selected).cloned() {
                    self.launch_item(entry.path, w, cx);
                } else if !q.is_empty() {
                    self.dispatch(Action::Search(q), w, cx)
                }
            }
            Panel::Island if self.island.showing_tasks() => self.add_island_task(cx),
            Panel::Task => {
                if widgets::new_task(&mut self.layout.organizer.widgets, &q) {
                    self.save();
                    self.show(Panel::Home, w, cx)
                } else {
                    self.input_error = Some("请输入 1 至 240 个字符".into());
                    cx.notify()
                }
            }
            Panel::City => self.find_city(w, cx),
            Panel::LaunchName => {
                if q.is_empty() {
                    self.input_error = Some("请输入文件夹名称".into());
                    cx.notify();
                    return;
                }
                if let Some(key) = self.launch.rename.take()
                    && let Some(f) = self.layout.launch_folders.get_mut(&key)
                {
                    f.name = q
                } else {
                    let key = self.layout.create_group(&q, vec![]);
                    if self.layout.launch_personal {
                        self.layout.favorites.insert(0, key)
                    } else {
                        self.layout.launch_order.insert(0, key)
                    }
                }
                self.save();
                self.show(Panel::Launch, w, cx)
            }
            Panel::NewBox => {
                if let Some(idx) = self.layout.add_box(&q) {
                    if let Some(path) = self.pending_box.take() {
                        for selected in self.selection.batch(&path) {
                            self.layout.assign(&selected, Some(idx));
                        }
                        self.selection.selected.clear();
                    }
                    self.save();
                    self.show(Panel::Home, w, cx)
                } else {
                    self.input_error = Some("请输入一个尚未使用的名称".into());
                    cx.notify()
                }
            }
            _ => {}
        }
    }
    fn end_trial(&mut self, keep: bool, cx: &mut Context<Self>) {
        if let Some(mut trial) = self.trial.take()
            && let Err(e) = trial.finish(keep)
        {
            self.report(e)
        }
        self.sync_monitor(cx);
    }
    fn preview_search(&mut self, cx: &mut Context<Self>) {
        self.search_control.cancel();
        self.search_generation += 1;
        self.search_control = Default::default();
        let control = self.search_control.clone();
        let sequence = self.search_generation;
        self.hits.clear();
        self.search_status.clear();
        let query = self.query(cx);
        if query.is_empty() || self.layout.windows_files {
            return;
        }
        self.search_status = "正在搜索…".into();
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(260))
                .await;
            if weak
                .update(cx, |d, _| d.search_generation != sequence)
                .unwrap_or(true)
            {
                return;
            }
            let result = cx
                .background_spawn(async move { shell::find(&query, &control) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.search_generation != sequence {
                    return;
                }
                match result {
                    Ok((items, incomplete)) => {
                        d.search_status = if items.is_empty() && incomplete {
                            "按回车在 Arke 中继续搜索".into()
                        } else if items.is_empty() {
                            "没有找到匹配的文件".into()
                        } else {
                            "按回车在 Arke 中查看全部结果".into()
                        };
                        d.hits = items;
                    }
                    Err(_) => d.search_status = "按回车打开 Arke 并搜索".into(),
                }
                if d.panel == Panel::Search {
                    cx.emit(Redraw::Overlay);
                }
            });
        })
        .detach();
    }
    fn keys(&mut self, event: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel == Panel::Island {
            self.pin_island()
        }
        let key = event.keystroke.key.as_str();
        let ctrl = event.keystroke.modifiers.control;
        match key {
            "f" if ctrl && self.panel == Panel::Folder => self.stack_find(w, cx),
            "backspace" if self.panel == Panel::Folder && !self.stack.search => {
                self.dispatch(Action::StackBack, w, cx)
            }
            "escape" => self.back(w, cx),
            "f1" => self.toggle_popup(Panel::Launch, w, cx),
            "f2" => self.toggle_popup(Panel::Search, w, cx),
            "f3" => self.show(Panel::Quick, w, cx),
            "f4" => self.show(Panel::Settings, w, cx),
            "f5" => self.dispatch(Action::Refresh, w, cx),
            "f6" => self.show(Panel::Notices, w, cx),
            "k" if ctrl => self.show(Panel::Search, w, cx),
            "q" if ctrl => cx.quit(),
            "enter" => self.confirm(w, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

fn main() {
    let args = std::env::args().collect::<Vec<_>>();
    if args.get(1).is_some_and(|a| a == menu_host::HOST) {
        std::process::exit(menu_host::host())
    }
    if args.get(1).is_some_and(|a| a == "--export-logs") {
        diagnostics::export_cli(args.iter().any(|a| a == "--no-open"));
        return;
    }
    if args.get(1).is_some_and(|a| a == "--guard") {
        let _session = diagnostics::start("guard");
        if let Some(pid) = args.get(2).and_then(|s| s.parse().ok())
            && let Some(raw) = args.get(3).and_then(|s| s.parse().ok())
        {
            native::guard(pid, raw)
        }
        return;
    }
    let preview = args.iter().any(|a| a == "--preview");
    let _session = diagnostics::start(if preview { "preview" } else { "desktop" });
    if !preview && native::running() {
        diagnostics::state("startup", "skipped_existing_desktop", true);
        return;
    }
    let _game_mode = if preview {
        None
    } else {
        native::GameModeWatch::register()
    };
    let keep_taskbar = args.iter().any(|a| a == "--keep-taskbar");
    let initial = match args.last().map(String::as_str) {
        Some("--power") => Panel::PowerMenu,
        Some("--island") => Panel::Island,
        Some("--widgets") => Panel::Widgets,
        Some("--settings") => Panel::Settings,
        Some("--notices") => Panel::Notices,
        Some("--quick") => Panel::Quick,
        Some("--launchpad") => Panel::Launch,
        Some("--search") => Panel::Search,
        _ => Panel::Home,
    };
    diagnostics::info(
        "startup",
        format_args!(
            "panel={initial:?} keep_taskbar_arg={keep_taskbar} game_watch={}",
            _game_mode.is_some()
        ),
    );
    let (app, boot) = startup::Startup::initialize();
    app.with_assets(Assets).run(move |cx: &mut App| {
        text_input::bind_keys(cx);
        let bounds = cx
            .primary_display()
            .map(|d| {
                if preview {
                    d.visible_bounds()
                } else {
                    d.bounds()
                }
            })
            .unwrap_or_else(|| Bounds::centered(None, size(px(1160.), px(740.)), cx));
        let dimensions = size(
            px(1220.).min(bounds.size.width * 0.9),
            px(790.).min(bounds.size.height * 0.9),
        );
        let area = if preview {
            Bounds::centered(None, dimensions, cx)
        } else {
            bounds
        };
        let result = cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(area)),
                show: preview,
                window_background: if preview && !args.iter().any(|a| a == "--backdrop") {
                    WindowBackgroundAppearance::Opaque
                } else {
                    WindowBackgroundAppearance::Transparent
                },
                titlebar: preview.then(|| TitlebarOptions {
                    title: Some("MAC Desktop".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_decorations: preview.then_some(desktop_kit::chrome::DECORATIONS),
                window_min_size: preview.then_some(size(px(840.), px(550.))),
                is_resizable: preview,
                is_minimizable: preview,
                is_movable: preview,
                focus: preview,
                // This overlay deliberately leaves the current application
                // in front during transitions. Animate on demand like the Dock.
                inactive_frame_interval: None,
                ..Default::default()
            },
            move |w, cx| {
                w.set_window_title("MAC Desktop");
                w.on_window_should_close(cx, |_, cx| {
                    cx.quit();
                    true
                });
                diagnostics::Timing::startup("model", || {
                    cx.new(|cx| Desktop::new(w, cx, preview, initial, boot))
                })
            },
        );
        match result {
            Ok(window) => {
                if !preview {
                    native::install(window, area, keep_taskbar, cx)
                } else {
                    cx.activate(true);
                }
            }
            Err(e) => {
                diagnostics::error("window.main", "open_failed");
                native::error(&format!("无法打开桌面窗口\n{e}"));
                cx.quit()
            }
        }
    });
}
