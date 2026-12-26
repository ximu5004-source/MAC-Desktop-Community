//! Single-line editing. Offsets inside the model are UTF-8 bytes; the only
//! conversion to UTF-16 happens at the text services boundary.
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub fn from_units(text: &str, n: usize) -> usize {
    if n == 0 {
        return 0;
    }
    let mut i = 0;
    for (start, c) in text.char_indices() {
        i += c.len_utf16();
        if i > n {
            return start;
        }
        if i == n {
            return start + c.len_utf8();
        }
    }
    text.len()
}
pub fn to_units(text: &str, byte: usize) -> usize {
    text[..text.floor_char_boundary(byte)]
        .encode_utf16()
        .count()
}
pub fn single_line(value: &str) -> String {
    value
        .chars()
        .filter(|c| !matches!(c, '\n' | '\r' | '\0' | '\u{2028}' | '\u{2029}'))
        .collect()
}
#[derive(Default, Clone, Debug, PartialEq, Eq)]
pub struct Line {
    pub value: String,
    pub anchor: usize,
    pub head: usize,
}
impl Line {
    pub fn range(&self) -> Range<usize> {
        self.head.min(self.anchor)..self.head.max(self.anchor)
    }
    pub fn select(&mut self, from: usize, to: usize) {
        self.anchor = self.value.floor_char_boundary(from);
        self.head = self.value.floor_char_boundary(to);
    }
    pub fn units(&self, r: Range<usize>) -> Range<usize> {
        to_units(&self.value, r.start)..to_units(&self.value, r.end)
    }
    pub fn bytes(&self, r: Range<usize>) -> Range<usize> {
        let a = from_units(&self.value, r.start);
        a..from_units(&self.value, r.end).max(a)
    }
    pub fn word(&self, at: usize) -> Range<usize> {
        self.value
            .split_word_bound_indices()
            .find_map(|(i, s)| (i + s.len() > at).then_some(i..i + s.len()))
            .unwrap_or(self.value.len()..self.value.len())
    }
    pub fn neighbor(&self, right: bool, by_word: bool) -> usize {
        let text = &self.value;
        let i = self.head;
        match (right, by_word) {
            (true, true) => text[i..]
                .split_word_bound_indices()
                .find(|(_, s)| !s.trim().is_empty())
                .map(|(n, s)| i + n + s.len())
                .unwrap_or(text.len()),
            (false, true) => text[..i]
                .split_word_bound_indices()
                .rev()
                .find(|(_, s)| !s.trim().is_empty())
                .map(|(n, _)| n)
                .unwrap_or(0),
            (true, false) => text
                .grapheme_indices(true)
                .map(|(n, _)| n)
                .find(|j| *j > i)
                .unwrap_or(text.len()),
            (false, false) => text
                .grapheme_indices(true)
                .rev()
                .map(|(n, _)| n)
                .find(|j| *j < i)
                .unwrap_or(0),
        }
    }
    pub fn display_index(&self, byte: usize, masked: bool) -> usize {
        if masked {
            self.value[..self.value.floor_char_boundary(byte)]
                .graphemes(true)
                .count()
                * "•".len()
        } else {
            byte
        }
    }
    pub fn source_index(&self, byte: usize, masked: bool) -> usize {
        if masked {
            self.value
                .grapheme_indices(true)
                .nth(byte / "•".len())
                .map(|(i, _)| i)
                .unwrap_or(self.value.len())
        } else {
            self.value.floor_char_boundary(byte)
        }
    }
}
#[derive(Default)]
pub struct Buffer {
    pub line: Line,
    pub marked: Option<Range<usize>>,
    pub secret: bool,
    past: Vec<Line>,
    future: Vec<Line>,
}
impl Buffer {
    pub fn uncommitted(&self) -> Range<usize> {
        self.marked.clone().unwrap_or_else(|| self.line.range())
    }
    pub fn committed(&self) -> String {
        let mut result = self.line.value.clone();
        if let Some(range) = self.marked.clone() {
            result.replace_range(range, "")
        }
        result
    }
    pub fn set(&mut self, text: &str) {
        self.past.clear();
        self.future.clear();
        self.marked = None;
        self.line.value = single_line(text);
        let end = self.line.value.len();
        self.line.select(end, end);
    }
    pub fn mask(&mut self, secret: bool) {
        self.secret = secret;
        if secret {
            self.past.clear();
            self.future.clear();
        }
    }
    pub fn insert(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        compose: bool,
        selection: Option<Range<usize>>,
    ) {
        let target = range
            .map(|r| self.line.bytes(r))
            .unwrap_or_else(|| self.uncommitted());
        let value = single_line(text);
        if self.marked.is_none() && !self.secret {
            if self.past.len() >= 64 {
                self.past.remove(0);
            }
            self.past.push(self.line.clone());
            self.future.clear();
        }
        let start = target.start;
        let end = start + value.len();
        self.line.value.replace_range(target, &value);
        self.marked = (compose && end > start).then_some(start..end);
        if let Some(s) = selection.filter(|_| compose) {
            self.line.select(
                start + from_units(&value, s.start),
                start + from_units(&value, s.end),
            );
        } else {
            self.line.select(end, end);
        }
    }
    pub fn history(&mut self, redo: bool) -> bool {
        if self.secret {
            return false;
        }
        let (source, dest) = if redo {
            (&mut self.future, &mut self.past)
        } else {
            (&mut self.past, &mut self.future)
        };
        if let Some(item) = source.pop() {
            dest.push(std::mem::replace(&mut self.line, item));
            self.marked = None;
            return true;
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn utf16_never_splits_a_surrogate_or_panics_on_invalid_request() {
        let mut b = Buffer::default();
        b.set("A🙂一");
        assert_eq!(b.line.bytes(1..2), 1..1);
        assert_eq!(b.line.bytes(3..4), 5..8);
        assert_eq!(b.line.bytes(std::ops::Range { start: 12, end: 1 }), 8..8);
        for (i, _) in b.line.value.char_indices() {
            assert_eq!(from_units(&b.line.value, to_units(&b.line.value, i)), i)
        }
    }
    #[test]
    fn composition_does_not_search_preedit_or_commit_twice() {
        let mut b = Buffer::default();
        b.set("准备 🎨");
        b.insert(None, "ni", true, None);
        b.insert(None, "nihao", true, Some(2..5));
        assert_eq!(b.committed(), "准备 🎨");
        b.insert(None, "你好", false, None);
        assert_eq!(b.committed(), "准备 🎨你好");
        assert!(b.history(false));
        assert_eq!(b.committed(), "准备 🎨");
        assert!(b.history(true));
        assert_eq!(b.committed(), "准备 🎨你好");
    }
    #[test]
    fn extended_grapheme_moves_and_mask_mapping() {
        let mut b = Buffer::default();
        b.set("a👨‍👩‍👧e\u{301}");
        b.mask(true);
        let tail = b.line.neighbor(false, false);
        assert_eq!(&b.line.value[tail..], "e\u{301}");
        b.line.select(tail, tail);
        assert_eq!(b.line.neighbor(false, false), 1);
        assert_eq!(b.line.display_index(tail, true), 6);
        assert_eq!(b.line.source_index(6, true), tail);
        b.insert(None, "x", false, None);
        assert!(!b.history(false));
    }
    #[test]
    fn multiline_paste_and_selection_replacement() {
        let mut b = Buffer::default();
        b.set("a\r\nbc");
        b.line.select(2, 1);
        b.insert(None, "你\0好", false, None);
        assert_eq!(b.committed(), "a你好c");
    }
}
