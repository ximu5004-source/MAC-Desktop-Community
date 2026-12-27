use super::*;

type Point2 = [f32; 2];
type Rect = [f32; 4];

#[derive(Default)]
pub struct State {
    pub selected: HashSet<String>,
    pub positions: HashMap<String, Point2>,
    pub original: Vec<(String, Point2)>,
    pub scrolls: HashMap<String, ScrollHandle>,
    pub expanded: HashSet<String>,
    pub page: usize,
    last_selected: Option<String>,
    area: Option<Area>,
}
struct Area {
    from: Point2,
    to: Point2,
    clip: Rect,
    entries: Vec<(String, Rect)>,
    baseline: HashSet<String>,
    scroll: Option<ScrollHandle>,
}
fn offset(handle: &Option<ScrollHandle>) -> f32 {
    handle.as_ref().map_or(0., |h| h.offset().y.into())
}
fn rect([x, y]: Point2, [a, b]: Point2) -> Rect {
    [x.min(a), y.min(b), x.max(a), y.max(b)]
}
fn hits(a: Rect, b: Rect) -> bool {
    a[2] > b[0] && a[0] < b[2] && a[3] > b[1] && a[1] < b[3]
}
fn coords(p: Point<Pixels>) -> Point2 {
    [p.x.into(), p.y.into()]
}
impl State {
    pub fn hide_items(&mut self) {
        // A hidden item must not remain a shortcut target. Keep scroll offsets,
        // stack expansion and the current page when showing the same layout.
        self.selected.clear();
        self.positions.clear();
        self.original.clear();
        self.last_selected = None;
        self.area = None;
    }

    pub fn start(
        &mut self,
        e: &MouseDownEvent,
        entries: Vec<(String, Rect)>,
        clip: Rect,
        scroll: Option<ScrollHandle>,
    ) {
        if !e.modifiers.control && !e.modifiers.shift {
            self.selected.clear()
        }
        self.last_selected = None;
        let mut p = coords(e.position);
        p[1] -= offset(&scroll);
        self.area = Some(Area {
            from: p,
            to: p,
            entries,
            clip,
            scroll,
            baseline: self.selected.clone(),
        });
    }
    pub fn update(&mut self, position: Point<Pixels>) -> bool {
        let Some(area) = &mut self.area else {
            return false;
        };
        let [x, y] = coords(position);
        let [l, t, r, b] = area.clip;
        if let Some(handle) = &area.scroll {
            let dy = if y > b - 18. {
                -14.
            } else if y < t + 18. {
                14.
            } else {
                0.
            };
            if dy != 0. {
                let top = (handle.offset().y + px(dy)).clamp(-handle.max_offset().y, px(0.));
                handle.set_offset(point(px(0.), top));
            }
        }
        let next = [x.clamp(l, r), y.clamp(t, b) - offset(&area.scroll)];
        if next == area.to {
            return false;
        }
        area.to = next;
        let region = rect(area.from, area.to);
        self.selected.clone_from(&area.baseline);
        if region[2] - region[0] + region[3] - region[1] > 3. {
            self.selected.extend(
                area.entries
                    .iter()
                    .filter(|(_, bounds)| hits(region, *bounds))
                    .map(|(p, _)| p.clone()),
            );
        }
        true
    }
    pub fn overlay(&self) -> Option<Div> {
        let area = self.area.as_ref()?;
        let [l, t, r, b] = area.clip;
        let [x, y, x2, y2] = rect(area.from, area.to);
        let dy = offset(&area.scroll);
        let (x, y, x2, y2) = (x.max(l), (y + dy).max(t), x2.min(r), (y2 + dy).min(b));
        if x2 <= x || y2 <= y {
            return None;
        }
        Some(
            div()
                .absolute()
                .top(px(y))
                .left(px(x))
                .w(px(x2 - x))
                .h(px(y2 - y))
                .rounded(px(5.))
                .border_1()
                .border_color(rgba(0xc7e3ffed))
                .bg(rgba(0x4899fd46)),
        )
    }
    pub fn selecting(&self) -> bool {
        self.area.is_some()
    }
    pub fn stop(&mut self) -> bool {
        self.original.clear();
        self.area.take().is_some()
    }
    pub fn last_selected(&self) -> Option<&str> {
        self.last_selected
            .as_deref()
            .filter(|p| self.selected.contains(*p))
    }

