use super::*;

const FADE: Duration = Duration::from_millis(260);

#[derive(Default)]
pub(super) struct Appearance {
    since: Option<Instant>,
}

impl Appearance {
    fn set_at(&mut self, app: Option<bool>, now: Instant) -> bool {
        match app {
            Some(true) if self.since.is_none() => self.since = Some(now),
            Some(false) if self.since.is_some() => self.since = None,
            _ => return false,
        }
        true
    }

    fn amount(&self, now: Instant) -> f32 {
        if !theme::motion_enabled() && self.since.is_some() {
            return 1.;
        }
        self.since.map_or(0., |t| {
            (now.saturating_duration_since(t).as_secs_f32() / FADE.as_secs_f32()).min(1.)
        })
    }
}

impl Desktop {
    fn has_widgets(&self) -> bool {
        !self.layout.experience.hide_widgets
            && self.layout.experience.widget_style == Style::Automatic
            && KINDS
                .iter()
                .any(|&(kind, _)| self.layout.organizer.widgets[kind] == true)
    }

    pub fn update_widget_focus(&mut self, app: Option<bool>, cx: &mut Context<Self>) {
        if self.widgets.focus(app) && self.has_widgets() {
            self.refresh_board(cx);
        }
    }

    pub fn animate_widgets(&self, w: &mut Window) {
        if !theme::motion_enabled() {
            return;
        }
        if self
            .widgets
            .appearance
            .since
            .is_some_and(|start| start.elapsed() < FADE)
            && self.has_widgets()
        {
            w.on_next_frame(|w, _| w.refresh());
        }
    }
}

impl State {
    pub fn focus(&mut self, app: Option<bool>) -> bool {
        self.appearance.set_at(app, Instant::now())
    }

    pub(super) fn tint(&self, preview: bool, style: Style) -> Tint {
        Tint(match style {
            Style::Automatic if !preview => self.appearance.amount(Instant::now()),
            Style::Glass => 1.,
            _ => 0.,
        })
    }
}

#[derive(Clone, Copy)]
pub(super) struct Tint(f32);

impl Tint {
    pub fn blend(self, from: Rgba, to: Rgba) -> Rgba {
        let mix = |a: f32, b: f32| a + (b - a) * self.0;
        Rgba {
            r: mix(from.r, to.r),
            g: mix(from.g, to.g),
            b: mix(from.b, to.b),
            a: mix(from.a, to.a),
        }
    }

    pub fn accent(self, color: u32) -> Rgba {
        self.blend(
            rgb(color),
            rgb(if theme::is_dark() { 0xe5ebf4 } else { 0x344052 }),
        )
    }

    pub fn contrast(self) -> Rgba {
        self.blend(
            rgb(0xffffff),
            rgb(if theme::is_dark() { 0x252832 } else { 0xffffff }),
        )
    }

    pub fn backdrop(self, glass: Div, base: Div) -> Div {
        let base = base.rounded(px(RADIUS));
        // Retain the same backdrop and clip under the opaque face. Otherwise
        // each focus change tears down the visuals and needs a warm-up frame.
        glass.relative().when(self.0 < 1., |d| {
            d.child(base.absolute().inset_0().opacity(1. - self.0))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{Appearance, FADE, Instant, State, Tint, rgba};

    #[test]
    fn desktop_click_restores_color_and_focusing_the_same_app_restarts_the_fade() {
        let mut state = Appearance::default();
        let start = Instant::now();
        assert!(state.set_at(Some(true), start));
        assert_eq!(state.amount(start + FADE / 4), 0.25);
        assert!(!state.set_at(Some(true), start + FADE / 4));
        assert_eq!(state.amount(start + FADE / 2), 0.5);
        assert!(!state.set_at(None, start + FADE / 2));
        assert_eq!(state.amount(start + FADE * 2), 1.);
        let desktop = start + FADE * 3;
        assert!(state.set_at(Some(false), desktop));
        assert_eq!(state.amount(desktop), 0.);
        assert!(!state.set_at(None, desktop));
        assert!(state.set_at(Some(true), desktop + FADE));
        assert_eq!(state.amount(desktop + FADE + FADE / 2), 0.5);
        assert!(state.set_at(Some(false), desktop + FADE * 2));
        assert_eq!(state.amount(desktop + FADE * 2), 0.);
    }

    #[test]
    fn every_widget_uses_the_same_linear_color_progression() {
        let quarter = Tint(0.25).blend(rgba(0x000000ff), rgba(0xffffff00));
        assert_eq!(
            [quarter.r, quarter.g, quarter.b, quarter.a],
            [0.25, 0.25, 0.25, 0.75]
        );
        let mut state = State::default();
        state.appearance.since = Some(Instant::now() - FADE);
        use super::Style;
        assert_eq!(state.tint(true, Style::Automatic).0, 0.);
        assert_eq!(state.tint(false, Style::Automatic).0, 1.);
        for preview in [false, true] {
            assert_eq!(state.tint(preview, Style::Glass).0, 1.);
            assert_eq!(state.tint(preview, Style::Color).0, 0.);
        }
    }
}
