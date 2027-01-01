use super::*;
use crate::display::Screen;
pub(super) const MENU_HEIGHT: f32 = 33.;
mod mask;
mod menu;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod workload;
pub(super) use mask::Mask;
use windows::Win32::{
    Foundation::RECT,
    Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow},
};
#[cfg(test)]
pub(crate) use workload::check_dock_route;

pub fn cursor_screen(screens: &[display::Monitor]) -> Option<Screen> {
    let mut p = POINT::default();
    unsafe { GetCursorPos(&mut p).ok()? }
    screens
        .iter()
        .map(|m| m.screen)
        .find(|s| s.contains(p.x, p.y))
}

pub fn screen_for(w: &Window) -> Option<Screen> {
    let h = shell::hwnd(w)?;
    let m = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST) };
    display::screens()
        .into_iter()
        .find(|s| s.handle == m.0 as isize)
}

pub(super) fn aim_at_pointer() {
    let mut p = POINT::default();
    if unsafe { GetCursorPos(&mut p) }.is_ok()
        && let Some(screen) = display::screens()
            .into_iter()
            .find(|s| s.contains(p.x, p.y))
    {
        popover::target(screen);
    }
}

pub(super) fn position(raw: isize, s: Screen) {
    let h = HWND(raw as _);
    unsafe {
        let mut r = RECT::default();
        let mut changed = false;
        // WM_DPICHANGED can apply a suggested size during a monitor transition.
        for _ in 0..2 {
            if GetWindowRect(h, &mut r).is_err()
                || (r.left, r.top, r.right - r.left, r.bottom - r.top)
                    == (s.left, s.top, s.width, s.height)
            {
                break;
            }
            if SetWindowPos(
                h,
                None,
                s.left,
                s.top,
                s.width,
                s.height,
                SWP_NOACTIVATE | SWP_NOZORDER | SWP_NOOWNERZORDER,
            )
            .is_err()
            {
                break;
            }
            changed = true;
        }
        if changed {
            post_client_size(h);
        }
    }
}

#[derive(Default)]
struct DockState {
    motion: motion::Motion,
    previews: Option<previews::Preview>,
    hovered: Option<(String, f32)>,
    shown: bool,
}
#[derive(Default)]
pub struct DockWindows {
    active: Option<isize>,
    saved: HashMap<isize, DockState>,
}

impl Desktop {
    // Windows captures the drag in Launchpad. The release is still in that
    // window's logical coordinates, even on another monitor's Dock.
    pub(crate) fn over_launch_dock(&self, pos: Point<Pixels>, w: &Window) -> bool {
        use windows::Win32::{
            Graphics::Gdi::{ClientToScreen, ScreenToClient},
            UI::HiDpi::GetDpiForWindow,
        };
        if self.preview_wallpaper {
            return self.motion.contains(pos.x.into(), pos.y.into());
        }
        let Some(origin) = shell::hwnd(w) else {
            return false;
        };
        let mut screen = POINT {
            x: (f32::from(pos.x) * w.scale_factor()).round() as i32,
            y: (f32::from(pos.y) * w.scale_factor()).round() as i32,
        };
        if !unsafe { ClientToScreen(origin, &mut screen) }.as_bool() {
            return false;
        }
        let docks = &self.dock_windows;
        let active = docks.active.map(|raw| (raw, &self.motion));
        active
            .into_iter()
            .chain(docks.saved.iter().map(|(&raw, s)| (raw, &s.motion)))
            .any(|(raw, motion)| {
                if motion.hit_areas.is_empty() || motion.slide.offset >= 1. {
                    return false;
                }
                let dock = HWND(raw as _);
                let mut pt = screen;
                let mut client = RECT::default();
                unsafe {
                    if !IsWindowVisible(dock).as_bool()
                        || !ScreenToClient(dock, &mut pt).as_bool()
                        || GetClientRect(dock, &mut client).is_err()
                        || pt.x < 0
                        || pt.y < 0
                        || pt.x >= client.right
                        || pt.y >= client.bottom
                    {
                        return false;
                    }
                    let scale = GetDpiForWindow(dock).max(96) as f32 / 96.;
                    motion.contains(pt.x as f32 / scale, pt.y as f32 / scale)
                }
            })
    }

