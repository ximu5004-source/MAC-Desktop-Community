use super::*;
use Setting::*;
mod channel;
#[cfg(test)]
pub(crate) mod dispatch_test;
#[cfg(test)]
pub(crate) mod glass_test;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum GlassTarget {
    Panels,
    Dock,
}

impl GlassTarget {
    fn value(self, layout: &Layout) -> u8 {
        match self {
            Self::Panels => glass::tint(layout.glass_tint),
            Self::Dock => glass::dock_tint(layout.dock_tint),
        }
    }
    fn apply(self, d: &mut Desktop, value: Option<u8>, cx: &mut Context<Desktop>) {
        match self {
            Self::Panels => {
                d.layout.glass_tint = value;
                glass::set_tint(value);
                if d.panel != Panel::Home {
                    cx.emit(crate::Redraw::Overlay);
                }
            }
            Self::Dock => {
                d.layout.dock_tint = value;
                // Refresh both monitors without invalidating other surfaces.
                cx.emit(crate::Redraw::Dock(None));
            }
        }
        if d.preview {
            cx.notify();
        }
    }
}

enum Track {
    Standard,
    Disabled,
    Capsule,
    Quick(Rc<Cell<channel::Motion>>),
}

const CACHED: [Setting; 11] = [
    Mouse,
    Wheel,
    Double,
    Speed,
    Delay,
    ScreenOff,
    Sleep,
    Hibernate,
    BatteryScreenOff,
    BatterySleep,
    BatteryHibernate,
];

#[derive(Default)]
struct Slot {
    position: Rc<Cell<Option<f32>>>,
    cached: Option<u32>,
    pending: Option<u32>,
    revision: u64,
}

impl Slot {
    fn display(&self, setting: Setting, current: Option<u32>) -> Option<u32> {
        self.position
            .get()
            .map(|x| setting.slider_value(x))
            .or(self.pending)
            .or(current)
    }

    // One writer per control. A newer target replaces all intermediate positions.
    fn request(&mut self, value: u32, current: Option<u32>) -> bool {
        if self.pending.or(current) == Some(value) {
            return false;
        }
        self.revision = self.revision.wrapping_add(1);
        self.pending.replace(value).is_none()
    }

    fn complete(&mut self, sent: u32, applied: Option<u32>) -> Option<u32> {
        self.revision = self.revision.wrapping_add(1);
        if self.pending == Some(sent) || self.pending == applied {
            self.pending = None;
        }
        self.pending
    }

    fn accept_read(&mut self, revision: u64, value: Option<u32>) {
        if self.revision == revision && self.pending.is_none() && self.position.get().is_none() {
            self.cached = value;
        }
    }
}

#[derive(Default)]
pub struct SliderStates {
    slots: [Slot; Brightness as usize + 1],
    magnification: Rc<Cell<Option<f32>>>,
    glass_tint: Rc<Cell<Option<f32>>>,
    dock_tint: Rc<Cell<Option<f32>>>,
    wheel: Option<i32>,
    quick: [Rc<Cell<channel::Motion>>; 2],
    brightness: HashMap<display::Device, Slot>,
}

fn magnification_at(position: f32) -> u32 {
    110 + (90. * position.clamp(0., 1.)).round() as u32
}

