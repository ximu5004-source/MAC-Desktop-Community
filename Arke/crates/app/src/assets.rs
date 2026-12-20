//! The icons, from arke-ui, plus the colored place icon, which draws a plain folder as the file
//! list does (`explorer::kind_icon`).

use arke_core::filetype::FileKind;
pub(crate) use arke_ui::assets::{Assets, Icon, RING_TRACK, ring_arc};
use gpui::{AnyElement, Hsla, IntoElement, ParentElement, Pixels, Styled, div, svg};

use crate::theme;

/// A navigation symbol inherits the sidebar's monochrome or active accent ink.
pub(crate) fn navigation_symbol(icon: Icon, size: Pixels, selected: bool) -> AnyElement {
    svg()
        .path(icon.path())
        .size(size)
        .flex_none()
        .text_color(if selected {
            theme::signal()
        } else {
            theme::text_muted()
        })
        .into_any_element()
}

/// A multicolor place icon for document views and the command palette.
pub(crate) fn tinted(icon: Icon, size: Pixels, color: impl Into<Hsla>) -> AnyElement {
    if icon == Icon::Folder {
        return crate::explorer::kind_icon(FileKind::Folder, size);
    }
    let layer = |icon: Icon, color: Hsla| {
        svg()
            .absolute()
            .top_0()
            .left_0()
            .size(size)
            .path(icon.path())
            .text_color(color)
    };
    match (theme::place_tint(icon), icon.tint_layer()) {
        (Some((line, fill)), Some(under)) => div()
            .relative()
            .size(size)
            .flex_none()
            .child(layer(under, fill.into()))
            .child(layer(icon, line.into()))
            .into_any_element(),
        _ => svg()
            .path(icon.path())
            .size(size)
            .flex_none()
            .text_color(color)
            .into_any_element(),
    }
}