    pub fn use_dock(&mut self, raw: isize) {
        if self.dock_windows.active == Some(raw) {
            return;
        }
        let state = self.dock_windows.saved.remove(&raw).unwrap_or_default();
        if let Some(old) = self.dock_windows.active.replace(raw) {
            self.dock_windows.saved.insert(
                old,
                DockState {
                    motion: std::mem::take(&mut self.motion),
                    previews: self.previews.take(),
                    hovered: self.hovered.take(),
                    shown: self.dock_shown,
                },
            );
        }
        self.motion = state.motion;
        self.previews = state.previews;
        self.hovered = state.hovered;
        self.dock_shown = state.shown;
    }
    pub fn follow_pointer(&mut self) {
        if !self.preview
            && let Some(s) = cursor_screen(&self.monitors)
        {
            self.screen = s.size();
            popover::target(s);
        }
    }
    pub fn refresh_monitors(&mut self, cx: &mut Context<Self>) {
        DISPLAY_CHANGED.set(false);
        let screens = display::screens();
        if screens.is_empty() || !screens.iter().any(|s| s.primary) {
            diagnostics::state("display.refresh", "no_primary_monitor", true);
            return;
        }
        let monitors = display::monitors(&screens);
        let rebuild = layout_changed(&self.monitors, &monitors);
        if monitors == self.monitors && (self.trial.is_some() || !self.monitor_mode_changed()) {
            return;
        }
        diagnostics::state(
            "display.refresh",
            format_args!("screens={} rebuild={rebuild}", screens.len()),
            false,
        );
        let selected_key = self
            .chosen
            .and_then(|mode| {
                self.monitors
                    .iter()
                    .find(|m| m.screen.device == mode.device)
            })
            .map(|m| m.key.clone());
        self.hardware.screen_plan = None;
        self.monitors = monitors;
        if self.trial.is_none()
            && let Some(key) = selected_key
        {
            self.chosen = self
                .monitors
                .iter()
                .find(|m| m.key == key)
                .and_then(|m| display::Mode::active(m.screen.device));
        }
        if self.quick_display.is_some() {
            self.quick_display = cursor_screen(&self.monitors).map(|s| s.device);
        }
        if self.trial.is_none() {
            self.sync_monitor(cx);
            if matches!(
                self.details.pane,
                Some(
                    controls::detail::Pane::Scale
                        | controls::detail::Pane::Refresh
                        | controls::detail::Pane::Color
                )
            ) {
                self.load_detail(cx);
            }
        }
        self.reset_display_readouts();
        self.refresh_devices(cx);
        if rebuild && !self.preview {
            self.finish_move();
            self.dock_windows = DockWindows::default();
            self.motion = Default::default();
            self.previews = None;
            self.hovered = None;
            self.dock_shown = false;
            self.follow_pointer();
            let model = cx.entity();
            cx.defer(move |cx| {
                for window in cx.windows() {
                    if let Some(h) = window.downcast::<Surface>() {
                        let _ = h.update(cx, |_, w, _| w.remove_window());
                    }
                }
                cx.defer(move |cx| {
                    if !create(&model, cx) {
                        cx.quit();
                    }
                });
            });
        }
        if rebuild {
            cx.notify();
        } else {
            cx.emit(Redraw::Settings);
            if self.quick_display.is_some() {
                cx.emit(Redraw::Overlay);
            }
        }
    }
}
// Friendly names and clone information can temporarily disappear during a
// driver transition. Only physical surface changes invalidate the HWNDs.
fn layout_changed(old: &[display::Monitor], new: &[display::Monitor]) -> bool {
    !old.iter()
        .map(|m| m.screen)
        .eq(new.iter().map(|m| m.screen))
}

