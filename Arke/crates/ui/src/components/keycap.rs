//! A key shown as a label ("Ctrl", "Shift+F2").

use gpui::{App, SharedString, StyleRefinement, Window, div, prelude::*};

use crate::theme;

/// Compact raised key label for shortcut settings, commands and preview hints.
#[derive(IntoElement)]
#[must_use]
pub struct Keycap {
    text: SharedString,
    refine: StyleRefinement,
}

impl Keycap {
    /// A keycap reading `text`.
    pub fn new(text: impl Into<SharedString>) -> Self {
        Self {
            text: text.into(),
            refine: StyleRefinement::default(),
        }
    }
}

impl Styled for Keycap {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.refine
    }
}

impl RenderOnce for Keycap {
    fn render(self, _: &mut Window, _: &mut App) -> impl IntoElement {
        let Self { text, refine } = self;
        let mut el = div()
            .flex_none()
            .px(theme::s_6())
            .rounded(theme::r_4())
            .bg(theme::glass())
            .shadow(theme::elev_thumb())
            .text_size(theme::fs_12())
            .text_color(theme::text_muted())
            .whitespace_nowrap()
            .child(text);
        el.style().refine(&refine);
        el
    }
}
