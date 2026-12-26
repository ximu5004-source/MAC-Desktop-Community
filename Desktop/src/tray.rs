use super::*;
use crate::dock_apps::Messenger;
pub(crate) mod attention;
mod discovery;
mod identity;
mod menu;
mod owner;
mod pinning;
mod reload;
pub(crate) mod snapshot;
pub use attention::Attention;

use windows::{
    Win32::{System::Com::*, UI::Accessibility::*},
    core::Interface,
};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};

pub(crate) const ICON_SIZE: f32 = 17.;
const GRID_COLUMNS: usize = 7;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub name: String,
    pub path: String,
    possible: Vec<String>,
    pub id: String,
    pub ordinal: usize,
    runtime: Option<Vec<i32>>,
    unread: attention::Unread,
    hidden: bool,
}
impl Item {
    pub(crate) fn messenger(&self) -> bool {
        attention::client(&self.path, &self.name).is_some()
    }
    pub(crate) fn ambiguous_for(&self, path: &str) -> bool {
        self.possible
            .iter()
            .any(|p| shell::packaged::same_executable(p, path))
    }
    pub fn bluetooth(&self) -> bool {
        (self.path.is_empty()
            || self.path.rsplit(['/', '\\']).next().is_some_and(|s| {
                ["explorer.exe", "bthprops.cpl", "bttray.exe"]
                    .iter()
                    .any(|exe| s.eq_ignore_ascii_case(exe))
            }))
            && matches!(
                self.name.trim().to_lowercase().as_str(),
                "蓝牙设备" | "藍牙裝置" | "bluetooth devices" | "bluetooth"
            )
    }
    fn same_icon(&self, other: &Self) -> bool {
        match (&self.runtime, &other.runtime) {
            (Some(a), Some(b)) => a == b,
            _ => self.name == other.name && self.ordinal == other.ordinal,
        }
    }
}