#[::core::prelude::v1::test]
fn labels_do_not_recreate_bars_but_scale_and_topology_do() {
    let mut monitor = display::Monitor {
        screen: Screen {
            handle: 1,
            device: [0; 32],
            primary: true,
            dpi: 96,
            left: 0,
            top: 0,
            width: 1920,
            height: 1080,
        },
        key: "panel".into(),
        label: "Display 1".into(),
        copies: 1,
    };
    let old = [monitor.clone()];
    monitor.label.clear();
    monitor.key.clear();
    monitor.copies = 2;
    assert!(!layout_changed(&old, std::slice::from_ref(&monitor)));
    monitor.screen.dpi = 144;
    assert!(layout_changed(&old, &[monitor]));
    assert!(layout_changed(&old, &[]));
}
thread_local! {
    pub(super) static DISPLAY_CHANGED: Cell<bool>=const{Cell::new(false)};
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Role {
    Board,
    Menu,
    Dock,
    Island,
}
impl Role {
    fn accepts(self, monitor: isize, request: Redraw) -> bool {
        match (self, request) {
            (Self::Board, Redraw::Board(target)) => target == monitor,
            (Self::Menu, Redraw::Menu)
            | (Self::Island, Redraw::Island | Redraw::IslandVisibility) => true,
            (Self::Menu | Self::Island, Redraw::Chrome(id)) | (Self::Menu, Redraw::Strip(id)) => {
                id == monitor
            }
            (Self::Dock, Redraw::Dock(target)) => target.is_none_or(|id| id == monitor),
            _ => false,
        }
    }

    fn title(self) -> &'static str {
        match self {
            Self::Board => "MAC Desktop Board",
            Self::Menu => "MAC Desktop Menu",
            Self::Island => "MAC Desktop Island",
            Self::Dock => "MAC Desktop Dock",
        }
    }
    fn area(self, screen: Screen) -> Bounds<Pixels> {
        let area = screen.bounds();
        match self {
            Self::Board => area,
            Self::Menu => Bounds::new(area.origin, size(area.size.width, px(MENU_HEIGHT))),
            Self::Island => {
                // Keep the center fixed even as the notification or media caption grows.
                let width = area.size.width.min(px(820.));
                Bounds::new(
                    point(
                        area.origin.x + (area.size.width - width) * 0.5,
                        area.origin.y,
                    ),
                    size(width, px(MENU_HEIGHT)),
                )
            }
            Self::Dock => {
                let width = area.size.width;
                let height = area.size.height.min(px(330.));
                Bounds::new(
                    point(
                        area.origin.x + (area.size.width - width) * 0.5,
                        area.bottom() - height,
                    ),
                    size(width, height),
                )
            }
        }
    }
}

