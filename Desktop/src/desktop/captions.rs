//! Two-line desktop labels keep the file extension and differentiating suffix
//! visible. Measure with the same font used to paint the foreground and shadow.
use gpui::{FontWeight, SharedString, Window, font, px};
use unicode_segmentation::UnicodeSegmentation;

pub(crate) const FONT_SIZE: f32 = 12.;
const WIDTH: f32 = 93.;

pub(crate) fn wrap(name: &str, window: &Window) -> (SharedString, bool) {
    let text: SharedString = name.replace(['\n', '\r', '\t'], " ").into();
    let mut run = window.text_style().to_run(text.len());
    run.font = font("Microsoft YaHei UI");
    run.font.weight = FontWeight::SEMIBOLD;
    let line = window
        .text_system()
        .shape_line(text.clone(), px(FONT_SIZE), &[run], None);
    let width = f32::from(line.width);
    if width <= WIDTH {
        return (text, false);
    }
    split(&text, width, WIDTH, |idx| f32::from(line.x_for_index(idx)))
}

fn split(
    text: &str,
    width: f32,
    limit: f32,
    advance: impl Fn(usize) -> f32,
) -> (SharedString, bool) {
    // Center two lines on a word break when possible. Never split a grapheme
    // (e.g. a flag, a skin tone sequence, or a letter with combining marks).
    let mut fit = None;
    let (mut first, mut last) = (0, text.len());
    for (i, part) in text.grapheme_indices(true).skip(1) {
        let x = advance(i);
        if x <= limit {
            first = i;
        }
        if width - x <= limit - FONT_SIZE - 1. {
            last = last.min(i);
        }
        if x <= limit && width - x <= limit {
            let at_word = part.trim().is_empty() || text[..i].ends_with([' ', '-', '_', '/']);
            let balance = (width - 2. * x).abs();
            let penalty = if at_word { 0. } else { limit * 0.45 };
            let score = balance + penalty;
            if fit.is_none_or(|(_, best)| score < best) {
                fit = Some((i, score));
            }
        }
    }
    if let Some((i, _)) = fit {
        return (
            format!("{}\n{}", text[..i].trim_end(), text[i..].trim_start()).into(),
            false,
        );
    }
    (
        format!(
            "{}\n…{}",
            text[..first].trim_end(),
            text[last..].trim_start()
        )
        .into(),
        true,
    )
}

#[cfg(test)]
mod tests {
    use super::split;
    use unicode_segmentation::UnicodeSegmentation;
    fn fixed(name: &str, limit: f32) -> (String, bool) {
        let size = |s: &str| s.graphemes(true).count() as f32 * 10.;
        let (text, cut) = split(name, size(name), limit, |i| size(&name[..i]));
        (text.to_string(), cut)
    }

    #[test]
    fn two_lines_prefer_words_and_keep_full_names() {
        assert_eq!(
            fixed("Design Studio", 80.),
            ("Design\nStudio".into(), false)
        );
        assert_eq!(
            fixed("产品设计文件.step", 65.),
            ("产品设计文\n件.step".into(), false)
        );
    }
    #[test]
    fn long_labels_keep_suffix_and_do_not_break_unicode_clusters() {
        let (label, clipped) = fixed("样品👨‍👩‍👧‍👦e\u{301}导出文件长名称数据-02.stl", 85.);
        assert!(clipped);
        assert!(label.starts_with("样品👨‍👩‍👧‍👦e\u{301}"));
        assert!(label.ends_with("…-02.stl"));
        assert_eq!(label.lines().count(), 2);
    }
}
