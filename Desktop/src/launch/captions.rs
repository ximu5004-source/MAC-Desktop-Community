//! Keep the tooltip in sync with the font and width used by the grid.
use super::*;
use unicode_segmentation::UnicodeSegmentation;

const PADDING: f32 = 3.;
const GAP: f32 = 3.;

#[derive(Clone)]
struct Caption {
    text: SharedString,
    suffix: Option<SharedString>,
    clipped: bool,
}

impl Caption {
    fn fit(name: &str, width: f32, measure: impl Fn(&SharedString) -> f32) -> Self {
        let mut text: SharedString = name.to_owned().into();
        let clipped = measure(&text) > width;
        let mut suffix = None;
        if clipped && let Some((title, edition)) = edition_label(name) {
            let edition: SharedString = edition.to_owned().into();
            // Reserve the first visible character and ellipsis. A fixed
            // two-em estimate drops (WOW) on a narrow, high-DPI screen.
            let first = title.graphemes(true).next().unwrap_or_default();
            if measure(&edition) + GAP + measure(&format!("{first}…").into()) <= width {
                text = title.to_owned().into();
                suffix = Some(edition);
            }
        }
        Self {
            text,
            suffix,
            clipped,
        }
    }
}

#[derive(Default)]
pub(super) struct Cache {
    metrics: [f32; 2],
    labels: HashMap<String, Caption>,
}

impl Cache {
    pub fn label(&mut self, grid: &Grid, name: &str, selected: bool, w: &Window) -> (Div, bool) {
        let font_size = (grid.row * 0.096).clamp(12., 18.);
        let width = grid.label_width() - 2. * PADDING;
        if self.metrics != [width, font_size] {
            self.metrics = [width, font_size];
            self.labels.clear();
        }
        let caption = if let Some(value) = self.labels.get(name) {
            value.clone()
        } else {
            let value = Caption::fit(name, width, |text| {
                let mut run = w.text_style().to_run(text.len());
                run.font = font("Microsoft YaHei UI");
                run.font.weight = FontWeight::MEDIUM;
                w.text_system()
                    .shape_line(text.clone(), px(font_size), &[run], None)
                    .width
                    .into()
            });
            self.labels.insert(name.to_owned(), value.clone());
            value
        };
        let label = div()
            .text_center()
            .max_w(px(grid.label_width()))
            .rounded(px(5.))
            .px(px(PADDING))
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(font_size))
            .line_height(px((grid.row * 0.128).clamp(17., 24.)))
            .when(selected, |s| s.bg(rgba(0x1976d8e6)));
        let label = if let Some(suffix) = caption.suffix {
            label
                .flex()
                .items_center()
                .justify_center()
                .gap(px(GAP))
                .child(div().min_w_0().truncate().child(caption.text))
                .child(div().flex_none().child(suffix))
        } else {
            label.truncate().child(caption.text)
        };
        (label, caption.clipped)
    }
}

#[cfg(test)]
mod tests {
    use super::{Caption, Grid, PADDING, SharedString};

    #[test]
    fn tooltip_depends_on_rendered_width_and_preserves_short_editions() {
        let measure = |name: &SharedString| {
            name.chars()
                .map(|c| match c {
                    'W' => 12.,
                    'i' => 3.,
                    _ => 7.,
                })
                .sum::<f32>()
        };
        assert!(Caption::fit("WWWWWWWW", 70., measure).clipped);
        assert!(!Caption::fit("iiiiiiiiiiii", 70., measure).clipped);
        for screen in [[380., 360.], [640., 360.], [800., 450.]] {
            let grid = Grid::new(screen, 72);
            for edition in ["(WOW)", "(X64)"] {
                let name = format!("Application Verifier {edition}");
                let c = Caption::fit(&name, grid.label_width() - 2. * PADDING, measure);
                assert!(c.clipped);
                assert_eq!(c.suffix.as_deref(), Some(edition));
                assert_eq!(&*c.text, "Application Verifier");
                let wide = Caption::fit(&name, 300., measure);
                assert!(!wide.clipped);
                assert_eq!(&*wide.text, name);
            }
        }
        let narrow = Caption::fit("Application Verifier (WWWWWW)", 70., measure);
        assert!(narrow.clipped && narrow.suffix.is_none());
    }
}
