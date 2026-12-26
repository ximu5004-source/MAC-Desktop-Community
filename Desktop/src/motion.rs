use std::time::Instant;

pub(crate) fn reduced(cx: &gpui::App) -> bool {
    cx.reduce_motion() || !desktop_kit::theme::motion_enabled()
}

/// The overlay's view is shared by every monitor. Queue only the window
/// rendering this animation, keeping unrelated surfaces idle.
pub(crate) fn enter(
    id: impl Into<gpui::ElementId>,
    duration_ms: u32,
    window: &mut gpui::Window,
    cx: &gpui::App,
) -> f32 {
    let now = cx.background_executor().now();
    window.with_global_id(id.into(), |id, w| {
        w.with_element_state(id, |start, w| {
            let start = start.unwrap_or(now);
            let progress = if reduced(cx) || duration_ms == 0 {
                1.
            } else {
                (now.saturating_duration_since(start).as_secs_f32() * 1000. / duration_ms as f32)
                    .min(1.)
            };
            if progress < 1. {
                w.on_next_frame(|w, _| w.refresh());
            }
            (progress, start)
        })
    })
}
/// All top-bar panels settle on their normal hit region. Never move the native
/// window or notify the desktop model for an intermediate animation frame.
pub(crate) fn popover(
    panel: crate::Panel,
    top: f32,
    w: &mut gpui::Window,
    cx: &gpui::App,
    node: gpui::Div,
) -> gpui::Div {
    use gpui::Styled;
    let progress = enter(("status-enter", panel as usize), 185, w, cx);
    let k = curve(progress, 0.18, 0.82, 0.25, 1.);
    node.top(gpui::px(top - 8. * (1. - k))).opacity(k)
}

#[derive(Clone, Copy, Debug)]
pub struct Cell {
    pub center: f32,
    pub width: f32,
    pub icon: bool,
}
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Shift {
    pub offset: f32,
    pub extra: f32,
}
#[derive(Default)]
pub struct Motion {
    pub(crate) row: crate::panels::DockRow,
    pub(crate) timing: crate::diagnostics::Timing,
    pub cursor: Option<f32>,
    pub slide: crate::dock_slide::Slide,
    start: Vec<Shift>,
    target: Vec<Shift>,
    since: Option<Instant>,
    pub launch: Option<(usize, Instant)>,
    pub floating: Option<[f32; 4]>,
    pub watching: bool,
    pub hit_areas: Vec<[f32; 4]>,
    duration_ms: f32,
    last_step: Option<Instant>,
    pub menu_held: bool,
}

// Only the two-pixel rule is painted. The gap on either side is part
// of its hit target and should stay still during consecutive clicks.
pub(crate) const DIVIDER_HALF_WIDTH: f32 = 13.;

pub fn lens(
    cells: &[Cell],
    cursor: Option<f32>,
    size: f32,
    range: f32,
    mag: f32,
    room: f32,
) -> Vec<Shift> {
    let still = || vec![Shift::default(); cells.len()];
    let Some(x) = cursor else { return still() };
    if size <= 0.
        || cells
            .iter()
            .any(|c| !c.icon && (x - c.center).abs() <= DIVIDER_HALF_WIDTH)
    {
        return still();
    }
    let mut growth = Vec::with_capacity(cells.len());
    let radius = size * range * 0.01;
    for c in cells {
        let d = ((x - c.center).abs() / radius).min(1.);
        let extra = if c.icon {
            size.min(c.width) * (mag - 100.) / 200. * (1. + (std::f32::consts::PI * d).cos())
        } else {
            0.
        };
        growth.push(extra);
    }
    let total: f32 = growth.iter().sum();
    if total < 0.001 {
        return still();
    }
    // Share the expansion equally between the two ends of the glass background.
    let amount = total.min(room.max(0.));
    let mut offset = -amount * 0.5;
    growth
        .into_iter()
        .map(|extra| {
            let extra = extra * amount / total;
            let shift = Shift {
                offset: offset + extra * 0.5,
                extra,
            };
            offset += extra;
            shift
        })
        .collect()
}
pub fn curve(t: f32, ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    if t <= 0. {
        return 0.;
    }
    if t >= 1. {
        return 1.;
    }
    let cubic = |t: f32, a: f32, b: f32| {
        3. * (1. - t) * (1. - t) * t * a + 3. * (1. - t) * t * t * b + t * t * t
    };
    let (mut lo, mut hi) = (0., 1.);
    for _ in 0..13 {
        let mid = (lo + hi) * 0.5;
        if cubic(mid, ax, bx) < t {
            lo = mid
        } else {
            hi = mid
        }
    }
    cubic((lo + hi) * 0.5, ay, by)
}
pub fn hop(ms: f32) -> f32 {
    let t = ms / 820.;
    if t < 0.39 {
        curve(t / 0.39, 0.2, 0.65, 0.38, 1.)
    } else if t < 0.76 {
        1. - curve((t - 0.39) / 0.37, 0.6, 0., 0.85, 0.45)
    } else {
        0.
    }
}
impl Motion {
    pub(crate) fn remap_cells(&mut self, indices: &[Option<usize>]) {
        for states in [&mut self.start, &mut self.target] {
            let old = std::mem::take(states);
            *states = indices
                .iter()
                .map(|i| i.and_then(|idx| old.get(idx).copied()).unwrap_or_default())
                .collect();
        }
    }

