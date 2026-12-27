use super::*;

#[derive(Clone, Copy)]
struct Slide {
    from: f32,
    to: f32,
    start: Instant,
}
impl Slide {
    fn at(self, now: Instant) -> f32 {
        let t = now.saturating_duration_since(self.start).as_secs_f32() / 0.21;
        let k = motion::curve(t, 0.23, 0.86, 0.24, 1.);
        self.from + (self.to - self.from) * k
    }
    fn update(old: Option<Self>, open: bool, now: Instant) -> Self {
        let to = if open { 1. } else { 0. };
        match old {
            Some(s) if s.to == to => s,
            _ => Self {
                from: old.map_or(to, |s| s.at(now)),
                to,
                start: now,
            },
        }
    }
}

pub(super) fn sidebar_expansion(open: bool, w: &mut Window, cx: &App) -> f32 {
    let now = cx.background_executor().now();
    w.with_global_id("settings-sidebar-motion".into(), |id, w| {
        w.with_element_state(id, |previous, w| {
            let state = Slide::update(
                if crate::motion::reduced(cx) {
                    None
                } else {
                    previous
                },
                open,
                now,
            );
            let k = state.at(now);
            if k != state.to {
                w.on_next_frame(|w, _| w.refresh());
            }
            (k, state)
        })
    })
}

#[derive(Default)]
struct CategoryList {
    handle: ScrollHandle,
    drag: desktop_kit::scrollbar::ScrollbarDrag,
    previous: Option<(Option<usize>, usize, f32)>,
}

/// Keep the selected row fully visible while leaving wheel and thumb
/// positions alone until the selection, filter or viewport actually changes.
fn reveal(rows: &[f32], selected: usize, height: f32, start: f32) -> f32 {
    let Some(&top) = rows.get(selected) else {
        return 0.;
    };
    if top < start {
        top
    } else if top + 38. > start + height {
        let minimum = top + 38. - height;
        rows.iter().copied().find(|y| *y >= minimum).unwrap_or(top)
    } else {
        start
    }
}

pub(super) fn sidebar_scroll(
    rows: &[f32],
    selected: Option<usize>,
    height: f32,
    w: &mut Window,
) -> (ScrollHandle, desktop_kit::scrollbar::ScrollbarDrag) {
    w.with_global_id("settings-list".into(), |id, w| {
        w.with_element_state(id, |state: Option<CategoryList>, _| {
            let mut list = state.unwrap_or_default();
            let new = (selected, rows.len(), height);
            if list.previous.replace(new) != Some(new) {
                let start = -f32::from(list.handle.offset().y);
                let dest = selected.map_or(0., |i| reveal(rows, i, height, start));
                list.handle.set_offset(point(px(0.), px(-dest)));
            }
            ((list.handle.clone(), list.drag.clone()), list)
        })
    })
}

#[derive(Clone, Copy)]
struct PageTurn {
    page: usize,
    detail: Option<usize>,
    start: Instant,
    dx: f32,
    dy: f32,
}

impl PageTurn {
    fn at(self, now: Instant) -> (f32, f32, f32) {
        let t = (now.saturating_duration_since(self.start).as_secs_f32() / 0.24).min(1.);
        let remaining = 1. - motion::curve(t, 0.2, 0.78, 0.24, 1.);
        (
            self.dx * remaining,
            self.dy * remaining,
            1. - 0.48 * remaining,
        )
    }

    fn change(previous: Option<Self>, page: usize, detail: Option<usize>, now: Instant) -> Self {
        let (dx, dy) = match previous {
            Some(old) if old.page == page && old.detail == detail => return old,
            Some(old) if old.page == page && detail.is_none() => (-24., 0.),
            _ if detail.is_some() => (30., 0.),
            Some(old) if old.page > page => (0., -9.),
            _ => (0., 9.),
        };
        Self {
            page,
            detail,
            start: now,
            dx,
            dy,
        }
    }
}

