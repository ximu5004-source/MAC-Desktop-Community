use super::*;
mod badges;
pub(crate) use badges::NoticeCounts;
use badges::{Status, alert_badge};
mod dock_row;
pub(crate) use dock_row::DockRow;
#[cfg(test)]
mod tests;
use controls::{cmd, heading, sub};
use workspace::Action as A;

struct DockItem {
    title: String,
    action: A,
    icon: Icon,
    path: Option<String>,
    status: Status,
}
impl DockItem {
    fn new(title: &str, action: A, icon: Icon, active: bool) -> Self {
        Self {
            title: title.into(),
            action,
            icon,
            path: None,
            status: Status {
                running: active,
                ..Default::default()
            },
        }
    }
}
fn dock_capacity(width: f32, requested: u32, gap: f32) -> (f32, usize) {
    let available = (width - 64.).max(4. * (gap + 1.));
    let size = (requested.clamp(32, 72) as f32).min(available / 4. - gap);
    (size, (available / (size + gap)).floor() as usize)
}

fn fit_items(items: &mut Vec<DockItem>, divider: usize, capacity: usize) -> usize {
    if items.len() <= capacity {
        return divider;
    }
    // Keep Finder, Launchpad, the last stack (when present) and the bin accessible.
    let keep_stack = capacity >= 5 && matches!(items[items.len() - 2].action, A::Folder(_));
    let tail = 1 + usize::from(keep_stack);
    let at = capacity - tail - 1;
    let hidden = items
        .drain(at..items.len() - tail)
        .map(|entry| {
            let action = match (entry.path, entry.action) {
                (Some(path), A::Task(..) | A::Open(_)) => A::DockApp(at, path),
                (_, action) => action,
            };
            (entry.title, action)
        })
        .collect();
    items.insert(
        at,
        DockItem::new("更多", A::DockMore(hidden), Icon::More, false),
    );
    divider.min(at)
}
fn badge(count: usize) -> Div {
    div()
        .absolute()
        .min_w(px(15.))
        .h(px(15.))
        .px(px(2.))
        .rounded_full()
        .bg(rgb(0x0088e4))
        .text_color(rgb(0xffffff))
        .text_size(px(10.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(count.min(99).to_string())
}
struct DragPin(String);
impl Render for DragPin {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(10.))
            .bg(art::surface())
            .p(px(8.))
            .text_color(theme::text())
            .child(self.0.clone())
    }
}
pub(crate) type MenuRegions = std::rc::Rc<std::cell::RefCell<Vec<[f32; 4]>>>;