pub(super) fn create(model: &Entity<Desktop>, cx: &mut App) -> bool {
    super::fullscreen::reset();
    let monitors = model.read(cx).monitors.clone();
    if monitors.is_empty() {
        diagnostics::error("display.create", "no_monitors");
        error("未检测到可用的显示器。");
        return false;
    }
    // Check before registering AppBars. A window already maximized at
    // startup should not resize twice while the menu is being created.
    model.update(cx, |d, cx| d.check_modes(true, false, cx));
    for monitor in monitors {
        let screen = monitor.screen;
        diagnostics::info(
            "display.create",
            format_args!(
                "origin={},{} size={}x{} dpi={} primary={}",
                screen.left, screen.top, screen.width, screen.height, screen.dpi, screen.primary
            ),
        );
        for role in [Role::Board, Role::Menu, Role::Island, Role::Dock] {
            let area = role.area(screen);
            let board = role == Role::Board;
            let state = model.clone();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(area)),
                #[cfg(test)]
                display_id: (crate::display::EXTRA_SCREEN.get() != Some(&screen))
                    .then(|| screen.id()),
                #[cfg(not(test))]
                display_id: Some(screen.id()),
                window_background: WindowBackgroundAppearance::Transparent,
                kind: if board {
                    WindowKind::Normal
                } else {
                    WindowKind::PopUp
                },
                titlebar: None,
                focus: false,
                inactive_frame_interval: None,
                is_movable: false,
                is_resizable: false,
                is_minimizable: false,
                ..Default::default()
            };
            let result = cx.open_window(options, move |w, cx| {
                if board {
                    w.use_element_hover_invalidation();
                }
                w.set_window_title(role.title());
                let raw = shell::hwnd(w).map_or(0, |h| h.0 as isize);
                if raw != 0 {
                    let h = HWND(raw as _);
                    unsafe {
                        // GPUI registers every window as an OLE file target. Only
                        // the separate island overlay handles external files.
                        // The launchpad's internal drags use GPUI events directly.
                        if let Err(e) = windows::Win32::System::Ole::RevokeDragDrop(h)
                            && e.code() != windows::Win32::Foundation::DRAGDROP_E_NOTREGISTERED
                        {
                            diagnostics::win_error("surface.revoke_drop", &e);
                        }
                        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
                        let style = (ex & !WS_EX_APPWINDOW.0) | WS_EX_TOOLWINDOW.0;
                        let style = style | WS_EX_NOACTIVATE.0;
                        SetWindowLongPtrW(h, GWL_EXSTYLE, style as _);
                        if board {
                            let _ = SetWindowSubclass(h, Some(board_proc), 2, 0);
                        }
                        place(
                            h,
                            if board { HWND_BOTTOM } else { HWND_TOPMOST },
                            area,
                            screen.scale(),
                        );
                        // Start with no hit target until the first layout measures the controls.
                        if matches!(role, Role::Menu | Role::Island) && !Mask::default().apply(h) {
                            diagnostics::error("menu.clip", "initial_region_failed");
                        }
                        if role == Role::Menu
                            && SetWindowSubclass(h, Some(menu_proc), 3, screen.handle as usize)
                                .as_bool()
                            && !cfg!(test)
                        {
                            sync_menu(h, screen)
                        }
                        if role == Role::Dock {
                            super::dock_focus::watch(h);
                            shell_visibility::position_dock(h, screen);
                        }
                    }
                }
                cx.new(|cx| {
                    cx.observe(&state, |_, _, cx| cx.notify()).detach();
                    cx.subscribe(&state, |s: &mut Surface, _, change: &Redraw, cx| {
                        if s.role.accepts(s.screen.handle, *change) {
                            if matches!(s.role, Role::Menu | Role::Island) {
                                s.sync_visibility(*change, cx);
                            }
                            cx.notify();
                        }
                    })
                    .detach();
                    if role == Role::Dock {
                        observe_edge(raw, screen, cx);
                    }
                    if board {
                        cx.observe_window_activation(w, |view: &mut Surface, w, cx| {
                            view.state.update(cx, |d, cx| {
                                let app = if w.is_window_active() {
                                    Some(false)
                                } else {
                                    shell::application_in_front(d.main_handle, false)
                                };
                                d.update_widget_focus(app, cx);
                            });
                        })
                        .detach();
                    }
                    cx.on_release(move |_: &mut Surface, _| glass::clear(raw))
                        .detach();
                    Surface {
                        state,
                        screen,
                        role,
                        menu: menu::Presentation::default(),
                        region: None,
                        edge: false,
                        raw,
                    }
                })
            });
            if let Err(e) = result {
                diagnostics::error(
                    "window.surface",
                    format_args!(
                        "open_failed role={role:?} origin={},{}",
                        screen.left, screen.top
                    ),
                );
                error(&format!("无法在 {} 上显示桌面\n{e}", monitor.label));
                return false;
            }
        }
    }
    true
}
fn at_bottom(screen: Screen, bottom: i32, cursor: POINT) -> bool {
    screen.contains(cursor.x, cursor.y) && cursor.y < bottom && cursor.y >= bottom - 3
}

