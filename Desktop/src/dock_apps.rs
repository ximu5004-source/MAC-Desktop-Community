mod inventory;
mod probe;
pub(crate) use inventory::Inventory;
mod messenger;
mod restore;
pub(crate) use messenger::{Messenger, main_window};
pub(crate) use restore::Requests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod toggle_tests;
use crate::{
    Action, Desktop,
    shell::{self, Task},
};
use gpui::{AppContext, Context, Window};
use std::{
    path::Path,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Background {
    pub path: String,
    pub app_id: Option<String>,
}

impl Background {
    pub fn matches(&self, target: &str) -> bool {
        shell::packaged::same_executable(&self.path, target)
            || self
                .app_id
                .as_deref()
                .is_some_and(|s| s.eq_ignore_ascii_case(target))
    }
}

fn background_apps(pins: &[String]) -> (Vec<Background>, bool) {
    let candidates: Vec<_> = pins
        .iter()
        .map(String::as_str)
        .filter(|p| {
            p.to_ascii_lowercase().ends_with(".exe")
                && !executable(p).eq_ignore_ascii_case("mac-desktop.exe")
        })
        .collect();
    let ids: Vec<_> = pins
        .iter()
        .filter(|p| p.starts_with(r"shell:AppsFolder\") && p.contains('!'))
        .collect();
    let mut apps = Vec::<Background>::new();
    let names: std::collections::HashSet<_> = candidates
        .iter()
        .map(|p| executable(p).to_ascii_lowercase())
        .collect();
    // Reuse this off-thread snapshot. Merely checking a process name does not
    // require a handle, a separate enumeration or polling from the glass pass.
    let mut moving_wallpaper = false;
    crate::inventory::process_match(
        |name| {
            moving_wallpaper |= crate::glass::wallpaper_player(name);
            Messenger::from_path(name).is_some()
                || !ids.is_empty()
                || names.contains(&name.to_ascii_lowercase())
        },
        |path, h| {
            if apps.iter().any(|a| a.matches(path)) {
                return false;
            }
            let by_path = Messenger::from_path(path).is_some()
                || candidates
                    .iter()
                    .any(|p| shell::packaged::same_executable(p, path));
            if !by_path && (ids.is_empty() || !path.to_ascii_lowercase().contains(r"\windowsapps\"))
            {
                return false;
            }
            let app_id = shell::app_id(h);
            if by_path
                || app_id
                    .as_ref()
                    .is_some_and(|id| ids.iter().any(|p| p.eq_ignore_ascii_case(id)))
            {
                apps.push(Background {
                    path: path.into(),
                    app_id,
                });
            }
            false
        },
    );
    (apps, moving_wallpaper)
}

fn executable(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}
fn steam(path: &str) -> bool {
    crate::tray::steam_exe(path) || executable(path).eq_ignore_ascii_case("steamwebhelper.exe")
}
fn steam_main(t: &Task) -> bool {
    steam(&t.path) && t.title.trim().eq_ignore_ascii_case("Steam")
}
fn chrome(path: &str) -> bool {
    executable(path).eq_ignore_ascii_case("chrome.exe")
}
fn browser_window(t: &Task) -> bool {
    if !chrome(&t.path) {
        return true;
    }
    let title = t.title.trim().to_ascii_lowercase();
    if title.ends_with(" - google chrome") || title == "google chrome" {
        return true;
    }
    !title.contains("gemini") && !t.app_id.as_deref().is_some_and(|id| id.contains("_crx_"))
}
pub(crate) fn wecom(path: &str) -> bool {
    Messenger::from_path(path) == Some(Messenger::WeCom)
}
pub fn auxiliary(task: &Task) -> bool {
    let title = task.title.trim();
    Messenger::from_path(&task.path).is_some()
        && (matches!(title, "预览" | "預覽") || title.eq_ignore_ascii_case("Preview"))
}
// EnumWindows follows foreground order. Keep that order for window selection only.
#[cfg(test)]
fn sync_order(order: &mut Vec<String>, tasks: &[Task]) {
    sync_visible(order, tasks, &[])
}
fn sync_visible(order: &mut Vec<String>, tasks: &[Task], background: &[Background]) {
    order.retain(|path| {
        tasks
            .iter()
            .any(|task| !auxiliary(task) && task.matches(path))
            || background
                .iter()
                .any(|a| Messenger::from_path(&a.path).is_some() && a.matches(path))
    });
    for task in tasks.iter().filter(|task| !auxiliary(task)) {
        if !order.iter().any(|path| task.matches(path)) {
            order.push(task.path.clone());
        }
    }
    for app in background
        .iter()
        .filter(|a| Messenger::from_path(&a.path).is_some())
    {
        if !order.iter().any(|p| app.matches(p)) {
            order.push(app.path.clone());
        }
    }
}

pub fn windows(tasks: &[Task], target: &str) -> Vec<Task> {
    let mut group = tasks
        .iter()
        .filter(|t| {
            (t.matches(target) || (steam(target) && steam_main(t)))
                && !auxiliary(t)
                && browser_window(t)
        })
        .cloned()
        .collect::<Vec<_>>();
    if let Some(index) = group.iter().position(|t| main_window(t) || steam_main(t)) {
        group[..=index].rotate_right(1);
    }
    group
}
fn tray_app(path: &str) -> bool {
    Messenger::from_path(path).is_some()
        || ["QQ.exe", "MagicHut.exe", "ChatGPT.exe"]
            .iter()
            .any(|name| executable(path).eq_ignore_ascii_case(name))
}
fn tray_matches(target: &str, path: &str, name: &str) -> bool {
    shell::packaged::same_executable(path, target)
        || (executable(target).eq_ignore_ascii_case("MagicHut.exe")
            && name.trim().eq_ignore_ascii_case("MagicHut")
            && (path.is_empty()
                || (executable(path).eq_ignore_ascii_case("MagicHut.exe")
                    && !Path::new(path).exists())))
}
fn is_app(target: &str) -> bool {
    target
        .get(.."shell:AppsFolder\\".len())
        .is_some_and(|s| s.eq_ignore_ascii_case("shell:AppsFolder\\"))
        || Path::new(target)
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe") || ext.eq_ignore_ascii_case("lnk"))
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum AppClick {
    Primary(isize),
    Open,
    Launchpad,
    Middle,
}

fn window_action(group: &[Task], first: &Task, click: AppClick) -> (Task, bool) {
    if crate::diagnostics::Timing::enabled()
        && let AppClick::Primary(active) = click
    {
        crate::diagnostics::info(
            "dock.match",
            format_args!(
                "exact={} owner={} can_minimize={}",
                group.iter().any(|t| t.handle == active),
                group.iter().any(|t| shell::owns_window(t, active)),
                shell::can_minimize(first),
            ),
        );
    }
    if let AppClick::Primary(active) = click
        && active != 0
        && let Some(t) = group.iter().find(|t| t.handle == active)
        && (Messenger::from_path(&t.path).is_none() || main_window(t))
        && shell::can_minimize(t)
    {
        return (t.clone(), true);
    }
    (first.clone(), false)
}

#[derive(Debug, PartialEq)]
enum Route {
    Activate(Task),
    Tray,
    Open,
    Launch,
}
fn route(
    windows: &[Task],
    target: &str,
    tray_count: usize,
    running: impl FnOnce() -> bool,
) -> Route {
    if let Some(t) = windows
        .iter()
        .find(|t| Messenger::from_path(&t.path).is_none() || main_window(t))
    {
        return Route::Activate(t.clone());
    }
    if tray_count == 1 && is_app(target) && !chrome(target) && !shell::is_manager(target) {
        return Route::Tray;
    }
    if !is_app(target) || tray_count > 0 || running() {
        Route::Open
    } else {
        Route::Launch
    }
}

impl Desktop {
    pub(crate) fn refresh_background(&mut self, cx: &mut Context<Self>) {
        if self.loading_background {
            return;
        }
        self.loading_background = true;
        let pins = self
            .layout
            .pinned
            .iter()
            .map(|p| self.dock_target(p).to_owned())
            .collect::<Vec<_>>();
        cx.spawn(async move |weak, cx| {
            let (next, moving_wallpaper) = cx
                .background_spawn(async move { background_apps(&pins) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.loading_background = false;
                if !d.preview {
                    d.glass_wallpaper_mode(moving_wallpaper, cx);
                }
                if next != d.background {
                    d.background = next;
                    d.sync_dock_order();
                    cx.emit(crate::Redraw::Dock(None));
                }
            });
        })
        .detach();
    }
    pub(super) fn set_tasks(&mut self, tasks: Vec<Task>) {
        self.inventory.supersede();
        self.attention.titles(&tasks, &self.tasks);
        self.inventory.remember_files(&tasks);
        self.tasks = tasks;
        self.sync_dock_order();
    }
    pub(super) fn sync_dock_order(&mut self) {
        self.notice_counts.clients(&self.tasks, &self.attention);
        sync_visible(&mut self.dock_order, &self.tasks, &self.background)
    }
    pub(super) fn background_for(&self, p: &str) -> Option<&Background> {
        self.background
            .iter()
            .find(|a| a.matches(self.dock_target(p)))
    }
    pub fn dock_target<'a>(&'a self, path: &'a str) -> &'a str {
        let target = self.targets.get(path).map_or(path, String::as_str);
        if !self.layout.windows_files && shell::is_manager(target) {
            self.bundled_manager
                .as_deref()
                .and_then(Path::to_str)
                .unwrap_or(target)
        } else {
            target
        }
    }
    pub fn bring_to_front(&mut self, task: Task, cx: &mut Context<Self>) {
        self.focus_window(task, true, cx)
    }
    fn focus_window(&mut self, task: Task, allow_tray: bool, cx: &mut Context<Self>) {
        let request = self.window_requests.cancel();
        let previous = shell::foreground_handle();
        let result = shell::activate(&task, false);
        if shell::in_front(&task) {
            return;
        }
        // Restoring a minimized window completes on the application's message loop.
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(160))
                .await;
            if shell::in_front(&task) || shell::foreground_changed(previous, &task) {
                return;
            }
            let path = task.path.clone();
            let group = cx
                .background_spawn(async move { windows(&shell::tasks_in_worker(), &path) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if !d.window_requests.current(request)
                    || shell::in_front(&task)
                    || shell::foreground_changed(previous, &task)
                {
                    return;
                }
                let retry = group
                    .iter()
                    .find(|t| t.handle == task.handle && t.pid == task.pid)
                    .or_else(|| group.iter().find(|t| !main_window(&task) || main_window(t)));
                if let Some(window) = retry {
                    if let Err(message) = shell::activate(window, false) {
                        d.report(message);
                        d.refresh_feedback(cx);
                    }
                } else if allow_tray
                    && tray_app(&task.path)
                    && let Some(icon) = d.unique_tray_icon(&task.path)
                {
                    d.native_restore(icon, task.path.clone(), task.path, cx);
                } else {
                    d.report(result.err().unwrap_or_else(|| "窗口已关闭".into()));
                    d.refresh_feedback(cx);
                }
            });
        })
        .detach();
    }
    pub(super) fn unique_tray_icon(&self, target: &str) -> Option<crate::tray::Item> {
        let mut items = self
            .tray
            .iter()
            .filter(|item| tray_matches(target, &item.path, &item.name));
        let first = items.next()?;
        items.next().is_none().then(|| first.clone())
    }
    pub fn click_app(
        &mut self,
        index: usize,
        path: Option<&str>,
        action: Action,
        click: AppClick,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.previews = None;
        if self.motion.launch.is_some_and(|(id, _)| id == index) {
            self.motion.launch = None;
        }
        w.refresh();
        if matches!(action, Action::Panel(crate::Panel::Settings))
            && let AppClick::Primary(active) = click
            && crate::settings_window::minimize_if_front(active, cx)
        {
            self.window_requests.cancel();
            self.show(crate::Panel::Home, w, cx);
            return;
        }
        let is_files = matches!(action, Action::FileManager);
        if is_files && self.layout.windows_files {
            self.window_requests.cancel();
            // Use folder windows only. Explorer also owns the taskbar, desktop
            // and unrelated notification icons, none of which is a launch target.
            if let AppClick::Primary(_) = click {
                let folders: Vec<_> = self
                    .tasks
                    .iter()
                    .filter(|t| shell::is_explorer(t))
                    .cloned()
                    .collect();
                if let Some(first) = folders.first() {
                    let (window, minimize) = window_action(&folders, first, click);
                    self.dispatch(Action::Task(window, minimize), w, cx);
                    return;
                }
            }
            self.dispatch(action, w, cx);
            return;
        }
        if matches!(action, Action::Folder(_)) || (!is_files && path.is_none()) {
            self.dispatch(action, w, cx);
            return;
        }
        let Some(path) = path
            .or_else(|| self.bundled_manager.as_deref().and_then(Path::to_str))
            .map(str::to_owned)
        else {
            self.dispatch(action, w, cx);
            return;
        };
        self.probe_app(
            probe::Press {
                index,
                path,
                click,
                is_files,
            },
            w,
            cx,
        );
    }
    fn finish_click(&mut self, snapshot: probe::Snapshot, w: &mut Window, cx: &mut Context<Self>) {
        let probe::Press {
            index,
            path,
            click,
            is_files,
        } = snapshot.press;
        let middle = click == AppClick::Middle;
        if let Some(target) = snapshot.link {
            self.targets.insert(path.clone(), target);
        }
        let Some(tasks) = snapshot.tasks else {
            self.dispatch(Action::Open(path), w, cx);
            return;
        };
        let target = self.background_for(&path).map_or_else(
            || self.dock_target(&path).to_owned(),
            |app| app.path.clone(),
        );
        if !middle {
            self.attention.open(&target, "");
        }
        self.apply_inventory(tasks, cx);
        let group = windows(&self.tasks, &target);
        if steam(&target) {
            // The UI is owned by steamwebhelper. Shell activation of that process
            // (or its last popup) cannot reliably restore the client.
            if let AppClick::Primary(active) = click
                && let Some(main) = group
                    .iter()
                    .find(|t| steam_main(t) && t.handle == active && shell::can_minimize(t))
            {
                crate::diagnostics::info("dock.click", "route=minimize_client");
                self.dispatch(Action::Task(main.clone(), true), w, cx);
            } else {
                self.show(crate::Panel::Home, w, cx);
                self.window_requests.cancel();
                crate::diagnostics::info("dock.click", "route=client_main");
                Desktop::shell_dialog(cx, crate::tray::steam_main);
            }
            return;
        }
        if chrome(&target) && group.is_empty() && chrome(&path) {
            // A background Gemini icon can be the only Chrome tray entry.
            // Launch an ordinary window instead of invoking the companion.
            self.show(crate::Panel::Home, w, cx);
            self.window_requests.cancel();
            crate::diagnostics::info("dock.click", "route=browser_window");
            Desktop::shell_dialog(cx, move || {
                std::process::Command::new(&path)
                    .arg("--new-window")
                    .spawn()
                    .map(|_| ())
                    .map_err(|e| {
                        crate::diagnostics::io_error("dock.browser", &e);
                        e.to_string()
                    })
            });
            return;
        }
        let icons = snapshot.fresh_tray.as_deref().unwrap_or(&self.tray);
        let tray = icons
            .iter()
            .filter(|item| {
                !item.ambiguous_for(&target) && tray_matches(&target, &item.path, &item.name)
            })
            .collect::<Vec<_>>();
        if !middle
            && group.is_empty()
            && !chrome(&target)
            && !shell::is_manager(&target)
            && (tray.len() > 1
                || (tray.is_empty() && icons.iter().any(|item| item.ambiguous_for(&target))))
        {
            crate::diagnostics::info("dock.click", "route=choose_tray");
            self.update_tray(cx);
            self.show(crate::Panel::Tray, w, cx);
            self.report("有多个同名托盘图标，请选择要显示的应用");
            cx.notify();
            return;
        }
        let choice = route(&group, &target, tray.len(), || {
            self.background_for(&path).is_some()
                || self.tasks.iter().any(|t| t.matches(&target))
                || snapshot.running
        });
        let open = if is_files || (!self.layout.windows_files && shell::is_manager(&target)) {
            Action::FileManager
        } else {
            Action::Open(path.clone())
        };
        let action = match choice {
            Route::Activate(task) if !middle => {
                let (window, minimize) = window_action(&group, &task, click);
                Action::Task(window, minimize)
            }
            Route::Tray if !middle && !is_files => Action::DockTray(tray[0].clone(), target, path),
            Route::Launch => {
                self.motion.launch = Some((index, Instant::now()));
                open
            }
            _ => open,
        };
        let route = match &action {
            Action::Task(_, true) => "minimize",
            Action::Task(_, false) => "activate",
            Action::DockTray(..) => "tray",
            _ => "open",
        };
        crate::diagnostics::info(
            "dock.click",
            format_args!(
                "route={route} windows={} tray_matches={}",
                group.len(),
                tray.len()
            ),
        );
        self.dispatch(action, w, cx);
    }
}

impl Desktop {
    pub(super) fn dock_menu(
        &mut self,
        index: usize,
        path: &str,
        pos: gpui::Point<gpui::Pixels>,
        cx: &mut Context<Self>,
    ) {
        use Action as A;
        self.window_requests.cancel();
        self.refresh_tasks(cx);
        let tasks = self.tasks_for(path);
        let exe = self
            .background_for(path)
            .map(|b| b.path.as_str())
            .or_else(|| tasks.first().map(|t| t.path.as_str()))
            .unwrap_or_else(|| self.dock_target(path))
            .to_owned();
        let running = !tasks.is_empty()
            || self.background_for(path).is_some()
            || self.unique_tray_icon(&exe).is_some();
        let mut items = Vec::<(String, A)>::new();
        let sep = || (String::new(), A::Divider);
        if tasks.len() > 1 {
            for t in &tasks {
                items.push((crate::text_clip(&t.title, 25), A::Task(t.clone(), false)));
            }
            items.push(sep());
        }
        let path = path.to_owned();
        items.push((
            if running { "显示应用" } else { "打开" }.into(),
            A::DockApp(index, path.clone()),
        ));
        if let Some(t) = tasks.first() {
            items.push(("最小化窗口".into(), A::Task(t.clone(), true)));
            items.push(("关闭窗口".into(), A::CloseWindow(t.clone())));
        }
        items.push(sep());
        if let Some(at) = self.layout.pinned.iter().position(|p| p == &path) {
            items.push(("取消固定".into(), A::Unpin(path.clone())));
            let can_move_to = |i: &usize| !self.layout.stacks.contains_key(&self.layout.pinned[*i]);
            if let Some(left) = (0..at).rev().find(can_move_to) {
                items.push((
                    "向左移动".into(),
                    A::Shift(path.clone(), left as isize - at as isize),
                ));
            }
            if let Some(right) = (at + 1..self.layout.pinned.len()).find(can_move_to) {
                items.push((
                    "向右移动".into(),
                    A::Shift(path.clone(), right as isize - at as isize),
                ));
            }
        } else {
            items.push(("固定到 Dock".into(), A::Pin(path.clone())));
        }
        items.push((
            if self.layout.is_favorite(&path) {
                "从我的应用移除"
            } else {
                "添加到我的应用"
            }
            .into(),
            A::Favorite(path.clone()),
        ));
        if exe.to_ascii_lowercase().ends_with(".exe") {
            items.push((
                if self.layout.marked_game(&exe) {
                    "取消游戏标记"
                } else {
                    "标记为游戏"
                }
                .into(),
                A::ToggleGame(exe.clone()),
            ));
        }
        if Path::new(&path).is_absolute() {
            items.push(sep());
            let file = if path.to_ascii_lowercase().ends_with(".exe") {
                exe.clone()
            } else {
                path.clone()
            };
            items.push(("打开文件所在位置".into(), A::Reveal(file.clone())));
            items.push(("复制路径".into(), A::CopyPath(file.clone())));
            items.push(("属性".into(), A::Properties(file.clone())));
            items.push(("Windows 属性…".into(), A::WindowsProperties(file.clone())));
            items.push(("更多文件操作…".into(), A::ShellMenu(file)));
        }
        if running {
            items.push(sep());
            items.push(("退出应用".into(), A::QuitApp(exe)));
        }
        if !self.preview {
            crate::native::popup(self.main_handle, true);
        }
        self.menu = Some(crate::Menu {
            pos: [pos.x.into(), pos.y.into()],
            items,
        });
        cx.notify();
    }

    pub(super) fn quit_app(&mut self, path: String, cx: &mut Context<Self>) {
        let icon = self.unique_tray_icon(&path);
        let tasks = windows(&shell::tasks(), &path);
        if let Some(icon) = icon {
            cx.spawn(async move |weak, cx| {
                let result = cx
                    .background_spawn(async move { crate::tray::request_quit(icon, &path) })
                    .await;
                let _ = weak.update(cx, |d, cx| {
                    if let Err(message) = result {
                        d.report(message);
                    }
                    d.update_tray(cx);
                    cx.notify();
                });
            })
            .detach();
        } else if tasks.is_empty() {
            self.report("请从系统托盘选择要退出的应用");
        } else {
            for task in tasks {
                if let Err(message) = shell::close_window(&task) {
                    self.report(message);
                }
            }
        }
    }
}
