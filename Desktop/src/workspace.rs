use super::*;

#[derive(Default)]
pub(crate) struct WallpaperLoad {
    pub(crate) glass: glass::Environment,
    pub(crate) busy: bool,
    pub(crate) custom: bool,
    committed: bool,
    next: Option<backgrounds::Selection>,
    pub(crate) picking: bool,
    pub(crate) rotated: Option<Instant>,
}
#[derive(Clone)]
pub enum Action {
    TrayIcon(tray::Item, bool),
    Keyboard(Box<windows::Win32::UI::TextServices::TF_INPUTPROCESSORPROFILE>),
    Panel(Panel),
    Page(Page),
    Open(String),
    QuickLook(String),
    FolderColor(String, Option<u8>),
    EmptyBin,
    FileManager,
    Search(String),
    Folder(String),
    CurrentFolder,
    DockMore(Vec<(String, Action)>),
    DockApp(usize, String),
    DockTray(tray::Item, String, String),
    Divider,
    QuitApp(String),
    InputMenu(Point<Pixels>),
    Pin(String),
    Unpin(String),
    ToggleGame(String),
    Shift(String, isize),
    Favorite(String),
    MakeBox(Option<String>),
    Assign(String, Option<usize>),
    Remove(usize),
    Collection(String),
    Fold(String, Option<usize>, bool),
    Wallpaper(Option<String>),
    Size(u32),
    Toggle(Toggle),
    Task(shell::Task, bool),
    DesktopMode(bool),
    Arrange,
    Refresh,
    Device(String),
    Properties(String),
    WindowsProperties(String),
    Reveal(String),
    ShellMenu(String),
    NewFolder,
    CopyPath(String),
    ExportLogs,
    Quit,
    Minimize,
    Maximize,
    Confirm,
    Cancel,
    Clear,
    Undo,
    Access,
    Dismiss(u32),
    DismissAll,
    WindowsNotifications,
    AllApps(bool),
    LaunchPage(usize),
    Place(usize),
    Month(i32),
    WidgetGallery(&'static str),
    WidgetVisible(&'static str),
    WidgetWide(&'static str, bool),
    UpdateWeather,
    CloseExplorer,
    CloseWindow(shell::Task),
    ChooseFavorites,
    LaunchName(Option<String>),
    Ungroup(String),
    Extract(String, String),
    MapFolder(Option<String>),
    StackOptions(String, stacks::Options),
    StackEnter(String),
    StackBack,
    TestDisplay,
    KeepDisplay(bool),
    Choose(display::Mode),
}
pub struct Menu {
    pub pos: [f32; 2],
    pub items: Vec<(String, Action)>,
}
fn item(name: &str, action: Action) -> (String, Action) {
    (name.to_owned(), action)
}
impl Desktop {
    fn checked_menu_item(&self, toggle: Toggle) -> (String, Action) {
        let label = if self.state(toggle) == Some(true) {
            format!("✓  {}", toggle.name())
        } else {
            toggle.name().to_owned()
        };
        (label, Action::Toggle(toggle))
    }

    pub(crate) fn await_background(
        wait: futures_channel::oneshot::Receiver<startup::Background>,
        cx: &mut Context<Self>,
    ) {
        cx.spawn(async move |weak, cx| {
            let Ok(bg) = wait.await else {
                diagnostics::error("wallpaper.decode", "worker_unavailable");
                return;
            };
            let _ = weak.update(cx, |d, cx| {
                // A slow startup read does not block, or supersede, a later
                // selection. The previous image is still useful if that fails.
                if d.wallpaper_load.committed {
                    return;
                }
                let old = std::mem::replace(&mut d.wallpaper, bg.image);
                cx.drop_image(old, None);
                d.wallpaper_load.custom = bg.custom;
                if bg.custom {
                    cx.notify();
                } else {
                    cx.emit(Redraw::Settings);
                    if d.preview_wallpaper {
                        cx.emit(Redraw::Overlay);
                    }
                }
            });
        })
        .detach();
    }
    // Decode at most one image at a time. A newer selection supersedes any
    // in-flight one, even when the previous file lives on a slow drive.
    pub(crate) fn load_wallpaper(&mut self, path: Option<String>, cx: &mut Context<Self>) {
        self.select_background(backgrounds::Selection::Single(path), cx);
    }
    pub(crate) fn rotate_background(&mut self, now: Instant, cx: &mut Context<Self>) {
        if !self.layout.album.rotating() || self.wallpaper_load.busy || self.wallpaper_load.picking
        {
            return;
        }
        let last = *self.wallpaper_load.rotated.get_or_insert(now);
        if now.saturating_duration_since(last).as_secs() >= self.layout.album.seconds as u64 {
            self.select_background(self.layout.next_photo(), cx);
        }
    }
    pub(crate) fn select_background(
        &mut self,
        path: backgrounds::Selection,
        cx: &mut Context<Self>,
    ) {
        if self.wallpaper_load.busy {
            self.wallpaper_load.next = Some(path);
            return;
        }
        self.wallpaper_load.busy = true;
        let advancing = matches!(&path, backgrounds::Selection::Next(..));
        cx.emit(Redraw::Settings);
        let job = cx.background_spawn(async move {
            let start = Instant::now();
            let custom = path.is_custom();
            let image = path.prepare();
            if diagnostics::Timing::enabled() || image.is_none() {
                diagnostics::info(
                    "wallpaper.decode",
                    format_args!(
                        "custom={} ok={} elapsed_ms={}",
                        custom,
                        image.is_some(),
                        start.elapsed().as_millis()
                    ),
                );
            }
            image
        });
        cx.spawn(async move |weak, cx| {
            let image = job.await;
            let _ = weak.update(cx, |d, cx| {
                d.wallpaper_load.busy = false;
                d.wallpaper_load.rotated = Some(Instant::now());
                if let Some(next) = d.wallpaper_load.next.take() {
                    d.select_background(next, cx);
                } else if let Some((path, album, image)) = image {
                    if let Some(a) = album {
                        d.layout.album = a;
                    }
                    let old = std::mem::replace(&mut d.wallpaper, image);
                    cx.drop_image(old, None);
                    d.wallpaper_load.committed = true;
                    d.wallpaper_load.custom = path.is_some();
                    d.layout.wallpaper = path;
                    d.save();
                    cx.notify();
                } else {
                    if advancing && d.layout.album.rotating() {
                        d.layout.album.seconds = 0;
                        d.save();
                    }
                    d.report("没有可读取的新图片。请选择 PNG、JPEG、BMP 或 WebP 文件");
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(crate) fn open_path(path: String, cx: &mut Context<Self>) {
        let pending = cx.background_spawn(async move { shell::open_on_worker(&path) });
        cx.spawn(async move |weak, cx| {
            if let Err(error) = pending.await {
                let _ = weak.update(cx, |d, cx| {
                    d.report(error);
                    cx.notify()
                });
            }
        })
        .detach();
    }
    // A shell dialog dispatches Windows messages while it is open. Run it after
    // returning from the input callback so GPUI can update the desktop normally.
    pub fn shell_dialog(
        cx: &mut Context<Self>,
        open: impl FnOnce() -> Result<(), String> + 'static,
    ) {
        cx.spawn(async move |weak, cx| {
            if let Err(error) = open() {
                let _ = weak.update(cx, |d, cx| {
                    d.report(error);
                    cx.notify()
                });
            }
        })
        .detach();
    }
    fn map_stack_folder(&mut self, owner: isize, old: Option<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |weak, cx| {
            if let Some(path) = native::choose_folder(owner) {
                let _ = weak.update(cx, |d, cx| {
                    d.layout.map_folder(old.as_deref(), path);
                    d.save();
                    d.refresh_stacks(cx);
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub fn dispatch(&mut self, action: Action, w: &mut Window, cx: &mut Context<Self>) {
        #[cfg(test)]
        native::check_dock_route(&action);
        use Action as A;
        if w.window_handle()
            .downcast::<settings_window::SettingsWindow>()
            .is_some()
        {
            match action {
                A::Page(p) => self.select_page(p, cx),
                A::MapFolder(old) => self.map_stack_folder(
                    shell::hwnd(w).map_or(self.main_handle, |h| h.0 as isize),
                    old,
                    cx,
                ),
                other => native::forward(other, cx),
            }
            return;
        }
        if !self.preview && w.window_handle().downcast::<Self>().is_none() {
            native::forward(action, cx);
            return;
        }
        // With no popover to dismiss, a warm app switch must not refocus the
        // invisible text input or invalidate the full desktop on every display.
        let switch_window = matches!(action, A::Task(..))
            && self.panel == Panel::Home
            && self.menu.is_none()
            && self.previews.is_none();
        let close_input_menu = matches!(action, A::InputMenu(_)) && self.input_menu_open();
        let switching = matches!(&action, A::Panel(p) if Self::is_status_panel(*p))
            || matches!(action, A::InputMenu(_)) && !close_input_menu;
        if self.menu.take().is_some() && !switching {
            self.sync_layer();
        }
        self.hovered = None;
        if !matches!(
            action,
            A::DockTray(..) | A::DockApp(..) | A::TrayIcon(_, false)
        ) {
            self.window_requests.cancel();
        }
        let operation = match &action {
            A::Keyboard(_) => "action.keyboard",
            A::Open(_) => "action.open",
            A::EmptyBin => "action.empty_bin",
            A::FileManager | A::Search(_) | A::Folder(_) | A::CurrentFolder
                if self.layout.windows_files =>
            {
                "action.explorer"
            }
            A::FileManager | A::Search(_) | A::Folder(_) | A::CurrentFolder => "action.files",
            A::Device(_) => "action.device",
            A::TestDisplay | A::KeepDisplay(_) | A::Choose(_) => "action.display",
            A::Task(..) | A::CloseWindow(_) | A::QuitApp(_) => "action.window",
            A::Wallpaper(_) => "action.wallpaper",
            A::Properties(_) | A::WindowsProperties(_) => "action.properties",
            A::Reveal(_) => "action.reveal",
            A::ShellMenu(_) => "action.shell_menu",
            A::NewFolder => "action.new_folder",
            A::CopyPath(_) => "action.copy_path",
            _ => "action.desktop",
        };
        let result: Result<(), String> = match action {
            A::TrayIcon(icon, context) => {
                self.tray_action(icon, context, w, cx);
                Ok(())
            }
            A::Keyboard(profile) => input::select(&profile)
                .map(|_| {
                    self.keyboard.selected(&profile);
                    cx.notify();
                })
                .map_err(|e| e.to_string()),
            A::Panel(p) => {
                self.show(p, w, cx);
                Ok(())
            }
            A::Choose(m) => {
                self.choose_mode(m);
                Ok(())
            }
            A::TestDisplay => {
                if self.trial.is_none()
                    && let Some(m) = self.chosen
                {
                    display::Trial::start(m).map(|t| self.trial = Some(t))
                } else {
                    Ok(())
                }
            }
            A::KeepDisplay(keep) => {
                self.end_trial(keep, cx);
                Ok(())
            }
            A::Page(p) => {
                self.select_page(p, cx);
                self.show(Panel::Settings, w, cx);
                Ok(())
            }
            A::FileManager => {
                self.show(Panel::Home, w, cx);
                shell::file_manager(None, None)
            }
            A::EmptyBin => {
                self.show(Panel::Home, w, cx);
                cx.spawn(async move |weak, cx| {
                    let result = native::empty_bin();
                    let _ = weak.update(cx, |d, cx| {
                        d.refresh_bin(cx);
                        if let Err(message) = result {
                            d.report(message);
                        }
                        cx.notify();
                    });
                })
                .detach();
                Ok(())
            }
            A::WidgetGallery(kind) => {
                self.show(Panel::Widgets, w, cx);
                self.widgets.gallery_source = Some(kind);
                Ok(())
            }
            A::WidgetVisible(kind) => {
                self.toggle_widget(kind, cx);
                Ok(())
            }
            A::WidgetWide(kind, wide) => {
                self.set_widget_width(kind, wide, cx);
                Ok(())
            }
            A::UpdateWeather => {
                self.refresh_weather(true, cx);
                Ok(())
            }
            A::Month(offset) => {
                self.widgets.month = if offset == 0 {
                    0
                } else {
                    self.widgets
                        .month
                        .saturating_add(offset)
                        .clamp(-12000, 12000)
                };
                Ok(())
            }
            A::Place(i) => {
                if self.panel == Panel::City
                    && !self.widgets.card_closing()
                    && let Some(city) = self.widgets.places.get(i)
                {
                    let data = &mut self.layout.organizer.widgets;
                    let same_city = data["lat"].as_f64() == Some(city.lat)
                        && data["lon"].as_f64() == Some(city.lon);
                    data["city"] = serde_json::json!(city.name);
                    data["lat"] = serde_json::json!(city.lat);
                    data["lon"] = serde_json::json!(city.lon);
                    if !same_city {
                        data["forecast"] = serde_json::Value::Null;
                    }
                    self.save();
                    self.refresh_weather(true, cx);
                    self.show(Panel::Home, w, cx);
                }
                Ok(())
            }
            A::CloseExplorer => {
                let tasks = shell::explorer_windows();
                let count = tasks
                    .iter()
                    .filter(|t| shell::close_window(t).is_ok())
                    .count();
                self.report(format!("已请求关闭 {count} 个资源管理器窗口"));
                Ok(())
            }
            A::Divider => Ok(()),
            A::QuitApp(path) => {
                self.show(Panel::Home, w, cx);
                self.quit_app(path, cx);
                Ok(())
            }
            A::CloseWindow(task) => shell::close_window(&task),
            A::Open(p)
                if !self.layout.windows_files
                    && shell::is_manager(self.targets.get(&p).unwrap_or(&p)) =>
            {
                self.show(Panel::Home, w, cx);
                shell::file_manager(None, None)
            }
            A::Open(p)
                if p.to_lowercase()
                    .starts_with(r"shell:appsfolder\windows.immersivecontrolpanel_")
                    || p.eq_ignore_ascii_case("::{26EE0668-A00A-44D7-9371-BEB064C98683}") =>
            {
                self.show(Panel::Settings, w, cx);
                Ok(())
            }
            A::FolderColor(path, tone) => {
                self.assign_folder_color(&path, tone, cx);
                Ok(())
            }
            A::QuickLook(path) => {
                self.show(Panel::Home, w, cx);
                self.quick_look(Some(&path), cx);
                Ok(())
            }
            A::Open(p) => {
                self.show(Panel::Home, w, cx);
                Self::open_path(p, cx);
                Ok(())
            }
            A::Search(q) => {
                let r = shell::file_manager(None, Some(&q));
                if r.is_ok() {
                    self.show(Panel::Home, w, cx)
                }
                r
            }
            A::Folder(p) => {
                if self.panel == Panel::Folder && self.stack.root.eq_ignore_ascii_case(&p) {
                    self.show(Panel::Home, w, cx);
                } else {
                    self.open_stack(p, true, w, cx);
                }
                Ok(())
            }
            A::StackEnter(p) => {
                self.stack.parents.push(self.folder_path.clone());
                self.open_stack(p, false, w, cx);
                Ok(())
            }
            A::StackBack => {
                if let Some(p) = self.stack.parents.pop() {
                    self.open_stack(p, false, w, cx)
                }
                Ok(())
            }
            A::StackOptions(p, o) => {
                let active =
                    self.panel == Panel::Folder && self.stack.root.eq_ignore_ascii_case(&p);
                self.layout.stacks.insert(p, o);
                if active {
                    self.open_stack(self.folder_path.clone(), false, w, cx);
                }
                self.refresh_stacks(cx);
                self.save();
                Ok(())
            }
            A::MapFolder(old) => {
                self.show(Panel::Home, w, cx);
                self.map_stack_folder(self.main_handle, old, cx);
                Ok(())
            }
            A::CurrentFolder => {
                self.show(Panel::Home, w, cx);
                shell::file_manager(Some(&self.folder_path), None)
            }
            A::Pin(p) => {
                if Path::new(&p).is_dir() {
                    self.layout.map_folder(None, p);
                } else {
                    self.layout.pin(&p);
                }
                self.refresh_stacks(cx);
                self.save();
                Ok(())
            }
            A::ToggleGame(path) => {
                native::tasks_changed();
                self.layout.toggle_game(path);
                self.save();
                Ok(())
            }
            A::Unpin(p) => {
                self.layout.unpin(&p);
                self.stack.previews.remove(&p);
                if self.panel == Panel::Folder && self.stack.root.eq_ignore_ascii_case(&p) {
                    self.show(Panel::Home, w, cx);
                }
                self.save();
                Ok(())
            }
            A::Shift(p, n) => {
                self.layout.move_pin(&p, n);
                self.save();
                Ok(())
            }
            A::Favorite(p) => {
                self.layout.toggle_favorite(&p);
                self.backup = None;
                self.save();
                if !self.launch.edit && self.favorites {
                    self.selected = self.selected.min(self.filtered(cx).len().saturating_sub(1));
                    self.launch_page = self.selected / self.geometry().1;
                }
                Ok(())
            }
            A::MakeBox(p) => {
                self.pending_box = p;
                self.show(Panel::NewBox, w, cx);
                Ok(())
            }
            A::Assign(p, i) => {
                for path in self.selection.batch(&p) {
                    self.layout.assign(&path, i);
                }
                self.selection.selected.clear();
                self.save();
                Ok(())
            }
            A::Remove(i) => {
                self.layout.remove_box(i);
                self.save();
                Ok(())
            }
            A::Fold(key, i, value) => {
                if let Some(index) = i
                    && let Some(b) = self.layout.boxes.get_mut(index)
                {
                    b.collapsed = value
                } else {
                    self.layout.folded.insert(key, value);
                }
                self.save();
                Ok(())
            }
            A::Collection(key) => {
                self.collection(&key, w, cx);
                Ok(())
            }
            A::Wallpaper(path) => {
                self.load_wallpaper(path, cx);
                Ok(())
            }
            A::Size(size) => {
                self.layout.dock_size = size;
                self.save();
                Ok(())
            }
            A::Toggle(t) => {
                self.toggle(t, cx);
                Ok(())
            }
            A::Task(task, minimize) => {
                if !switch_window {
                    self.show(Panel::Home, w, cx);
                }
                if minimize {
                    self.minimize_window(task, cx)
                } else {
                    self.bring_to_front(task, cx);
                    Ok(())
                }
            }
            A::DockTray(icon, path, launch) => {
                if self.panel != Panel::Home {
                    self.show(Panel::Home, w, cx);
                }
                self.native_restore(icon, path, launch, cx);
                Ok(())
            }
            A::Device(id) => {
                let res = system::set_default(&id).map_err(|e| e.to_string());
                self.refresh_devices(cx);
                res
            }
            A::DesktopMode(mac) => {
                self.layout.mac_mode = mac;
                self.refresh_boxes(false, cx);
                self.selection = selection::State::default();
                self.dragging = None;
                self.save();
                Ok(())
            }
            A::Arrange => {
                if self.layout.mac_mode {
                    self.layout.mac_positions.clear()
                } else {
                    self.layout.positions.clear()
                }
                self.selection = selection::State::default();
                self.save();
                Ok(())
            }
            A::Refresh => {
                self.refresh_bin(cx);
                self.refresh_weather(true, cx);
                self.update_tray(cx);
                self.refresh_stacks(cx);
                self.refresh_desktop_files(cx);
                self.refresh_boxes(true, cx);
                self.refresh_tasks(cx);
                self.icons.refresh();
                self.reload_apps(cx);
                self.refresh_devices(cx);
                if self.panel == Panel::Notices {
                    self.read_notices(false, cx)
                }
                if self.panel == Panel::Folder && !self.folder_path.is_empty() {
                    self.open_stack(self.folder_path.clone(), false, w, cx)
                }
                Ok(())
            }
            A::Properties(p) => {
                self.show(Panel::Home, w, cx);
                Self::shell_dialog(cx, move || shell::properties(&p));
                Ok(())
            }
            A::WindowsProperties(p) => {
                self.show(Panel::Home, w, cx);
                Self::shell_dialog(cx, move || shell::windows_properties(&p));
                Ok(())
            }
            A::Reveal(p) => {
                self.show(Panel::Home, w, cx);
                shell::reveal(&p)
            }
            A::ShellMenu(p) => {
                let request = crate::menu_host::Request::capture(
                    windows::Win32::Foundation::HWND(self.main_handle as _),
                    vec![p.into()],
                );
                cx.spawn(async move |weak, cx| {
                    let result = match request {
                        Ok(request) => request.open().await,
                        Err(e) => Err(e),
                    };
                    let _ = weak.update(cx, |d, cx| match result {
                        Ok(true) => d.refresh_desktop_files(cx),
                        Ok(false) => {}
                        Err(e) => {
                            d.report(e.to_string());
                            cx.notify()
                        }
                    });
                })
                .detach();
                Ok(())
            }
            A::CopyPath(p) => {
                cx.write_to_clipboard(ClipboardItem::new_string(p));
                self.report("已复制路径");
                Ok(())
            }
            A::NewFolder => {
                let r = shell::new_folder();
                self.refresh_desktop_files(cx);
                r
            }
            A::Minimize => {
                w.minimize_window();
                Ok(())
            }
            A::Maximize => {
                w.zoom_window();
                Ok(())
            }
            A::ExportLogs => {
                self.export_logs(cx);
                Ok(())
            }
            A::Quit => {
                diagnostics::info("session", "quit_requested");
                cx.quit();
                Ok(())
            }
            A::Confirm => {
                self.confirm(w, cx);
                Ok(())
            }
            A::Cancel => {
                self.back(w, cx);
                Ok(())
            }
            A::Clear => {
                let old = std::mem::take(&mut self.layout.favorites);
                match self.profile.write(&config(), &self.layout) {
                    Ok(()) => {
                        self.invalidate_launch_list();
                        self.backup = Some(old);
                        self.favorites = false;
                        self.show(Panel::Launch, w, cx);
                        Ok(())
                    }
                    Err(e) => {
                        self.layout.favorites = old;
                        Err(e.to_string())
                    }
                }
            }
            A::Undo => {
                if let Some(f) = self.backup.take() {
                    self.layout.favorites = f;
                    self.favorites = true;
                    self.layout.launch_personal = true;
                    self.save();
                }
                Ok(())
            }
            A::Access => {
                self.read_notices(true, cx);
                Ok(())
            }
            A::Dismiss(id) => self.dismiss_notices(Some(id), cx),
            A::DismissAll => self.dismiss_notices(None, cx),
            A::WindowsNotifications => {
                self.show(Panel::Home, w, cx);
                native::open_notifications();
                Ok(())
            }
            A::ChooseFavorites => {
                self.launch = launch::State::default();
                self.launch.edit = true;
                w.focus(&self.input.focus_handle(cx), cx);
                self.favorites = false;
                self.launch_page = 0;
                self.selected = 0;
                self.clear(cx);
                Ok(())
            }
            A::LaunchName(id) => {
                self.launch.rename = id.clone();
                self.show(Panel::LaunchName, w, cx);
                if let Some(key) = id
                    && let Some(f) = self.layout.launch_folders.get(&key)
                {
                    self.input.update(cx, |t, cx| {
                        t.set_text(&f.name, cx);
                        t.select_all_text(cx);
                    });
                }
                Ok(())
            }
            A::Ungroup(key) => {
                self.layout.dissolve(&key);
                if self.launch.folder.as_ref() == Some(&key) {
                    self.leave_launch_folder();
                }
                self.save();
                Ok(())
            }
            A::Extract(key, p) => {
                self.layout.take_out(&key, &p);
                if self.launch.folder.as_ref() == Some(&key)
                    && !self.layout.launch_folders.contains_key(&key)
                {
                    self.leave_launch_folder();
                }
                self.save();
                Ok(())
            }
            A::AllApps(f) => {
                self.launch = launch::State::default();
                self.favorites = f;
                if self.layout.launch_personal != f {
                    self.layout.launch_personal = f;
                    self.save();
                }
                self.selected = 0;
                self.launch_page = 0;
                self.clear(cx);
                w.focus(&self.input.focus_handle(cx), cx);
                Ok(())
            }
            A::LaunchPage(n) => {
                self.turn_page(n);
                w.refresh();
                return;
            }
            A::InputMenu(pos) => {
                if Self::is_status_panel(self.panel) {
                    self.clear_status();
                } else if self.panel != Panel::Home {
                    self.show(Panel::Home, w, cx);
                }
                if !close_input_menu {
                    self.main_menu("输入法", pos, cx);
                }
                Ok(())
            }
            A::DockMore(items) => {
                self.open_dock_more(items, w, cx);
                Ok(())
            }
            A::DockApp(index, path) => {
                self.click_app(
                    index,
                    Some(&path),
                    A::Open(path.clone()),
                    dock_apps::AppClick::Open,
                    w,
                    cx,
                );
                Ok(())
            }
        };
        if switch_window && result.is_ok() {
            return;
        }
        if let Err(e) = result {
            diagnostics::error(operation, format_args!("failed panel={:?}", self.panel));
            self.report(e);
        }
        if !self.preview && self.menu.is_none() && self.panel == Panel::Home {
            native::layer(self.main_handle, true);
        }
        cx.notify()
    }
    pub fn main_menu(&mut self, name: &str, pos: Point<Pixels>, cx: &mut Context<Self>) {
        use Action as A;
        let mut items = match name {
            "输入法" => {
                let mut list = self
                    .keyboard
                    .sources()
                    .into_iter()
                    .map(|(name, p)| (name, A::Keyboard(Box::new(p))))
                    .collect::<Vec<_>>();
                let root = PathBuf::from(
                    std::env::var_os("SystemRoot").unwrap_or_else(|| r"C:\Windows".into()),
                )
                .join("System32");
                for (label, file) in [
                    ("显示字符检视器", "charmap.exe"),
                    ("显示虚拟键盘", "osk.exe"),
                ] {
                    let path = root.join(file);
                    if path.is_file() {
                        list.push(item(label, A::Open(path.to_string_lossy().into_owned())));
                    }
                }
                list.push(item("键盘设置…", A::Page(Page::Input)));
                list
            }
            "文件" => vec![
                item(self.layout.open_manager_label(), A::FileManager),
                item("新建桌面文件夹", A::NewFolder),
                item("搜索文件    F2", A::Panel(Panel::Search)),
                item("下载项目", A::Folder(shell::downloads())),
            ],
            "视图" | "桌面" if self.layout.experience.hide_desktop_items => vec![
                item("显示桌面项目", A::Toggle(Toggle::DesktopItems)),
                item("编辑小组件…", A::Panel(Panel::Widgets)),
                item("刷新桌面    F5", A::Refresh),
                item("桌面与 Dock", A::Page(Page::Desktop)),
                item("显示器设置", A::Page(Page::Display)),
            ],
            "视图" | "桌面" if self.layout.mac_mode => vec![
                item("隐藏桌面项目", A::Toggle(Toggle::DesktopItems)),
                item("新建文件夹", A::NewFolder),
                item(
                    if self.layout.stacked {
                        "✓  启用堆叠"
                    } else {
                        "启用堆叠"
                    },
                    A::Toggle(Toggle::Stacked),
                ),
                item("重新排列图标", A::Arrange),
                item("编辑小组件…", A::Panel(Panel::Widgets)),
                item("刷新桌面    F5", A::Refresh),
                item("桌面与 Dock", A::Page(Page::Desktop)),
                item("显示器设置", A::Page(Page::Display)),
            ],
            "视图" | "桌面" => vec![
                item("隐藏桌面项目", A::Toggle(Toggle::DesktopItems)),
                item("编辑小组件…", A::Panel(Panel::Widgets)),
                item(
                    if self.layout.grouped {
                        "展开桌面图标"
                    } else {
                        "按类型整理桌面"
                    },
                    A::Toggle(Toggle::Group),
                ),
                item("重新排列图标", A::Arrange),
                item("新建整理盒…", A::MakeBox(None)),
                item("新建文件夹", A::NewFolder),
                item("刷新桌面    F5", A::Refresh),
                item("桌面与 Dock", A::Page(Page::Desktop)),
                item("显示器设置", A::Page(Page::Display)),
            ],
            "前往" => vec![
                item("启动台    F1", A::Panel(Panel::Launch)),
                item(
                    "桌面",
                    A::Open(shell::desktop_path().to_string_lossy().into_owned()),
                ),
                item("下载", A::Folder(shell::downloads())),
                item("搜索文件", A::Panel(Panel::Search)),
                item("回收站", A::Open(shell::RECYCLE_BIN.into())),
            ],
            "窗口" => self
                .tasks
                .iter()
                .map(|task| item(&text_clip(&task.title, 21), A::Task(task.clone(), false)))
                .collect(),
            "回收站" => vec![
                item("打开回收站", A::Open(shell::RECYCLE_BIN.into())),
                item("清空回收站…", A::EmptyBin),
            ],
            "文件管理器" => vec![
                item(self.layout.open_manager_label(), A::FileManager),
                item("搜索文件", A::Panel(Panel::Search)),
                item("下载", A::Open(shell::downloads())),
            ],
            "启动台" => vec![
                item("打开启动台", A::Panel(Panel::Launch)),
                item("应用与通知", A::Page(Page::Apps)),
            ],
            "系统设置" => vec![
                item("显示设置窗口", A::Panel(Panel::Settings)),
                item("全部设置", A::Page(Page::Index)),
            ],
            "Dock" => vec![
                item("设置…    F4", A::Panel(Panel::Settings)),
                item("桌面与 Dock", A::Page(Page::Desktop)),
                item("映射文件夹…", A::MapFolder(None)),
                item("始终自动隐藏", A::Toggle(Toggle::AutoHide)),
                self.checked_menu_item(Toggle::HideMenuWhenMaximized),
                self.checked_menu_item(Toggle::HideBarsInFullscreen),
                item("悬停放大", A::Toggle(Toggle::Magnify)),
                item("启动台", A::Panel(Panel::Launch)),
            ],
            _ => vec![
                item("关于本机", A::Page(Page::General)),
                item("导出诊断日志…", A::ExportLogs),
                item("启动台    F1", A::Panel(Panel::Launch)),
                item("搜索文件    F2", A::Panel(Panel::Search)),
                item(self.layout.open_manager_label(), A::FileManager),
                item(
                    self.layout.monitor_name(),
                    A::Open(self.layout.monitor_target().into()),
                ),
                item("系统设置…    F4", A::Panel(Panel::Settings)),
                item("控制中心    F3", A::Panel(Panel::Quick)),
                item("电源与会话…", A::Panel(Panel::PowerMenu)),
                item("通知中心    F6", A::Panel(Panel::Notices)),
                item("退出桌面    Ctrl+Alt+Q", A::Quit),
            ],
        };
        if name == "窗口" {
            items.insert(
                0,
                item(
                    self.layout.monitor_name(),
                    A::Open(self.layout.monitor_target().into()),
                ),
            );
            if !self.layout.windows_task_manager {
                items.push(item("Windows 任务管理器", A::Open("taskmgr.exe".into())))
            }
        }
        let offset = if self.preview {
            0.
        } else if name == "输入法" {
            native::status_popup(self.main_handle)
        } else {
            native::popup(self.main_handle, true);
            0.
        };
        self.menu = Some(Menu {
            pos: [f32::from(pos.x) - offset, f32::from(pos.y).max(37.)],
            items,
        });
        cx.notify();
    }
    pub fn item_menu(&mut self, p: &str, pos: Point<Pixels>, cx: &mut Context<Self>) {
        use Action as A;
        if shell::is_recycle_bin(p) {
            self.main_menu("回收站", pos, cx);
            return;
        }
        let path = p.to_owned();
        let mut items = vec![item("打开", A::Open(path.clone()))];
        if Path::new(p).is_absolute() {
            items.push(item("快速查看", A::QuickLook(path.clone())));
        }
        if Path::new(p).is_absolute() && Path::new(p).parent().is_some() {
            items.push(item("打开文件所在的位置", A::Reveal(path.clone())));
        }
        if self.board_directory(p) {
            items.push(item("文件夹颜色", A::FolderColor(path.clone(), None)));
        }
        let targets = self.tasks_for(p);
        let target = self.dock_target(p);
        let exe = targets.first().map_or(target, |task| task.path.as_str());
        if Path::new(exe).is_absolute()
            && Path::new(exe)
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
        {
            let label = if self.layout.marked_game(exe) {
                "取消游戏标记"
            } else {
                "标记为游戏"
            };
            items.push(item(label, A::ToggleGame(exe.to_owned())));
        }
        for task in targets {
            items.push(item(
                &text_clip(&task.title, 22),
                A::Task(task.clone(), false),
            ));
            items.push(item("最小化窗口", A::Task(task.clone(), true)));
            items.push(item("关闭窗口", A::CloseWindow(task)));
        }
        if self.layout.pinned.iter().any(|v| v.eq_ignore_ascii_case(p)) {
            items.extend([
                item("从 Dock 移除", A::Unpin(path.clone())),
                item("向左移动", A::Shift(path.clone(), -1)),
                item("向右移动", A::Shift(path.clone(), 1)),
            ]);
        } else {
            items.push(item("固定到 Dock", A::Pin(path.clone())))
        }
        let favorite = self.layout.is_favorite(&path);
        items.push(item(
            if favorite {
                "从我的应用移除"
            } else {
                "添加到我的应用"
            },
            A::Favorite(path.clone()),
        ));
        if self.board_directory(p) || self.stack.directories.contains(p) {
            items.push(item("浏览文件夹堆栈", A::Folder(path.clone())))
        }
        if ["png", "jpg", "jpeg"].contains(
            &Path::new(p)
                .extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
                .as_str(),
        ) {
            items.push(item("设为桌面背景", A::Wallpaper(Some(path.clone()))))
        }
        if !self.layout.mac_mode
            && (self.files.items.iter().any(|x| x.path == p) || self.panel == Panel::Folder)
        {
            for (idx, b) in self.layout.boxes.iter().enumerate() {
                if b.paths
                    .iter()
                    .any(|value| value.eq_ignore_ascii_case(&path))
                {
                    items.push(item("移出整理盒", A::Assign(path.clone(), None)))
                } else {
                    items.push(item(
                        &format!("移到「{}」", b.name),
                        A::Assign(path.clone(), Some(idx)),
                    ))
                }
            }
            items.push(item("新建整理盒…", A::MakeBox(Some(path.clone()))));
        }
        let batch = self.selection.batch(p);
        if batch.len() > 1 {
            items.insert(
                0,
                item(
                    &format!("复制所选 {} 项的路径", batch.len()),
                    A::CopyPath(batch.join("\r\n")),
                ),
            );
        }
        items.push(item("复制路径", A::CopyPath(path.clone())));
        if !self.layout.windows_files
            && Path::new(p).is_absolute()
            && shell::manager_exe().is_some()
        {
            items.push(item("属性", A::Properties(path.clone())));
            items.push(item("Windows 属性…", A::WindowsProperties(path.clone())));
        } else {
            items.push(item("属性", A::WindowsProperties(path.clone())));
        }
        items.push(item("更多文件操作…", A::ShellMenu(path)));
        if !self.preview {
            native::popup(self.main_handle, true);
        }
        self.menu = Some(Menu {
            pos: [pos.x.into(), pos.y.into()],
            items,
        });
        cx.notify()
    }
    pub fn context_menu(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let menu = self.menu.as_ref()?;
        let [width, height] = self.screen;
        if self.input_menu_open() {
            return Some(input::popup(&self.keyboard, menu, self.screen, cx));
        }
        let h = menu.height().min(height - 56.);
        let mut node = glass::panel(glass::MENU_RADIUS)
            .absolute()
            .w(px(242.))
            .rounded(px(14.))
            .h(px(h))
            .p(px(6.))
            .top(px(menu.pos[1].clamp(5., height - h - 4.)))
            .left(px(menu.pos[0].clamp(5., width - 248.)))
            .on_mouse_down_out(cx.listener(|d, _, _, cx| {
                d.menu = None;
                d.sync_layer();
                cx.notify()
            }))
            .id("context")
            .overflow_y_scroll();
        for (i, (label, a)) in menu.items.iter().enumerate() {
            if matches!(a, Action::Divider) {
                node = node.child(
                    div()
                        .h(px(9.))
                        .flex_none()
                        .px(px(7.))
                        .flex()
                        .items_center()
                        .child(div().w_full().h(px(1.)).bg(theme::line_strong())),
                );
                continue;
            }
            if let Action::FolderColor(path, _) = a {
                node = node.child(self.folder_palette(path, cx));
                continue;
            }
            let action = a.clone();
            node = node.child(
                div()
                    .id(("menu", i))
                    .h(px(33.))
                    .flex_none()
                    .when(matches!(a, Action::QuitApp(_)), |d| {
                        d.text_color(rgb(if theme::is_dark() { 0xff7874 } else { 0xd12b27 }))
                    })
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .rounded(px(8.))
                    .px(px(10.))
                    .hover(|d| d.bg(theme::signal()).text_color(rgb(0xffffff)))
                    .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                    .child(div().truncate().child(label.clone())),
            );
        }
        Some(node.into_any_element())
    }
    pub fn tasks_for(&self, path: &str) -> Vec<shell::Task> {
        dock_apps::windows(&self.tasks, self.dock_target(path))
    }
    pub fn free_files(&self) -> Vec<Entry> {
        self.files
            .items
            .iter()
            .filter(|e| {
                !self
                    .layout
                    .boxes
                    .iter()
                    .any(|b| b.paths.iter().any(|p| p.eq_ignore_ascii_case(&e.path)))
            })
            .cloned()
            .collect()
    }
    pub fn shortcut(
        &mut self,
        e: Entry,
        idx: usize,
        pos: [f32; 2],
        w: &Window,
        cx: &Context<Self>,
    ) -> Stateful<Div> {
        self.selection.positions.insert(e.path.clone(), pos);
        let art = if self.board_directory(&e.path) {
            picture(
                self.layout.folder_image(&e.path),
                if self.layout.mac_mode { 58. } else { 48. },
            )
        } else {
            self.art(&e.path, if self.layout.mac_mode { 56. } else { 48. })
        };
        let path = e.path.clone();
        let target = path.clone();
        let key = path.clone();
        let mac = self.layout.mac_mode;
        let selected = self.selection.selected.contains(&key);
        let mut tooltip = None;
        let caption = if mac {
            let (lines, clipped) = desktop::captions::wrap(&e.name, w);
            if clipped
                && self.menu.is_none()
                && self.dragging.is_none()
                && self.panel == Panel::Home
            {
                tooltip = Some(e.name.clone());
            }
            let label = || {
                div()
                    .text_center()
                    .whitespace_nowrap()
                    .text_size(px(desktop::captions::FONT_SIZE))
                    .line_height(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(lines.clone())
            };
            div()
                .max_w_full()
                .relative()
                .px(px(3.))
                .rounded(px(4.))
                .when(selected, |d| d.bg(rgba(0x0a73effa)))
                .when(!selected, |d| {
                    // The broad shadow softens busy wallpaper while the narrow
                    // glyph shadow keeps light strokes distinct on white.
                    d.rounded(px(9.))
                        .shadow(vec![
                            BoxShadow::new(px(0.), px(1.), rgba(0x03091d85).into())
                                .blur_radius(px(6.))
                                .spread_radius(px(-1.5)),
                        ])
                        .child(
                            label()
                                .absolute()
                                .left(px(3.))
                                .right(px(3.))
                                .top(px(1.))
                                .text_color(rgba(0x01040cb0)),
                        )
                })
                .child(label().text_color(rgb(0xffffff)))
        } else {
            div()
                .max_w_full()
                .truncate()
                .bg(rgba(0x0c23536c))
                .text_size(px(12.))
                .text_color(rgb(0xffffff))
                .px(px(5.))
                .rounded(px(5.))
                .child(e.name)
        };
        div()
            .id(("desktop-icon", idx))
            .when_some(tooltip, |d, name| {
                d.tooltip(move |_, cx| cx.new(|_| glass::Tip(name.clone())).into())
            })
            .when(selected && !mac, |s| {
                s.bg(rgba(0x2683ef80))
                    .border_1()
                    .border_color(rgba(0xa1d1ffb0))
            })
            .absolute()
            .top(px(pos[1]))
            .left(px(pos[0]))
            .w(px(100.))
            .h(px(if mac { 98. } else { 85. }))
            .rounded(px(12.))
            .flex()
            .flex_col()
            .items_center()
            .when(!mac, |d| d.justify_center())
            .gap(px(if mac { 2. } else { 5. }))
            .hover(|s| s.bg(rgba(0xffffff24)))
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |d, ev: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    d.selection.select(&key, ev);
                    d.moving = false;
                    if d.selection.selected.contains(&key)
                        && (if d.layout.mac_mode {
                            !d.layout.stacked
                        } else {
                            !d.layout.organizer.locked
                        })
                    {
                        d.selection.drag();
                        d.dragging = Some((key.clone(), ev.position, pos));
                    }
                    d.refresh_board(cx)
                }),
            )
            .on_click(cx.listener(move |d, ev: &ClickEvent, w, cx| {
                if ev.click_count() >= 2 && !d.moving {
                    d.dispatch(Action::Open(path.clone()), w, cx)
                } else if !d.moving {
                    d.focus_selected_files(w, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    d.item_menu(&target, e.position, cx)
                }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_center()
                    .when(mac, |d| d.size(px(64.)).flex_none().rounded(px(10.)))
                    .when(mac && selected, |d| {
                        d.bg(rgba(0x13192681))
                            .border_1()
                            .border_color(rgba(0xffffff80))
                    })
                    .child(art),
            )
            .child(caption)
    }
    pub fn board(&mut self, w: &Window, cx: &Context<Self>) -> AnyElement {
        self.selection.positions.clear();
        let board = div()
            .track_focus(&self.file_keys)
            .on_key_down(cx.listener(Self::file_key))
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|d, e: &MouseDownEvent, _, cx| d.main_menu("桌面", e.position, cx)),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, e: &MouseDownEvent, w, cx| {
                    if d.layout.experience.hide_desktop_items {
                        if d.panel != Panel::Home {
                            d.show(Panel::Home, w, cx);
                        }
                        return;
                    }
                    let icon_height = if d.layout.mac_mode { 98. } else { 85. };
                    let cells = d
                        .selection
                        .positions
                        .iter()
                        .map(|(p, [x, y])| (p.clone(), [*x, *y, *x + 100., *y + icon_height]))
                        .collect();
                    d.selection
                        .start(e, cells, [0., 33., d.screen[0], d.screen[1]], None);
                    d.refresh_board(cx);
                    if d.panel != Panel::Home {
                        d.show(Panel::Home, w, cx)
                    } else if d.preview {
                        w.focus(&d.focus, cx)
                    }
                }),
            );
        let board = if self.layout.experience.hide_desktop_items {
            board
        } else if self.layout.mac_mode {
            self.mac_icons(board, w, cx)
        } else {
            self.organizer(board, w, cx)
        };
        self.widget_cards(board, cx)
            .children(self.selection.overlay())
            .into_any_element()
    }
    pub fn moved(&mut self, e: &MouseMoveEvent, cx: &mut Context<Self>) {
        let pos = e.position;
        let [sw, sh] = self.screen;
        if self.preview && self.layout.auto_hide {
            let y = f32::from(pos.y);
            let show = y >= sh - 3.
                || (self.motion.slide.offset < 1.
                    && (self.motion.contains(pos.x.into(), y)
                        || self
                            .previews
                            .as_ref()
                            .is_some_and(previews::Preview::visible)));
            if self.dock_shown != show {
                self.dock_shown = show;
                cx.notify()
            }
        }
        if e.pressed_button != Some(MouseButton::Left) {
            if self.finish_move() {
                self.refresh_board(cx);
            }
            return;
        }
        if self.selection.update(pos) {
            self.refresh_board(cx);
            return;
        }
        self.drag_panel(pos, cx);
        if let Some((_, start, _)) = &self.dragging {
            let dx = f32::from(pos.x - start.x);
            let dy = f32::from(pos.y - start.y);
            if dx.abs() + dy.abs() > 5. {
                self.moving = true;
                let positions = if self.layout.mac_mode {
                    &mut self.layout.mac_positions
                } else {
                    &mut self.layout.positions
                };
                for (path, start) in &self.selection.original {
                    positions.insert(
                        path.clone(),
                        [
                            (start[0] + dx).clamp(0., sw - 102.),
                            (start[1] + dy).clamp(36., sh - 92.),
                        ],
                    );
                }
                self.refresh_board(cx)
            }
        }
    }
    pub fn finish_move(&mut self) -> bool {
        let marquee = self.selection.stop();
        let card = self.move_card.take().is_some();
        let drag = self.dragging.take().is_some();
        if card || drag && self.moving {
            self.save()
        }
        marquee || card || drag
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static OVERLAY_FRAMES: std::cell::Cell<usize> = const {std::cell::Cell::new(0)};
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        diagnostics::View::Overlay.record(true);
        #[cfg(test)]
        OVERLAY_FRAMES.set(OVERLAY_FRAMES.get() + 1);
        self.icons.drawing(Some(w.window_handle()));
        let trace =
            (self.panel == Panel::Launch && diagnostics::Timing::enabled()).then(Instant::now);
        let paper = self.preview_wallpaper;
        if self.panel == Panel::Launch {
            self.launch.reveal = motion::enter("launchpad-enter", 205, w, cx);
        }
        // A fully open Launchpad draws its own wallpaper texture. Avoid
        // constructing and animating the desktop, media meters and widgets
        // behind it. The first exit frame restores them for the crossfade.
        let paint_desktop = paper && !self.launch_covers_desktop();
        if (paint_desktop || matches!(self.panel, Panel::Tray | Panel::TrayManager))
            && !self.layout.paused()
            && self.attention.animating()
        {
            w.on_next_frame(|w, _| w.refresh());
        }
        glass::begin(w, paper.then_some(&self.wallpaper), cx);
        if !self.preview
            && let Some(screen) = native::overlay_screen()
        {
            self.project_glass(w, screen);
        }
        let size = w.viewport_size();
        self.screen = if self.panel == Panel::PowerMenu {
            [f32::from(size.width), f32::from(size.height)]
        } else if self.panel == Panel::Launch {
            // Use the measured monitor size on high-DPI displays. Inflating the
            // canvas would put the last row or the page dots below the window.
            [
                f32::from(size.width).max(380.),
                f32::from(size.height).max(360.),
            ]
        } else {
            [
                if !self.preview && self.status_open() {
                    f32::from(size.width)
                } else {
                    f32::from(size.width).max(690.)
                },
                f32::from(size.height).max(460.),
            ]
        };
        let sw = self.screen[0];
        let mut frame = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .font_family("Microsoft YaHei UI")
            .text_size(px(14.))
            .text_color(theme::text())
            .track_focus(&self.focus)
            .when(self.panel != Panel::Island, |frame| {
                frame.on_drag_move::<ExternalPaths>(|_, _, _| gpui_windows::set_drop_effect(None))
            })
            .capture_key_down(cx.listener(|d, e: &KeyDownEvent, w, cx| d.launch_keys(e, w, cx)))
            .on_key_down(cx.listener(|d, e: &KeyDownEvent, w, cx| d.keys(e, w, cx)))
            .on_mouse_move(cx.listener(|d, e: &MouseMoveEvent, _, cx| d.moved(e, cx)))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    if d.finish_move() {
                        d.refresh_board(cx);
                    }
                }),
            );
        if !self.preview && !(self.panel == Panel::Island && self.island.passive()) {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x00000001))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|d, _, w, cx| {
                            if d.trial.is_none() {
                                d.show(Panel::Home, w, cx)
                            }
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|d, _, w, cx| d.show(Panel::Home, w, cx)),
                    ),
            );
        }
        if paint_desktop {
            self.animate_widgets(w);
            frame = frame
                .child(
                    img(self.wallpaper.clone())
                        .absolute()
                        .inset_0()
                        .size_full()
                        .object_fit(ObjectFit::Cover),
                )
                .child(self.board(w, cx))
                .child(self.bar(cx));
            if self.panel != Panel::Launch {
                let dock = self.dock(sw, None, w, cx);
                if self.motion.slide.offset < 1. {
                    frame = frame.child(dock);
                }
            }
        }
        if paper
            && ((self.panel == Panel::Island && !self.island.passive())
                || matches!(
                    self.panel,
                    Panel::Task | Panel::City | Panel::Widgets | Panel::Calendar
                ))
        {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(MouseButton::Left, cx.listener(|d, _, w, cx| d.back(w, cx))),
            )
        }
        match self.panel {
            Panel::Home => {}
            Panel::Widgets | Panel::City | Panel::Task | Panel::Calendar => {
                frame = frame.child(self.widget_panel(w, cx))
            }
            Panel::Tray => frame = frame.child(self.tray_panel(w, cx)),
            Panel::TrayManager => frame = frame.child(self.tray_manager(w, cx)),
            Panel::Settings => {}
            Panel::Audio | Panel::Network | Panel::Bluetooth => {
                frame = frame.child(self.status_panel(w, cx))
            }
            Panel::Island => frame = frame.child(self.island_view(w, cx)),
            Panel::PowerMenu => frame = frame.child(self.power_menu(w, cx)),
            Panel::Quick => frame = frame.child(self.quick(w, cx)),
            Panel::Launch => {
                // A direct preview has no previous desktop frame to fade from.
                // Show the blurred wallpaper behind the entering controls.
                if self.launch.direct_preview && self.launch.closing.is_none() {
                    frame = frame.child(glass::launch_backdrop());
                }
                frame = frame.child(self.launchpad(w, cx));
                if paper {
                    let dock = self.dock(sw, None, w, cx);
                    frame = frame.child(dock);
                }
            }
            Panel::Notices => frame = frame.child(self.notifications(w, cx)),
            Panel::Search | Panel::NewBox | Panel::ConfirmClear | Panel::LaunchName => {
                frame = frame.child(self.dialog(w, cx))
            }
            Panel::Folder => frame = frame.child(self.folder_view(w, cx)),
        }
        if let Some(menu) = self.context_menu(cx) {
            frame = frame.child(menu)
        }
        let raw = self.main_handle;
        let showing = !self.preview && (self.panel != Panel::Home || self.menu.is_some());
        let frame = self
            .feedback(frame, sw, false, cx)
            .child(glass::finish())
            .when(showing, |f| {
                f.child(
                    canvas(|_, _, _| (), move |_, _, _, _| native::frame_ready(raw))
                        .absolute()
                        .inset_0(),
                )
            });
        self.icons.drawing(None);
        diagnostics::trace_scene(frame, trace)
    }
}
impl Desktop {
    pub fn feedback(&self, mut frame: Div, sw: f32, settings: bool, cx: &Context<Self>) -> Div {
        if settings && let Some(trial) = self.trial.as_ref() {
            frame = frame.child(
                div()
                    .absolute()
                    .inset_0()
                    .bg(rgba(0x0b132859))
                    .occlude()
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(
                        sheet()
                            .w(px(420.))
                            .flex()
                            .flex_col()
                            .gap(px(14.))
                            .p(px(22.))
                            .child(controls::heading("保留此显示设置？"))
                            .child(trial.label())
                            .child(format!("{} 秒后自动恢复原有显示模式", trial.remaining()))
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap(px(10.))
                                    .child(controls::cmd("恢复", Action::KeepDisplay(false), cx))
                                    .child(
                                        controls::cmd("保留更改", Action::KeepDisplay(true), cx)
                                            .variant(ButtonVariant::Primary),
                                    ),
                            ),
                    ),
            )
        }
        if let Some((message, _)) = &self.status {
            frame = frame.child(
                div()
                    .absolute()
                    .left(px(20.))
                    .bottom(px(112.))
                    .max_w(px(sw - 45.))
                    .bg(rgba(0x101b32ee))
                    .rounded(px(14.))
                    .px(px(18.))
                    .py(px(12.))
                    .text_color(rgb(0xffffff))
                    .child(message.clone()),
            )
        }
        frame
    }
}

impl Menu {
    pub(crate) fn height(&self) -> f32 {
        14. + self
            .items
            .iter()
            .map(|(_, a)| {
                if matches!(a, Action::Divider) {
                    9.
                } else {
                    33.
                }
            })
            .sum::<f32>()
    }
}