/// Animate the pane alone. Its window, sidebar and title bar remain stationary.
pub(super) fn animate_pane(
    body: Div,
    page: usize,
    detail: Option<usize>,
    w: &mut Window,
    cx: &App,
) -> Div {
    if motion::reduced(cx) {
        return body;
    }
    let now = cx.background_executor().now();
    w.with_global_id("settings-content-motion".into(), |id, w| {
        w.with_element_state(id, |old, w| {
            let state = PageTurn::change(old, page, detail, now);
            let (dx, dy, alpha) = state.at(now);
            if alpha < 1. {
                w.on_next_frame(|w, _| w.refresh());
            }
            (body.left(px(dx)).top(px(dy)).opacity(alpha), state)
        })
    })
}

#[cfg(test)]
mod tests {
    use super::{Duration, Instant, PageTurn, Slide, reveal};
    #[test]
    fn visiting_deep_pages_keeps_the_selection_visible_and_aligns_the_first_row() {
        let rows = [0., 40., 80., 131., 171., 211., 251.];
        assert_eq!(reveal(&rows, 1, 135., 15.), 15.);
        assert_eq!(reveal(&rows, 6, 135., 0.), 171.);
        assert_eq!(reveal(&rows, 2, 135., 171.), 80.);
        assert_eq!(reveal(&[], 0, 135., 0.), 0.);
    }
    #[test]
    fn navigating_in_and_back_has_opposite_motion_and_stable_endpoints() {
        let t = Instant::now();
        let list = PageTurn::change(None, 2, None, t);
        let sub = PageTurn::change(Some(list), 2, Some(5), t);
        assert!(sub.at(t).0 > 0.);
        let later = t + Duration::from_millis(250);
        assert_eq!(
            PageTurn::change(Some(sub), 2, Some(5), later).at(later),
            (0., 0., 1.)
        );
        let back = PageTurn::change(Some(sub), 2, None, later);
        assert!(back.at(later).0 < 0.);
        let another = PageTurn::change(Some(back), 1, None, later);
        assert!(another.at(later).1 < 0.);
    }
    #[test]
    fn sidebar_reverses_without_a_jump_and_finishes_at_the_exact_width() {
        let t = Instant::now();
        let open = Slide::update(None, true, t);
        assert_eq!(open.at(t), 1.);
        let closing = Slide::update(Some(open), false, t);
        let mid = t + Duration::from_millis(55);
        let reopen = Slide::update(Some(closing), true, mid);
        assert!(reopen.at(mid) > 0. && reopen.at(mid) < 1.);
        assert_eq!(reopen.at(mid), closing.at(mid));
        assert_eq!(reopen.at(mid + Duration::from_millis(211)), 1.);
        assert_eq!(Slide::update(None, false, t).at(t), 0.);
    }
}

fn activate(w: &Window) {
    use windows::Win32::UI::WindowsAndMessaging::*;
    if let Some(h) = shell::hwnd(w) {
        unsafe {
            if IsIconic(h).as_bool() {
                let _ = ShowWindow(h, SW_RESTORE);
            } else if !IsWindowVisible(h).as_bool() {
                let _ = ShowWindow(h, SW_SHOW);
            }
        }
        if unsafe { GetForegroundWindow() } != h {
            w.activate_window();
        }
    }
}
pub fn minimize_if_front(active: isize, cx: &mut Context<Desktop>) -> bool {
    let Some(handle) = handle(cx) else {
        return false;
    };
    handle
        .update(cx, |_, w, _| {
            use windows::Win32::UI::WindowsAndMessaging::{IsIconic, IsWindowVisible};
            if let Some(h) = shell::hwnd(w)
                && h.0 as isize == active
                && unsafe { IsWindowVisible(h).as_bool() && !IsIconic(h).as_bool() }
            {
                w.minimize_window();
                return true;
            }
            false
        })
        .unwrap_or(false)
}
// GPUI's settings window belongs to the shell process but participates in
// ordinary maximize/restore, unlike the wallpaper, bar and popup surfaces.
thread_local! {
    static SETTINGS_HWND: std::cell::Cell<isize> = const { std::cell::Cell::new(0) };
}

pub(crate) fn is_settings_window(raw: isize) -> bool {
    raw != 0 && SETTINGS_HWND.get() == raw
}

fn needs_settings_frame(raw: isize) -> bool {
    use windows::Win32::{Foundation::HWND, UI::WindowsAndMessaging::IsIconic};
    raw == 0 || !unsafe { IsIconic(HWND(raw as _)).as_bool() }
}

