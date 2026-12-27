use super::*;
const EXIT: Duration = Duration::from_millis(180);

#[derive(Clone, Copy)]
struct Placement {
    from: [f32; 2],
    target: [f32; 2],
    start: Instant,
}
impl Placement {
    fn retarget(previous: Option<Self>, target: [f32; 2], now: Instant) -> Self {
        match previous {
            Some(p) if p.target == target => p,
            Some(p) => Self {
                from: p.sample(now).0,
                target,
                start: now,
            },
            None => Self {
                from: target,
                target,
                start: now,
            },
        }
    }
    fn sample(&self, now: Instant) -> ([f32; 2], bool) {
        if self.from == self.target {
            return (self.target, false);
        }
        let t = now.saturating_duration_since(self.start).as_secs_f32() / 0.175;
        if t >= 1. {
            return (self.target, false);
        }
        let k = motion::curve(t, 0.2, 0.77, 0.25, 1.);
        (
            std::array::from_fn(|i| self.from[i] + (self.target[i] - self.from[i]) * k),
            true,
        )
    }
}

/// Only the selection travels. Both tab hitboxes stay fixed during a reversal.
pub(super) fn selection(w: &mut Window, personal: bool, reduce: bool, now: Instant) -> f32 {
    let target = [if personal { 0. } else { 1. }, 0.];
    w.with_global_id("launch-selection".into(), |id, w| {
        w.with_element_state(id, |previous, w| {
            let pos = Placement::retarget(if reduce { None } else { previous }, target, now);
            let ([x, _], moving) = pos.sample(now);
            if moving {
                w.on_next_frame(|w, _| w.refresh());
            }
            (x, pos)
        })
    })
}