impl SliderStates {
    fn slot(&self, s: Setting) -> &Slot {
        &self.slots[s as usize]
    }
    fn slot_mut(&mut self, s: Setting) -> &mut Slot {
        &mut self.slots[s as usize]
    }
    pub(super) fn revision(&self, s: Setting) -> u64 {
        self.slot(s).revision
    }
    pub(super) fn accepts(&self, s: Setting, revision: u64) -> bool {
        let slot = self.slot(s);
        slot.revision == revision && slot.position.get().is_none() && slot.pending.is_none()
    }
    fn bound(&self, s: Setting, device: Option<display::Device>) -> &Slot {
        if s == Brightness
            && let Some(device) = device
            && let Some(slot) = self.brightness.get(&device)
        {
            return slot;
        }
        self.slot(s)
    }
    fn bound_mut(&mut self, s: Setting, device: Option<display::Device>) -> &mut Slot {
        if s == Brightness
            && let Some(device) = device
        {
            return self.brightness.entry(device).or_default();
        }
        self.slot_mut(s)
    }
    pub(super) fn display_revision(&mut self, device: display::Device) -> u64 {
        self.brightness.entry(device).or_default().revision
    }
    pub(super) fn accept_display(
        &mut self,
        device: display::Device,
        revision: u64,
        value: Option<u32>,
    ) {
        self.brightness
            .entry(device)
            .or_default()
            .accept_read(revision, value);
    }
    pub(super) fn reset_brightness(&mut self) {
        self.brightness.clear();
    }
    pub fn active(&self) -> bool {
        self.magnification.get().is_some()
            || self.glass_tint.get().is_some()
            || self.dock_tint.get().is_some()
            || self
                .brightness
                .values()
                .any(|slot| slot.position.get().is_some())
            || self.slots.iter().any(|slot| slot.position.get().is_some())
    }
    pub fn reset(&self) {
        self.magnification.set(None);
        self.glass_tint.set(None);
        self.dock_tint.set(None);
        for state in &self.quick {
            state.set(Default::default());
        }
        for slot in self.slots.iter().chain(self.brightness.values()) {
            slot.position.set(None);
        }
    }
}

fn live(s: Setting) -> bool {
    matches!(s, Volume | Microphone | Brightness)
}

impl Desktop {
    pub(crate) fn dock_magnification(&self) -> u32 {
        self.layout
            .dock_magnification
            .unwrap_or(self.original.magnify)
            .clamp(110, 200)
    }