pub fn pins() -> Vec<String> {
    let Some(dir) = std::env::var_os("APPDATA") else {
        return vec![];
    };
    let Some(value) = fs::read(PathBuf::from(dir).join(r"com.jona.mac-ui\settings.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<serde_json::Value>(&bytes).ok())
    else {
        return vec![];
    };
    value["byWidget"]["@macui/system-tray"]["toolbarPins"]
        .as_object()
        .into_iter()
        .flatten()
        .filter_map(|(id, on)| {
            if !on.as_bool().unwrap_or(false) {
                return None;
            }
            let parts = serde_json::from_str::<serde_json::Value>(id).ok()?;
            Some(parts[0].as_str()?.to_lowercase())
        })
        .collect()
}
fn candidates(owners: &mut owner::Owners) -> Vec<(String, String)> {
    let Ok(key) =
        RegKey::predef(HKEY_CURRENT_USER).open_subkey(r"Control Panel\NotifyIconSettings")
    else {
        return vec![];
    };
    let mut items = Vec::new();
    for name in key.enum_keys().flatten() {
        let Ok(k) = key.open_subkey(name) else {
            continue;
        };
        let Some(path) = snapshot::executable(&k) else {
            continue;
        };
        owners.register(&k, &path);
        if let Ok(tip) = k.get_value::<String, _>("InitialTooltip") {
            let n = tip.lines().next().unwrap_or_default().trim().to_lowercase();
            if !n.is_empty() {
                items.push((n, path.clone()))
            }
        }
        items.push((shell::label(&path).to_lowercase(), path));
    }
    items
}
fn wecom_label(name: &str) -> bool {
    Messenger::from_label(name) == Some(Messenger::WeCom)
}
fn wechat_label(name: &str) -> bool {
    Messenger::from_label(name) == Some(Messenger::WeChat)
}
fn wechat_file(path: &str) -> bool {
    Path::new(path).file_stem().is_some_and(|s| {
        matches!(
            s.to_string_lossy().to_ascii_lowercase().as_str(),
            "wechat" | "weixin" | "wechatstore" | "微信"
        )
    })
}
fn with_com<T>(f: impl FnOnce() -> T) -> T {
    let com = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = f();
    if com {
        unsafe { CoUninitialize() }
    }
    result
}
#[cfg(test)]
pub fn list() -> Vec<Item> {
    for_restore(&[])
}
// Called from a worker when an app hid its window before our regular scan.
// Keep the background refresh's missing-button confirmation state intact.
pub(crate) fn for_restore(previous: &[Item]) -> Vec<Item> {
    scan_icons(previous).items
}
#[derive(Default)]
struct Snapshot {
    items: Vec<Item>,
    main_ready: bool,
    hidden_ready: bool,
}
pub(crate) fn live_status() -> String {
    with_com(|| match discovery::read() {
        Ok(scan) => {
            let hidden = scan.buttons.iter().filter(|b| b.hidden).count();
            let unnamed = scan
                .buttons
                .iter()
                .filter(|b| b.name == discovery::UNNAMED)
                .count();
            format!(
                "main={} overflow={hidden} unnamed={unnamed} main_ready={} overflow_ready={} {}",
                scan.buttons.len() - hidden,
                scan.main_ready,
                scan.hidden_ready,
                scan.stats
            )
        }
        Err(e) => format!("read_failed hresult=0x{:08X}", e.code().0),
    })
}
fn scan_icons(previous: &[Item]) -> Snapshot {
    with_com(|| {
        let scan = match discovery::read() {
            Ok(scan) => scan,
            Err(e) => {
                diagnostics::win_error("tray.read", &e);
                return Snapshot::default();
            }
        };
        diagnostics::state(
            "tray.sources",
            scan.stats,
            !scan.main_ready || !scan.hidden_ready,
        );
        if scan.buttons.is_empty() {
            return Snapshot {
                items: Vec::new(),
                main_ready: scan.main_ready,
                hidden_ready: scan.hidden_ready,
            };
        }
        let mut owners = owner::Owners::default();
        let candidates = candidates(&mut owners);
        let identities = identity::resolve(&scan.buttons, &candidates, &owners, previous);
        let mut seen = HashMap::new();
        let items = scan
            .buttons
            .into_iter()
            .zip(identities)
            .map(|(button, identity)| {
                let discovery::Button {
                    mut name,
                    title,
                    element,
                    runtime,
                    hidden,
                } = button;
                let identity::Identity { path, possible } = identity;
                if name == discovery::UNNAMED && !path.is_empty() {
                    name = shell::label(&path);
                }
                let id = if path.is_empty() {
                    name.to_lowercase()
                } else {
                    path.to_lowercase()
                };
                let unread = if attention::client(&path, &name).is_some() {
                    // Reuse the complete UIA title. Discovery uses just its first
                    // line for identity and falls back to HelpText if empty.
                    let signal = attention::unread(if title.is_empty() { &name } else { &title });
                    if !title.is_empty() && !matches!(signal, attention::Unread::Count(_)) {
                        unsafe { element.CurrentHelpText() }
                            .ok()
                            .map_or(signal, |help| {
                                signal.max(attention::unread(&help.to_string()))
                            })
                    } else {
                        signal
                    }
                } else {
                    attention::Unread::None
                };
                let n = seen.entry(name.clone()).or_insert(0usize);
                let ordinal = *n;
                *n += 1;
                Item {
                    name,
                    path,
                    possible,
                    id,
                    ordinal,
                    runtime,
                    unread,
                    hidden,
                }
            })
            .collect();
        Snapshot {
            items,
            main_ready: scan.main_ready,
            hidden_ready: scan.hidden_ready,
        }
    })
}
fn holds_panel(panel: Panel, right: bool) -> bool {
    right && matches!(panel, Panel::Tray | Panel::TrayManager)
}

mod quit;
pub(crate) use quit::request_quit;

pub(crate) fn steam_exe(path: &str) -> bool {
    path.rsplit(['\\', '/'])
        .next()
        .is_some_and(|s| s.eq_ignore_ascii_case("steam.exe"))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ClickRoute {
    Invoke,
    ClientMain,
    ContextMenu,
}

fn click_route(icon: &Item, context: bool) -> ClickRoute {
    if context {
        return ClickRoute::ContextMenu;
    }
    // The generic resolver also matches substrings ("Steam++", "SteamVR").
    // Only use the Steam client command for its own tooltip or unnamed icon.
    let label = icon.name.trim();
    let client = label.eq_ignore_ascii_case("Steam")
        || label
            .get(..8)
            .is_some_and(|s| s.eq_ignore_ascii_case("Steam - "));
    if (steam_exe(&icon.path) && (client || label.is_empty() || label == discovery::UNNAMED))
        || (icon.path.is_empty() && client)
    {
        ClickRoute::ClientMain
    } else {
        ClickRoute::Invoke
    }
}

pub(crate) fn restore(icon: Item) -> Result<(), String> {
    invoke(icon, false, None, "dock").map(|_| ())
}
pub(crate) fn steam_main() -> Result<(), String> {
    shell::open("steam://open/main").or_else(|error| {
        diagnostics::state("tray.client_main", "protocol_failed", true);
        let Some(exe) = inventory::find_running(steam_exe, steam_exe) else {
            return Err(error);
        };
        shell::open(&exe)
    })
}
fn invoke(
    icon: Item,
    context: bool,
    anchor: Option<menu::Anchor>,
    source: &'static str,
) -> Result<Option<menu::Popup>, String> {
    let route = click_route(&icon, context);
    diagnostics::info(
        "tray.click",
        format_args!(
            "source={source} route={route:?} overflow={} resolved={}",
            icon.hidden,
            !icon.path.is_empty()
        ),
    );
    let result = with_com(|| {
        // Steam's UIA Invoke can display its menu even on a primary click.
        // Ask the client to show its existing main window, preserving the current tab.
        if route == ClickRoute::ClientMain {
            return steam_main().map(|_| None);
        }
        let scan = discovery::read().map_err(|e| {
            diagnostics::win_error("tray.lookup", &e);
            e.to_string()
        })?;
        let exact = icon.runtime.as_ref().and_then(|expected| {
            scan.buttons
                .iter()
                .find(|button| button.runtime.as_ref() == Some(expected))
        });
        let Some(button) = exact.or_else(|| {
            scan.buttons
                .iter()
                .filter(|button| button.name == icon.name)
                .nth(icon.ordinal)
                .filter(|button| icon.runtime.is_none() || button.runtime.is_none())
        }) else {
            diagnostics::state("tray.lookup", "icon_no_longer_present", true);
            return Err("此托盘图标已退出，请刷新托盘".into());
        };
        let e = &button.element;
        let menus = anchor
            .as_ref()
            .and_then(|_| menu::unrelated_menus(unsafe { e.CurrentBoundingRectangle() }.ok()));
        let result = unsafe {
            if route == ClickRoute::ContextMenu {
                e.cast::<IUIAutomationElement3>()
                    .and_then(|p| p.ShowContextMenu())
            } else {
                e.GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                    .and_then(|p| p.Invoke())
            }
        };
        result.map_err(|e| {
            diagnostics::win_error(
                if context {
                    "tray.context"
                } else {
                    "tray.invoke"
                },
                &e,
            );
            format!("{} 暂时无法响应此操作", icon.name)
        })?;
        if let (Some(anchor), Some(menus)) = (anchor, menus) {
            return Ok(anchor.place_menu(&icon.path, menus));
        }
        Ok(None)
    });
    diagnostics::state(
        "tray.result",
        format_args!(
            "source={source} route={route:?} accepted={}",
            result.is_ok()
        ),
        result.is_err(),
    );
    result
}
type ButtonKey = (&'static str, usize);
pub struct Press(ButtonKey, Item);
impl Press {
    fn matches(&self, key: ButtonKey, item: &Item) -> bool {
        self.0 == key && self.1.same_icon(item)
    }
}
pub fn button(key: ButtonKey, item: Item, cx: &Context<Desktop>) -> Stateful<Div> {
    let primary = item.clone();
    let pressed = item.clone();
    div()
        .id(key)
        .cursor_pointer()
        .on_click(cx.listener(move |d, _, w, cx| {
            cx.stop_propagation();
            d.dispatch(Action::TrayIcon(primary.clone(), false), w, cx);
        }))
        .on_mouse_down(
            MouseButton::Right,
            cx.listener(move |d, _, _, cx| {
                cx.stop_propagation();
                d.tray_press = Some(Press(key, pressed.clone()));
            }),
        )
        .on_mouse_up_out(
            MouseButton::Right,
            cx.listener(move |d, _, _, _| {
                if d.tray_press.as_ref().is_some_and(|p| p.0 == key) {
                    d.tray_press = None;
                }
            }),
        )
        .on_mouse_up(
            MouseButton::Right,
            cx.listener(move |d, _, w, cx| {
                cx.stop_propagation();
                if d.tray_press
                    .take()
                    .is_some_and(|press| press.matches(key, &item))
                {
                    d.dispatch(Action::TrayIcon(item.clone(), true), w, cx);
                }
            }),
        )
}

fn stable_icons(previous: &[Item], scan: Snapshot, missing: &mut Vec<Item>) -> Vec<Item> {
    let Snapshot {
        items: mut next,
        main_ready,
        hidden_ready,
    } = scan;
    // Reserve runtime matches first. If Explorer temporarily returns only the
    // second of two same-name buttons it gets ordinal zero in this scan.
    // No fresh button may account for two previous ones.
    let mut used = vec![false; next.len()];
    let mut matches = vec![None; previous.len()];
    for exact in [true, false] {
        for (index, old) in previous.iter().enumerate() {
            if matches[index].is_some() {
                continue;
            }
            if let Some(slot) = next.iter().enumerate().position(|(j, item)| {
                !used[j]
                    && if exact {
                        old.runtime.is_some() && old.runtime == item.runtime
                    } else {
                        old.same_icon(item)
                            || (old.id == item.id
                                && old.ordinal == item.ordinal
                                && old.name == item.name)
                    }
            }) {
                used[slot] = true;
                matches[index] = Some(slot);
            }
        }
    }
    let mut retained = Vec::new();
    let mut pending = Vec::new();
    for (index, old) in previous.iter().enumerate() {
        let ready = if old.hidden { hidden_ready } else { main_ready };
        if let Some(slot) = matches[index] {
            let item = &mut next[slot];
            if item.name == discovery::UNNAMED
                && item.runtime.is_some()
                && item.runtime == old.runtime
            {
                item.name.clone_from(&old.name);
                item.id.clone_from(&old.id);
                item.unread = old.unread;
            }
            if item.path.is_empty()
                && item.possible.is_empty()
                && !old.path.is_empty()
                && item.name == old.name
            {
                item.path.clone_from(&old.path);
                item.id.clone_from(&old.id);
            }
        } else if !ready || !missing.iter().any(|item| item.same_icon(old)) {
            if ready {
                pending.push(old.clone());
            }
            retained.push((index, old));
        }
    }
    if !retained.is_empty() {
        for (index, old) in retained {
            next.insert(index.min(next.len()), old.clone());
        }
        // Preserve distinct per-button pin keys while a sibling is pending.
        let mut occupied = HashSet::new();
        for item in &mut next {
            while !occupied.insert((item.name.as_str(), item.ordinal)) && item.runtime.is_some() {
                item.ordinal += 1;
            }
        }
    }
    *missing = pending;
    next
}
impl Desktop {
    pub(crate) fn pinned_tray_indices(&self) -> Vec<usize> {
        pinning::indices(
            &self.tray,
            self.layout.tray_pins.as_deref().unwrap_or_default(),
        )
    }

    pub(crate) fn tray_summary(&self) -> String {
        let pinned = self.pinned_tray_indices().len();
        let saved = self.layout.tray_pins.as_ref().map_or(0, Vec::len);
        let mut ids = std::collections::HashSet::new();
        let shared = self
            .tray
            .iter()
            .filter(|t| !ids.insert(t.id.as_str()))
            .count();
        format!(
            "tray_pins={saved} pins_matched={pinned} grid_items={} shared_ids={shared} incomplete={}",
            self.tray.len(),
            self.tray_incomplete
        )
    }

    pub fn update_tray(&mut self, cx: &mut Context<Self>) {
        self.scan_tray(false, cx)
    }
    fn scan_tray(&mut self, reload: bool, cx: &mut Context<Self>) {
        if self.tray_reloading {
            return;
        }
        if self.loading_tray {
            if reload {
                self.tray_reloading = true;
                cx.notify();
            }
            return;
        }
        self.tray_reloading = reload;
        self.loading_tray = true;
        if reload {
            cx.notify();
        }
        let previous = self.tray.clone();
        let mut missing = self.tray_missing.clone();
        cx.spawn(async move |weak, cx| {
            let (next, missing, incomplete) = cx
                .background_spawn(async move {
                    let scan = if reload { reload::read(&previous) } else { scan_icons(&previous) };
                    let hidden = scan.items.iter().filter(|i| i.hidden).count();
                    let main = scan.items.len() - hidden;
                    let unresolved = scan.items.iter().filter(|i| i.path.is_empty()).count();
                    let ambiguous = scan.items.iter().filter(|i| !i.possible.is_empty()).count();
                    let unnamed = scan.items.iter().filter(|i| i.name == discovery::UNNAMED).count();
                    let (main_ready, overflow_ready) = (scan.main_ready, scan.hidden_ready);
                    let next = stable_icons(&previous, scan, &mut missing);
                    diagnostics::state("tray.scan", format_args!(
                        "main={main} overflow={hidden} main_ready={main_ready} overflow_ready={overflow_ready} unnamed={unnamed} unresolved={unresolved} ambiguous={ambiguous} cached={} pending={}",
                        next.len(), missing.len()
                    ), !main_ready || !overflow_ready);
                    (next, missing, !main_ready || !overflow_ready)
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.loading_tray = false;
                let queued = d.tray_reloading && !reload;
                d.tray_reloading = false;
                let refresh = d.tray_incomplete != incomplete || reload;
                d.tray_incomplete = incomplete;
                d.tray_missing = missing;
                if next != d.tray {
                    if d.attention.tray(&next) {
                        d.notice_counts.clients(&d.tasks,&d.attention);
                        cx.emit(crate::Redraw::Dock(None));
                    }
                    d.tray = next;
                    diagnostics::state("tray.display",d.tray_summary(),incomplete);
                    cx.emit(crate::Redraw::Menu);
                    if matches!(d.panel, Panel::Tray | Panel::TrayManager) {
                        cx.emit(crate::Redraw::Overlay);
                    }
                } else if refresh && matches!(d.panel, Panel::Tray | Panel::TrayManager) {
                    cx.emit(crate::Redraw::Overlay);
                }
                if queued && matches!(d.panel, Panel::Tray | Panel::TrayManager) {
                    d.scan_tray(true, cx);
                }
            });
        })
        .detach()
    }
    pub fn on_tray_blur(&self, w: &Window, cx: &mut Context<Self>) {
        let Some(handle) = w.window_handle().downcast::<Self>() else {
            return;
        };
        let panel = self.panel;
        // Activation may change before the mouse release reaches its tray button.
        cx.spawn(async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let _ = handle.update(cx, |d, w, cx| {
                if d.panel == panel
                    && !d.tray_reloading
                    && d.tray_context.is_none()
                    && !w.is_window_active()
                {
                    d.show(Panel::Home, w, cx);
                }
            });
        })
        .detach();
    }

    pub fn tray_action(&mut self, item: Item, right: bool, w: &mut Window, cx: &mut Context<Self>) {
        let keep_panel = holds_panel(self.panel, right);
        if !right {
            self.attention.open(&item.path, &item.name);
        }
        let anchor = right.then(menu::Anchor::at_cursor).flatten();
        if !keep_panel && self.panel != Panel::Home {
            self.show(Panel::Home, w, cx);
        }
        if !right
            && Messenger::from_path(&item.path).is_some()
            && self.unique_tray_icon(&item.path).is_some()
        {
            self.set_tasks(shell::tasks());
            if let Some(main) = dock_apps::windows(&self.tasks, &item.path)
                .into_iter()
                .find(dock_apps::main_window)
            {
                self.bring_to_front(main, cx);
            } else {
                let path = item.path.clone();
                self.native_restore(item, path.clone(), path, cx);
            }
            return;
        }
        self.window_requests.cancel();
        let handle = w.window_handle().downcast::<Self>();
        let task = cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { invoke(item, right, anchor, "tray") })
                .await;
            if keep_panel && let Some(handle) = handle {
                if let Ok(Some(popup)) = &result {
                    while popup.open() {
                        cx.background_executor()
                            .timer(Duration::from_millis(32))
                            .await;
                    }
                }
                let _ = handle.update(cx, |d, w, cx| {
                    d.tray_context = None;
                    match result {
                        Ok(Some(_)) => d.show(Panel::Home, w, cx),
                        Ok(None) if !w.is_window_active() => d.show(Panel::Home, w, cx),
                        Ok(None) => {}
                        Err(message) => {
                            d.report(message);
                            d.update_tray(cx);
                            cx.notify();
                        }
                    }
                });
            } else if let Err(message) = result {
                let _ = weak.update(cx, |d, cx| {
                    d.report(message);
                    if d.panel == Panel::Home && d.menu.is_none() {
                        native::forward(Action::Panel(Panel::TrayManager), cx);
                    } else {
                        d.update_tray(cx);
                    }
                    cx.notify()
                });
            }
        });
        if keep_panel {
            self.tray_context = Some(task);
        } else {
            task.detach();
        }
    }
    pub fn tray_art(&mut self, icon: &Item, size: f32) -> AnyElement {
        let face = self.tray_picture(icon, size);
        let Some(alpha) = self
            .attention
            .alpha(icon)
            .filter(|_| !self.layout.quiet_badges)
        else {
            return face;
        };
        div()
            .size(px(size))
            .opacity(alpha)
            .child(face)
            .into_any_element()
    }
    fn tray_picture(&mut self, icon: &Item, size: f32) -> AnyElement {
        if icon.bluetooth() {
            return div()
                .size(px(size))
                .flex()
                .items_center()
                .justify_center()
                .rounded(px(size * 0.24))
                .bg(rgb(0x087afa))
                .text_color(rgb(0xffffff))
                .font_family("Segoe Fluent Icons")
                .text_size(px(size * 0.79))
                .child("\u{e702}")
                .into_any_element();
        }
        if wecom_label(&icon.name) {
            let path = Some(&icon.path)
                .into_iter()
                .chain(self.tasks.iter().map(|t| &t.path))
                .chain(
                    self.layout
                        .pinned
                        .iter()
                        .map(|p| self.targets.get(p).unwrap_or(p)),
                )
                .find(|p| dock_apps::wecom(p))
                .cloned();
            if let Some(path) = path {
                return self.plain_art(&path, size);
            }
        }
        if wechat_label(&icon.name)
            && !wechat_file(&icon.path)
            && let Some(path) = self
                .layout
                .pinned
                .iter()
                .chain(self.tasks.iter().map(|t| &t.path))
                .find(|p| wechat_file(p))
                .cloned()
        {
            return self.plain_art(&path, size);
        }
        if !icon.path.is_empty() {
            return self.plain_art(&icon.path, size);
        }
        if !icon.possible.is_empty()
            && let Some(image) = self
                .icons
                .request(&snapshot::key(&icon.possible), &self.queue)
        {
            return picture(image, size);
        }
        if let Some(first) = icon.possible.first()
            && icon
                .possible
                .iter()
                .all(|p| shell::label(p).eq_ignore_ascii_case(&shell::label(first)))
        {
            return self.plain_art(first, size);
        }
        if let Some(p) = self
            .tasks
            .iter()
            .find(|t| {
                icon.name
                    .to_lowercase()
                    .contains(&shell::label(&t.path).to_lowercase())
            })
            .map(|t| t.path.clone())
        {
            return self.plain_art(&p, size);
        }
        tile(Icon::FtApp, size, 0x697daa)
    }
    pub fn toggle_popup(&mut self, panel: Panel, w: &mut Window, cx: &mut Context<Self>) {
        self.show(
            if self.panel == panel {
                Panel::Home
            } else {
                panel
            },
            w,
            cx,
        )
    }

    fn toggle_tray_pin(&mut self, item: &Item, cx: &mut Context<Self>) {
        let pins = self.layout.tray_pins.get_or_insert_default();
        if pinning::toggle(&self.tray, pins, item) {
            self.save();
            cx.emit(crate::Redraw::Menu);
            cx.notify();
        }
    }

    fn reload_tray_button(&self, cx: &Context<Self>) -> Button {
        Button::new(
            "reload-tray",
            if self.tray_reloading {
                "正在读取…"
            } else {
                "重新读取隐藏图标"
            },
        )
        .on_click(cx.listener(|d, _, _, cx| {
            if d.tray_context.is_none() {
                d.scan_tray(true, cx);
            }
        }))
    }

    pub fn tray_panel(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let mut grid = div()
            .id("tray-grid")
            .w(px(336.))
            .max_h(px(self.screen[1] - 110.))
            .overflow_y_scroll();
        if self.tray.is_empty() {
            grid = grid.child(
                div()
                    .h(px(48.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(rgb(0xe5e6e9))
                    .child(if self.loading_tray {
                        "正在读取系统托盘…"
                    } else {
                        "暂无托盘图标"
                    }),
            );
        }
        let pins = self.pinned_tray_indices();
        for (r, icons) in self.tray.clone().chunks(GRID_COLUMNS).enumerate() {
            let mut row = div().flex().flex_none().h(px(48.)).items_center();
            for (c, icon) in icons.iter().enumerate() {
                let i = r * GRID_COLUMNS + c;
                let key = icon.clone();
                let name = icon.name.clone();
                let pinned = pins.contains(&i);
                let group = SharedString::from(format!("tray-{i}"));
                let pin = div()
                    .id(("tray-grid-pin", i))
                    .absolute()
                    .right(px(1.))
                    .top(px(1.))
                    .size(px(19.))
                    .rounded_full()
                    .border_1()
                    .border_color(rgb(0xffffff))
                    .flex()
                    .items_center()
                    .justify_center()
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(11.))
                    .text_color(rgb(0xffffff))
                    .bg(if pinned { rgb(0x137cea) } else { rgb(0x1f2126) })
                    .invisible()
                    .group_hover(group.clone(), gpui::Styled::visible)
                    .hover(|s| s.bg(rgb(0x2789ee)))
                    .tooltip(move |_, cx| {
                        cx.new(|_| {
                            glass::Tip(
                                if pinned {
                                    "取消固定"
                                } else {
                                    "固定到顶栏"
                                }
                                .into(),
                            )
                        })
                        .into()
                    })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        cx.stop_propagation();
                        d.toggle_tray_pin(&key, cx);
                    }))
                    .child(if pinned { "\u{e77a}" } else { "\u{e718}" });
                row = row.child(
                    button(("tray-cell", i), icon.clone(), cx)
                        .group(group.clone())
                        .relative()
                        .size(px(48.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .id(("tray-face", i))
                                .size(px(40.))
                                .rounded(px(12.))
                                .group_hover(group, |s| s.bg(rgba(0xffffff22)))
                                .flex()
                                .items_center()
                                .justify_center()
                                .tooltip(move |_, cx| cx.new(|_| glass::Tip(name.clone())).into())
                                .child(self.tray_art(icon, ICON_SIZE)),
                        )
                        .child(pin),
                );
            }
            grid = grid.child(row);
        }
        if self.tray_incomplete || self.tray_reloading {
            grid = grid.child(self.reload_tray_button(cx));
        }
        glass::popover()
            .absolute()
            .right(px(12.))
            .top(px(42.))
            .w(px(360.))
            .p(px(11.))
            .child(grid)
            .map(|s| motion::popover(self.panel, 42., w, cx, s))
            .into_any_element()
    }

    pub fn tray_manager(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let mut panel = glass::popover()
            .absolute()
            .right(px(16.))
            .top(px(41.))
            .w(px(390.))
            .max_h(px((self.screen[1] - 140.).min(590.)))
            .p(px(15.))
            .gap(px(10.))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(controls::heading(format!("系统托盘 · {}", self.tray.len())))
                    .child(self.reload_tray_button(cx)),
            );
        let mut list = div().id("tray-list").min_h_0().overflow_y_scroll();
        if self.tray.is_empty() {
            list = list.child(controls::sub("未找到可访问的托盘图标"))
        }
        let pins = self.pinned_tray_indices();
        for (i, icon) in self.tray.clone().into_iter().enumerate() {
            let pinned = pins.contains(&i);
            let key = icon.clone();
            list = list.child(
                div()
                    .flex()
                    .h(px(40.))
                    .items_center()
                    .gap(px(6.))
                    .child(
                        button(("tray-item", i), icon.clone(), cx)
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .flex()
                            .gap(px(9.))
                            .px(px(8.))
                            .items_center()
                            .rounded(px(10.))
                            .hover(|s| s.bg(theme::wash_strong()))
                            .child(self.tray_art(&icon, 25.))
                            .child(div().flex_1().truncate().child(icon.name)),
                    )
                    .child(
                        div()
                            .id(("tray-pin", i))
                            .text_size(px(12.))
                            .text_color(theme::signal())
                            .p(px(7.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::wash()))
                            .on_click(cx.listener(move |d, _, _, cx| d.toggle_tray_pin(&key, cx)))
                            .child(if pinned {
                                "取消固定"
                            } else {
                                "固定到顶栏"
                            }),
                    ),
            );
        }
        panel = panel.child(list);
        panel
            .child(controls::sub("左键打开应用，右键显示应用菜单"))
            .map(|s| motion::popover(self.panel, 41., w, cx, s))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::{Item, Press, list, wechat_file, wechat_label, with_com};
    use crate::shell;
    use std::path::Path;
    fn complete(items: Vec<Item>) -> super::Snapshot {
        super::Snapshot {
            items,
            main_ready: true,
            hidden_ready: true,
        }
    }
    fn test_icon(name: &str, runtime: Option<i32>, ordinal: usize) -> Item {
        Item {
            name: name.to_owned(),
            id: "client.exe".into(),
            path: "client.exe".into(),
            possible: vec![],
            ordinal,
            runtime: runtime.map(|id| vec![12, 3, id]),
            unread: Default::default(),
            hidden: false,
        }
    }
    #[test]
    fn tray_counts_are_independent_of_tray_flashes_and_only_redraw_on_change() {
        let mut attention = super::Attention::default();
        let mut chat = test_icon("微信", Some(1), 0);
        chat.path = "Weixin.exe".into();
        chat.unread = super::attention::unread("微信\n4 条未读消息");
        let mut work = test_icon("企业微信-测试(2)", Some(2), 0);
        work.path = "WXWork.exe".into();
        work.unread = super::attention::unread("WeCom 3 unread messages");
        let mut copy = chat.clone();
        copy.hidden = true;
        let mut icons = vec![chat, work, copy];
        assert!(attention.tray(&icons));
        assert_eq!(
            attention.reported_counts(),
            [
                (super::Messenger::WeChat, Some(4)),
                (super::Messenger::WeCom, Some(3)),
                (super::Messenger::Feishu, None)
            ]
        );
        icons.pop();
        assert!(!attention.tray(&icons));
        assert!(!attention.flashing(&icons[0]));
        icons[0].unread = super::attention::unread("微信\n5 条新消息");
        assert!(attention.tray(&icons));
        assert!(attention.flashing(&icons[0]));
        attention.open("Weixin.exe", "");
        assert!(!attention.flashing(&icons[0]));
        assert_eq!(attention.reported_counts()[0].1, Some(5));
        icons[0].unread = super::attention::unread("微信\n无新消息");
        assert!(attention.tray(&icons));
        assert_eq!(attention.reported_counts()[0].1, None);
        icons[0].unread = super::attention::unread("微信\n有新消息");
        assert!(!attention.tray(&icons));
        assert!(attention.flashing(&icons[0]));
        assert_eq!(attention.reported_counts()[0].1, None);
        assert!(attention.tray(&[]));
        assert_eq!(attention.reported_counts()[1].1, None);
        assert!(!attention.tray(&[]));
    }
    #[test]
    fn consecutive_tray_snapshots_confirm_removal_and_preserve_known_paths() {
        let a = test_icon("Client", Some(13), 0);
        let b = test_icon("Other", Some(14), 0);
        let previous = vec![a.clone(), b.clone()];
        let mut pending = vec![];
        let first = super::stable_icons(&previous, complete(vec![b.clone()]), &mut pending);
        assert_eq!(first, previous);
        let mut incomplete = a.clone();
        incomplete.path.clear();
        incomplete.id = "client".into();
        let returned = super::stable_icons(&first, complete(vec![incomplete, b]), &mut pending);
        assert_eq!(returned, previous);
        assert!(pending.is_empty());
        let retained = super::stable_icons(&returned, complete(vec![]), &mut pending);
        assert_eq!(retained, previous);
        assert!(super::stable_icons(&retained, complete(vec![]), &mut pending).is_empty());
    }
    #[test]
    fn absent_explorer_does_not_age_out_any_tray_icons() {
        let mut both = vec![
            test_icon("Main", Some(1), 0),
            test_icon("Overflow", Some(2), 1),
        ];
        both[1].hidden = true;
        let mut pending = Vec::new();
        let mut shown = super::stable_icons(&both, complete(Vec::new()), &mut pending);
        assert_eq!(pending.len(), 2);
        for _ in 0..32 {
            shown = super::stable_icons(&shown, super::Snapshot::default(), &mut pending);
            assert_eq!(shown, both);
            assert!(pending.is_empty());
        }
        let next = super::stable_icons(&shown, complete(Vec::new()), &mut pending);
        assert_eq!(next, both);
        assert!(super::stable_icons(&next, complete(Vec::new()), &mut pending).is_empty());
    }

    #[test]
    fn partial_overflow_reads_do_not_remove_thirteen_hidden_buttons() {
        let visible: Vec<_> = (0..6)
            .map(|i| test_icon("Client", Some(i), i as usize))
            .collect();
        let mut all = visible.clone();
        for i in 6..19 {
            let mut item = test_icon("Client", Some(i), i as usize);
            item.hidden = true;
            all.push(item);
        }
        let mut missing = Vec::new();
        let mut current = super::stable_icons(&visible, complete(all.clone()), &mut missing);
        assert_eq!(
            current
                .chunks(super::GRID_COLUMNS)
                .map(|row| row.len())
                .collect::<Vec<_>>(),
            [7, 7, 5]
        );
        for _ in 0..5 {
            let mut partial = complete(visible.clone());
            partial.hidden_ready = false;
            current = super::stable_icons(&current, partial, &mut missing);
            assert_eq!(current, all);
            assert!(missing.is_empty());
        }
        let once = super::stable_icons(&current, complete(visible.clone()), &mut missing);
        assert_eq!(once, all);
        let twice = super::stable_icons(&once, complete(visible.clone()), &mut missing);
        assert_eq!(twice, visible);
        assert!(missing.is_empty());
    }

    #[test]
    fn incomplete_same_name_scan_does_not_steal_a_siblings_slot() {
        let mut first = test_icon("Display", Some(1), 0);
        let mut second = test_icon("Display", Some(2), 1);
        first.hidden = true;
        second.hidden = true;
        let all = vec![first, second.clone()];
        let saved = vec![super::pinning::key(&all, &second)];
        second.ordinal = 0;
        let mut pending = vec![];
        let mut shown = all.clone();
        for ready in [false, false, true] {
            let mut scan = complete(vec![second.clone()]);
            scan.hidden_ready = ready;
            shown = super::stable_icons(&shown, scan, &mut pending);
            assert_eq!(shown, all);
            assert_eq!(super::pinning::indices(&shown, &saved), [1]);
        }
        let shown = super::stable_icons(&shown, complete(vec![second.clone()]), &mut pending);
        assert_eq!(shown, [second]);
        assert_eq!(super::pinning::indices(&shown, &saved), [0]);
    }
    #[test]
    fn each_area_confirms_removals_independently() {
        let main = test_icon("First", Some(1), 0);
        let mut hidden = test_icon("Second", Some(2), 0);
        hidden.hidden = true;
        let mut pending = Vec::new();
        let mut current = vec![main.clone(), hidden.clone()];
        for _ in 0..3 {
            current = super::stable_icons(&current, super::Snapshot::default(), &mut pending);
            assert_eq!(current.len(), 2);
        }
        for _ in 0..2 {
            current = super::stable_icons(
                &current,
                super::Snapshot {
                    hidden_ready: true,
                    ..Default::default()
                },
                &mut pending,
            );
        }
        assert_eq!(current, vec![main]);
    }

    #[test]
    fn promotion_and_temporary_blank_tooltips_preserve_the_same_icon() {
        let mut hidden = test_icon("Chat", Some(7), 0);
        hidden.hidden = true;
        let mut promoted = hidden.clone();
        promoted.hidden = false;
        let mut pending = Vec::new();
        let current =
            super::stable_icons(&[hidden], complete(vec![promoted.clone()]), &mut pending);
        assert_eq!(current, vec![promoted.clone()]);
        let mut blank = test_icon(super::discovery::UNNAMED, Some(7), 0);
        blank.path.clear();
        blank.id = blank.name.clone();
        let restored = super::stable_icons(&current, complete(vec![blank]), &mut pending);
        assert_eq!(restored, vec![promoted]);
        assert!(pending.is_empty());
    }
    #[test]
    #[ignore = "set MAC_DESKTOP_SAMPLE_ICONS=1 after building the dist tray_sample example"]
    fn live_hidden_tray_sample() {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
            thread::sleep,
            time::Duration,
        };
        if std::env::var("MAC_DESKTOP_SAMPLE_ICONS").as_deref() != Ok("1") {
            return;
        }
        let sample = |item: &Item| item.name.starts_with("MAC-Tray-Check-");
        let original = list();
        assert!(!original.iter().any(sample));
        let child = Command::new(r"target\dist\examples\tray_sample.exe")
            .args(["--run", "6"])
            .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut current = Vec::new();
        for _ in 0..10 {
            sleep(Duration::from_millis(120));
            current = list();
            if current.iter().filter(|i| sample(i)).count() == 3 {
                break;
            }
        }
        let shown = list();
        let hidden = shown.iter().filter(|i| i.hidden).count();
        println!(
            "Tray buttons before={} main={} hidden={hidden} unnamed={}",
            original.len(),
            shown.len() - hidden,
            shown
                .iter()
                .filter(|i| i.name == super::discovery::UNNAMED)
                .count()
        );
        for items in [&current, &shown] {
            assert_eq!(items.iter().filter(|i| sample(i)).count(), 3);
        }
        let actions = [
            ("MAC-Tray-Check-A", false),
            ("MAC-Tray-Check-B", true),
            ("MAC-Tray-Check-C", false),
        ];
        for (name, right) in actions {
            let icon = shown.iter().find(|i| i.name == name).unwrap();
            assert!(current.iter().any(|old| old.same_icon(icon)));
            super::invoke(icon.clone(), right, None, "tray").unwrap();
            sleep(Duration::from_millis(100));
        }
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success());
        let events = String::from_utf8(output.stdout).unwrap();
        for (name, right) in actions {
            let event = if right {
                "WM_RBUTTONUP"
            } else {
                "WM_LBUTTONUP"
            };
            assert!(
                events
                    .lines()
                    .any(|line| line.contains(name) && line.ends_with(event)),
                "{events}"
            );
        }
        sleep(Duration::from_millis(300));
        let mut previous = shown;
        let mut pending = vec![];
        for _ in 0..2 {
            previous = super::stable_icons(&previous, super::scan_icons(&previous), &mut pending);
        }
        assert!(!previous.iter().any(sample));
        println!(
            "Received all three callbacks. Tray buttons after exit={}",
            previous.len()
        );
    }
    #[test]
    fn only_a_tray_context_menu_holds_its_parent_panel() {
        use super::{Panel, holds_panel};
        for panel in [Panel::Tray, Panel::TrayManager] {
            assert!(holds_panel(panel, true));
            assert!(!holds_panel(panel, false));
        }
        for panel in [Panel::Home, Panel::Audio, Panel::Launch] {
            assert!(!holds_panel(panel, true));
        }
    }

    #[test]
    fn right_click_belongs_to_the_pressed_icon_and_surface() {
        for key in [("running", 1), ("tray-cell", 1), ("tray-item", 1)] {
            let pressed = Press(key, test_icon("Client", Some(10), 0));
            let updated = test_icon("Client (1)", Some(10), 0);
            assert!(pressed.matches(key, &updated));
            assert!(!pressed.matches((key.0, 2), &updated));
            assert!(!pressed.matches(("other", 1), &updated));
            assert!(!pressed.matches(key, &test_icon("Client", Some(20), 0)));
        }
    }
    #[test]
    fn missing_runtime_id_keeps_same_name_icons_separate() {
        let a = test_icon("Client", None, 0);
        assert!(a.same_icon(&test_icon("Client", None, 0)));
        assert!(!a.same_icon(&test_icon("Client", None, 1)));
        assert!(!a.same_icon(&test_icon("Other", None, 0)));
    }
    #[test]
    #[ignore = "requires a running Windows notification area"]
    fn live_tray_reuses_distinct_runtime_ids() {
        let read = || {
            list()
                .into_iter()
                .filter_map(|item| item.runtime)
                .collect::<Vec<_>>()
        };
        let first = read();
        let second = read();
        let distinct: std::collections::HashSet<_> = first.iter().collect();
        let matched = second.iter().filter(|id| distinct.contains(id)).count();
        println!(
            "Tray buttons with runtime IDs: {}, distinct: {}, matched on refresh: {matched}",
            first.len(),
            distinct.len()
        );
        assert!(!first.is_empty());
        assert_eq!(distinct.len(), first.len());
        assert!(matched > 0);
    }
    #[test]
    fn wechat_names_distinguish_other_clients() {
        for name in ["微信", "微信（2）", "WeChat (1)", "WEIXIN", "微信 新消息"] {
            assert!(wechat_label(name));
        }
        for name in ["微信开发者工具", "企业微信", "WeChatBrowser", "WeChatWork"] {
            assert!(!wechat_label(name));
        }
        for path in [
            r"C:\Apps\WEIXIN.EXE",
            "WeChat.exe",
            "WeChatStore.exe",
            "微信.lnk",
        ] {
            assert!(wechat_file(path));
        }
        assert!(!wechat_file("WeChatHelper.exe"));
    }
    #[test]
    #[ignore = "requires the Windows notification area and a running WeChat client"]
    fn live_wechat_icon() {
        let items = list();
        let Some(item) = items.iter().find(|i| wechat_label(&i.name)) else {
            if std::env::var_os("MAC_DESKTOP_REQUIRE_WECHAT").is_some() {
                panic!("WeChat tray icon not present");
            }
            return;
        };
        assert!(wechat_file(&item.path));
        assert!(Path::new(&item.path).is_file());
        assert!(with_com(|| shell::icon(&item.path)).is_some());
        assert!(crate::inventory::running(&item.path));
        println!(
            "WeChat tray icon loaded from {:?}",
            Path::new(&item.path).file_name().unwrap()
        );
    }
    #[test]
    fn steam_client_primary_avoids_uia_but_context_and_other_apps_do_not_change() {
        use super::{ClickRoute::*, click_route};
        let mut icon = test_icon("Steam", Some(1), 0);
        for name in [
            "Steam",
            "steam",
            "Steam - 正在同步",
            "Steam - Offline",
            "托盘图标",
        ] {
            icon.name = name.into();
            icon.path = r"D:\Program Files\Steam\STEAM.EXE".into();
            assert_eq!(click_route(&icon, false), ClientMain);
            assert_eq!(click_route(&icon, true), ContextMenu);
        }
        for name in [
            "SteamVR",
            "Steam++",
            "Steam Link",
            "Steam Game",
            "LiveSteam",
        ] {
            icon.name = name.into();
            assert_eq!(click_route(&icon, false), Invoke);
        }
        icon.name = "Steam".into();
        icon.path.clear();
        assert_eq!(click_route(&icon, false), ClientMain);
        icon.path = r"C:\Tools\Other.exe".into();
        assert_eq!(click_route(&icon, false), Invoke);
    }

    #[test]
    #[ignore = "opens the running Steam client's main window when explicitly enabled"]
    fn live_steam_primary() {
        if std::env::var_os("MAC_DESKTOP_TEST_STEAM").is_none() {
            return;
        }
        let icon = list()
            .into_iter()
            .find(|i| super::steam_exe(&i.path) || i.name.eq_ignore_ascii_case("Steam"))
            .expect("Steam tray icon");
        assert_eq!(
            super::click_route(&icon, true),
            super::ClickRoute::ContextMenu
        );
        assert_eq!(
            super::click_route(&icon, false),
            super::ClickRoute::ClientMain
        );
        let main = || {
            shell::tasks().iter().any(|t| {
                (super::steam_exe(&t.path)
                    || t.path
                        .to_ascii_lowercase()
                        .ends_with(r"\steamwebhelper.exe"))
                    && t.title.trim().eq_ignore_ascii_case("Steam")
            })
        };
        println!(
            "main before={} overflow={} path_resolved={}",
            main(),
            icon.hidden,
            !icon.path.is_empty()
        );
        super::invoke(icon.clone(), false, None, "tray").unwrap();
        for _ in 0..40 {
            if main() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        assert!(main(), "Steam main window did not appear");
        let task = shell::tasks()
            .into_iter()
            .find(|t| {
                t.title.trim().eq_ignore_ascii_case("Steam")
                    && (super::steam_exe(&t.path)
                        || t.path
                            .to_ascii_lowercase()
                            .ends_with(r"\steamwebhelper.exe"))
            })
            .unwrap();
        use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsIconic};
        let iconic = || unsafe { IsIconic(HWND(task.handle as _)).as_bool() };
        shell::activate(&task, true).unwrap();
        for _ in 0..20 {
            if iconic() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        let minimized = iconic();
        super::steam_main().unwrap();
        for _ in 0..30 {
            if !iconic() && main() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
        assert!(
            minimized && !iconic() && main(),
            "Dock did not restore minimized Steam"
        );
        super::restore(icon).unwrap();
        assert!(main(), "Steam main window missing after tray restore");
    }
}