pub struct SettingsWindow {
    desktop: Entity<Desktop>,
    corners: frame::WindowCorners,
    focus: FocusHandle,
}

pub fn handle(cx: &App) -> Option<WindowHandle<SettingsWindow>> {
    cx.windows()
        .into_iter()
        .find_map(|w| w.downcast::<SettingsWindow>())
}

impl Desktop {
    pub fn select_page(&mut self, page: Page, cx: &mut Context<Self>) {
        if self.page != page
            || self.details.pane.is_some()
            || !self.settings_input.read(cx).text().is_empty()
        {
            self.remember_settings(cx);
        }
        self.restore_page(page, cx)
    }
    pub(crate) fn restore_page(&mut self, page: Page, cx: &mut Context<Self>) {
        self.restore_search(page, String::new(), cx);
    }
    pub(crate) fn clear_settings_search(&mut self, cx: &mut Context<Self>) {
        self.settings_input
            .update(cx, |input, cx| input.set_text("", cx));
        self.dragging_slider.reset();
        self.cancel_settings_password();
        self.details.reset();
        self.browser.reset();
        self.settings_query_changed("", cx);
        cx.emit(Redraw::Settings);
    }
    pub(crate) fn restore_search(&mut self, page: Page, query: String, cx: &mut Context<Self>) {
        self.hardware.screen_plan = None;
        self.dragging_slider.reset();
        self.page = page;
        self.hardware.search_page = Page::search_page(&query);
        self.cancel_settings_password();
        self.details.reset();
        self.browser.reset();
        self.settings_input
            .update(cx, |input, cx| input.set_text(query, cx));
        if self.hardware.search_page.unwrap_or(page) == Page::Display && self.trial.is_none() {
            self.sync_monitor(cx);
        }
        self.refresh_devices(cx);
        cx.emit(Redraw::Settings);
    }