    /// An oversized hit target surrounds the narrow visible channel.
    pub(super) fn quick_channel(&self, s: Setting, n: u32, cx: &Context<Self>) -> Div {
        let binding = self.display_binding(readouts::Scope::Quick);
        let position = self
            .dragging_slider
            .bound(s, binding.map(|b| b.device))
            .position
            .clone();
        let fraction = position
            .get()
            .unwrap_or_else(|| s.slider_position(n))
            .clamp(0., 1.);
        let weak = cx.weak_entity();
        let adjust = move |x: f32, _: bool, cx: &mut App| {
            let _ = weak.update(cx, |d, cx| {
                d.write_bound_slider(s, s.slider_value(x), binding, cx)
            });
        };
        let motion = self.dragging_slider.quick[usize::from(s == Volume)].clone();
        div().relative().h(px(28.)).flex_1().min_w_0().child(
            div()
                .id(("quick-track", s as usize))
                .size_full()
                .on_hover(cx.listener(|_, _, w, _| w.refresh()))
                .child(track(fraction, position, adjust, Track::Quick(motion)).size_full()),
        )
    }
    pub(super) fn glass_tint_slider(&self, target: GlassTarget, cx: &Context<Self>) -> Div {
        let (title, reset, position) = match target {
            GlassTarget::Panels => (
                "面板不透明度",
                "reset-glass",
                self.dragging_slider.glass_tint.clone(),
            ),
            GlassTarget::Dock => (
                "Dock 不透明度",
                "reset-dock-tint",
                self.dragging_slider.dock_tint.clone(),
            ),
        };
        if glass::forced_solid() {
            return row(title, sub("已跟随 Windows 使用不透明背景"));
        }
        let value = target.value(&self.layout);
        let fraction = position.get().unwrap_or(value as f32 / 100.);
        let weak = cx.weak_entity();
        let adjust = move |x: f32, end: bool, cx: &mut App| {
            let _ = weak.update(cx, |d, cx| {
                let value = (x.clamp(0., 1.) * 100.).round() as u8;
                if target.value(&d.layout) != value {
                    target.apply(d, Some(value), cx);
                }
                if end {
                    d.save();
                    if target == GlassTarget::Panels {
                        cx.refresh_windows();
                    }
                }
            });
        };
        let rail = div().flex().items_center().gap(px(8.)).child(
            track(fraction, position, adjust, Track::Standard)
                .w(px(176.))
                .h(px(28.)),
        );
        #[cfg(test)]
        let rail = rail.on_children_prepainted(move |children, _, _| {
            let bounds = children.first().copied();
            match target {
                GlassTarget::Panels => {
                    GLASS_RAIL.set(bounds);
                    GLASS_TINT_RESET.set(children.last().map(|b| b.center()));
                }
                GlassTarget::Dock => {
                    DOCK_RAIL.set(bounds);
                    DOCK_TINT_RESET.set(children.last().map(|b| b.center()));
                }
            }
        });
        row(
            title,
            rail.child(
                div()
                    .w(px(52.))
                    .text_right()
                    .text_size(px(13.))
                    .text_color(theme::text_muted())
                    .child(format!("{value}%")),
            )
            .child(
                div()
                    .id(reset)
                    .rounded_full()
                    .px(px(8.))
                    .py(px(3.))
                    .text_size(px(12.))
                    .text_color(theme::signal())
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::wash()))
                    .child("还原")
                    .on_click(cx.listener(move |d, _, _, cx| {
                        target.apply(d, None, cx);
                        d.save();
                        if target == GlassTarget::Panels {
                            cx.refresh_windows();
                        }
                        cx.notify();
                    })),
            ),
        )
    }
    pub(super) fn magnification_slider(&self, cx: &Context<Self>) -> Div {
        let position = self.dragging_slider.magnification.clone();
        let fraction = position
            .get()
            .unwrap_or_else(|| (self.dock_magnification() - 110) as f32 / 90.);
        let value = magnification_at(fraction);
        let ratio = value as f32 / 100.;
        let weak = cx.weak_entity();
        let adjust = move |x: f32, end: bool, cx: &mut App| {
            if end {
                let _ = weak.update(cx, |d, cx| {
                    d.layout.dock_magnification = Some(magnification_at(x));
                    d.save();
                    cx.emit(crate::Redraw::Dock(None));
                });
            }
        };
        row(
            "放大倍率",
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(
                    div()
                        .w(px(36.))
                        .h(px(34.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(picture(SystemIcon::Finder.image(), 16. * ratio)),
                )
                .child(track(fraction, position, adjust, Track::Standard).w(px(176.)))
                .child(
                    div()
                        .w(px(76.))
                        .text_right()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(format!("{ratio:.2}×")),
                ),
        )
    }

    pub(crate) fn refresh_slider_values(&mut self, cx: &mut Context<Self>) {
        self.hardware.slider_generation = self.hardware.slider_generation.wrapping_add(1);
        let generation = self.hardware.slider_generation;
        let revisions = CACHED.map(|s| self.dragging_slider.slot(s).revision);
        cx.spawn(async move |weak, cx| {
            let values = cx
                .background_spawn(async { CACHED.map(|s| s.access(None).ok()) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if generation != d.hardware.slider_generation {
                    return;
                }
                for ((s, rev), value) in CACHED.into_iter().zip(revisions).zip(values) {
                    d.dragging_slider.slot_mut(s).accept_read(rev, value);
                }
                cx.emit(crate::Redraw::Settings);
            });
        })
        .detach();
    }

    fn slider_current(&self, s: Setting, device: Option<display::Device>) -> Option<u32> {
        match s {
            Volume => self.hardware.audio.map(|a| a.0),
            Microphone => self.hardware.mic.map(|a| a.0),
            _ => self.dragging_slider.bound(s, device).cached,
        }
    }

    pub(super) fn slider_display(&self, s: Setting) -> Option<u32> {
        self.slider_for(s, readouts::Scope::Settings)
    }
    pub(super) fn slider_for(&self, s: Setting, scope: readouts::Scope) -> Option<u32> {
        let device = if s == Brightness {
            Some(self.display_binding(scope)?.device)
        } else {
            None
        };
        self.dragging_slider
            .bound(s, device)
            .display(s, self.slider_current(s, device))
    }

    /// Accumulate wheel steps during a Core Audio read. The first step is
    /// relative to the live endpoint, even after an external volume change.
    pub(crate) fn scroll_volume(&mut self, delta: i32, cx: &mut Context<Self>) {
        let slot = self.dragging_slider.slot(Volume);
        if slot.position.get().is_some() {
            return;
        }
        if let Some(target) = slot.pending {
            self.write_slider(Volume, target.saturating_add_signed(delta).min(100), cx);
            self.refresh_device_views(cx);
            return;
        }
        let revision = slot.revision;
        if let Some(steps) = &mut self.dragging_slider.wheel {
            *steps = steps.saturating_add(delta).clamp(-100, 100);
            return;
        }
        self.dragging_slider.wheel = Some(delta);
        cx.spawn(async move |weak, cx| {
            let observed = cx
                .background_spawn(async {
                    settings_data::com(|| {
                        system::audio(false, None, None).map_err(|e| e.to_string())
                    })
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                let steps = d.dragging_slider.wheel.take().unwrap_or(0);
                if !d.dragging_slider.accepts(Volume, revision) {
                    return;
                }
                if let Ok(state) = observed {
                    if d.hardware.audio.map(|value| value.1) != Some(state.1) {
                        cx.emit(crate::Redraw::Menu);
                    }
                    d.hardware.audio = Some(state);
                    d.write_slider(Volume, state.0.saturating_add_signed(steps).min(100), cx);
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }
    fn write_slider(&mut self, s: Setting, value: u32, cx: &mut Context<Self>) {
        self.write_bound_slider(s, value, None, cx);
    }
    fn write_bound_slider(
        &mut self,
        s: Setting,
        value: u32,
        binding: Option<readouts::Binding>,
        cx: &mut Context<Self>,
    ) {
        if s == Brightness && !binding.is_some_and(|b| b.current(self)) {
            return;
        }
        let device = binding.map(|b| b.device);
        let current = self.slider_current(s, device);
        if !self
            .dragging_slider
            .bound_mut(s, device)
            .request(value, current)
        {
            return;
        }
        let epoch = self.brightness_epoch;
        cx.spawn(async move |weak, cx| {
            let mut target = value;
            loop {
                let start = Instant::now();
                let result = cx
                    .background_spawn(async move {
                        if s == Brightness {
                            return system::brightness(device, Some(target))
                                .map_err(|e| e.to_string());
                        }
                        settings_data::com(|| s.access(Some(target)).map_err(|e| e.to_string()))
                    })
                    .await;
                if live(s) {
                    let interval = Duration::from_millis(if s == Brightness { 75 } else { 24 });
                    let wait = interval.saturating_sub(start.elapsed());
                    if !wait.is_zero() {
                        cx.background_executor().timer(wait).await;
                    }
                }
                let next = weak
                    .update(cx, |d, cx| {
                        if s == Brightness && epoch != d.brightness_epoch {
                            return None;
                        }
                        let slot = d.dragging_slider.bound_mut(s, device);
                        let next = slot.complete(target, result.as_ref().ok().copied());
                        match result {
                            Ok(level) => match s {
                                Volume => {
                                    if let Some(audio) = &mut d.hardware.audio {
                                        audio.0 = level;
                                    }
                                }
                                Microphone => {
                                    if let Some(mic) = &mut d.hardware.mic {
                                        mic.0 = level;
                                    }
                                }
                                _ => slot.cached = Some(level),
                            },
                            Err(error) if next.is_none() => d.report(error),
                            Err(_) => {}
                        }
                        if next.is_none()
                            && d.dragging_slider.bound(s, device).position.get().is_none()
                        {
                            d.refresh_device_views(cx);
                            if d.status.is_some() {
                                cx.emit(crate::Redraw::Overlay);
                            }
                        }
                        next
                    })
                    .ok()
                    .flatten();
                let Some(latest) = next else { break };
                target = latest;
            }
        })
        .detach();
    }
    pub(super) fn slider(&self, title: &'static str, s: Setting, cx: &Context<Self>) -> AnyElement {
        self.slider_row(title, s, false, cx)
    }
    pub(super) fn control_slider(
        &self,
        title: &'static str,
        s: Setting,
        cx: &Context<Self>,
    ) -> AnyElement {
        self.slider_row(title, s, true, cx)
    }
    fn slider_row(
        &self,
        title: &'static str,
        s: Setting,
        capsule: bool,
        cx: &Context<Self>,
    ) -> AnyElement {
        let Some(n) = self.slider_display(s) else {
            if capsule {
                return row(title, sub("不可用")).into_any_element();
            }
            return unavailable(
                title,
                match s {
                    Volume | Microphone => "ms-settings:sound",
                    Brightness => "ms-settings:display",
                    Wheel | Mouse | Double => "main.cpl",
                    Speed | Delay => "ms-settings:typing",
                    _ => "ms-settings:powersleep",
                },
                cx,
            );
        };
        let caption = match s {
            Volume | Microphone | Brightness => format!("{n}%"),
            Double => format!("{n} 毫秒"),
            Sleep | ScreenOff | Hibernate | BatteryScreenOff | BatterySleep | BatteryHibernate
                if n == 0 =>
            {
                "从不".into()
            }
            Sleep | ScreenOff | Hibernate | BatteryScreenOff | BatterySleep | BatteryHibernate => {
                format!("{n} 分钟")
            }
            Wheel if n == u32::MAX => "整页".into(),
            _ => n.to_string(),
        };
        let weak = cx.weak_entity();
        let binding = self.display_binding(readouts::Scope::Settings);
        let position = self
            .dragging_slider
            .bound(s, binding.map(|b| b.device))
            .position
            .clone();
        let fraction = position.get().unwrap_or_else(|| s.slider_position(n));
        let adjust = move |x: f32, end: bool, cx: &mut App| {
            if end || live(s) {
                let _ = weak.update(cx, |d, cx| {
                    d.write_bound_slider(s, s.slider_value(x), binding, cx)
                });
            }
        };
        if capsule {
            let muted = match s {
                Microphone => self.hardware.mic.is_some_and(|v| v.1),
                Volume => self.hardware.audio.is_some_and(|v| v.1),
                _ => false,
            };
            let ink = if fraction >= 0.07 || !theme::is_dark() {
                rgb(0x505662)
            } else {
                rgb(0xf5f6fb)
            };
            let symbol = match s {
                Brightness => glyph(Icon::Sun, 18., ink).into_any_element(),
                Microphone => div()
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(16.))
                    .text_color(ink)
                    .child(if muted { "\u{ec54}" } else { "\u{e720}" })
                    .into_any_element(),
                _ => glyph(
                    if muted || n == 0 {
                        Icon::VolumeMuted
                    } else {
                        Icon::Volume
                    },
                    18.,
                    ink,
                )
                .into_any_element(),
            };
            let pressed = position.get().is_some();
            let channel = div()
                .w_full()
                .relative()
                .h(px(32.))
                .rounded_full()
                .overflow_hidden()
                .bg(if theme::is_dark() {
                    rgba(0x05091069)
                } else {
                    rgba(0x29384a42)
                })
                .child(
                    div()
                        .h_full()
                        .w(relative(fraction.clamp(0., 1.)))
                        .rounded_full()
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(rgb(0xffffff), 0.),
                            linear_color_stop(rgb(0xf1f3f6), 1.),
                        )),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(10.))
                        .top_0()
                        .bottom_0()
                        .w(px(18.))
                        .flex()
                        .justify_center()
                        .items_center()
                        .child(symbol),
                )
                .child(
                    div()
                        .absolute()
                        .inset_0()
                        .rounded_full()
                        .border_1()
                        .border_color(if pressed {
                            rgba(0xffffffcc)
                        } else {
                            rgba(0xffffff4a)
                        }),
                )
                .child(
                    track(fraction, position, adjust, Track::Capsule)
                        .absolute()
                        .inset_0()
                        .size_full(),
                );
            return div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.))
                .py(px(6.))
                .when(self.panel == Panel::Audio, |d| d.px(px(10.)).py(px(10.)))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .px(px(3.))
                        .text_size(px(13.))
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(title))
                        .child(sub(caption)),
                )
                .child(channel)
                .into_any_element();
        }
        row(
            title,
            div()
                .flex()
                .gap(px(8.))
                .items_center()
                .child(track(fraction, position, adjust, Track::Standard).w(px(176.)))
                .child(
                    div()
                        .w(px(76.))
                        .text_right()
                        .text_size(px(13.))
                        .text_color(theme::text_muted())
                        .child(caption),
                ),
        )
        .into_any_element()
    }
}
pub(super) fn level_track(
    value: u32,
    position: Rc<Cell<Option<f32>>>,
    busy: bool,
    submit: impl Fn(f32, bool, &mut App) + 'static,
) -> impl IntoElement {
    let fraction = position.get().unwrap_or(value as f32 / 100.);
    track(
        fraction,
        position,
        submit,
        if busy {
            Track::Disabled
        } else {
            Track::Standard
        },
    )
    .w(px(146.))
}
// Keep the continuous thumb position independent of the setting's discrete steps.
fn track(
    fraction: f32,
    position: Rc<Cell<Option<f32>>>,
    submit: impl Fn(f32, bool, &mut App) + 'static,
    style: Track,
) -> impl IntoElement + Styled {
    let interactive = !matches!(style, Track::Disabled);
    canvas(
        |bounds, w, _| w.insert_hitbox(bounds, HitboxBehavior::Normal),
        move |bounds, hitbox, w, _| {
            let center = bounds.origin.y + bounds.size.height / 2.;
            let inset = match style {
                Track::Standard | Track::Disabled => px(9.),
                Track::Capsule => px(0.),
                Track::Quick(_) => px(10.),
            };
            let left = bounds.origin.x + inset;
            let width = (bounds.size.width - inset * 2.).max(px(1.));
            if let Track::Quick(state) = &style {
                channel::draw(
                    w,
                    state,
                    point(left, center),
                    width,
                    fraction,
                    hitbox.is_hovered(w),
                    position.get().is_some(),
                );
            }
            if matches!(style, Track::Standard | Track::Disabled) {
                let x = left + width * fraction;
                for (length, color) in [
                    (width, theme::wash_strong()),
                    (width * fraction, theme::signal()),
                ] {
                    let bar = Bounds::new(point(left, center - px(2.)), size(length, px(4.)));
                    w.paint_quad(gpui::fill(bar, color).corner_radii(px(2.)));
                }
                let held = position.get().is_some();
                let circle =
                    |r: Pixels| Bounds::new(point(x - r, center - r), size(r * 2., r * 2.));
                let r = px(if held { 10. } else { 9. });
                w.paint_quad(
                    gpui::fill(circle(r), rgb(0xffffff))
                        .corner_radii(r)
                        .border_widths(px(1.))
                        .border_color(theme::line_strong()),
                );
            }

            if !interactive {
                return;
            }
            let at = move |x: Pixels| ((x - left) / width).clamp(0., 1.);
            let moving = position.clone();
            let releasing = position.clone();
            let change = Rc::new(move |x: f32, end: bool, w: &mut Window, cx: &mut App| {
                let new = (!end).then_some(x);
                if position.replace(new) != new {
                    submit(x, end, cx);
                    w.refresh();
                }
                cx.stop_propagation();
            });
            let begin = change.clone();
            w.on_mouse_event(move |e: &MouseDownEvent, phase, w, cx| {
                if phase == DispatchPhase::Bubble
                    && e.button == MouseButton::Left
                    && hitbox.is_hovered(w)
                {
                    begin(at(e.position.x), false, w, cx);
                }
            });
            let motion = change.clone();
            w.on_mouse_event(move |e: &MouseMoveEvent, phase, w, cx| {
                if phase == DispatchPhase::Capture
                    && let Some(last) = moving.get()
                {
                    if e.pressed_button == Some(MouseButton::Left) {
                        motion(at(e.position.x), false, w, cx);
                    } else {
                        motion(last, true, w, cx);
                    }
                }
            });
            w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                if phase == DispatchPhase::Capture
                    && e.button == MouseButton::Left
                    && releasing.get().is_some()
                {
                    change(at(e.position.x), true, w, cx);
                }
            });
        },
    )
    .h(theme::scaled_px(24.))
    .when(interactive, |v| v.cursor_pointer())
}

