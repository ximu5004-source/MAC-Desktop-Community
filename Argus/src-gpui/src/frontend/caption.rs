//! Window controls lead the title row. The pin stays at the trailing edge.
//!
//! Minimize, maximize and close are native caption areas
//! (`WindowControlArea`): Windows hit-tests them as its own buttons, so the
//! maximize button keeps its snap layouts flyout, and their clicks go
//! through the platform window rather than through GPUI. Keeping on top is
//! an ordinary control of the client area.
use super::*;
use gpui_kit::component::{ActiveTheme, GlobalState, Icon, IconName};

/// The 12 px lights are centred in adjoining 20 × 32 px native targets.
/// In the 52 px title row their centres are (26, 26), (46, 26) and (66, 26).
const BUTTON_WIDTH: f32 = 20.;
const BUTTON_HEIGHT: f32 = 32.;
const LIGHT_SIZE: f32 = 12.;
/// Base dialogs defer their draggable backdrops above the page. The window
/// controls must win against those hit boxes, but not a menu or tooltip.
const CAPTION_PRIORITY: usize = gpui_kit::base::POPUP_PRIORITY - 2;
/// The part of the row reserved before the title, including the leading inset.
pub(super) fn lights_width(height: Pixels) -> Pixels {
    (height - px(BUTTON_WIDTH)) / 2. + px(3. * BUTTON_WIDTH)
}

/// Separate strips keep blank space draggable without a native drag region
/// underneath the caption buttons. Overlapping regions would steal clicks.
fn drag_strip() -> Div {
    div()
        .flex_grow(1.)
        .window_control_area(WindowControlArea::Drag)
}
/// The preference that keeps the main window above other windows.
pub(super) const KEEP_ON_TOP: &str = "alwaysOnTop";
/// The keep-on-top button, and its test anchor.
pub(super) const KEEP_ON_TOP_BUTTON: &str = "caption-on-top";

impl Desktop {
    /// Whether the main window stays above other windows.
    pub(super) fn keeps_on_top(&self) -> bool {
        self.prefs.get(KEEP_ON_TOP, false)
    }

    /// Keeps the main window above other windows, or returns it to the
    /// normal level. Test instances keep their place at the bottom of the
    /// desktop: above every window, one would cover the desktop in use.
    pub(super) fn keep_on_top(&mut self, on: bool) {
        self.prefs.set(KEEP_ON_TOP, on);
        if !self.options.test {
            crate::platform::keep_on_top(&self.host, on);
        }
    }