    pub fn select(&mut self, p: &str, e: &MouseDownEvent) {
        if e.modifiers.control && self.selected.remove(p) {
            return;
        }
        if !e.modifiers.control && !e.modifiers.shift && !self.selected.contains(p) {
            self.selected.clear()
        }
        self.last_selected = Some(p.to_owned());
        self.selected.insert(p.to_owned());
    }
    pub fn drag(&mut self) {
        self.original = self
            .positions
            .iter()
            .filter(|(p, _)| self.selected.contains(*p))
            .map(|(p, v)| (p.clone(), *v))
            .collect()
    }
    pub fn batch(&self, path: &str) -> Vec<String> {
        if !self.selected.contains(path) {
            return vec![path.to_owned()];
        }
        let mut list: Vec<_> = self.selected.iter().cloned().collect();
        list.sort();
        list
    }
}
fn kind(p: &str) -> &'static str {
    match Path::new(p)
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
        .as_str()
    {
        "zip" | "7z" | "rar" | "gz" | "tar" | "xz" => "压缩文件",
        "mp3" | "wav" | "aac" | "flac" | "ogg" | "m4a" | "wma" => "音频",
        "mp4" | "avi" | "mov" | "webm" | "m4v" | "mkv" | "wmv" | "mpeg" | "mpg" => "影片",
        "pdf" => "PDF 文稿",
        _ => ["应用程序", "图像", "文稿", "其他文件"][Layout::category(p)],
    }
}
fn cell(index: usize, rows: usize, sw: f32) -> Point2 {
    [
        sw - 112. - (index / rows) as f32 * 105.,
        46. + (index % rows) as f32 * 105.,
    ]
}
fn place_icons(
    saved: impl Iterator<Item = Option<Point2>>,
    rows: usize,
    capacity: usize,
    [sw, sh]: Point2,
) -> Vec<Point2> {
    let rect = |[x, y]: Point2| [x, y, x + 98., y + 98.];
    let mut occupied = Vec::new();
    let positions: Vec<_> = saved
        .map(|value| {
            let [x, y] = value?;
            let p = [x.clamp(0., sw - 100.), y.clamp(36., sh - 112.)];
            if occupied.iter().any(|r| hits(*r, rect(p))) {
                return None;
            }
            occupied.push(rect(p));
            Some(p)
        })
        .collect();
    let mut available = (0..capacity)
        .map(|i| cell(i, rows, sw))
        .filter(|p| !occupied.iter().any(|r| hits(*r, rect(*p))));
    let n = positions.len();
    positions
        .into_iter()
        .map(|p| p.or_else(|| available.next()))
        .collect::<Option<Vec<_>>>()
        .unwrap_or_else(|| (0..n).map(|i| cell(i, rows, sw)).collect())
}
impl Desktop {
    pub fn mac_icons(&mut self, mut board: Div, w: &Window, cx: &Context<Self>) -> Div {
        let [sw, sh] = self.screen;
        let rows = (((sh - 136.) / 105.) as usize).max(1);
        let capacity = rows * (((sw - 16.) / 105.) as usize).max(1);
        let mut ordered = self.files.items.clone();
        ordered.sort_by_cached_key(|e| e.name.to_lowercase());
        let mut stacks = std::collections::BTreeMap::<&str, Vec<Entry>>::new();
        let mut tiles = Vec::new();
        for e in ordered {
            if !self.layout.stacked
                || e.path.starts_with("::")
                || self.files.directories.contains(&e.path)
            {
                tiles.push((e, None));
            } else {
                stacks.entry(kind(&e.path)).or_default().push(e);
            }
        }
        for (name, items) in stacks {
            if items.len() == 1 {
                tiles.push((items[0].clone(), None));
                continue;
            }
            let key = name.to_owned();
            let open = self.selection.expanded.contains(&key);
            tiles.push((
                Entry {
                    name: key.clone(),
                    path: String::new(),
                },
                Some((items.clone(), open)),
            ));
            if open {
                tiles.extend(items.into_iter().map(|e| (e, None)))
            }
        }
        let pages = tiles.len().div_ceil(capacity).max(1);
        self.selection.page = self.selection.page.min(pages - 1);
        let page = self.selection.page;
        let visible = tiles
            .into_iter()
            .skip(page * capacity)
            .take(capacity)
            .collect::<Vec<_>>();
        let positions = place_icons(
            visible.iter().map(|(e, _)| {
                if self.layout.stacked {
                    None
                } else {
                    self.layout.mac_positions.get(&e.path).copied()
                }
            }),
            rows,
            capacity,
            [sw, sh],
        );
        for (i, ((e, stack), pos)) in visible.into_iter().zip(positions).enumerate() {
            if let Some((items, open)) = stack {
                let key = e.name.clone();
                let mut face = div().relative().size(px(66.));
                for (n, item) in items.iter().take(3).enumerate().rev() {
                    face = face.child(
                        div()
                            .absolute()
                            .left(px(n as f32 * 6.))
                            .top(px(12. - n as f32 * 6.))
                            .opacity(1. - n as f32 * 0.18)
                            .child(self.art(&item.path, 53.)),
                    );
                }
                board = board.child(
                    div()
                        .id(("desktop-stack", i))
                        .absolute()
                        .left(px(pos[0]))
                        .top(px(pos[1]))
                        .w(px(100.))
                        .h(px(92.))
                        .flex()
                        .flex_col()
                        .gap(px(5.))
                        .items_center()
                        .rounded(px(12.))
                        .cursor_pointer()
                        .hover(|s| s.bg(rgba(0xffffff24)))
                        .when(open, |s| s.bg(rgba(0x2384f55e)))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(move |d, _, _, cx| {
                            if !d.selection.expanded.remove(&key) {
                                d.selection.expanded.insert(key.clone());
                            }
                            d.selection.selected.clear();
                            d.refresh_board(cx);
                        }))
                        .child(face)
                        .child(
                            div()
                                .text_color(rgb(0xffffff))
                                .text_size(px(12.))
                                .bg(rgba(0x13192280))
                                .px(px(5.))
                                .rounded(px(5.))
                                .child(format!(
                                    "{}  {} {}",
                                    e.name,
                                    items.len(),
                                    if open { "⌃" } else { "⌄" }
                                )),
                        ),
                );
            } else {
                if self.layout.stacked {
                    let id = SharedString::from(format!("stack-entry-{}", e.path));
                    let icon = self.shortcut(e, i, pos, w, cx);
                    board = board.child(icon.with_animation(
                        id,
                        Animation::new(Duration::from_millis(215)),
                        move |d, t| {
                            let k = motion::curve(t, 0.15, 0.78, 0.2, 1.);
                            d.opacity(k).top(px(pos[1] - 9. * (1. - k)))
                        },
                    ));
                } else {
                    board = board.child(self.shortcut(e, i, pos, w, cx));
                }
            }
        }
        if pages > 1 {
            let mut nav = div()
                .absolute()
                .right(px(22.))
                .bottom(px(62.))
                .rounded_full()
                .bg(rgba(0x10151dbb))
                .flex()
                .occlude();
            for i in 0..pages {
                nav = nav.child(
                    div()
                        .id(("desk-page", i))
                        .cursor_pointer()
                        .px(px(9.))
                        .py(px(4.))
                        .text_color(if i == page {
                            rgb(0xffffff)
                        } else {
                            rgb(0xa5a6ac)
                        })
                        .child((i + 1).to_string())
                        .on_click(cx.listener(move |d, _, _, cx| {
                            d.selection.page = i;
                            d.selection.selected.clear();
                            cx.notify()
                        })),
                );
            }
            board = board.child(nav);
        }
        board
    }
}
#[cfg(test)]
mod tests {
    use super::{cell, hits, kind, place_icons, rect};
    #[test]
    fn smaller_screen_repositions_colliding_icons() {
        let icons = place_icons(
            [Some([1024., 46.]), Some([1270., 46.]), None].into_iter(),
            4,
            28,
            [800., 600.],
        );
        assert_eq!(icons, [[700., 46.], [688., 151.], [688., 256.]]);
    }

    #[test]
    fn columns_start_at_upper_right() {
        assert_eq!(cell(0, 2, 1000.), [888., 46.]);
        assert_eq!(cell(1, 2, 1000.), [888., 151.]);
        assert_eq!(cell(2, 2, 1000.), [783., 46.])
    }
    #[test]
    fn reverse_marquee_and_stack_kind() {
        let r = rect([30., 35.], [10., 5.]);
        assert!(hits(r, [8., 4., 12., 7.]));
        assert!(!hits(r, [32., 6., 45., 22.]));
        assert_eq!(kind("TEST.ZIP"), "压缩文件");
        assert_eq!(kind("a.PNG"), "图像")
    }
}