#[cfg(test)]
mod tests {
    use super::{CACHED, SliderStates, Slot, live};
    use crate::system::Setting::*;

    #[test]
    fn switching_outputs_never_reuses_a_pending_level_or_drag() {
        let mut controls = SliderStates::default();
        let primary = [1; 32];
        let other = [2; 32];
        controls.accept_display(primary, 0, Some(25));
        controls.accept_display(other, 0, Some(80));
        let a = controls.bound_mut(Brightness, Some(primary));
        assert!(a.request(90, a.cached));
        a.position.set(Some(0.75));
        controls.accept_display(primary, 0, Some(20));
        controls.accept_display(other, 0, Some(60));
        let b = controls.bound(Brightness, Some(other));
        assert_eq!(
            (b.cached, b.pending, b.position.get()),
            (Some(60), None, None)
        );
        let a = controls.bound(Brightness, Some(primary));
        assert_eq!(
            (a.cached, a.pending, a.position.get()),
            (Some(25), Some(90), Some(0.75))
        );
        assert!(controls.active());
        controls.reset();
        assert!(!controls.active());
        controls.reset_brightness();
        assert!(controls.brightness.is_empty());
    }

    #[test]
    fn dock_magnification_preserves_the_legacy_scale_and_drag_range() {
        let sliders = SliderStates::default();
        for n in 110..=200 {
            assert_eq!(super::magnification_at((n - 110) as f32 / 90.), n);
        }
        sliders.magnification.set(Some(0.5));
        assert!(sliders.active());
        sliders.reset();
        assert!(!sliders.active());
        let layout = crate::Layout {
            dock_magnification: Some(173),
            ..Default::default()
        };
        let mut restored: crate::Layout =
            serde_json::from_slice(&serde_json::to_vec(&layout).unwrap()).unwrap();
        restored.magnify = false;
        assert_eq!(restored.dock_magnification, Some(173));
        assert_eq!(
            serde_json::from_str::<crate::Layout>("{}")
                .unwrap()
                .dock_magnification,
            None
        );
    }

