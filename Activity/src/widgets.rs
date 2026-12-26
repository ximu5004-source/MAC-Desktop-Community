use super::*;
use resident::Notice;
use windows::Win32::UI::{
    Shell::{QUNS_PRESENTATION_MODE, QUNS_RUNNING_D3D_FULL_SCREEN, SHQueryUserNotificationState},
    WindowsAndMessaging::{
        GWL_EXSTYLE, GetWindowLongPtrW, HWND_NOTOPMOST, HWND_TOPMOST, IsIconic, IsWindowVisible,
        SW_HIDE, SW_RESTORE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        SetWindowPos, ShowWindowAsync, WS_EX_TOPMOST,
    },
};
fn set_top(w: &Window, on: bool) {
    if let Some(hwnd) = ui::hwnd(w) {
        let old = unsafe { GetWindowLongPtrW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOPMOST.0 != 0;
        if old != on {
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    Some(if on { HWND_TOPMOST } else { HWND_NOTOPMOST }),
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOSIZE | SWP_NOMOVE,
                )
            };
        }
    }
}
fn show_no_focus(w: &Window, value: bool) {
    if let Some(hwnd) = ui::hwnd(w)
        && unsafe { IsWindowVisible(hwnd) }.as_bool() != value
    {
        let _ = unsafe { ShowWindowAsync(hwnd, if value { SW_SHOWNOACTIVATE } else { SW_HIDE }) };
    }
}
fn fullscreen() -> bool {
    matches!(
        unsafe { SHQueryUserNotificationState() },
        Ok(QUNS_RUNNING_D3D_FULL_SCREEN | QUNS_PRESENTATION_MODE)
    )
}
pub(super) struct Meter {
    shell: ui::Surface,
    owner: WindowHandle<Monitor>,
    metric: Metric,
    hud: bool,
    hidden: bool,
    palette: Palette,
    frame: Arc<Snapshot>,
    timeline: Timeline,
}
impl Meter {
    fn open(
        hud: bool,
        owner: WindowHandle<Monitor>,
        monitor: &Monitor,
        cx: &mut Cx,
    ) -> Option<WindowHandle<Meter>> {
        let dims = if hud { (263., 244.) } else { (240., 114.) };
        let name = if hud {
            "资源面板"
        } else {
            "性能悬浮窗"
        };
        let mut opts = ui::options(name, dims, dims, cx);
        opts.kind = WindowKind::Floating;
        opts.focus = false;
        opts.is_resizable = false;
        opts.is_minimizable = false;
        let hidden = fullscreen();
        opts.show = !hidden;
        if let Some(screen) = cx.primary_display() {
            let rect = screen.bounds();
            let start = point(
                rect.right() - px(dims.0 + 26.),
                rect.top() + px(if hud { 196. } else { 67. }),
            );
            opts.window_bounds = Some(WindowBounds::Windowed(Bounds::new(
                start,
                size(px(dims.0), px(dims.1)),
            )));
        }
        let mut meter = Meter {
            shell: Default::default(),
            owner,
            metric: monitor.prefs.meter,
            hud,
            hidden,
            palette: monitor.palette,
            frame: monitor.data.latest.clone(),
            timeline: Default::default(),
        };
        meter.timeline.live = monitor.data.timeline.live.clone();
        cx.open_window(opts, move |w, cx| {
            set_top(w, true);
            w.on_window_should_close(cx, move |_, cx| {
                owner_change(owner, hud, false, cx);
                true
            });
            cx.new(|_| meter)
        })
        .ok()
    }
}
fn owner_change(owner: WindowHandle<Monitor>, hud: bool, show: bool, cx: &mut App) {
    cx.defer(move |cx| {
        let _ = owner.update(cx, move |s, w, cx| {
            if show {
                s.show(w, cx);
                s.data.metric = s.prefs.meter;
                s.go(Page::Performance, w, cx)
            } else {
                if hud {
                    s.hud = None;
                    s.prefs.hud = false
                } else {
                    s.meter = None;
                    s.prefs.floating = false
                }
                s.changed(cx)
            }
        });
    })
}
impl Render for Meter {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let hud = self.hud;
        let owner = self.owner;
        let frame = &self.frame;
        let color = chart::tone(self.metric);
        let title = if hud {
            "资源面板"
        } else {
            "性能悬浮窗"
        };
        let mut head = row().w_full().gap(px(6.)).h(px(25.)).flex_none();
        if hud {
            head = head.child(strong(title))
        } else {
            head = head
                .child(mark(chart::symbol(self.metric), 16., color))
                .child(strong(self.metric.label()))
                .child(strong(self.metric.describe(&frame.metrics)))
        }
        head = head
            .child(drag())
            .child(
                action("monitor", "打开活动监视器", Icon::External, false)
                    .size(px(22.))
                    .on_click(move |_, _, cx| owner_change(owner, hud, true, cx)),
            )
            .child(
                action("hide", "关闭", Icon::Close, false)
                    .size(px(22.))
                    .on_click(move |_, w, cx| {
                        owner_change(owner, hud, false, cx);
                        w.remove_window()
                    }),
            );
        let mut body = self
            .shell
            .frame(w, title, self.palette)
            .flex_col()
            .p(px(12.))
            .gap(px(7.))
            .child(head);
        if hud {
            for m in Metric::ALL {
                let color = chart::tone(m);
                body = body.child(
                    row()
                        .w_full()
                        .flex_1()
                        .gap(px(6.))
                        .child(mark(chart::symbol(m), 15., color))
                        .child(quiet(m.label()).w(px(36.)))
                        .child(
                            div()
                                .flex_1()
                                .h(px(23.))
                                .child(chart::Plot::recent(&self.timeline, m, 60).show(color)),
                        )
                        .child(
                            strong(m.describe(&frame.metrics))
                                .text_size(px(12.))
                                .w(px(82.))
                                .text_right(),
                        ),
                )
            }
        } else {
            let mut chart = chart::Plot::recent(&self.timeline, self.metric, 60);
            chart.grid = true;
            body = body.child(
                div()
                    .id("meter-graph")
                    .w_full()
                    .flex_1()
                    .cursor_pointer()
                    .child(chart.show(color))
                    .on_click(move |_, _, cx| owner_change(owner, hud, true, cx)),
            )
        }
        let _ = cx;
        body
    }
}
impl Monitor {
    pub(super) fn show(&mut self, w: &mut Window, cx: &mut Cx) {
        self.hidden = false;
        self.signal(Command::Background(false));
        if let Some(hwnd) = ui::hwnd(w) {
            unsafe {
                if !IsWindowVisible(hwnd).as_bool() || IsIconic(hwnd).as_bool() {
                    let _ = ShowWindowAsync(hwnd, SW_RESTORE);
                }
            }
        }
        ui::raise(w);
        self.focus.focus(w, cx);
        self.unfreeze(cx)
    }
    pub(super) fn hide(&mut self, w: &mut Window, cx: &mut Cx) {
        self.hidden = true;
        if matches!(self.panel, Some(Panel::Bind { .. })) {
            self.panel = None
        }
        self.grid.pressed = false;
        self.menu = None;
        self.ctrl_hold = false;
        show_no_focus(w, false);
        self.signal(Command::Background(true));
        cx.notify()
    }
    pub(super) fn prepare_close(&mut self, force: bool, w: &mut Window, cx: &mut Cx) -> bool {
        if self.working {
            self.toast("操作正在进行，请稍后再退出", true, cx);
            return false;
        }
        self.flush();
        if self.dirty && !self.no_save && !force {
            self.toast("设置未能写入。如要放弃更改，请使用退出命令。", true, cx);
            return false;
        }
        if !force && self.prefs.tray && self.prefs.resident {
            self.hide(w, cx);
            return false;
        }
        self.worker = None;
        self.platform = Default::default();
        for h in [self.meter.take(), self.hud.take()].into_iter().flatten() {
            let _ = h.update(cx, |_, w, _| w.remove_window());
        }
        true
    }
    pub(super) fn close(&mut self, force: bool, w: &mut Window, cx: &mut Cx) {
        if self.prepare_close(force, w, cx) {
            w.remove_window()
        }
    }
    pub(super) fn update_meters(&mut self, cx: &mut Cx) {
        if self.meter.is_none() && self.hud.is_none() {
            return;
        }
        let hidden = fullscreen();
        for h in [self.meter, self.hud].into_iter().flatten() {
            let _ = h.update(cx, |m, w, cx| {
                if m.hidden != hidden {
                    show_no_focus(w, !hidden);
                    m.hidden = hidden
                }
                if !hidden {
                    m.palette = self.palette;
                    m.frame = self.data.latest.clone();
                    m.metric = self.prefs.meter;
                    let points = &self.data.timeline.live;
                    m.timeline.live = points
                        .iter()
                        .skip(points.len().saturating_sub(65))
                        .cloned()
                        .collect();
                    cx.notify()
                }
            });
        }
    }
    fn notice(&mut self, n: Notice, w: &mut Window, cx: &mut Cx) {
        match n {
            Notice::Show => self.show(w, cx),
            Notice::Toggle => {
                if w.is_window_active() && !self.hidden {
                    self.hide(w, cx)
                } else {
                    self.show(w, cx)
                }
            }
            Notice::Quit => self.close(true, w, cx),
            Notice::Meter => {
                self.prefs.floating = !self.prefs.floating;
                self.settings_refresh(w, cx)
            }
            Notice::HotkeyError(chord) => {
                if self.prefs.chord != chord || !self.prefs.hotkey {
                    return;
                }
                self.prefs.hotkey = false;
                self.settings_refresh(w, cx);
                self.toast("系统快捷键已被占用，未拦截任何按键", true, cx)
            }
            Notice::TrayError | Notice::Unavailable => {
                self.prefs.tray = false;
                self.prefs.resident = false;
                if matches!(n, Notice::Unavailable) {
                    self.prefs.hotkey = false
                }
                self.show(w, cx);
                self.settings_refresh(w, cx);
                self.toast("状态图标不可用，已保留主窗口", true, cx)
            }
        }
    }
    pub(super) fn overlays(&mut self, w: &mut Window, cx: &mut Cx) {
        set_top(w, self.prefs.sticky);
        match self.platform.set(
            self.prefs.tray,
            self.prefs.hotkey.then_some(self.prefs.chord),
            self.prefs.meter,
        ) {
            Ok(Some(notices)) => cx
                .spawn_in(w, async move |weak, cx| {
                    while let Ok(n) = notices.recv().await {
                        if weak.update_in(cx, |s, w, cx| s.notice(n, w, cx)).is_err() {
                            break;
                        }
                    }
                })
                .detach(),
            Err(e) => {
                self.prefs.resident = false;
                self.prefs.tray = false;
                self.prefs.hotkey = false;
                if self.hidden {
                    self.show(w, cx)
                }
                self.error(e, cx)
            }
            _ => (),
        }
        let Some(owner) = w.window_handle().downcast::<Monitor>() else {
            return;
        };
        for hud in [false, true] {
            let (wanted, active) = if hud {
                (self.prefs.hud, self.hud)
            } else {
                (self.prefs.floating, self.meter)
            };
            if wanted && active.is_none() {
                let h = Meter::open(hud, owner, self, cx);
                if hud {
                    self.hud = h;
                    self.prefs.hud = h.is_some()
                } else {
                    self.meter = h;
                    self.prefs.floating = h.is_some()
                }
                if h.is_none() {
                    self.toast("无法打开资源悬浮窗", true, cx)
                }
            } else if !wanted && let Some(handle) = active {
                let _ = handle.update(cx, |_, w, _| w.remove_window());
                if hud {
                    self.hud = None
                } else {
                    self.meter = None
                }
            }
        }
        self.update_meters(cx)
    }
}