fn corner_keys() -> (bool, u8) {
    let held = |key: VIRTUAL_KEY| unsafe { GetAsyncKeyState(key.0 as i32) < 0 };
    let busy = [
        VK_LBUTTON,
        VK_RBUTTON,
        VK_MBUTTON,
        VK_XBUTTON1,
        VK_XBUTTON2,
        VK_LWIN,
        VK_RWIN,
    ]
    .into_iter()
    .any(held);
    let keys = u8::from(held(VK_CONTROL))
        | (u8::from(held(VK_MENU)) << 1)
        | (u8::from(held(VK_SHIFT)) << 2);
    (busy, keys)
}
fn watch_corners(
    gate: &mut crate::corners::Dwell,
    screen: Screen,
    cursor: POINT,
    weak: &WeakEntity<Surface>,
    cx: &mut AsyncApp,
) {
    let Some(index) = crate::corners::which(screen, cursor.x, cursor.y, 2) else {
        gate.moved(crate::corners::which(screen, cursor.x, cursor.y, 12));
        return;
    };
    let Ok((binding, busy)) = weak.read_with(cx, |view, cx| {
        let d = view.state.read(cx);
        (
            d.layout.corners[index],
            d.panel != Panel::Home || d.menu.is_some() || d.previews.is_some() || d.trial.is_some(),
        )
    }) else {
        return;
    };
    if binding.target == crate::corners::Target::Off {
        gate.moved(None);
        return;
    }
    let (pressed, keys) = corner_keys();
    let blocked = pressed || busy || !super::fullscreen::hot_corner_allowed(screen.handle);
    let Some(panel) = gate
        .tick(index, binding, blocked, keys, Instant::now())
        .and_then(|v| v.panel())
    else {
        return;
    };
    if super::fullscreen::pointer_reserved(cursor) {
        return;
    }
    let _ = weak.update(cx, |view, cx| {
        view.state.update(cx, |d, cx| {
            super::sync_fullscreen(d, cx);
            if super::fullscreen::hot_corner_allowed(screen.handle)
                && cursor_screen(&d.monitors) == Some(screen)
            {
                super::forward(Action::Panel(panel), cx);
            }
        });
    });
}

// The first reveal can recover a Dock that Explorer demoted. Calling
// SetWindowPos for a topmost Dock would also move it above capture overlays.
fn retain_dock_layer(h: HWND) {
    if unsafe { GetWindowLongPtrW(h, GWL_EXSTYLE) as u32 } & WS_EX_TOPMOST.0 == 0 {
        unsafe {
            let _ = SetWindowPos(
                h,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_NOOWNERZORDER,
            );
        }
    }
}