    #[test]
    fn each_slider_keeps_its_own_drag_state() {
        let sliders = SliderStates::default();
        for s in CACHED.into_iter().chain([Volume, Microphone, Brightness]) {
            let slot = sliders.slot(s);
            slot.position.set(Some(0.37));
            assert!(sliders.active());
            for other in CACHED.into_iter().chain([Volume, Microphone, Brightness]) {
                let expected = if s == other {
                    Some(other.slider_value(0.37))
                } else {
                    None
                };
                assert_eq!(sliders.slot(other).display(other, None), expected);
            }
            sliders.reset();
            assert!(!sliders.active());
        }
    }

    #[test]
    fn pointer_moves_continuously_between_keyboard_delay_steps() {
        let slot = Slot::default();
        for i in 0..=1000 {
            let at = i as f32 / 1000.;
            slot.position.set(Some(at));
            assert_eq!(slot.display(Delay, Some(1)), Some((at * 3.).round() as u32));
            assert_eq!(slot.position.get(), Some(at));
            assert_eq!(slot.pending, None);
        }
        assert!(CACHED.into_iter().all(|s| !live(s)));
        assert!([Volume, Microphone, Brightness].into_iter().all(live));
    }

    #[test]
    fn slow_hardware_gets_only_the_latest_queued_target() {
        let mut slot = Slot::default();
        assert!(!slot.request(50, Some(50)));
        assert!(slot.request(51, Some(50)));
        for v in (0..=100).cycle().take(10_000) {
            assert!(!slot.request(v, Some(50)));
            assert_eq!(slot.display(Volume, Some(50)), Some(v));
        }
        assert!(!slot.request(50, Some(50)));
        assert_eq!(slot.complete(51, Some(51)), Some(50));
        assert_eq!(slot.complete(50, Some(50)), None);
        assert_eq!(slot.display(Volume, Some(50)), Some(50));
    }