    /// The title row: `content` drags the window, and so does the room
    /// under the caption buttons.
    pub(super) fn title_row(
        &self,
        content: impl IntoElement,
        height: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        div()
            .id("title-bar")
            .h(height)
            .flex_shrink_0()
            .flex()
            .flex_row()
            // A press here moves the window; it never starts a text
            // selection. A press on the caption arrives through the hit
            // test, and the move loop swallows its release, so a selection
            // started by it would follow the pointer afterwards.
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                GlobalState::suppress_text_selection(cx)
            })
            .child(deferred(self.traffic_lights(window, height)).with_priority(CAPTION_PRIORITY))
            .child(
                div()
                    .h_full()
                    .w_0()
                    .flex_grow(1.)
                    .min_w_0()
                    .window_control_area(WindowControlArea::Drag)
                    .child(content),
            )
            .child(
                div()
                    .h_full()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    // Keep the glyphs above the same dim that covers the page
                    // and the transparent space between the caption buttons.
                    .child(drag_strip().w_full())
                    .child(
                        div()
                            .flex()
                            .flex_shrink_0()
                            .h(px(BUTTON_HEIGHT))
                            .child(deferred(self.pin_button(cx)).with_priority(CAPTION_PRIORITY))
                            .child(drag_strip().w((height - px(BUTTON_HEIGHT)) / 2.).h_full()),
                    )
                    .child(drag_strip().w_full()),
            )
    }

    fn traffic_lights(&self, window: &Window, height: Pixels) -> Div {
        let light = |id: &'static str, area, glyph: IconName, color: u32| {
            div()
                .id(id)
                // Modal drags otherwise remain eligible behind this native target.
                .occlude()
                .window_control_area(area)
                .w(px(BUTTON_WIDTH))
                .h(px(BUTTON_HEIGHT))
                .flex_shrink_0()
                .flex()
                .items_center()
                .justify_center()
                .active(|s| s.opacity(0.65))
                .child(
                    div()
                        .size(px(LIGHT_SIZE))
                        .rounded_full()
                        .bg(rgb(color))
                        .border_1()
                        .border_color(hsla(0., 0., 0., 0.10))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            div()
                                .flex()
                                .opacity(0.)
                                .group_hover("window-lights", |s| s.opacity(1.))
                                .child(Icon::new(glyph).size(px(9.)).text_color(rgb(0x312620))),
                        ),
                )
        };
        let maximized = window.is_maximized();
        let lights = div()
            .group("window-lights")
            .h(px(BUTTON_HEIGHT))
            .flex_shrink_0()
            .flex()
            .child(light(
                "close",
                WindowControlArea::Close,
                IconName::WindowClose,
                0xff5f57,
            ))
            .child(light(
                "minimize",
                WindowControlArea::Min,
                IconName::WindowMinimize,
                0xfebc2e,
            ))
            .child(light(
                if maximized { "restore" } else { "maximize" },
                WindowControlArea::Max,
                if maximized {
                    IconName::WindowRestore
                } else {
                    IconName::WindowMaximize
                },
                0x28c840,
            ));
        div()
            .w(lights_width(height))
            .h(height)
            .flex_shrink_0()
            .flex()
            .child(drag_strip().h_full())
            .child(
                div()
                    .flex()
                    .flex_col()
                    .h_full()
                    .w(px(3. * BUTTON_WIDTH))
                    .flex_shrink_0()
                    .child(drag_strip().w_full())
                    .child(lights)
                    .child(drag_strip().w_full()),
            )
    }

    fn pin_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme();
        let ink = theme.foreground;
        let plain = (
            theme.secondary_hover,
            theme.secondary_active,
            theme.secondary_foreground,
        );
        let button = move |id: &'static str, (hover, press, hover_ink): (Hsla, Hsla, Hsla)| {
            div()
                .id(id)
                .relative()
                .flex_shrink_0()
                .w(px(BUTTON_HEIGHT))
                .h(px(BUTTON_HEIGHT))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .text_color(ink)
                .hover(move |s| s.bg(hover).text_color(hover_ink))
                .active(move |s| s.bg(press).text_color(hover_ink))
        };
        let on_top = self.keeps_on_top();
        let control: SharedString = KEEP_ON_TOP_BUTTON.into();
        let title = label(if on_top {
            "shell.window.onTopOff"
        } else {
            "shell.window.onTop"
        });
        let p = self.nav.palette;
        button(KEEP_ON_TOP_BUTTON, plain)
            // The modal backdrop makes its top strip draggable. Keep this
            // deferred client button above that drag target as well as its dim.
            .occlude()
            .role(Role::Button)
            .aria_label(label("shell.window.onTop"))
            .aria_toggled(if on_top {
                Toggled::True
            } else {
                Toggled::False
            })
            .tooltip(move |window, cx| widgets::tooltip(title.clone(), window, cx))
            // Kept on top, the pin is filled with the accent.
            .child(self.moving_icon(
                &control,
                if on_top { "PinFilledIcon" } else { "PinIcon" },
                Some(if on_top { p.accent } else { ink }),
                Some(px(14.)),
            ))
            .child(self.icon_probe(&control))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                this.act(
                    FrontendAction::Preference(KEEP_ON_TOP.into(), json!(!on_top)),
                    window,
                    cx,
                )
            }))
    }
}
