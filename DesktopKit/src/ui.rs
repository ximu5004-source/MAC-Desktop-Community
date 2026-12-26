//! Window primitives shared by the two stand-alone tools. Transparent
//! sidebars use a single clipped compositor surface, never a screen capture.
use crate::{
    assets::Icon, backdrop::Sheet, chrome, profile::Palette, text_input::TextInput, theme as t,
};
use gpui::{prelude::*, *};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::Win32::{
    Foundation::HWND,
    UI::WindowsAndMessaging::{SW_RESTORE, ShowWindowAsync},
};

pub fn hwnd(w: &Window) -> Option<HWND> {
    let RawWindowHandle::Win32(h) = HasWindowHandle::window_handle(w).ok()?.as_raw() else {
        return None;
    };
    Some(HWND(h.hwnd.get() as _))
}
pub fn options(
    title: &'static str,
    preferred: (f32, f32),
    min: (f32, f32),
    cx: &App,
) -> WindowOptions {
    let mut size_px = size(px(preferred.0), px(preferred.1));
    if let Some(screen) = cx.primary_display() {
        let available = screen.bounds().size;
        size_px.width = size_px.width.min(available.width - px(60.)).max(px(min.0));
        size_px.height = size_px
            .height
            .min(available.height - px(105.))
            .max(px(min.1));
    }
    WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size_px, cx))),
        window_min_size: Some(size(px(min.0), px(min.1))),
        window_background: WindowBackgroundAppearance::Transparent,
        window_decorations: Some(chrome::DECORATIONS),
        titlebar: Some(TitlebarOptions {
            title: Some(title.into()),
            appears_transparent: true,
            ..Default::default()
        }),
        is_resizable: true,
        is_minimizable: true,
        is_movable: true,
        focus: true,
        ..Default::default()
    }
}
pub fn setup(cx: &mut App) {
    crate::text_input::bind_keys(cx);
    cx.on_window_closed(|cx, _| {
        if cx.windows().is_empty() {
            cx.quit()
        }
    })
    .detach();
}
#[derive(Default)]
pub struct Surface {
    corners: chrome::WindowCorners,
    sheet: Sheet,
    title: String,
}
impl Surface {
    pub fn frame(&mut self, w: &mut Window, title: &str, p: Palette) -> Div {
        p.apply();
        if self.title != title {
            self.title = title.into();
            w.set_window_title(title)
        }
        let flat = w.is_fullscreen() || w.is_maximized();
        let r = if flat {
            0.
        } else {
            (18. * w.scale_factor()).round() / w.scale_factor()
        };
        self.corners
            .sync(w, WindowBackgroundAppearance::Transparent, r);
        let glass = self.sheet.sync(w, r, p.glass);
        let color = if p.graphite {
            rgb(0x323335)
        } else {
            t::pick(0xf5f6fbff, 0x242630ff)
        };
        let alpha = if glass {
            (if p.dark { 0.46 } else { 0.50 }) + 0.0045 * p.tint as f32
        } else {
            1.
        };
        div()
            .relative()
            .flex()
            .size_full()
            .rounded(px(r))
            .overflow_hidden()
            .bg(Rgba { a: alpha, ..color })
            .text_color(t::text())
            .text_size(px(13.))
            .line_height(px(18.))
            .font_family("Segoe UI")
            .when(!flat, |d| {
                d.border_1().border_color(t::pick(0x00000016, 0xffffff2c))
            })
    }
}
pub fn paper() -> Rgba {
    t::pick(0xfcfcfdfd, 0x1c1d20fb)
}
pub fn inset() -> Rgba {
    t::pick(0xf0f0f4f8, 0x303135e8)
}
pub fn layer() -> Rgba {
    t::pick(0xfffffffb, 0x333438fc)
}
pub fn row() -> Div {
    div().flex().flex_row().items_center()
}
pub fn column() -> Div {
    div().flex().flex_col().min_h_0().min_w_0()
}
pub fn space() -> Div {
    div().flex_1().min_w_0().min_h_0()
}
pub fn drag() -> Div {
    space()
        .h_full()
        .window_control_area(WindowControlArea::Drag)
}
pub fn rule() -> Div {
    div().h(px(1.)).w_full().flex_none().bg(t::line())
}
pub fn separator() -> Div {
    div()
        .w(px(1.))
        .h(px(16.))
        .flex_none()
        .bg(t::line_strong())
        .mx(px(5.))
}
pub fn mark(icon: Icon, side: f32, color: Rgba) -> Svg {
    svg()
        .path(icon.path())
        .flex_none()
        .size(px(side))
        .text_color(color)
}
pub fn label(text: impl Into<SharedString>) -> Div {
    div().min_w_0().truncate().child(text.into())
}
pub fn quiet(text: impl Into<SharedString>) -> Div {
    label(text).text_size(px(12.)).text_color(t::text_muted())
}
pub fn heading(text: impl Into<SharedString>) -> Div {
    label(text)
        .text_size(px(15.))
        .font_weight(FontWeight::SEMIBOLD)
}
pub fn section(text: impl Into<SharedString>) -> Div {
    quiet(text)
        .text_size(px(11.))
        .font_weight(FontWeight::SEMIBOLD)
        .pt(px(12.))
        .pb(px(5.))
        .px(px(10.))
        .flex_none()
}
pub fn badge(text: impl Into<SharedString>) -> Div {
    row()
        .flex_none()
        .px(px(7.))
        .h(px(18.))
        .rounded_full()
        .bg(t::wash_strong())
        .text_size(px(11.))
        .text_color(t::text_muted())
        .child(text.into())
}
pub fn show_tip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    struct Hint(SharedString);
    impl Render for Hint {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            label(self.0.clone())
                .px(px(9.))
                .py(px(4.))
                .rounded(px(7.))
                .bg(layer())
                .shadow_sm()
                .border_1()
                .border_color(t::line())
                .text_size(px(12.))
                .text_color(t::text())
        }
    }
    let text = text.into();
    move |_, cx| cx.new(|_| Hint(text.clone())).into()
}
pub fn action(
    id: impl Into<ElementId>,
    tip: impl Into<SharedString>,
    sym: Icon,
    active: bool,
) -> Stateful<Div> {
    let tip = tip.into();
    row()
        .id(id)
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(tip.clone())
        .tooltip(show_tip(tip))
        .flex_none()
        .size(px(30.))
        .justify_center()
        .rounded(px(9.))
        .when(active, |d| d.bg(t::signal_wash()))
        .hover(move |d| {
            d.bg(if active {
                t::signal_wash()
            } else {
                t::wash_strong()
            })
        })
        .active(|d| d.bg(t::line_strong()))
        .cursor_pointer()
        .child(mark(sym, 17., if active { t::signal() } else { t::text() }))
}
pub fn nav(
    id: impl Into<ElementId>,
    icon: Icon,
    text: impl Into<SharedString>,
    active: bool,
) -> Stateful<Div> {
    let text = text.into();
    row()
        .id(id)
        .w_full()
        .flex_none()
        .min_w_0()
        .rounded(px(9.))
        .h(px(31.))
        .px(px(9.))
        .gap(px(8.))
        .role(Role::Button)
        .tab_stop(true)
        .aria_label(text.clone())
        .aria_selected(active)
        .cursor_pointer()
        .text_color(if active { t::on_signal() } else { t::text() })
        .when(active, |s| {
            s.bg(t::signal()).font_weight(FontWeight::MEDIUM)
        })
        .when(!active, |s| s.hover(|d| d.bg(t::wash_strong())))
        .child(mark(
            icon,
            16.,
            if active { t::on_signal() } else { t::signal() },
        ))
        .child(label(text).flex_1())
}
pub fn field(
    id: impl Into<ElementId>,
    text: &Entity<TextInput>,
    sym: Option<Icon>,
    w: &Window,
    cx: &App,
) -> Stateful<Div> {
    let focus = text.focus_handle(cx);
    let active = focus.is_focused(w);
    row()
        .id(id)
        .flex_none()
        .min_w_0()
        .h(px(31.))
        .px(px(9.))
        .gap(px(6.))
        .rounded(px(10.))
        .bg(if active { layer() } else { t::wash() })
        .border_1()
        .border_color(if active { t::signal() } else { t::line() })
        .when(active, |d| {
            d.shadow(vec![BoxShadow {
                inset: false,
                color: t::signal_wash().into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(2.),
            }])
        })
        .cursor_text()
        .on_mouse_down(MouseButton::Left, move |_, w, cx| w.focus(&focus, cx))
        .when_some(sym, |d, i| d.child(mark(i, 15., t::text_muted())))
        .child(
            row()
                .h_full()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .child(text.clone()),
        )
}
/// Raise a previously opened tool without changing a maximized window's size.
pub fn raise(w: &mut Window) {
    if let Some(h) = hwnd(w) {
        unsafe {
            if windows::Win32::UI::WindowsAndMessaging::IsIconic(h).as_bool() {
                let _ = ShowWindowAsync(h, SW_RESTORE);
            }
        }
    }
    w.activate_window();
}
pub fn zoom(w: &mut Window) {
    if w.is_maximized()
        && let Some(h) = hwnd(w)
    {
        unsafe {
            let _ = ShowWindowAsync(h, SW_RESTORE);
        }
    } else {
        w.zoom_window()
    }
}
pub fn lights(w: &Window, close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static) -> Div {
    let active = w.is_window_active();
    let mut buttons = row().group("traffic").flex_none().gap(px(3.));
    let close = std::rc::Rc::new(close);
    for (i, (name, col, glyph)) in [
        ("关闭", 0xff5f57, Icon::WinClose),
        ("最小化", 0xfebb2d, Icon::WinMin),
        ("缩放", 0x28c840, Icon::WinMax),
    ]
    .into_iter()
    .enumerate()
    {
        let close = close.clone();
        buttons = buttons.child(
            row()
                .id(("light", i))
                .role(Role::Button)
                .aria_label(name)
                .tab_stop(true)
                .justify_center()
                .size(px(17.))
                .cursor_pointer()
                .child(
                    row()
                        .size(px(12.))
                        .justify_center()
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0x00000015))
                        .bg(if active {
                            rgb(col)
                        } else {
                            t::pick(0xbbbcc2ff, 0x62646aff)
                        })
                        .text_color(rgba(0x00000000))
                        .group_hover("traffic", move |d| {
                            d.bg(rgb(col)).text_color(rgba(0x00000094))
                        })
                        .child(svg().path(glyph.path()).size(px(10.))),
                )
                .on_click(move |e, w, cx| match i {
                    0 => close(e, w, cx),
                    1 => w.minimize_window(),
                    _ => zoom(w),
                }),
        );
    }
    buttons
}
pub fn popover() -> Div {
    column()
        .p(px(6.))
        .rounded(px(14.))
        .border_1()
        .border_color(t::line_strong())
        .bg(layer())
        .shadow_lg()
        .text_color(t::text())
        .occlude()
}
pub fn cell(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    icon: Option<Icon>,
    selected: bool,
) -> Stateful<Div> {
    let text = text.into();
    row()
        .id(id)
        .h(px(29.))
        .flex_none()
        .w_full()
        .gap(px(9.))
        .px(px(9.))
        .rounded(px(8.))
        .role(Role::MenuItem)
        .aria_label(text.clone())
        .tab_stop(true)
        .cursor_pointer()
        .when(selected, |d| d.bg(t::signal_wash()))
        .hover(|d| d.bg(t::signal_wash()))
        .child(
            row()
                .w(px(16.))
                .flex_none()
                .justify_center()
                .when_some(icon, |d, v| d.child(mark(v, 15., t::text()))),
        )
        .child(label(text).flex_1())
}
pub fn empty(icon: Icon, title: impl Into<SharedString>, detail: impl Into<SharedString>) -> Div {
    column()
        .size_full()
        .items_center()
        .justify_center()
        .gap(px(7.))
        .px(px(10.))
        .child(mark(icon, 42., t::text_disabled()))
        .child(heading(title))
        .child(quiet(detail))
}
