//! Shared window composition. Content fills the window, with navigation and
//! tools on a separate layer. The sidebar's resize target stays at its outer edge.

use gpui::{Div, Pixels, Window, div, prelude::*};

use crate::theme;

/// The corner arc and the first traffic light share the toolbar's center line.
pub fn navigation_radius() -> Pixels {
    theme::r_sheet() - theme::s_6()
}

/// The material is inset independently of the interactive column. This keeps
/// edge hits, drag targets, and the compact rail reachable at all densities.
pub fn navigation_surface() -> Div {
    let inset = theme::s_6();
    div()
        .debug_selector(|| "navigation-surface".to_owned())
        .absolute()
        .left(inset)
        .right(theme::s_4())
        .top(inset)
        .bottom(inset)
        .rounded(navigation_radius())
        .bg(theme::sidebar_material())
        .shadow(theme::navigation_shadow())
}

/// The document and the toolbar share one continuous background. Split panes
/// use their own outline to show focus.
pub fn document(trailing: Pixels) -> Div {
    div()
        .relative()
        .flex()
        .flex_col()
        .flex_1()
        .min_h_0()
        .min_w_0()
        .mr(trailing)
        .mb(theme::paper_gap())
}

/// Content for a whole tab with its own scroll region.
pub fn page_body() -> Div {
    document(theme::paper_gap()).overflow_hidden()
}

/// The leading controls and title can shrink independently of the search field.
pub fn toolbar() -> Div {
    div()
        .h(theme::h_bar())
        .flex_none()
        .flex()
        .items_center()
        .gap(theme::s_2())
        .pr(theme::s_12())
}

/// Anchor the field to the trailing edge across page changes and window resizes.
/// Measuring the window directly also works when the first tab is a settings page.
pub fn search_width(window: &Window) -> Pixels {
    // Reserve space for navigation and the folder title before sharing the rest.
    (window.viewport_size().width * 0.33 - theme::scaled_px(120.))
        .clamp(theme::scaled_px(216.), theme::scaled_px(408.))
}

/// Pages without an active folder query use a fixed-width search field.
pub fn search_slot(window: &Window, search: impl IntoElement) -> Div {
    div()
        .w(search_width(window))
        .flex_shrink(1.)
        .min_w(theme::h_ctl() * 3.)
        .child(search)
}

/// Navigation rows use the same pill shape for hover, selection and motion.
pub fn row_radius() -> Pixels {
    theme::h_row_side() / 2.
}