    #[test]
    fn late_reads_cannot_undo_a_drag_or_a_completed_write() {
        let mut slot = Slot::default();
        slot.accept_read(0, Some(10));
        slot.position.set(Some(0.9));
        slot.accept_read(0, Some(5));
        assert_eq!(slot.cached, Some(10));
        slot.position.set(None);
        assert!(slot.request(18, slot.cached));
        let old_revision = slot.revision;
        slot.accept_read(old_revision, Some(10));
        assert_eq!(slot.display(Mouse, slot.cached), Some(18));
        assert_eq!(slot.complete(18, Some(18)), None);
        slot.cached = Some(18);
        slot.accept_read(old_revision, Some(10));
        assert_eq!(slot.cached, Some(18));
        slot.accept_read(slot.revision, Some(12));
        assert_eq!(slot.cached, Some(12));
    }

    #[test]
    fn failed_writes_restore_the_last_known_value_and_allow_retry() {
        let mut slot = Slot::default();
        assert!(slot.request(60, Some(40)));
        assert!(!slot.request(80, Some(40)));
        assert_eq!(slot.complete(60, None), Some(80));
        assert_eq!(slot.complete(80, None), None);
        assert_eq!(slot.display(Brightness, Some(40)), Some(40));
        assert!(slot.request(80, Some(40)));
        assert_eq!(slot.complete(80, Some(80)), None);
    }
}