    pub fn suspend_for_game(&mut self) {
        self.row = Default::default();
        self.cursor = None;
        self.launch = None;
        self.hit_areas.clear();
        self.floating = None;
        self.start.clear();
        self.target.clear();
        self.since = None;
        self.menu_held = false;
        self.last_step = None;
        self.slide.suspend();
    }
    #[cfg(test)]
    pub fn animating(&self) -> bool {
        self.since.is_some()
    }
    pub fn contains(&self, x: f32, y: f32) -> bool {
        self.hit_areas
            .iter()
            .any(|&[left, top, right, bottom]| x >= left && x < right && y >= top && y < bottom)
    }
    fn sample(&self, now: Instant) -> (Vec<Shift>, bool) {
        let Some(at) = self.since else {
            return (self.target.clone(), false);
        };
        let ms = self.duration_ms;
        let t = if ms > 0. {
            now.saturating_duration_since(at).as_secs_f32() * 1000. / ms
        } else {
            1.
        };
        if t >= 1. {
            return (self.target.clone(), false);
        }
        let k = curve(t, 0.2, 0.75, 0.24, 1.);
        (
            self.start
                .iter()
                .zip(&self.target)
                .map(|(a, b)| Shift {
                    offset: a.offset + (b.offset - a.offset) * k,
                    extra: a.extra + (b.extra - a.extra) * k,
                })
                .collect(),
            true,
        )
    }
    pub fn hold_menu(&mut self) {
        if let Some(t) = self.last_step {
            self.target = self.sample(t).0;
        }
        self.menu_held = true;
        self.since = None;
        self.cursor = None;
    }
    pub fn menu_anchor(&self, x: f32, y: f32) -> Option<(f32, f32)> {
        self.hit_areas
            .iter()
            .skip(1)
            .find(|r| x >= r[0] && x < r[2] && y >= r[1] && y < r[3])
            .map(|r| ((r[0] + r[2]) * 0.5, r[1] - 6.))
    }
    pub fn step(&mut self, desired: Vec<Shift>, ms: f32, now: Instant) -> (Vec<Shift>, bool) {
        self.last_step = Some(now);
        if self.menu_held && self.target.len() == desired.len() {
            return (self.target.clone(), false);
        }
        if self.target.len() != desired.len() {
            self.target = vec![Shift::default(); desired.len()];
            self.since = None
        }
        if self.target != desired {
            self.start = self.sample(now).0;
            self.duration_ms = ms;
            self.target = desired;
            self.since = Some(now)
        }
        let out = self.sample(now);
        if !out.1 {
            self.since = None
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn row() -> Vec<Cell> {
        (0..11)
            .map(|i| Cell {
                center: 31. + 53. * i as f32,
                width: 45.,
                icon: i != 7,
            })
            .collect()
    }
    #[test]
    fn sweep_preserves_spacing() {
        let row = row();
        for x in 0..600 {
            let mut edge = -100.;
            for (c, s) in row
                .iter()
                .zip(lens(&row, Some(x as f32), 45., 216., 144., 500.))
            {
                let left = c.center + s.offset - (c.width + s.extra) * 0.5;
                assert!(left - edge >= 7.999);
                edge = left + c.width + s.extra;
            }
        }
        let v = lens(&row, Some(row[4].center), 45., 216., 144., 500.);
        assert!((v[4].extra - 19.8).abs() < 0.02 && v[3].extra > 0. && v[3].extra < v[4].extra);
        assert!(
            lens(&row, Some(row[7].center), 45., 216., 144., 500.)
                .iter()
                .all(|v| *v == Shift::default())
        )
    }
    #[test]
    fn leaving_mid_animation_reverses_from_the_current_size() {
        use std::time::Duration;
        let cells = row();
        let start = Instant::now();
        let mut m = Motion::default();
        let hover = lens(&cells, Some(cells[3].center), 45., 216., 144., 500.);
        let rest = vec![Shift::default(); cells.len()];
        m.step(hover.clone(), 120., start);
        let exit = start + Duration::from_millis(38);
        let before = m.step(hover, 120., exit).0;
        assert!(before[3].extra > 0.);
        let after = m.step(rest.clone(), 175., exit).0;
        assert_eq!(before, after);
        let (frame, active) = m.step(rest.clone(), 175., exit + Duration::from_millis(180));
        assert_eq!(frame, rest);
        assert!(!active && !m.animating());
    }
    #[test]
    fn changing_direction_preserves_the_gaps_and_screen_margins() {
        let cells = row();
        let mut m = Motion::default();
        let start = Instant::now();
        for t in 0..120 {
            let index = (t * 5) % cells.len();
            let target = lens(&cells, Some(cells[index].center), 45., 400., 180., 24.);
            let at = start + std::time::Duration::from_millis(t as u64 * 11);
            let (frame, _) = m.step(target, 120., at);
            let growth: f32 = frame.iter().map(|s| s.extra).sum();
            assert!(growth <= 24.001);
            assert!((frame[0].offset - frame[0].extra * 0.5 + growth * 0.5).abs() < 0.001);
            for pair in frame.windows(2) {
                let gap =
                    8. + pair[1].offset - pair[0].offset - (pair[0].extra + pair[1].extra) * 0.5;
                assert!((gap - 8.).abs() < 0.001);
            }
        }
    }
    #[test]
    fn pointer_can_cross_the_top_edge_only_over_a_raised_icon() {
        let m = Motion {
            hit_areas: vec![[260., 261., 890., 322.], [431., 248., 498., 322.]],
            ..Default::default()
        };
        assert!(m.contains(458., 250.));
        assert!(m.contains(430., 261.));
        assert!(!m.contains(430., 250.));
        assert!(!m.contains(890., 315.));
        assert!(!m.contains(461., 322.));
    }
    #[test]
    fn menu_holds_the_last_painted_size_and_releases_smoothly() {
        let mut motion = Motion::default();
        let now = Instant::now();
        let t = |ms| now + std::time::Duration::from_millis(ms);
        let hover = lens(&row(), Some(85.), 45., 216., 144., 500.);
        let rest = vec![Shift::default(); hover.len()];
        motion.step(hover.clone(), 120., now);
        let mid = motion.step(hover, 120., t(34)).0;
        motion.hold_menu();
        assert!(mid[1].extra > 0.);
        assert_eq!(
            motion.step(rest.clone(), 175., t(567)),
            (mid.clone(), false)
        );
        motion.menu_held = false;
        assert_eq!(motion.step(rest.clone(), 175., t(580)), (mid, true));
        assert_eq!(motion.step(rest.clone(), 175., t(770)), (rest, false));
        motion.hit_areas = vec![[0., 70., 260., 140.], [35., 52., 110., 140.]];
        assert_eq!(motion.menu_anchor(48., 60.), Some((72.5, 46.)));
        assert_eq!(motion.menu_anchor(24., 90.), None);
    }
    #[test]
    fn timeline_is_continuous() {
        let mut m = Motion::default();
        let start = Instant::now();
        let mut sizes = vec![];
        for t in [0, 15, 40, 80, 120] {
            sizes.push(
                m.step(
                    lens(&row(), Some(31.), 45., 216., 144., 500.),
                    120.,
                    start + std::time::Duration::from_millis(t),
                )
                .0[0]
                    .extra,
            )
        }
        assert!(sizes.windows(2).all(|p| p[1] > p[0]));
        assert!(hop(0.) == 0. && hop(320.) > 0.99 && hop(600.) < 0.25 && hop(820.) == 0.);
    }
}