fn observe_edge(raw: isize, screen: Screen, cx: &mut Context<Surface>) {
    cx.spawn(async move |weak, cx| {
        let mut corners = crate::corners::Dwell::default();
        let mut was_at_edge = false;
        let mut near = false;
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(if near { 24 } else { 90 }))
                .await;
            let h = HWND(raw as _);
            let mut cursor = POINT::default();
            let mut bounds = RECT::default();
            let located = unsafe { GetCursorPos(&mut cursor) }.is_ok();
            let edge = unsafe {
                if !IsWindow(Some(h)).as_bool() {
                    break;
                }
                located
                    && screen.contains(cursor.x, cursor.y)
                    && GetWindowRect(h, &mut bounds).is_ok()
                    && at_bottom(screen, bounds.bottom, cursor)
            };
            if weak.upgrade().is_none() {
                break;
            }
            if located {
                watch_corners(&mut corners, screen, cursor, &weak, cx);
            } else {
                corners.moved(None);
            }
            near = located && screen.contains(cursor.x, cursor.y) && cursor.y >= bounds.bottom - 96;
            if located
                && screen.contains(cursor.x, cursor.y)
                && super::track_board_selection(cursor)
            {
                // Clicking back into the same app after a non-activating
                // desktop click doesn't generate a foreground-change event.
                let _ = weak.update(cx, |view, cx| {
                    view.state.update(cx, |d, cx| {
                        d.update_widget_focus(
                            shell::application_in_front(d.main_handle, false),
                            cx,
                        );
                    });
                });
            }
            if edge != was_at_edge {
                // A blocked gesture must leave the edge before it can reveal
                // the Dock. A picker releasing capture isn't a new gesture.
                let reveal = edge && !super::fullscreen::pointer_reserved(cursor);
                if weak
                    .update(cx, |view, cx| {
                        if reveal {
                            // Recheck the foreground between visibility updates.
                            view.state.update(cx, |d, cx| {
                                super::sync_fullscreen(d, cx);
                            });
                        }
                        view.edge = reveal && super::fullscreen::edge_allowed(screen.handle);
                        if view.edge {
                            retain_dock_layer(h);
                        }
                        cx.notify();
                    })
                    .is_err()
                {
                    break;
                }
                was_at_edge = edge;
            }
        }
    })
    .detach();
}
struct Surface {
    state: Entity<Desktop>,
    screen: Screen,
    role: Role,
    menu: menu::Presentation,
    region: Option<Mask>,
    edge: bool,
    raw: isize,
}
impl Surface {
    fn region(&mut self, w: &Window, region: Mask) {
        if self.region.as_ref() == Some(&region) {
            return;
        }
        let visible = region.visible();
        if self.role == Role::Dock && self.region.as_ref().is_none_or(|r| r.visible() != visible) {
            diagnostics::info(
                "dock.visibility",
                format_args!(
                    "origin={},{} visible={visible} edge={}",
                    self.screen.left, self.screen.top, self.edge
                ),
            );
        }
        if shell::hwnd(w).is_some_and(|h| region.apply(h)) {
            self.region = Some(region);
        } else {
            diagnostics::error("window.clip", "set_region_failed");
        }
    }
}
impl Render for Surface {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        #[cfg(test)]
        workload::count(self.role, self.screen.primary);
        match self.role {
            Role::Board => crate::diagnostics::View::Board,
            Role::Menu | Role::Island => crate::diagnostics::View::Bar,
            Role::Dock => crate::diagnostics::View::Dock,
        }
        .record(self.screen.primary);
        let width = f32::from(w.viewport_size().width);
        let screen = self.screen;
        let role = self.role;
        let raw = self.raw;
        self.state.clone().update(cx, |d, cx| {
            d.icons.drawing(Some(w.window_handle()));
            let saved = std::mem::replace(&mut d.screen, screen.size());
            let frame = div()
                .relative()
                .size_full()
                .font_family("Microsoft YaHei UI")
                .text_color(theme::text())
                .text_size(px(14.))
                .when(role != Role::Dock, |frame| {
                    frame.capture_any_mouse_down(cx.listener(move |d, _, _, cx| {
                        d.screen = screen.size();
                        if role == Role::Board {
                            super::select_board();
                            d.update_widget_focus(Some(false), cx);
                        }
                        popover::target(screen);
                        if role == Role::Board && d.status_open() {
                            d.clear_status();
                            d.sync_layer();
                            cx.notify();
                        }
                    }))
                });
            let frame = match role {
                Role::Board => {
                    // Leave a live wallpaper visible while loading a custom image or
                    // if its disk is no longer connected.
                    let paper = d.wallpaper_load.custom;
                    glass::begin(w, paper.then_some(&d.wallpaper), cx);
                    let frame = frame.bg(rgba(0x00000001)).when(paper, |node| {
                        node.child(
                            img(d.wallpaper.clone())
                                .absolute()
                                .inset_0()
                                .size_full()
                                .object_fit(ObjectFit::Cover),
                        )
                    });
                    let host =
                        display::desktop_monitor(&d.monitors, d.layout.desktop_display.as_deref());
                    let frame = if host == Some(screen) {
                        d.animate_widgets(w);
                        frame
                            .on_mouse_move(cx.listener(move |d, e: &MouseMoveEvent, _, cx| {
                                d.screen = screen.size();
                                d.moved(e, cx)
                            }))
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(|d, _, w, cx| {
                                    let marquee = d.selection.selecting();
                                    if d.finish_move() {
                                        if marquee {
                                            d.focus_selected_files(w, cx);
                                        }
                                        d.refresh_board(cx);
                                    }
                                }),
                            )
                            .child(d.board(w, cx))
                    } else {
                        frame
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|d, e: &MouseDownEvent, _, cx| {
                                    d.main_menu("桌面", e.position, cx)
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|d, _, w, cx| {
                                    if !d.selection.selected.is_empty() {
                                        d.selection.selected.clear();
                                        d.refresh_board(cx);
                                    }
                                    if d.panel != Panel::Home || d.menu.is_some() {
                                        d.show(Panel::Home, w, cx);
                                    }
                                }),
                            )
                    };
                    frame.child(glass::finish()).into_any_element()
                }
                Role::Menu | Role::Island => {
                    let mode = super::fullscreen::menu_mode(screen.handle);
                    frame
                        .child(self.menu.render(d, screen.handle, mode, role, w, cx))
                        .into_any_element()
                }
                Role::Dock if !super::fullscreen::edge_allowed(screen.handle) => {
                    d.use_dock(raw);
                    self.edge = false;
                    d.dock_shown = false;
                    d.leave_dock();
                    d.previews = None;
                    d.motion.suspend_for_game();
                    self.region(w, Mask::default());
                    glass::begin(w, None, cx);
                    frame.child(glass::finish()).into_any_element()
                }
                Role::Dock => {
                    d.use_dock(raw);
                    glass::begin(w, None, cx);
                    d.project_glass(w, screen);
                    if !w.is_window_hovered() {
                        d.leave_dock();
                        d.dock_shown = false;
                    }
                    let dock = d.dock(width, Some((screen.handle, self.edge)), w, cx);
                    let offset = d.motion.slide.offset;
                    let visible = offset < 1.;
                    let shape = if visible {
                        Mask::dock(&d.motion.hit_areas, d.motion.floating, w.scale_factor())
                    } else {
                        Mask::default()
                    };
                    self.region(w, shape);
                    let model = cx.entity();
                    frame
                        .child(
                            canvas(
                                |_, _, _| (),
                                move |_, _, w, _| {
                                    // The Dock plate occludes the frame's hitbox. Bind the
                                    // popup to this HWND before any child consumes the press.
                                    let pressed = model.clone();
                                    w.on_mouse_event(move |_: &MouseDownEvent, phase, _, cx| {
                                        if phase == DispatchPhase::Capture {
                                            pressed.update(cx, |d, cx| {
                                                d.screen = screen.size();
                                                d.use_dock(raw);
                                                popover::target(screen);
                                                if d.status_open() {
                                                    d.clear_status();
                                                    d.sync_layer();
                                                    cx.notify();
                                                }
                                            });
                                        }
                                    });
                                    w.on_mouse_event(move |_: &MouseMoveEvent, phase, _, cx| {
                                        if phase == DispatchPhase::Capture {
                                            model.update(cx, |d, _| d.use_dock(raw));
                                        }
                                    });
                                },
                            )
                            .absolute()
                            .inset_0(),
                        )
                        .when(visible, |f| f.child(dock))
                        .child(glass::finish())
                        .id("floating-dock")
                        .on_hover(cx.listener(move |d, over: &bool, w, _| {
                            d.use_dock(raw);
                            if !over {
                                d.leave_dock()
                            }
                            if d.dock_shown != *over {
                                d.dock_shown = *over;
                                w.refresh()
                            }
                        }))
                        .into_any_element()
                }
            };
            d.screen = saved;
            d.icons.drawing(None);
            frame
        })
    }
}
