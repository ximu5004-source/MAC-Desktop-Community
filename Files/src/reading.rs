//! Keep the original UTF-8 offsets while rendering styled Markdown and
//! code lines. Copy uses the source slice, including its original CRLFs.
use super::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

#[derive(Default, Clone, Copy)]
pub(super) struct Span {
    anchor: usize,
    head: usize,
    pub(super) held: bool,
    pub(super) focused: bool,
}
impl Span {
    fn range(&self) -> Range<usize> {
        self.anchor.min(self.head)..self.anchor.max(self.head)
    }
    fn local(&self, start: usize, count: usize) -> Option<Range<usize>> {
        let r = self.range();
        let visible =
            r.start.saturating_sub(start).min(count)..r.end.saturating_sub(start).min(count);
        (!visible.is_empty()).then_some(visible)
    }
    pub(super) fn selected<'a>(&self, source: &'a str) -> Option<&'a str> {
        source.get(self.range()).filter(|s| !s.is_empty())
    }
    pub(super) fn all(&mut self, source: &str) {
        *self = Self {
            head: source.len(),
            focused: true,
            ..Default::default()
        }
    }
    fn down(&mut self, source: &str, range: Range<usize>, hit: usize, count: usize, shift: bool) {
        let Some(line) = source.get(range.clone()) else {
            return;
        };
        let index = line.floor_char_boundary(hit.min(line.len()));
        let at = range.start + index;
        if count >= 3 {
            self.anchor = range.start;
            self.head = range.end
        } else if count == 2 {
            let (begin, word) = line
                .split_word_bound_indices()
                .find(|(begin, word)| index < begin + word.len())
                .unwrap_or((index, ""));
            self.anchor = range.start + begin;
            self.head = self.anchor + word.len();
        } else {
            if !shift || !self.focused {
                self.anchor = at
            }
            self.head = at;
        }
        self.held = count <= 1;
        self.focused = true;
    }
}
impl Browser {
    pub(super) fn readable_line(
        &self,
        line: Div,
        display: String,
        start: usize,
        count: usize,
        cx: &mut Cx,
    ) -> Div {
        let mut text = StyledText::new(display);
        if let Some(local) = self.inspector.selection.local(start, count) {
            text = text.with_highlights([(
                local,
                HighlightStyle {
                    background_color: Some(t::pick(0xa7d3ffff, 0x235881ff).into()),
                    color: Some(t::text().into()),
                    ..Default::default()
                },
            )])
        }
        let layout = text.layout().clone();
        let index = move |at: Point<Pixels>| {
            if count == 0 {
                0
            } else {
                layout
                    .index_for_position(at)
                    .unwrap_or_else(|close| close)
                    .min(count)
            }
        };
        let hit = index.clone();
        line.cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    let state = &mut s.inspector;
                    state.selection.down(
                        &state.preview.text,
                        start..start + count,
                        hit(e.position),
                        e.click_count,
                        e.modifiers.shift,
                    );
                    s.drag = None;
                    w.focus(&s.focus, cx);
                    cx.stop_propagation();
                    cx.notify()
                }),
            )
            .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                let state = &mut s.inspector;
                if !state.selection.held {
                    return;
                }
                if e.pressed_button != Some(MouseButton::Left) {
                    state.selection.held = false;
                    return;
                }
                let end = state
                    .preview
                    .text
                    .floor_char_boundary(start + index(e.position));
                if end != state.selection.head {
                    state.selection.head = end;
                    cx.notify()
                }
                cx.stop_propagation()
            }))
            .child(text)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn unicode_source_ranges_preserve_markdown_lines() {
        let source = "# 桌面\r\nRust 测试 👨‍👩‍👧‍👦";
        let mut span = Span::default();
        let start = source.find("Rust").unwrap();
        span.down(source, start..source.len(), 2, 2, false);
        assert_eq!(span.selected(source), Some("Rust"));
        span.down(source, 2..8, 0, 1, true);
        assert_eq!(span.selected(source), Some("桌面\r\n"));
        span.down(source, 2..8, 2, 1, false);
        assert!(span.selected(source).is_none());
        span.down(source, start..source.len(), 4, 1, true);
        assert_eq!(span.selected(source), Some("桌面\r\nRust"));
        span.down(source, start..source.len(), 14, 2, false);
        assert_eq!(span.selected(source), Some("👨‍👩‍👧‍👦"));
        span.all(source);
        assert_eq!(span.local(start, 4), Some(0..4));
        assert_eq!(span.selected(source), Some(source));
    }
}
