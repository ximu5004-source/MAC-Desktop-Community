//! Lightweight controls for panels that are recreated on every render.
use crate::{assets::Icon, theme};
use gpui::{prelude::*, *};
use std::time::Instant;

type ButtonAction = Box<dyn Fn(&ClickEvent, &mut Window, &mut App)>;
type SwitchAction = Box<dyn Fn(bool, &mut Window, &mut App)>;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub enum ButtonVariant {
    #[default]
    Standard,
    Primary,
    Destructive,
}
#[derive(IntoElement)]
pub struct Button {
    id: ElementId,
    title: SharedString,
    icon: Option<Icon>,
    disabled: bool,
    variant: ButtonVariant,
    action: Option<ButtonAction>,
}
impl Button {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            title: label.into(),
            icon: None,
            disabled: false,
            variant: Default::default(),
            action: None,
        }
    }
    pub fn variant(mut self, v: ButtonVariant) -> Self {
        self.variant = v;
        self
    }
    pub fn disabled(mut self, v: bool) -> Self {
        self.disabled = v;
        self
    }
    pub fn icon(mut self, v: Icon) -> Self {
        self.icon = Some(v);
        self
    }
    pub fn on_click(mut self, f: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Box::new(f));
        self
    }
}
impl RenderOnce for Button {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let (bg, fg) = match self.variant {
            ButtonVariant::Standard => (theme::pick(0xffffffdd, 0xffffff12), theme::text()),
            ButtonVariant::Primary => (theme::signal(), theme::on_signal()),
            ButtonVariant::Destructive => (theme::danger(), rgb(0xffffff)),
        };
        div()
            .id(self.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .role(Role::Button)
            .aria_label(self.title.clone())
            .tab_stop(!self.disabled)
            .whitespace_nowrap()
            .text_size(px(12.))
            .h(px(27.))
            .px(px(11.))
            .gap(px(5.))
            .rounded_full()
            .border_1()
            .border_color(theme::line())
            .bg(bg)
            .text_color(fg)
            .when(self.disabled, |b| b.opacity(0.43))
            .when(!self.disabled, |b| {
                b.cursor_pointer()
                    .shadow_sm()
                    .hover(|s| s.border_color(theme::line_strong()))
                    .active(|s| s.opacity(0.7))
                    .focus_visible(|s| s.border_color(theme::signal()))
                    .when_some(self.action, |b, f| b.on_click(f))
            })
            .when_some(self.icon, |b, i| {
                b.child(svg().path(i.path()).size(px(14.)).text_color(fg))
            })
            .child(self.title)
    }
}
#[derive(IntoElement)]
pub struct Switch {
    id: ElementId,
    state: bool,
    title: SharedString,
    disabled: bool,
    keyboard: bool,
    action: Option<SwitchAction>,
}
impl Switch {
    pub fn new(id: impl Into<ElementId>, state: bool) -> Self {
        Self {
            id: id.into(),
            state,
            title: "".into(),
            disabled: false,
            keyboard: false,
            action: None,
        }
    }
    pub fn label(mut self, v: impl Into<SharedString>) -> Self {
        self.title = v.into();
        self
    }
    pub fn disabled(mut self, v: bool) -> Self {
        self.disabled = v;
        self
    }
    pub fn key_stop(mut self) -> Self {
        self.keyboard = true;
        self
    }
    pub fn on_toggle(mut self, f: impl Fn(bool, &mut Window, &mut App) + 'static) -> Self {
        self.action = Some(Box::new(f));
        self
    }
}
struct Slide {
    value: f32,
    last: Instant,
}
impl Slide {
    fn approach(&mut self, target: f32, now: Instant) -> f32 {
        let dt = now
            .saturating_duration_since(self.last)
            .as_secs_f32()
            .min(0.024);
        self.last = now;
        self.value = if !theme::motion_enabled() || (self.value - target).abs() < 0.007 {
            target
        } else {
            target + (self.value - target) * (-dt * 31.).exp()
        };
        self.value
    }
}
impl RenderOnce for Switch {
    fn render(self, w: &mut Window, cx: &mut App) -> impl IntoElement {
        let target = if self.state { 1. } else { 0. };
        let now = Instant::now();
        let slide = w.with_id("desktop-switch", |w| {
            w.use_keyed_state(self.id.clone(), cx, |_, _| Slide {
                value: target,
                last: now,
            })
        });
        let t = slide.update(cx, |slide, _| slide.approach(target, now));
        if t != target {
            w.request_animation_frame();
        }
        let track = blend(theme::pick(0xc3c5caff, 0x616268ff), theme::signal(), t);
        div()
            .id(self.id)
            .relative()
            .w(px(40.))
            .h(px(23.))
            .flex_none()
            .rounded_full()
            .role(Role::Switch)
            .aria_label(self.title)
            .aria_toggled(if self.state {
                Toggled::True
            } else {
                Toggled::False
            })
            .tab_stop(self.keyboard && !self.disabled)
            .bg(track)
            .border_1()
            .border_color(theme::line())
            .when(self.disabled, |b| b.opacity(0.45))
            .when(!self.disabled, |b| {
                b.cursor_pointer()
                    .active(|s| s.opacity(0.83))
                    .focus_visible(|s| s.border_color(theme::text()))
                    .when_some(self.action, |b, f| {
                        b.on_click(move |_, w, cx| {
                            cx.stop_propagation();
                            f(!self.state, w, cx)
                        })
                    })
            })
            .child(
                div()
                    .absolute()
                    .top(px(1.))
                    .left(px(1. + 17. * t))
                    .rounded_full()
                    .size(px(19.))
                    .bg(rgb(0xffffff))
                    .shadow_sm(),
            )
    }
}
pub fn blend(a: Rgba, b: Rgba, t: f32) -> Rgba {
    let mix = |u: f32, v: f32| u + (v - u) * t.clamp(0., 1.);
    Rgba {
        r: mix(a.r, b.r),
        g: mix(a.g, b.g),
        b: mix(a.b, b.b),
        a: mix(a.a, b.a),
    }
}
pub fn search_frame(focused: bool, typed: bool) -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .h(px(30.))
        .min_w_0()
        .px(px(9.))
        .rounded(px(10.))
        .bg(if focused || typed {
            theme::pick(0xffffffd0, 0x16171c82)
        } else {
            theme::wash()
        })
        .border_1()
        .border_color(if focused {
            theme::signal()
        } else {
            theme::line()
        })
        .text_color(theme::text())
}