impl Desktop {
    pub fn lights(&self, w: &Window, cx: &Context<Self>) -> Div {
        let active = w.is_window_active();
        let mut lights = div()
            .group("window-lights")
            .flex()
            .h(theme::h_ctl())
            .items_center()
            .pl(theme::r_sheet() - theme::s_20() / 2. - px(10.));
        for (i, (color, glyph)) in [
            (0xff5f57, Icon::WinClose),
            (0xffbd2e, Icon::WinMin),
            (0x28c840, Icon::WinMax),
        ]
        .into_iter()
        .enumerate()
        {
            lights = lights.child(
                div()
                    .id(("light", i))
                    .w(theme::s_20())
                    .h(theme::h_ctl())
                    .flex()
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .child(
                        div()
                            .size(theme::s_12())
                            .rounded_full()
                            .bg(if active {
                                rgb(color)
                            } else if theme::is_dark() {
                                rgb(0x656568)
                            } else {
                                rgb(0xc6c6c9)
                            })
                            .border_1()
                            .border_color(rgba(0x00000014))
                            .flex()
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .text_color(rgba(0x00000000))
                            .group_hover("window-lights", move |d| {
                                d.bg(rgb(color)).text_color(rgba(0x00000099))
                            })
                            .child(svg().path(glyph.path()).size(theme::s_12())),
                    )
                    .on_click(cx.listener(move |d, _, w, cx| match i {
                        0 => {
                            if d.trial.is_some() {
                                d.end_trial(false, cx);
                                cx.notify()
                            }
                            w.remove_window()
                        }
                        1 => w.minimize_window(),
                        _ if w.is_maximized() => {
                            if let Some(hwnd) = shell::hwnd(w) {
                                use windows::Win32::UI::WindowsAndMessaging::{
                                    SW_RESTORE, ShowWindowAsync,
                                };
                                let _ = unsafe { ShowWindowAsync(hwnd, SW_RESTORE) };
                            }
                        }
                        _ => w.zoom_window(),
                    })),
            );
        }
        lights
    }
    pub fn search_field(&self, w: &Window, cx: &Context<Self>) -> Div {
        let settings = w
            .window_handle()
            .downcast::<settings_window::SettingsWindow>()
            .is_some();
        let input = if settings {
            &self.settings_input
        } else {
            &self.input
        };
        let typed = !input.read(cx).text().trim().is_empty();
        let focused = input.focus_handle(cx).is_focused(w);
        desktop_kit::components::search_frame(focused, typed)
            .h(px(if settings { 34. } else { 35. }))
            .rounded(px(11.))
            .when(settings && !focused, |s| {
                s.bg(if theme::is_dark() {
                    rgba(0x0000002a)
                } else {
                    rgba(0xffffff79)
                })
                .border_color(if theme::is_dark() {
                    rgba(0xffffff16)
                } else {
                    rgba(0x00000014)
                })
            })
            .child(glyph(Icon::Search, 16., theme::text_muted()))
            .child(input.clone())
            .when(typed, |d| {
                d.child(
                    div()
                        .id("clear-input")
                        .cursor_pointer()
                        .p(px(5.))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            if settings {
                                d.clear_settings_search(cx);
                                w.focus(&d.settings_input.focus_handle(cx), cx);
                            } else {
                                d.clear(cx);
                                d.launch_page = 0;
                                d.selected = 0;
                                w.focus(&d.input.focus_handle(cx), cx);
                                w.refresh();
                            }
                        }))
                        .child(glyph(Icon::Close, 15., theme::text_muted())),
                )
            })
    }
    pub fn bar(&mut self, cx: &Context<Self>) -> AnyElement {
        self.menu_frame(
            1.,
            if self.panel == Panel::Island { 0. } else { 1. },
            None,
            None,
            cx,
        )
    }

    pub(crate) fn menu_frame(
        &mut self,
        sides: f32,
        cap: f32,
        message: Option<native::MessageFrame>,
        controls: Option<MenuRegions>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut root = div().absolute().left_0().right_0().top_0().h(px(33.));
        if sides > 0. {
            root = root.child(self.menu_controls(sides, controls, cx));
        }
        if cap > 0. {
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .opacity(cap)
                    .child(self.island_cap(message, cx)),
            );
        }
        root.into_any_element()
    }

    fn menu_controls(
        &mut self,
        opacity: f32,
        controls: Option<MenuRegions>,
        cx: &Context<Self>,
    ) -> AnyElement {
        let mut bar = div()
            .absolute()
            .left_0()
            .right_0()
            .top(px(-10. * (1. - opacity)))
            .opacity(opacity)
            .h(px(33.))
            .flex()
            .items_center()
            .px(px(13.))
            .occlude()
            .text_color(rgb(0xffffff))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(12.));
        let button_with_hover = |tint: gpui::Rgba| {
            div()
                .cursor_pointer()
                .rounded(px(6.))
                .px(px(7.))
                .h(px(26.))
                .flex()
                .items_center()
                .justify_center()
                .gap(px(8.))
                .hover(move |d| d.bg(tint))
        };
        let button = || button_with_hover(rgba(0xffffff24));
        bar = bar
            .child(
                button()
                    .id("mac-menu")
                    .on_click(
                        cx.listener(|d, e: &ClickEvent, _, cx| {
                            d.main_menu("MAC", e.position(), cx)
                        }),
                    )
                    .child(
                        div()
                            .rounded(px(4.))
                            .overflow_hidden()
                            .size(px(16.))
                            .child(picture(self.mac.clone(), 16.)),
                    ),
            )
            .child(div().mx(px(6.)).h(px(14.)).w(px(2.)).bg(rgba(0xffffffbb)));
        let (icon, name, title) = if let Some(task) = self.tasks.first().cloned() {
            (
                self.art(&task.path, 15.),
                shell::label(&task.path),
                task.title,
            )
        } else {
            (
                if self.layout.windows_files {
                    picture(art::SystemIcon::Finder.image(), 15.)
                } else {
                    picture(self.manager_icon.clone(), 15.)
                },
                self.layout.manager_name().into(),
                "桌面".into(),
            )
        };
        bar = bar.child(
            button()
                .id("front")
                .on_click(
                    cx.listener(|d, e: &ClickEvent, _, cx| d.main_menu("窗口", e.position(), cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|d, e: &MouseDownEvent, _, cx| d.main_menu("文件", e.position, cx)),
                )
                .child(icon)
                .child(text_clip(&name, 16))
                .when(!self.layout.experience.no_active_title, |b| {
                    b.child("   -   ").child(text_clip(
                        &title,
                        if self.screen[0] < 1180. { 12 } else { 40 },
                    ))
                }),
        );
        bar = bar.child(div().flex_1().h_full().on_mouse_down(
            MouseButton::Left,
            cx.listener(|d, ev: &MouseDownEvent, w, _| {
                if d.preview
                    && (f32::from(ev.position.x) - f32::from(w.viewport_size().width) * 0.5).abs()
                        > 130.
                {
                    if ev.click_count == 2 {
                        w.zoom_window()
                    } else {
                        w.start_window_move()
                    }
                }
            }),
        ));
        let mut tray_slots = 0;
        if self.screen[0] > 720. {
            let mut pinned = self
                .pinned_tray_indices()
                .into_iter()
                .map(|i| self.tray[i].clone())
                .collect::<Vec<_>>();
            let flashing = |t: &tray::Item| !self.layout.paused() && self.attention.flashing(t);
            for item in self.tray.iter().filter(|t| flashing(t)) {
                if !pinned.contains(item) {
                    pinned.insert(0, item.clone());
                }
            }
            let room = (self.screen[0] * 0.5
                - 245.
                - if self.preview { 82. } else { 0. }
                - if self.island.playing() { 220. } else { 80. })
            .max(0.);
            tray_slots = pinned.len().min((room / (tray::ICON_SIZE + 12.)) as usize);
            if pinned.iter().skip(tray_slots).any(flashing) {
                pinned.sort_by_key(|t| !flashing(t));
            }
            for (i, t) in pinned.into_iter().take(tray_slots).enumerate() {
                let active = !self.layout.paused() && self.attention.flashing(&t);
                let icon = self.tray_art(&t, tray::ICON_SIZE);
                bar = bar.child(
                    tray::button(("running", i), t, cx)
                        .rounded(px(6.))
                        .when(active, |b| b.bg(rgba(0xff3b305c)))
                        .h(px(26.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .hover(|s| s.bg(rgba(0xffffff24)))
                        .px(px(6.))
                        .relative()
                        .child(icon)
                        .child(if active {
                            badges::alert_dot(9.).right(px(2.)).top(px(1.))
                        } else {
                            div()
                                .absolute()
                                .right(px(3.))
                                .bottom(px(2.))
                                .size(px(6.))
                                .rounded_full()
                                .bg(rgb(0x55d796))
                                .border_1()
                                .border_color(rgb(0x23252c))
                        }),
                );
            }
        }
        let fluent = |c: &'static str| {
            div()
                .font_family("Segoe Fluent Icons")
                .text_size(px(14.))
                .font_weight(FontWeight::NORMAL)
                .child(c)
        };
        bar = bar
            .child(
                button()
                    .id("windows")
                    .child(fluent("\u{e70d}"))
                    .on_click(cx.listener(|d, _, w, cx| d.toggle_popup(Panel::Tray, w, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|d, _, w, cx| {
                            cx.stop_propagation();
                            d.toggle_popup(Panel::TrayManager, w, cx)
                        }),
                    ),
            )
            .when(!self.layout.experience.no_keyboard, |b| {
                b.child(
                    button()
                        .id("keyboard")
                        .w(px(33.))
                        .when(self.input_menu_open(), |s| s.bg(rgba(0xffffff24)))
                        .child(self.keyboard.badge())
                        .on_click(cx.listener(|d, e: &ClickEvent, w, cx| {
                            d.dispatch(Action::InputMenu(e.position()), w, cx)
                        })),
                )
            });
        for (i, (symbol, a)) in [
            ("\u{e702}", Panel::Bluetooth),
            ("\u{e839}", Panel::Network),
            (
                if self.hardware.audio.is_some_and(|(_, v)| v) {
                    "\u{e74f}"
                } else {
                    "\u{e767}"
                },
                Panel::Audio,
            ),
            ("\u{ea8f}", Panel::Notices),
            ("\u{e9e9}", Panel::Quick),
        ]
        .into_iter()
        .enumerate()
        {
            let opts = &self.layout.experience;
            let hidden = match a {
                Panel::Bluetooth => opts.no_bluetooth,
                Panel::Network => opts.no_network,
                Panel::Audio => opts.no_audio,
                Panel::Notices => opts.no_bell,
                _ => false,
            };
            if hidden {
                continue;
            }
            let mut control = button()
                .id(("status", i))
                .relative()
                .w(px(31.))
                .when(self.panel == a, |s| s.bg(rgba(0xffffff24)))
                .on_click(cx.listener(move |d, _, w, cx| d.toggle_popup(a, w, cx)))
                .child(fluent(symbol));
            if a == Panel::Audio {
                control = control
                    .on_scroll(cx.listener(|d, e: &ScrollEvent, _, cx| {
                        let delta = f32::from(e.delta.pixel_delta(px(1.)).y);
                        if delta == 0. {
                            return;
                        }
                        d.scroll_volume(if delta > 0. { 2 } else { -2 }, cx);
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(|d, _, _, cx| {
                            if d.hardware.audio.is_some() {
                                d.toggle(Toggle::Mute, cx);
                            }
                        }),
                    );
            }
            if i == 3 && !self.layout.paused() && !self.notices.is_empty() {
                control = control.child(badge(self.notices.len()).top(px(0.)).right(px(0.)))
            }
            bar = bar.child(control);
        }
        if self.preview {
            for (i, (icon, action)) in [
                (Icon::WinMin, A::Minimize),
                (Icon::WinMax, A::Maximize),
                (Icon::WinClose, A::Quit),
            ]
            .into_iter()
            .enumerate()
            {
                bar = bar.child(
                    button_with_hover(if i == 2 {
                        rgb(0xff5f57)
                    } else {
                        rgba(0xffffff22)
                    })
                    .id(("caption", i))
                    .size(px(26.))
                    .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                    .child(glyph(icon, 12., rgb(0xffffff))),
                );
            }
        }
        bar.children(self.lyric_pill(tray_slots, cx))
            .when_some(controls, |bar, controls| {
                bar.on_children_prepainted(move |buttons, _, _| {
                    // Logo, separator, active app, flexible spacer, tray and lyric pill.
                    let mut areas = controls.borrow_mut();
                    areas.clear();
                    for (index, bounds) in buttons.iter().enumerate() {
                        if index != 3 && index != 1 {
                            areas.push([
                                bounds.left().into(),
                                bounds.top().into(),
                                bounds.right().into(),
                                bounds.bottom().into(),
                            ]);
                        }
                    }
                })
            })
            .into_any_element()
    }
    // Read the final hit box, including DPI, any divider and the per-display
    // plate offset. Never dispatch a fixture press against a guessed index.
    #[cfg(test)]
    pub(crate) fn dock_test_point(&self, hwnd: isize, path: &str) -> Option<[f32; 2]> {
        let row = &self.motion.row;
        if row.moving() || self.motion.slide.offset != 0. {
            return None;
        }
        let icons = row.slots.iter().filter(|s| s.index.is_some());
        let areas = self.motion.hit_areas.get(1..)?;
        if icons.clone().count() != areas.len() {
            return None;
        }
        icons.zip(areas).find_map(|(slot, &[l, t, r, b])| {
            (slot.item.path.as_deref() == Some(path)
                && matches!(&slot.item.action, A::Task(task, false) if task.handle == hwnd))
            .then_some([(l + r) * 0.5, (t + b) * 0.5])
        })
    }

    #[cfg(test)]
    pub(crate) fn dock_test_badge(&self, path: &str) -> ([f32; 2], usize) {
        let row = &self.motion.row;
        assert!(!row.moving());
        let [left, top, _, bottom] = self.motion.hit_areas[0];
        let (cells, _) = row.cells(
            self.layout.dock_size as f32,
            self.original.gap.clamp(3, 20) as f32,
        );
        let item = row
            .slots
            .iter()
            .find(|s| s.item.path.as_deref() == Some(path))
            .unwrap();
        (
            [left + cells[row.divider].center, (top + bottom) * 0.5],
            item.item.status.alerts,
        )
    }

    #[cfg(all(test, feature = "visual-tests"))]
    pub(crate) fn check_system_tiles(&self) {
        for icon in [Icon::Folder, Icon::ViewGrid, Icon::Settings] {
            assert!(
                self.motion.row.slots.iter().any(|s| s.item.icon == icon
                    && s.item.path.is_none()
                    && s.index.is_some()
                    && s.fraction >= 0.99),
                "missing built-in Dock tile {icon:?}"
            );
        }
    }

    fn dock_items(&self, cx: &App) -> (Vec<DockItem>, usize) {
        let mut items = vec![
            DockItem::new(
                self.layout.manager_name(),
                A::FileManager,
                Icon::Folder,
                false,
            ),
            DockItem::new(
                "启动台",
                A::Panel(if self.panel == Panel::Launch {
                    Panel::Home
                } else {
                    Panel::Launch
                }),
                Icon::ViewGrid,
                self.panel == Panel::Launch,
            ),
        ];
        let mut used = HashSet::new();
        for p in self
            .layout
            .pinned
            .iter()
            .filter(|p| !self.layout.stacks.contains_key(*p))
        {
            let tasks = self.tasks_for(p);
            let target = self.targets.get(p).unwrap_or(p).to_lowercase();
            let is_files = !self.layout.windows_files && shell::is_manager(&target);
            used.insert(target);
            let background = self.background_for(p);
            if let Some(app) = background {
                used.insert(app.path.to_lowercase());
            }
            used.extend(tasks.iter().map(|t| t.path.to_lowercase()));
            let open = if is_files {
                A::FileManager
            } else {
                A::Open(p.clone())
            };
            let action = tasks
                .first()
                .map(|t| A::Task(t.clone(), false))
                .unwrap_or(open);
            let title = if is_files {
                "文件管理器".into()
            } else {
                shell::label(p)
            };
            items.push(DockItem {
                status: self.app_status(p, &title, &tasks, background),
                title,
                action,
                icon: Icon::FtApp,
                path: Some(p.clone()),
            });
        }
        let divider = items.len();
        for path in &self.dock_order {
            let Some(task) = self
                .tasks
                .iter()
                .find(|t| t.matches(path) && !dock_apps::auxiliary(t))
            else {
                if let Some(app) = self.background_for(path)
                    && (self.layout.windows_files || !shell::is_manager(&app.path))
                    && used.insert(app.path.to_lowercase())
                {
                    let title = shell::label(&app.path);
                    items.push(DockItem {
                        status: self.app_status(&app.path, &title, &[], Some(app)),
                        title,
                        action: A::Open(app.path.clone()),
                        icon: Icon::FtApp,
                        path: Some(app.path.clone()),
                    });
                }
                continue;
            };
            let path = task.path.to_lowercase();
            let manager = if self.layout.windows_files {
                shell::is_explorer(task)
            } else {
                shell::is_manager(&path)
            };
            if manager {
                // dock_order is one entry per executable, not per window.
                if !used.contains(&path) {
                    let tasks = self.tasks_for(&task.path);
                    items[0].status =
                        self.app_status(&task.path, self.layout.manager_name(), &tasks, None);
                }
                continue;
            }
            if !used.insert(path) {
                continue;
            }
            let title = shell::label(&task.path);
            let tasks = self.tasks_for(&task.path);
            items.push(DockItem {
                status: self.app_status(&task.path, &title, &tasks, None),
                title,
                action: A::Task(task.clone(), false),
                icon: Icon::FtApp,
                path: Some(task.path.clone()),
            });
        }
        if settings_window::handle(cx).is_some() {
            items.push(DockItem::new(
                "系统设置",
                A::Panel(Panel::Settings),
                Icon::Settings,
                true,
            ));
        }
        for p in self
            .layout
            .pinned
            .iter()
            .filter(|p| self.layout.stacks.contains_key(*p))
        {
            items.push(DockItem {
                title: shell::label(p),
                action: A::Folder(p.clone()),
                icon: Icon::Folder,
                path: Some(p.clone()),
                status: Status::default(),
            });
        }
        items.push(DockItem::new(
            "回收站",
            A::Open(shell::RECYCLE_BIN.into()),
            Icon::Trash,
            false,
        ));
        (items, divider)
    }
    pub fn leave_dock(&mut self) {
        self.motion.cursor = None;
        self.hovered = None;
    }

    fn watch_dock_pointer(&mut self, w: &Window, cx: &Context<Self>) {
        if self.motion.watching
            || (self.motion.cursor.is_none()
                && self.hovered.is_none()
                && (self.preview || !self.dock_shown))
        {
            return;
        }
        self.motion.watching = true;
        let weak = cx.weak_entity();
        // The popup can lose mouse tracking when another window captures the pointer.
        w.spawn(cx, async move |cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(48))
                    .await;
                let watching = cx.update(|w, cx| {
                    weak.update(cx, |d, _| {
                        if !d.preview
                            && let Some(h) = shell::hwnd(w)
                        {
                            d.use_dock(h.0 as isize);
                        }
                        let tracking = d.motion.cursor.is_some()
                            || d.hovered.is_some()
                            || (!d.preview && d.dock_shown);
                        if tracking
                            && native::dock_pointer(w).is_some_and(|(x, y)| {
                                d.motion.contains(x, y)
                                    || d.previews.as_ref().is_some_and(previews::Preview::visible)
                            })
                        {
                            return true;
                        }
                        d.motion.watching = false;
                        if tracking {
                            if !d.preview {
                                d.dock_shown = false;
                            }
                            d.leave_dock();
                            w.refresh();
                        }
                        false
                    })
                    .unwrap_or(false)
                });
                if !watching.unwrap_or(false) {
                    break;
                }
            }
        })
        .detach();
    }

    pub fn dock(
        &mut self,
        sw: f32,
        host: Option<(isize, bool)>,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let (mut items, divider) = self.dock_items(cx);
        let gap = self.original.gap.clamp(3, 20) as f32;
        let (size, capacity) = dock_capacity(sw, self.layout.dock_size, gap);
        let divider = fit_items(&mut items, divider, capacity);
        let now = Instant::now();
        let mut row = std::mem::take(&mut self.motion.row);
        if self.motion.menu_held && self.menu.is_none() {
            self.motion.menu_held = false;
            self.motion.cursor = native::dock_pointer(w)
                .filter(|&(x, y)| self.motion.contains(x, y))
                .map(|(x, _)| x);
        }
        if self.motion.menu_held && !row.slots.is_empty() {
            row.hold(now);
        } else {
            if row.moving() {
                let model = cx.entity();
                w.on_next_frame(move |_, cx| model.update(cx, |d, cx| d.collect_icons(16, cx)));
            }
            if let Some(map) = row.update(items, divider, now, |p| {
                self.icons.request(p, &self.queue).is_some()
            }) {
                self.motion.remap_cells(&map.cells);
                let index = |i: usize| map.items.get(i).copied().flatten();
                self.motion.launch = self
                    .motion
                    .launch
                    .and_then(|(old, at)| Some((index(old)?, at)));
                self.hovered = self
                    .hovered
                    .take()
                    .and_then(|(label, old)| Some((label, index(old as usize)? as f32)));
                if self.previews.as_mut().is_some_and(|p| !p.remap(&map.items)) {
                    self.previews = None;
                }
            }
        }
        let divider = row.divider;
        let (cells, width) = row.cells(size, gap);
        let left = (sw - width) * 0.5;
        let cursor = self
            .motion
            .cursor
            .filter(|_| self.layout.magnify)
            .map(|x| x - left);
        let aim = motion::lens(
            &cells,
            cursor,
            size,
            self.original.range.clamp(100, 500) as f32,
            self.dock_magnification() as f32,
            sw - width - 8.,
        );
        let ms = self.original.duration.clamp(60, 500) as f32
            * if cursor.is_some() { 1. } else { 35. / 24. };
        let reduced = crate::motion::reduced(cx) || self.attention.reduced();
        let (mut frame, animating) = self.motion.step(aim, if reduced { 0. } else { ms }, now);
        for (cell, shift) in cells.iter().zip(&mut frame) {
            if cell.icon {
                shift.extra *= cell.width / size;
            }
        }
        let grow = frame.iter().map(|s| s.extra).sum::<f32>() * 0.5;
        let mut offset = -grow;
        for shift in &mut frame {
            shift.offset = offset + shift.extra * 0.5;
            offset += shift.extra;
        }
        let plate_left = left - grow;
        let plate_width = width + grow * 2.;
        self.motion.floating = None;
        let blocked = host.is_some_and(|(monitor, _)| {
            native::dock_obstructed(monitor, self.layout.hide_dock_on_maximize())
        });
        let edge = host.is_some_and(|(_, at_edge)| at_edge);
        let pointer_inside = if self.preview {
            let p = w.mouse_position();
            let y = f32::from(p.y);
            let height = f32::from(w.viewport_size().height);
            w.is_window_hovered()
                && (y >= height - 3.
                    || (self.motion.slide.offset < 1.
                        && (self.motion.contains(p.x.into(), y)
                            || self
                                .previews
                                .as_ref()
                                .is_some_and(previews::Preview::visible))))
        } else {
            self.dock_shown
        };
        // The gap below a thumbnail belongs to the app underneath. Keep the
        // plate open while the pointer crosses it within the preview grace time.
        let interacting = self.motion.menu_held
            || self
                .previews
                .as_ref()
                .is_some_and(previews::Preview::visible)
            || pointer_inside
            || edge
            || self.hovered.is_some()
            || cx.has_active_drag();
        // A fullscreen surface never reaches this path. In windowed mode
        // let a hidden Dock show the message briefly, without raising it
        // underneath an in-progress external file drag.
        let reveal = (self.layout.auto_hide || blocked)
            && !self.layout.paused()
            && !self.attention.reduced()
            && row.slots.iter().any(|slot| {
                slot.index.is_some()
                    && slot
                        .item
                        .status
                        .messenger
                        .is_some_and(|app| self.attention.reveal_dock(app, now))
            })
            && !native::button_pressed();
        let hide = self.panel != Panel::Launch
            && (self.layout.auto_hide || blocked)
            && !interacting
            && !reveal;
        let delay = if hide {
            self.original.delay_to_hide
        } else {
            self.original.delay_to_show
        };
        let entering = self.motion.slide.entered_maximize(
            blocked && host.is_some_and(|(monitor, _)| native::space_released(monitor)),
        );
        let force = (hide && entering)
            || reveal
            || cx.has_active_drag()
            || (!self.layout.auto_hide && !blocked);
        let slide = self.motion.slide.step(hide, force, delay, now);
        match self.motion.slide.presentation(slide, reduced) {
            dock_slide::Frame::Rest => {}
            dock_slide::Frame::Animate => w.on_next_frame(|w, _| w.refresh()),
            dock_slide::Frame::Wake(wait) => {
                w.spawn(cx, async move |cx| {
                    cx.background_executor().timer(wait).await;
                    let _ = cx.update(|w, _| w.refresh());
                })
                .detach();
            }
        }
        let travel = (size + 32.) * self.motion.slide.offset;
        let bottom = f32::from(w.viewport_size().height) - 8. + travel;
        self.motion.hit_areas.clear();
        self.motion.hit_areas.push([
            plate_left,
            bottom - size - 16.,
            plate_left + plate_width,
            bottom,
        ]);
        self.watch_dock_pointer(w, cx);
        let mut lift = None;
        if let Some((idx, start)) = self.motion.launch {
            let elapsed = now.saturating_duration_since(start).as_secs_f32() * 1000.;
            if elapsed < 820. && !self.layout.experience.no_bounce && !reduced {
                lift = Some((
                    idx,
                    motion::hop(elapsed) * size * self.original.bounce.clamp(10, 100) as f32 * 0.01,
                ))
            } else {
                self.motion.launch = None
            }
        }
        let phase = if lift.is_some() {
            Some("dock.launch")
        } else if row.moving() {
            Some("dock.items")
        } else if self.motion.slide.offset > 0. && self.motion.slide.offset < 1. {
            Some("dock.hide")
        } else if animating {
            Some("dock.hover")
        } else {
            None
        };
        self.motion.timing.frame(phase, now);
        if row.moving() || animating || lift.is_some() {
            w.on_next_frame(|w, _| w.refresh());
        }
        let mut dock = div()
            .id("dock")
            .absolute()
            .left(px(plate_left))
            .bottom(px(8. - travel))
            .h(px(size + 16.))
            .w(px(plate_width))
            .occlude()
            .on_mouse_move(cx.listener(move |d, e: &MouseMoveEvent, w, _| {
                let x = f32::from(e.position.x);
                if !d.motion.menu_held && d.motion.cursor != Some(x) {
                    d.motion.cursor = Some(x);
                    w.refresh();
                }
            }))
            .on_mouse_exit(cx.listener(|d, _, w, _| {
                d.leave_dock();
                w.refresh()
            }))
            .on_hover(cx.listener(|d, yes: &bool, w, _| {
                if !yes {
                    let p = w.mouse_position();
                    if !d.motion.contains(p.x.into(), p.y.into()) {
                        d.leave_dock();
                        w.refresh();
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|d, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    d.main_menu("Dock", d.menu_point(e.position, w), cx);
                    d.position_dock_menu(w);
                }),
            )
            .child(
                glass::dock_plate(size * 0.36, self.layout.dock_tint)
                    .absolute()
                    .inset_0(),
            );
        let mut tooltip = None;
        for (n, slot) in row.slots.iter().enumerate() {
            if n == divider {
                let half = motion::DIVIDER_HALF_WIDTH;
                let line = div()
                    .absolute()
                    .left(px(half - 1.))
                    .bottom(px(14.))
                    .rounded_full()
                    .w(px(2.))
                    .h(px(size - 12.))
                    .bg(rgba(0x1920308a));
                dock = dock.child(
                    div()
                        .id("dock-divider")
                        .absolute()
                        .left(px(grow + cells[n].center + frame[n].offset - half))
                        .bottom_0()
                        .w(px(half * 2.))
                        .h_full()
                        .on_mouse_down_out(
                            cx.listener(|d, _, _, _| d.notice_counts.divider = Default::default()),
                        )
                        .on_click(cx.listener(|d, e: &ClickEvent, w, cx| {
                            let ClickEvent::Mouse(click) = e else { return };
                            if click.down.button != MouseButton::Left {
                                return;
                            }
                            cx.stop_propagation();
                            let id = w.window_handle().window_id();
                            if d.notice_counts.divider.press(id, Instant::now()) {
                                d.notice_counts.clear_current(&d.notices);
                                d.attention.acknowledge_all();
                                cx.emit(Redraw::Menu);
                                cx.emit(Redraw::Dock(None));
                            }
                        }))
                        .child(line),
                );
            }
            let it = &slot.item;
            let j = n + usize::from(n >= divider);
            let shift = frame[j];
            let center = cells[j].center + shift.offset;
            let icon_x = left + center;
            let s = cells[j].width + shift.extra;
            if s < 0.5 {
                continue;
            }
            let inset = (size - cells[j].width) * 0.5;
            let hop = lift.filter(|l| Some(l.0) == slot.index).map_or(0., |l| l.1);
            let label = it.title.clone();
            let art = match it.icon {
                Icon::ViewGrid => picture(self.grid.clone(), s),
                Icon::Settings => picture(SystemIcon::Settings.image(), s),
                Icon::Trash => self.art(shell::RECYCLE_BIN, s),
                Icon::Folder if it.path.is_none() => picture(SystemIcon::Finder.image(), s),
                Icon::Folder => self.stack_icon(it.path.as_deref().unwrap_or_default(), s),
                _ => match &it.path {
                    Some(path) => self.art(path, s),
                    None => tile(it.icon, s, 0x55647c),
                },
            };
            let Some(i) = slot.index else {
                dock = dock.child(
                    div()
                        .absolute()
                        .left(px(grow + center - s * 0.5))
                        .bottom(px(8. + inset))
                        .size(px(s))
                        .child(art),
                );
                continue;
            };
            let pulse = it
                .status
                .messenger
                .filter(|_| !self.layout.paused() && slot.fraction >= 0.85)
                .and_then(|app| self.attention.dock_pulse(app, now));
            let mut hop = hop;
            if let Some(age) = pulse
                && !self.attention.reduced()
                && !self.motion.menu_held
                && !interacting
                && self.motion.slide.offset == 0.
                && let Some(rise) = badges::message_lift(age, size)
            {
                hop = hop.max(rise);
                w.on_next_frame(|w, _| w.refresh());
            }
            let alerts = (it.status.alerts > 0 || pulse.is_some()) && slot.fraction >= 0.85;
            let windows = !self.layout.hide_dock_window_count
                && it.status.windows > 1
                && slot.fraction >= 0.85;
            let up = if alerts { 3. } else { 0. };
            let right = if alerts || windows {
                (gap - 2.).min(3.)
            } else {
                0.
            };
            self.motion.hit_areas.push([
                icon_x - s * 0.5 - 1.,
                bottom - s - hop - inset - 9. - up,
                icon_x + s * 0.5 + 1. + right,
                bottom,
            ]);
            if let Some(preview) = &mut self.previews {
                preview.follow_icon(i, icon_x);
            }
            let preview_path = it.path.clone().filter(|_| it.status.windows > 0);
            let path = it.path.clone();
            let pin = it.path.clone();
            let builtin_menu = match it.icon {
                Icon::Trash => "回收站",
                Icon::Folder => "文件管理器",
                Icon::ViewGrid => "启动台",
                Icon::Settings => "系统设置",
                _ => "窗口",
            };
            let middle = it.path.clone();
            let action = it.action.clone();
            let extra = if let A::DockMore(items) = &action {
                Some(items.clone())
            } else {
                None
            };
            let mut face = div()
                .absolute()
                .left(px(1.))
                .bottom(px(8. + hop + inset))
                .size(px(s))
                .child(art);
            if let Some(job) = self.inventory.transfer
                && ((!self.layout.windows_files && matches!(it.action, A::FileManager))
                    || it
                        .path
                        .as_deref()
                        .is_some_and(|p| shell::is_manager(self.dock_target(p))))
            {
                let length = (s * 0.64).max(12.);
                let amount = job.fraction.map_or(0.28, |v| v as f32 / 1000.);
                face = face.child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .left(px((s - length) * 0.5 - 2.))
                        .w(px(length + 4.))
                        .h(px(7.))
                        .rounded_full()
                        .bg(rgba(0x0b101ecc))
                        .p(px(2.))
                        .child(
                            div()
                                .rounded_full()
                                .h(px(3.))
                                .w(px((length * amount).clamp(2., length)))
                                .bg(if job.paused {
                                    rgb(0xffb52b)
                                } else {
                                    rgb(0x84dbff)
                                }),
                        ),
                )
            }
            if alerts {
                let mark = if it.status.alerts == 0 {
                    badges::alert_dot((s * 0.28).clamp(12., 16.))
                } else {
                    alert_badge(it.status.alerts)
                };
                face = face.child(mark.top(px(-up)).right(px(-right)))
            }
            if windows {
                face = face.child(badge(it.status.windows).bottom(px(-3.)).right(px(-right)))
            }
            let mut cell = div()
                .id(("dock-item", slot.id))
                .absolute()
                .left(px(grow + center - s * 0.5 - 1.))
                .bottom_0()
                .w(px(s + 2. + right))
                .h(px(s + hop + inset + 9. + up))
                .cursor_pointer()
                .on_hover(cx.listener(move |d, yes: &bool, w, _| {
                    if d.motion.menu_held {
                        return;
                    }
                    if *yes {
                        d.previews = preview_path
                            .clone()
                            .map(|p| previews::Preview::new(i, p, icon_x, false));
                        d.hovered = Some((label.clone(), i as f32));
                        d.motion.cursor = Some(f32::from(w.mouse_position().x));
                    } else if d.hovered.as_ref().is_some_and(|(_, n)| *n == i as f32) {
                        d.hovered = None
                    }
                    w.refresh();
                }))
                .on_mouse_move(cx.listener(move |d, e: &MouseMoveEvent, w, _| {
                    let x = f32::from(e.position.x);
                    if !d.motion.menu_held && d.motion.cursor != Some(x) {
                        d.motion.cursor = Some(x);
                        w.refresh();
                    }
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |d, _, w, cx| {
                        if let Some(p) = &middle {
                            d.click_app(
                                i,
                                Some(p),
                                A::Open(p.clone()),
                                dock_apps::AppClick::Middle,
                                w,
                                cx,
                            )
                        }
                    }),
                )
                .on_click(cx.listener(move |d, event: &ClickEvent, w, cx| {
                    if let A::DockMore(items) = &action {
                        d.open_dock_more(items.clone(), w, cx);
                        return;
                    }
                    if let A::Folder(p) = &action
                        && event.modifiers().control
                    {
                        d.stack_menu(p.clone(), d.menu_point(event.position(), w), cx);
                        d.position_dock_menu(w);
                        return;
                    }
                    if matches!(action, A::Folder(_)) {
                        d.stack.anchor = Some((d.screen[0] - width) * 0.5 + center);
                    }
                    let click = match event {
                        ClickEvent::Mouse(m) if m.down.button == MouseButton::Left => {
                            dock_apps::AppClick::Primary(native::dock_foreground(w))
                        }
                        _ => dock_apps::AppClick::Open,
                    };
                    d.click_app(i, path.as_deref(), action.clone(), click, w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, e: &MouseDownEvent, w, cx| {
                        cx.stop_propagation();
                        let pos = d.menu_point(e.position, w);
                        if let Some(items) = &extra {
                            d.open_dock_more(items.clone(), w, cx);
                            return;
                        }
                        if let Some(p) = &pin {
                            if d.layout.stacks.contains_key(p) {
                                d.stack_menu(p.clone(), pos, cx)
                            } else {
                                d.dock_menu(i, p, pos, cx)
                            }
                        } else {
                            d.main_menu(builtin_menu, pos, cx)
                        }
                        d.position_dock_menu(w);
                    }),
                )
                .child(face)
                .when(
                    it.status.running && !self.layout.experience.no_running_dot,
                    |d| {
                        d.child(
                            div()
                                .absolute()
                                .bottom(px(2.))
                                .left(px(1. + s * 0.5 - 1.7))
                                .size(px(3.4))
                                .opacity(slot.fraction)
                                .rounded_full()
                                .bg(rgb(0xffffff)),
                        )
                    },
                );
            if let Some(path) = it.path.clone()
                && self.layout.pinned.contains(&path)
            {
                cell = cell
                    .on_drag(path.clone(), |p, _, _, cx| {
                        cx.new(|_| DragPin(shell::label(p)))
                    })
                    .on_drop(cx.listener(move |d, source: &String, _, cx| {
                        if let (Some(from), Some(to)) = (
                            d.layout.pinned.iter().position(|p| p == source),
                            d.layout.pinned.iter().position(|p| p == &path),
                        ) {
                            d.layout.move_pin(source, to as isize - from as isize);
                            d.save();
                            cx.notify();
                        }
                    }));
            }
            if self.hovered.as_ref().is_some_and(|(_, v)| *v == i as f32) && lift.is_none() {
                let label: SharedString = text_clip(&it.title, 20).into();
                let mut run = w.text_style().to_run(label.len());
                run.font = font("Microsoft YaHei UI");
                let measured = w
                    .text_system()
                    .shape_line(label.clone(), px(12.), &[run], None);
                let span = (f32::from(measured.width).ceil() + 24.).clamp(38., 244.);
                let x = (icon_x - span * 0.5).clamp(3., (sw - span - 3.).max(3.));
                let y = bottom - s - inset - 18.;
                self.motion.floating = Some([x, y - 27., x + span, y]);
                tooltip = Some(
                    div()
                        .absolute()
                        .bottom(px(s + inset + 18.))
                        .w(px(span))
                        .left(px(x - plate_left))
                        .flex()
                        .justify_center()
                        .child(
                            glass::dock_material(
                                8.,
                                if theme::is_dark() {
                                    rgba(0x17191ea0)
                                } else {
                                    rgba(0xffffff8c)
                                },
                            )
                            .size_full()
                            .h(px(27.))
                            .px(px(10.))
                            .flex()
                            .justify_center()
                            .items_center()
                            .text_size(px(12.))
                            .child(div().truncate().child(label)),
                        ),
                );
            }
            dock = dock.child(cell);
        }
        self.motion.row = row;
        let was_visible = self
            .previews
            .as_ref()
            .is_some_and(previews::Preview::visible);
        if let Some(preview) = self.previews(plate_left, w, cx) {
            dock.child(preview).into_any_element()
        } else {
            if was_visible {
                // Reevaluate auto-hide after the last preview has disappeared.
                w.on_next_frame(|w, _| w.refresh());
            }
            dock.children(tooltip).into_any_element()
        }
    }
    pub fn open_dock_more(&mut self, items: Vec<(String, A)>, w: &Window, cx: &mut Context<Self>) {
        let p = self.menu_point(w.mouse_position(), w);
        if !self.preview {
            native::popup(self.main_handle, true);
        }
        self.menu = Some(Menu {
            pos: [p.x.into(), p.y.into()],
            items,
        });
        self.position_dock_menu(w);
        cx.notify();
    }
    fn position_dock_menu(&mut self, w: &Window) {
        let pointer = w.mouse_position();
        let anchor = self
            .motion
            .menu_anchor(pointer.x.into(), pointer.y.into())
            .map(|(x, y)| self.menu_point(point(px(x), px(y)), w));
        self.previews = None;
        self.leave_dock();
        if let Some(menu) = &mut self.menu {
            self.motion.hold_menu();
            let offset = if self.preview {
                0.
            } else {
                native::dock_offset(w)
            };
            let top = self.screen[1] - offset - self.layout.dock_size as f32 - 36.;
            if let Some(anchor) = anchor {
                menu.pos[0] = anchor.x.into();
            }
            menu.pos[0] -= 121.;
            let top = anchor.map_or(top, |p| top.min(p.y.into()));
            menu.pos[1] = (top - menu.height()).max(38.);
        }
    }
    fn menu_point(&self, p: Point<Pixels>, w: &Window) -> Point<Pixels> {
        if self.preview {
            return p;
        }
        let size = w.viewport_size();
        point(
            p.x + px((self.screen[0] - f32::from(size.width)) * 0.5),
            p.y + px(self.screen[1] - native::dock_offset(w)) - size.height,
        )
    }
    pub fn dialog(&self, w: &Window, cx: &Context<Self>) -> AnyElement {
        let [sw, sh] = self.screen;
        let clear = self.panel == Panel::ConfirmClear;
        let search = self.panel == Panel::Search;
        let title = if self.panel == Panel::LaunchName {
            "启动台文件夹"
        } else if clear {
            "清空启动台收藏？"
        } else if search {
            "搜索这台电脑"
        } else {
            "新建整理盒"
        };
        let mut node = sheet()
            .absolute()
            .left(px((sw - 540.) / 2.))
            .top(px((sh - 195.) * 0.37))
            .w(px(540.))
            .p(px(23.))
            .flex()
            .flex_col()
            .gap(px(15.))
            .child(heading(title));
        if clear {
            node = node.child("仅清空收藏列表，应用和文件将保留。")
        } else {
            node = node.child(self.search_field(w, cx))
        }
        if let Some(e) = &self.input_error {
            node = node.child(sub(e.clone()))
        }
        if search {
            let mut list = div()
                .id("hits")
                .max_h(px((sh * 0.44).min(304.)))
                .overflow_y_scroll();
            for (i, hit) in self.hits.iter().enumerate() {
                let path = hit.path.clone();
                list =
                    list.child(
                        div()
                            .id(("hit", i))
                            .flex()
                            .flex_col()
                            .px(px(10.))
                            .py(px(5.))
                            .rounded(px(8.))
                            .cursor_pointer()
                            .hover(|s| s.bg(theme::wash_strong()))
                            .on_click(cx.listener(move |d, _, w, cx| {
                                d.dispatch(A::Open(path.clone()), w, cx)
                            }))
                            .child(div().truncate().child(hit.name.clone()))
                            .child(sub(hit.path.clone()).truncate()),
                    );
            }
            if !self.hits.is_empty() {
                node = node.child(list)
            }
            node = node.top(px((sh * 0.16).max(43.)));
        }
        node.child(
            div()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(div().flex_1().child(sub(if search {
                    if self.layout.windows_files {
                        "按回车在文件资源管理器中搜索".to_string()
                    } else if self.search_status.is_empty() {
                        "在文件管理器中搜索".to_string()
                    } else {
                        self.search_status.clone()
                    }
                } else {
                    String::new()
                })))
                .child(cmd("取消", A::Cancel, cx))
                .child(
                    cmd(
                        if clear {
                            "清空收藏"
                        } else if search {
                            "搜索"
                        } else if self.panel == Panel::LaunchName {
                            "保存"
                        } else {
                            "创建"
                        },
                        if clear { A::Clear } else { A::Confirm },
                        cx,
                    )
                    .variant(ButtonVariant::Primary),
                ),
        )
        .into_any_element()
    }
}