    pub fn present_settings(&mut self, cx: &mut Context<Self>) {
        let desktop = cx.entity();
        let target = native::cursor_screen(&self.monitors).map(|s| s.id());
        cx.defer(move |cx| {
            if let Some(h) = handle(cx) {
                let _ = h.update(cx, |_, w, _| activate(w));
                return;
            }
            let area = cx
                .displays()
                .into_iter()
                .find(|d| Some(d.id()) == target)
                .or_else(|| cx.primary_display())
                .map(|d| d.visible_bounds().size)
                .unwrap_or(size(px(1200.), px(850.)));
            let bounds = Bounds::centered(
                target,
                size(
                    (area.width - px(40.)).clamp(px(740.), px(1060.)),
                    (area.height - px(80.)).clamp(px(520.), px(816.)),
                ),
                cx,
            );
            let state = desktop.clone();
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: target,
                window_background: WindowBackgroundAppearance::Transparent,
                window_min_size: Some(size(px(740.), px(520.))),
                window_decorations: Some(desktop_kit::chrome::DECORATIONS),
                titlebar: Some(TitlebarOptions {
                    title: Some("MAC Desktop 设置".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                is_resizable: true,
                is_minimizable: true,
                is_movable: true,
                focus: true,
                ..Default::default()
            };
            let opened = cx.open_window(options, move |w, cx| {
                w.set_window_title("MAC Desktop 设置");
                cx.new(|cx| {
                    let raw = shell::hwnd(w).map_or(0, |h| h.0 as isize);
                    SETTINGS_HWND.set(raw);
                    cx.observe(&state, move |_, _, cx| {
                        if needs_settings_frame(raw) {
                            cx.notify();
                        }
                    })
                    .detach();
                    cx.subscribe(&state, move |_, _, change: &Redraw, cx| {
                        if *change == Redraw::Settings && needs_settings_frame(raw) {
                            cx.notify();
                        }
                    })
                    .detach();
                    cx.observe_window_activation(w, |this: &mut SettingsWindow, w, cx| {
                        if w.is_window_active() {
                            // Include any model changes accumulated while minimized.
                            cx.notify();
                        }
                        this.desktop.update(cx, |d, cx| {
                            if w.is_window_active()
                                && d.visible_settings_page(cx) == Some(Page::General)
                            {
                                d.refresh_login();
                                cx.emit(Redraw::Settings);
                            } else if w.is_window_active()
                                && matches!(
                                    d.visible_settings_page(cx),
                                    Some(Page::Input | Page::Power)
                                )
                            {
                                d.refresh_slider_values(cx);
                            }
                            if w.is_window_active() && d.shows_system_switches(cx) {
                                d.refresh_catalog(cx);
                            } else if !w.is_window_active() && d.panel == Panel::Home {
                                d.dragging_slider.reset();
                            }
                        });
                    })
                    .detach();
                    cx.on_release(move |this: &mut SettingsWindow, cx| {
                        if is_settings_window(raw) {
                            SETTINGS_HWND.set(0);
                        }
                        glass::clear(raw);
                        this.desktop.update(cx, |d, cx| {
                            d.dragging_slider.reset();
                            d.cancel_settings_password();
                            d.hardware.screen_plan = None;
                            d.details.reset();
                            if d.trial.is_some() {
                                d.end_trial(false, cx);
                            }
                            cx.notify();
                        });
                    })
                    .detach();
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    SettingsWindow {
                        focus,
                        desktop: state,
                        corners: Default::default(),
                    }
                })
            });
            match opened {
                Ok(h) => {
                    let _ = h.update(cx, |_, w, _| activate(w));
                    desktop.update(cx, |d, cx| {
                        d.select_page(d.page, cx);
                        // Settings is a client of this process, so no external
                        // task-created event will invalidate the monitor Docks.
                        cx.emit(Redraw::Dock(None));
                    });
                }
                Err(e) => {
                    crate::diagnostics::error("window.settings", "open_failed");
                    native::error(&format!("无法打开设置窗口\n{e}"));
                }
            }
        });
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static FRAMES: Cell<usize> = const { Cell::new(0) };
}

impl Render for SettingsWindow {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::diagnostics::View::Settings.record(true);
        #[cfg(test)]
        FRAMES.set(FRAMES.get() + 1);
        self.corners.sync(
            w,
            WindowBackgroundAppearance::Transparent,
            glass::window_radius(w),
        );
        glass::begin(w, None, cx);
        let t = motion::enter("settings-window-in", 165, w, cx);
        let reveal = motion::curve(t, 0.18, 0.82, 0.24, 1.);
        self.desktop.update(cx, |d, cx| {
            d.icons.drawing(Some(w.window_handle()));
            if !self.focus.is_focused(w)
                && !d.details.input_focused(w, cx)
                && !d.wifi_password_focused(w, cx)
                && (d.layout.sidebar_collapsed || !d.settings_input.focus_handle(cx).is_focused(w))
            {
                w.focus(&self.focus, cx);
            }
            let frame = div()
                .opacity(0.5 + reveal * 0.5)
                .track_focus(&self.focus)
                .size_full()
                .relative()
                .overflow_hidden()
                .font_family("Microsoft YaHei UI")
                .text_size(px(14.))
                .text_color(theme::text())
                .on_key_down(cx.listener(
                    |d, e: &KeyDownEvent, w, cx| match e.keystroke.key.as_str() {
                        "f" if e.keystroke.modifiers.control && d.details.can_filter(cx) => {
                            d.details.focus_filter(w, cx)
                        }
                        "k" if e.keystroke.modifiers.control => {
                            if d.layout.sidebar_collapsed {
                                d.layout.sidebar_collapsed = false;
                                d.save();
                                cx.notify();
                            }
                            w.focus(&d.settings_input.focus_handle(cx), cx)
                        }
                        "escape" if d.trial.is_some() => {
                            d.end_trial(false, cx);
                            cx.notify();
                        }
                        "w" if e.keystroke.modifiers.control => w.remove_window(),
                        "escape" if d.details.pane.is_some() => d.detail_back(cx),
                        "left" | "right" if e.keystroke.modifiers.alt => {
                            d.navigate_settings(e.keystroke.key == "right", cx)
                        }
                        "f5" => d.reload_settings(cx),
                        _ => {}
                    },
                ))
                .child(d.settings(w, cx));
            d.icons.drawing(None);
            d.feedback(frame, w.viewport_size().width.into(), true, cx)
                .child(glass::finish())
        })
    }
}
