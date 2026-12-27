// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The frames text boxes sit in: a form's field and a search box.
//!
//! These return the styled `div`: the caller puts the [`TextInput`] (and a search box's icon and
//! ×, an [`super::IconButton`] of the small size) in it and sets its width.

use gpui::{App, Div, Entity, Focusable as _, Rgba, Window, div, prelude::*};

use crate::text_input::TextInput;
use crate::theme;

/// The frame of a text box: a regular button's height, a hairline around a light wash at rest,
/// the paper inside the accent's line while it has the focus. The caller puts the [`TextInput`]
/// in it (or uses [`field`]) and sets its width. The placeholder's color is the input's own.
pub fn field_frame(focused: bool) -> Div {
    div()
        .h(theme::h_ctl())
        .px(theme::s_8())
        .flex()
        .items_center()
        .rounded(theme::r_8())
        .border_1()
        .when(focused, |d| {
            d.bg(theme::surface())
                .border_color(theme::signal())
                .shadow(theme::field_ring())
        })
        .when(!focused, |d| {
            d.bg(theme::glass()).border_color(theme::line_strong())
        })
}

/// `input` in a [`field_frame`].
pub fn field(input: &Entity<TextInput>, window: &Window, cx: &App) -> Div {
    field_frame(input.focus_handle(cx).is_focused(window)).child(input.clone())
}

/// Shared search and location capsule colors. The focus halo sits outside the border.
pub fn search_field(focused: bool, typed: bool) -> (Rgba, Rgba) {
    if focused {
        (theme::surface(), theme::signal_line())
    } else if typed {
        (theme::glass(), theme::line_strong())
    } else {
        (theme::glass(), theme::line())
    }
}

/// The frame of a search box (a magnifier, the input, and a small × [`super::IconButton`] once
/// something is typed): a [`field_frame`] colored as [`search_field`].
pub fn search_frame(focused: bool, typed: bool) -> Div {
    let (fill, line) = search_field(focused, typed);
    div()
        .h(theme::h_ctl())
        .pl(theme::s_12())
        .pr(theme::s_4())
        .flex()
        .items_center()
        .gap(theme::s_6())
        .rounded(theme::R_FULL)
        .border_1()
        .shadow(theme::field_shadow(focused))
        .bg(fill)
        .border_color(line)
}