#[derive(Default)]
pub(super) struct Movement {
    pub source: Option<String>,
    source_slot: usize,
    pub cursor: [f32; 2],
    hovered_gap: Option<(usize, Instant)>,
    items: HashMap<String, Placement>,
    page: usize,
}
impl Movement {
    pub fn source_index(&mut self, apps: &[Entry]) -> Option<usize> {
        let path = self.source.as_ref()?;
        // A drag can span many frames and pages. Recheck the cached slot so
        // an asynchronous catalogue refresh can never move a different app.
        if !apps.get(self.source_slot).is_some_and(|e| &e.path == path) {
            self.source_slot = apps.iter().position(|e| &e.path == path)?;
        }
        Some(self.source_slot)
    }
    pub fn prepare(&mut self, dragging: bool, page: usize) {
        if self.page != page {
            self.items.clear();
            self.hovered_gap = None;
            self.page = page;
        }
        if !dragging {
            self.source = None;
            self.hovered_gap = None;
        }
    }
    pub fn preview(
        &mut self,
        hit: Option<DropTarget>,
        folder: bool,
        now: Instant,
    ) -> (Option<DropTarget>, bool) {
        // Crossing a gap on the way to an icon must not push that icon away.
        // Only delay the reflow preview. Dropping or hovering an icon is immediate.
        let Some(gap) = hit.filter(|t| !folder && !t.merge && t.index != self.source_slot) else {
            self.hovered_gap = None;
            return (hit, false);
        };
        let hover = self.hovered_gap.get_or_insert((gap.index, now));
        if hover.0 != gap.index {
            *hover = (gap.index, now);
        }
        if now.saturating_duration_since(hover.1) < Duration::from_millis(120) {
            (None, true)
        } else {
            (hit, false)
        }
    }
    pub fn merged(&mut self, source: &str, target: &str, folder: &str) {
        self.items.remove(source);
        if target != folder
            && let Some(position) = self.items.remove(target)
        {
            self.items.insert(folder.to_owned(), position);
        }
    }
    pub(super) fn release(&mut self, path: &str, point: [f32; 2]) {
        self.items.insert(
            path.to_owned(),
            Placement {
                from: point,
                target: point,
                start: Instant::now(),
            },
        );
    }
    pub fn position(&mut self, path: &str, point: [f32; 2], now: Instant) -> ([f32; 2], bool) {
        let Some(item) = self.items.get_mut(path) else {
            self.items.insert(
                path.into(),
                Placement {
                    from: point,
                    target: point,
                    start: now,
                },
            );
            return (point, false);
        };
        *item = Placement::retarget(Some(*item), point, now);
        item.sample(now)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct DropTarget {
    pub index: usize,
    pub merge: bool,
}

impl Grid {
    pub fn icon_height(&self) -> f32 {
        self.size + (self.row * 0.18).clamp(23., 37.)
    }
    pub fn point(&self, slot: usize) -> [f32; 2] {
        [
            self.center(slot % self.cols),
            self.top + (slot / self.cols) as f32 * self.row + self.row * 0.5,
        ]
    }
    pub fn drag_direction(&self, [x, y]: [f32; 2], width: f32, folder: bool) -> isize {
        // A folder can be far from the monitor edges. Its inner side padding
        // also turns pages, without crossing the boundary used for extraction.
        let (left, right) = if folder && !self.outside_folder(x, y) {
            (self.left, self.left + self.cell * self.cols as f32)
        } else {
            (36., width - 36.)
        };
        if x < left {
            -1
        } else if x >= right {
            1
        } else {
            0
        }
    }
    pub fn drop_target(
        &self,
        [x, y]: [f32; 2],
        page: usize,
        folder: bool,
        count: usize,
    ) -> Option<DropTarget> {
        if x < self.left
            || y < self.top
            || x >= self.left + self.cell * self.cols as f32
            || y >= self.top + self.row * self.rows as f32
        {
            return None;
        }
        let col = ((x - self.left) / self.cell) as usize;
        let row = ((y - self.top) / self.row) as usize;
        let slot = row * self.cols + col;
        let index = page * self.cols * self.rows + slot;
        if index >= count {
            // Empty cells on the last page append. Never combine with the
            // last icon just because the pointer is centered on an empty cell.
            return Some(DropTarget {
                index: count.checked_sub(1)?,
                merge: false,
            });
        }
        let [cx, cy] = self.point(slot);
        // Match the painted icon. Its caption and the surrounding gaps reorder.
        let top = cy - self.icon_height() * 0.5;
        let merge = !folder
            && (cx - self.size * 0.5..cx + self.size * 0.5).contains(&x)
            && (top..top + self.size).contains(&y);
        Some(DropTarget { index, merge })
    }
}

pub(super) fn reflow(slot: usize, src: usize, dst: usize) -> usize {
    if slot == src {
        dst
    } else if slot > src && slot <= dst {
        slot - 1
    } else if slot < src && slot >= dst {
        slot + 1
    } else {
        slot
    }
}

impl Desktop {
    pub(crate) fn close_launch(&mut self, w: &Window, cx: &mut Context<Self>) -> bool {
        if crate::motion::reduced(cx) {
            return false;
        }
        if self.launch.closing.is_some() {
            return true;
        }
        let Some(handle) = w.window_handle().downcast::<Self>() else {
            return false;
        };
        let now = Instant::now();
        self.launch.closing = Some(now);
        cx.spawn(async move |_, cx| {
            cx.background_executor().timer(EXIT).await;
            let _ = handle.update(cx, |d, w, cx| {
                if d.panel == Panel::Launch && d.launch.closing == Some(now) {
                    d.launch = State::default();
                    d.panel = Panel::Home;
                    d.show(Panel::Home, w, cx);
                }
            });
        })
        .detach();
        cx.notify();
        true
    }
    pub(super) fn launch_exit(&self, w: &mut Window) -> f32 {
        let Some(start) = self.launch.closing else {
            return 0.;
        };
        let t = (start.elapsed().as_secs_f32() / EXIT.as_secs_f32()).min(1.);
        if t < 1. {
            w.on_next_frame(|w, _| w.refresh());
        }
        motion::curve(t, 0.35, 0., 0.4, 1.)
    }
    pub(super) fn cancel_launch_drag(&mut self) {
        self.launch.edge = 0;
        self.launch.edge_timer = None;
        self.launch.movement.source = None;
    }
    pub(super) fn finish_launch_drag(
        &mut self,
        src: &str,
        point: Point<Pixels>,
        w: &Window,
        cx: &mut Context<Self>,
    ) {
        let apps = self.filtered(cx);
        if !apps.iter().any(|app| app.path == src) {
            return;
        }
        if self.over_launch_dock(point, w) {
            self.pin_launch_app(src, cx);
            return;
        }
        let size = w.viewport_size();
        if point.x < px(0.)
            || point.y < px(0.)
            || point.x >= size.width
            || point.y >= size.height
            || !self.query(cx).is_empty()
        {
            return;
        }
        let grid = self.launch_grid();
        self.launch.movement.release(
            src,
            [
                point.x.into(),
                f32::from(point.y) + (grid.icon_height() - grid.size) * 0.5 - 6.,
            ],
        );
        if let Some(hit) = grid.drop_target(
            [point.x.into(), point.y.into()],
            self.launch_page,
            self.launch.folder.is_some(),
            apps.len(),
        ) {
            self.move_launch_item(src, &apps[hit.index].path, hit.merge, cx);
        } else if self.launch.folder.is_some() {
            self.launch_drop_outside(src, point, cx);
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests {
    use super::{
        Duration, Entry, Grid, HEADER_GAP, Instant, Movement, SEARCH_HEIGHT, TABS_HEIGHT, reflow,
    };
    #[test]
    fn reversing_selection_uses_the_current_position_and_settles() {
        let now = Instant::now();
        let left = [0., 0.];
        let right = [1., 0.];
        let first = super::Placement::retarget(None, right, now);
        assert_eq!(first.sample(now), (right, false));
        let moving = super::Placement::retarget(Some(first), left, now);
        let mid = now + Duration::from_millis(55);
        let reverse = super::Placement::retarget(Some(moving), right, mid);
        assert_eq!(moving.sample(mid), reverse.sample(mid));
        assert_eq!(
            reverse.sample(mid + Duration::from_millis(180)),
            (right, false)
        );
    }
    #[test]
    fn drag_source_tracks_catalogue_changes_across_pages() {
        let mut apps = (0..4096)
            .map(|i| Entry {
                path: format!("{i}.exe"),
                name: format!("App {i}"),
            })
            .collect::<Vec<_>>();
        let mut movement = Movement {
            source: Some(apps[4000].path.clone()),
            ..Default::default()
        };
        for page in (0..100).rev() {
            movement.prepare(true, page);
            assert_eq!(movement.source_index(&apps), Some(4000));
        }
        apps.swap(4000, 12);
        assert_eq!(movement.source_index(&apps), Some(12));
        apps.remove(12);
        assert_eq!(movement.source_index(&apps), None);
        movement.prepare(false, 0);
        assert!(movement.source.is_none());
    }
    #[test]
    fn page_clipping_skips_only_fully_hidden_columns() {
        for screen in [[380., 360.], [1220., 790.], [3840., 2160.]] {
            let g = Grid::new(screen, 72);
            for (grid, left, width) in [(g, 0., screen[0]), {
                let folder = g.folder(screen, 50);
                let [left, _, width, _] = folder.folder_bounds();
                (folder, left, width)
            }] {
                let mut visible = 0;
                for col in 0..grid.cols {
                    let x = grid.center(col);
                    assert!(grid.visible(x, 0., left, width));
                    for step in -100..=100 {
                        let offset = step as f32 / 100.;
                        let center = x + offset * width;
                        if center + grid.label_width() * 0.5 > left
                            && center - grid.label_width() * 0.5 < left + width
                        {
                            assert!(grid.visible(x, offset, left, width));
                        }
                    }
                    visible += usize::from(grid.visible(x, -0.5, left, width));
                    visible += usize::from(grid.visible(x, 0.5, left, width));
                }
                assert!(visible >= grid.cols && visible <= grid.cols + 2);
            }
        }
    }
    #[test]
    fn grid_scales_to_screen_and_preserves_room_above_the_dock() {
        for (screen, expected) in [
            ([3840., 2160.], (12, 8)),
            ([1920., 1080.], (9, 6)),
            ([1222., 791.], (8, 5)),
        ] {
            let g = Grid::new(screen, 55);
            assert_eq!((g.cols, g.rows), expected);
            assert!(g.size <= 104. && g.icon_height() < g.row);
            assert!(g.top >= g.search + SEARCH_HEIGHT + HEADER_GAP + TABS_HEIGHT + 8.);
            assert!(g.dots < screen[1] - 89.);
            let [x, y] = g.point(3);
            let icon_y = y - (g.icon_height() - g.size) * 0.5;
            let count = 2 * g.rows * g.cols;
            let hit = g.drop_target([x, icon_y], 1, false, count).unwrap();
            assert!(hit.merge);
            assert_eq!(hit.index, g.rows * g.cols + 3);
            assert!(
                !g.drop_target([x + g.size * 0.5, icon_y], 0, false, count)
                    .unwrap()
                    .merge
            );
            assert!(!g.drop_target([x, icon_y], 0, true, count).unwrap().merge);
        }
    }
    #[test]
    fn crossing_a_gap_keeps_the_icon_in_place_and_highlights_it_immediately() {
        for screen in [[380., 360.], [1220., 790.], [3840., 2160.]] {
            let g = Grid::new(screen, 56);
            let mut movement = Movement::default();
            let now = Instant::now();
            let [x, y] = g.point(1);
            let top = y - g.icon_height() * 0.5;
            let gap = g.drop_target([x, top + g.size + g.icon_gap()], 0, false, 3);
            assert!(!gap.unwrap().merge);
            assert_eq!(movement.preview(gap, false, now), (None, true));
            let enter = now + Duration::from_millis(30);
            for pos in [
                [x, top + 0.5],
                [x + g.size * 0.49, top + g.size * 0.5],
                [x, top + g.size - 0.5],
            ] {
                let icon = g.drop_target(pos, 0, false, 3);
                assert!(icon.unwrap().merge);
                assert_eq!(movement.preview(icon, false, enter), (icon, false));
                assert!(!g.drop_target(pos, 0, true, 3).unwrap().merge);
            }
            assert_eq!(movement.preview(gap, false, enter), (None, true));
            let settled = enter + Duration::from_millis(150);
            assert_eq!(movement.preview(gap, false, settled), (gap, false));
            assert_eq!(movement.preview(gap, true, settled), (gap, false));
        }
    }
    #[test]
    fn created_folder_animates_from_the_target_and_consumes_the_drag() {
        let mut movement = Movement::default();
        let now = Instant::now();
        movement.position("a", [100., 80.], now);
        movement.position("b", [220., 80.], now);
        movement.merged("a", "b", "folder");
        assert_eq!(movement.items.len(), 1);
        let dest = [100., 80.];
        assert_eq!(movement.position("folder", dest, now), ([220., 80.], true));
        let settled = now + Duration::from_millis(200);
        assert_eq!(movement.position("folder", dest, settled), (dest, false));
    }
    #[test]
    fn folder_padding_turns_pages_without_extracting_an_app() {
        for screen in [[380., 360.], [1920., 1080.], [3840., 2160.]] {
            let g = Grid::new(screen, 56).folder(screen, 50);
            let [left, top, width, height] = g.folder_bounds();
            let y = top + height * 0.5;
            for (x, direction) in [(left + 4., -1), (left + width - 4., 1)] {
                assert!(!g.outside_folder(x, y));
                assert_eq!(g.drag_direction([x, y], screen[0], true), direction);
            }
            for slot in 0..g.rows * g.cols {
                assert_eq!(g.drag_direction(g.point(slot), screen[0], true), 0);
            }
        }
    }
    #[test]
    fn dropping_on_a_blank_cell_appends_and_previews_the_same_order() {
        let screen = [1280., 720.];
        let grid = Grid::new(screen, 56);
        for (g, folder) in [(grid, false), (grid.folder(screen, 18), true)] {
            let capacity = g.cols * g.rows;
            let count = capacity + 3;
            let [x, y] = g.point(capacity - 1);
            let cursor = [x, y - (g.icon_height() - g.size) * 0.5];
            let hit = g.drop_target(cursor, 1, folder, count).unwrap();
            assert!(!hit.merge);
            assert_eq!(hit.index, count - 1);
            assert!(g.drop_target(cursor, 0, folder, 0).is_none());
            let mut saved = (0..count).map(|i| i.to_string()).collect::<Vec<_>>();
            super::reorder(&mut saved, "0", &hit.index.to_string());
            for (slot, name) in saved.iter().enumerate() {
                assert_eq!(*name, reflow(slot, hit.index, 0).to_string());
            }
        }
    }
    #[test]
    fn drag_moves_only_the_icons_between_the_two_slots() {
        assert_eq!(
            (0..6).map(|i| reflow(i, 1, 4)).collect::<Vec<_>>(),
            [0, 4, 1, 2, 3, 5]
        );
        assert_eq!(
            (0..6).map(|i| reflow(i, 4, 1)).collect::<Vec<_>>(),
            [0, 2, 3, 4, 1, 5]
        );
    }
    #[test]
    fn a_drag_across_pages_previews_exactly_the_committed_layout() {
        for n in [1, 15, 35, 36, 96, 97, 127] {
            let original = (0..n).collect::<Vec<_>>();
            for from in 0..n {
                for to in 0..n {
                    let mut saved = original.clone();
                    let app = saved.remove(from);
                    saved.insert(to, app);
                    for (slot, expected) in saved.iter().enumerate() {
                        assert_eq!(reflow(slot, to, from), *expected);
                        assert_eq!(reflow(*expected, from, to), slot);
                    }
                }
            }
        }
    }

    #[test]
    fn scaled_layouts_leave_space_for_title_dots_dock_and_hit_targets() {
        for [width, height] in [
            [1280., 720.],
            [380., 360.],
            [640., 360.],
            [768., 432.],
            [1366., 768.],
            [1920., 1080.],
            [2560., 1440.],
            [3840., 2160.],
            [5120., 1440.],
            [1080., 1920.],
            [3440., 1440.],
            [2160., 3840.],
        ] {
            for ratio in 4..=12 {
                let scale = ratio as f32 / 4.;
                let screen = [width / scale, height / scale];
                if screen[1] < 360. || screen[0] < 380. {
                    continue;
                }
                for dock in [32, 44, 56, 64, 72] {
                    let base = Grid::new(screen, dock);
                    for count in [0, 1, 4, 6, 9, 12, 15, 16, 56, 125] {
                        let g = if count == 0 {
                            base
                        } else {
                            base.folder(screen, count)
                        };
                        assert!(g.left >= 0. && g.cell > g.size);
                        assert!(
                            g.icon_height() + 2. <= g.row,
                            "{screen:?} {dock} {count} h={} row={}",
                            g.icon_height(),
                            g.row
                        );
                        assert!(g.top + g.row * g.rows as f32 <= screen[1] - dock as f32 - 18.);
                        if count == 0 || count > g.rows * g.cols {
                            assert!(g.dots + 11. < screen[1] - dock as f32 - 24.);
                        }
                        if count > 0 {
                            let [x, y, w, h] = g.folder_bounds();
                            assert!(x >= 0. && x + w <= screen[0] + 0.5);
                            assert!(
                                y - 57. >= 26. && y + h <= screen[1] - dock as f32 - 18.,
                                "{screen:?} {dock} {count} y={y} h={h}"
                            );
                        }
                        for slot in 0..g.rows * g.cols {
                            let [x, y] = g.point(slot);
                            let icon = [x, y - (g.icon_height() - g.size) * 0.5];
                            let target =
                                g.drop_target(icon, 0, count > 0, g.rows * g.cols).unwrap();
                            assert_eq!(target.index, slot);
                            assert_eq!(target.merge, count == 0);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn retargeting_reorder_keeps_current_position() {
        let mut m = Movement::default();
        let t = Instant::now();
        m.position("app", [100., 120.], t);
        m.position("app", [230., 120.], t);
        let mid = t + Duration::from_millis(40);
        let (at, active) = m.position("app", [230., 120.], mid);
        assert!(active && at[0] > 100. && at[0] < 230.);
        assert_eq!(m.position("app", [100., 120.], mid).0, at);
        assert_eq!(
            m.position("app", [100., 120.], mid + Duration::from_millis(200)),
            ([100., 120.], false)
        );
    }
}
