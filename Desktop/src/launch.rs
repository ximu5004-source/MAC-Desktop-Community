use super::*;
mod animation;
mod captions;
mod catalogue;
mod list;
pub(crate) use catalogue::{app_names, favorite_ids, installed};
mod organize;
mod paging;
#[cfg(test)]
mod view_tests;
pub(crate) use organize::store_games;
use workspace::Action as A;
#[derive(Default)]
pub struct State {
    pub folder: Option<String>,
    pub edit: bool,
    pub(super) closing: Option<Instant>,
    movement: animation::Movement,
    captions: captions::Cache,
    results: list::Results,
    pub parent_page: usize,
    pub edge: isize,
    edge_timer: Option<Task<()>>,
    pager: paging::Pager,
    timing: diagnostics::Timing,
    #[cfg(test)]
    pub(crate) renders: Vec<Instant>,
    pub(crate) reveal: f32,
    pub(crate) direct_preview: bool,
    opened: Option<Instant>,
    navigated: bool,
    pub(crate) edit_title: bool,
    pub rename: Option<String>,
}
// The grid and its drag avatar share the same snapshot, including missing
// icons. A folder's miniatures must not switch positions when lifted.
#[derive(Clone)]
enum Artwork {
    Icon(Option<art::Picture>),
    Folder(Vec<Option<art::Picture>>),
}
impl Artwork {
    fn paint(&self, size: f32) -> AnyElement {
        let icon = |image: &Option<art::Picture>, size| match image {
            Some(pic) => picture(pic.clone(), size),
            None => tile(Icon::FtApp, size, 0x5266dc),
        };
        match self {
            Self::Icon(image) => icon(image, size),
            Self::Folder(contents) => {
                let mut card = folder_tile(size);
                for (idx, image) in contents.iter().enumerate() {
                    card = card.child(miniature(size, idx, icon(image, size * 0.246)));
                }
                card.into_any_element()
            }
        }
    }
}
struct Drag {
    art: Artwork,
    offset: Point<Pixels>,
    size: f32,
}
impl Render for Drag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let size = self.size;
        let offset = self.offset;
        let art = self.art.clone();
        div().size(px(size)).with_animation(
            "launch-drag-lift",
            Animation::new(Duration::from_millis(140)),
            move |d, t| {
                let k = motion::curve(t, 0.2, 0.77, 0.25, 1.);
                let s = size * (1. + 0.10 * k);
                // GPUI anchors the avatar at the original cell, including its
                // caption. Keep the lifted icon over the actual drop point.
                d.child(
                    div()
                        .absolute()
                        .left(offset.x - px(s * 0.5))
                        .top(offset.y - px(s * 0.5 + 6. * k))
                        .opacity(0.94)
                        .child(art.paint(s)),
                )
            },
        )
    }
}
fn folder_tile(size: f32) -> Div {
    div()
        .relative()
        .size(px(size))
        .rounded(px(size * 0.23))
        .bg(linear_gradient(
            152.,
            linear_color_stop(rgba(0xffffff65), 0.),
            linear_color_stop(rgba(0xf3f6ff31), 1.),
        ))
        .border_1()
        .border_color(rgba(0xffffff35))
}
fn miniature(size: f32, index: usize, icon: AnyElement) -> Div {
    let offset = |n: usize| px(size * (0.083 + n as f32 * 0.283));
    div()
        .absolute()
        .left(offset(index % 3))
        .top(offset(index / 3))
        .child(icon)
}
fn button(name: &'static str, action: A, cx: &Context<Desktop>) -> Stateful<Div> {
    div()
        .id(name)
        .flex()
        .items_center()
        .justify_center()
        .h(px(32.))
        .px(px(11.))
        .rounded(px(10.))
        .cursor_pointer()
        .hover(|d| d.bg(theme::wash_strong()))
        .on_click(cx.listener(move |d, _, w, cx| {
            cx.stop_propagation();
            d.dispatch(action.clone(), w, cx)
        }))
        .child(name)
}
impl Layout {
    pub fn create_group(&mut self, name: &str, items: Vec<String>) -> String {
        let mut n = self.launch_folders.len();
        loop {
            let key = format!("folder:local-{n}");
            if !self.launch_folders.contains_key(&key) {
                self.launch_folders.insert(
                    key.clone(),
                    favorites::Folder {
                        name: name.to_string(),
                        items,
                    },
                );
                return key;
            }
            n += 1;
        }
    }
    /// Returns the final slot in the visible order, after removing the source.
    fn arrange(
        &mut self,
        order: &mut Vec<String>,
        src: &str,
        target: &str,
        combine: bool,
    ) -> Option<usize> {
        if src.eq_ignore_ascii_case(target) {
            return None;
        }
        if !combine {
            return reorder(order, src, target);
        }
        let from = order.iter().position(|p| p == src)?;
        let to = order.iter().position(|p| p == target)?;
        let index = to - usize::from(from < to);
        let incoming = if let Some(f) = self.launch_folders.remove(src) {
            self.favorites.retain(|p| p != src);
            self.launch_order.retain(|p| p != src);
            f.items
        } else {
            vec![src.to_string()]
        };
        order.remove(from);
        if let Some(f) = self.launch_folders.get_mut(target) {
            for path in incoming {
                if !f.items.iter().any(|p| p.eq_ignore_ascii_case(&path)) {
                    f.items.push(path)
                }
            }
        } else {
            let mut items = vec![target.to_string()];
            items.extend(incoming);
            let key = self.create_group("新建文件夹", items);
            order[index] = key;
        }
        Some(index)
    }
}
fn reorder(v: &mut Vec<String>, src: &str, dst: &str) -> Option<usize> {
    let from = v.iter().position(|p| p == src)?;
    let to = v.iter().position(|p| p == dst)?;
    let item = v.remove(from);
    v.insert(to, item);
    Some(to)
}
const SEARCH_HEIGHT: f32 = 34.;
const TABS_HEIGHT: f32 = 36.;
const TAB_WIDTH: f32 = 108.;
const TABS_WIDTH: f32 = TAB_WIDTH * 2. + 8.;
const HEADER_GAP: f32 = 16.;

#[derive(Clone, Copy)]
struct Grid {
    cols: usize,
    rows: usize,
    cell: f32,
    row: f32,
    size: f32,
    left: f32,
    top: f32,
    dots: f32,
    search: f32,
}
/// Keep short edition or architecture markers intact when names share a
/// long prefix. A long parenthesized title still gets the ordinary ellipsis.
fn edition_label(name: &str) -> Option<(&str, &str)> {
    let close = name.chars().next_back()?;
    let open = match close {
        ')' => '(',
        '）' => '（',
        ']' => '[',
        _ => return None,
    };
    let (prefix, suffix) = name.split_at(name.rfind(open)?);
    let prefix = prefix.trim_end();
    let width = suffix
        .chars()
        .map(|ch| if ch.is_ascii() { 1 } else { 2 })
        .sum::<usize>();
    (!prefix.is_empty() && (3..=10).contains(&width)).then_some((prefix, suffix))
}
impl Grid {
    fn new([sw, sh]: [f32; 2], dock: u32) -> Self {
        let cols = if sw >= 3300. {
            12
        } else if sw >= 2300. {
            11
        } else if sw >= 1780. {
            9
        } else if sw >= 1080. {
            8
        } else if sw >= 850. {
            7
        } else if sw >= 720. {
            6
        } else if sw >= 500. {
            5
        } else {
            4
        };
        let rows = if sh >= 1400. {
            8
        } else if sh >= 1220. {
            7
        } else if sh >= 940. {
            6
        } else if sh >= 690. {
            5
        } else if sh >= 555. {
            4
        } else {
            3
        };
        let bottom = dock.clamp(32, 72) as f32 + 33.;
        let dots = sh - bottom - (sh * 0.04).clamp(21., 60.);
        let search = (sh * 0.052).clamp(34., 95.);
        let top = search + SEARCH_HEIGHT + HEADER_GAP + TABS_HEIGHT + (sh * 0.013).clamp(8., 21.);
        // Keep a full label and its drag target even on a scaled laptop display.
        let rows = rows.min(((dots - top - 5.) / 60.).floor().max(1.) as usize);
        let row = (dots - top - 5.) / rows as f32;
        // A short display can still have room for readable, distinct titles.
        let cell = (sw * 0.834 / cols as f32).min((row * 1.32).clamp(102., 248.));
        let size = (row * 0.536).min(cell * 0.54).clamp(28., 104.);
        Self {
            cols,
            rows,
            cell,
            row,
            size,
            left: (sw - cols as f32 * cell) * 0.5,
            top,
            dots,
            search,
        }
    }
    fn folder(mut self, [sw, _]: [f32; 2], count: usize) -> Self {
        // A small folder should not spread one row across the entire display.
        let cols = count.clamp(3, 5).min(self.cols);
        let available = (self.dots - self.top - 28.).max(60.);
        let rows = count
            .div_ceil(cols)
            .clamp(1, 3)
            .min(self.rows)
            .min((available / 60.).floor() as usize);
        let center = (self.top + self.dots - if count > rows * cols { 28. } else { 0. }) * 0.5;
        self.cell = self.cell.clamp(98., 178.).min((sw - 54.) / cols as f32);
        self.row = self.row.min(164.).min(available / rows as f32);
        self.size = self.size.min(self.row * 0.56).min(self.cell * 0.60);
        self.cols = cols;
        self.rows = rows;
        self.left = (sw - self.cell * cols as f32) * 0.5;
        self.top = center - self.row * rows as f32 * 0.5;
        self.dots = self.top + self.row * rows as f32 + 28.;
        self
    }
    fn folder_bounds(&self) -> [f32; 4] {
        let pad = if self.rows == 1 { 19. } else { 13. };
        [
            self.left - pad,
            self.top - pad,
            self.cell * self.cols as f32 + pad * 2.,
            self.row * self.rows as f32 + pad * 2.,
        ]
    }
    fn outside_folder(&self, x: f32, y: f32) -> bool {
        let [l, t, w, h] = self.folder_bounds();
        x < l || x > l + w || y < t || y > t + h
    }

    fn label_width(&self) -> f32 {
        (self.cell - 5.).min((self.size * 2.16).max(112.))
    }
    fn icon_gap(&self) -> f32 {
        (self.row * 0.058).clamp(4., 11.)
    }
    fn center(&self, col: usize) -> f32 {
        self.left + (col as f32 + 0.5) * self.cell
    }
    fn visible(&self, x: f32, offset: f32, left: f32, width: f32) -> bool {
        // Both pages slide within the same clip, including a folder's smaller
        // viewport. Keep the shadow and a little lead for icons about to enter.
        let x = x - left + offset * width;
        let margin = self.label_width() * 0.5 + 16.;
        x + margin > 0. && x - margin < width
    }
}

impl Desktop {
    fn launch_grid(&self) -> Grid {
        let g = Grid::new(self.screen, self.layout.dock_size);
        if let Some(key) = self.launch.folder.as_ref()
            && let Some(group) = self.layout.launch_folders.get(key)
        {
            let count = self
                .launch
                .results
                .folder_len(key, self.favorites)
                .unwrap_or_else(|| {
                    group
                        .items
                        .iter()
                        .filter(|p| {
                            self.favorites || self.app_names.contains_key(&p.to_lowercase())
                        })
                        .count()
                });
            g.folder(self.screen, count)
        } else {
            g
        }
    }
    pub(crate) fn begin_folder_title(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(group) = self.layout.launch_folders.get(key) {
            self.launch.edit_title = true;
            self.input.update(cx, |t, cx| {
                t.set_text(&group.name, cx);
                t.select_all_text(cx);
            });
            w.focus(&self.input.focus_handle(cx), cx);
            cx.notify();
        }
    }

    pub(crate) fn finish_folder_title(&mut self, save: bool, cx: &mut Context<Self>) -> bool {
        if !self.launch.edit_title {
            return false;
        }
        let name = self.query(cx);
        if save
            && !name.is_empty()
            && let Some(group) = self
                .launch
                .folder
                .as_ref()
                .and_then(|key| self.layout.launch_folders.get_mut(key))
            && group.name != name
        {
            group.name = name;
            self.save();
        }
        self.launch.edit_title = false;
        self.clear(cx);
        cx.notify();
        true
    }

    pub(crate) fn reset_launch_input(&mut self, cx: &App) {
        if self.launch.edit_title {
            return;
        }
        self.launch.pager = Default::default();
        self.launch.movement = Default::default();
        self.launch.navigated = false;
        if !self.query(cx).is_empty() {
            self.launch.folder = None;
        }
        self.launch_page = 0;
        self.selected = 0;
    }

    pub(crate) fn leave_launch_folder(&mut self) {
        self.launch.folder = None;
        self.launch_page = self.launch.parent_page;
        self.selected = self.launch_page * self.geometry().1;
        self.launch.navigated = false;
        self.launch.pager = Default::default();
        self.launch.opened = None;
        self.launch.movement = Default::default();
    }

    pub(super) fn preload_launch_icons(&mut self) {
        let grid = Grid::new(self.screen, self.layout.dock_size);
        let capacity = grid.rows * grid.cols;
        let mut paths = Vec::new();
        let mut seen = HashSet::new();
        for personal in [self.layout.launch_personal, !self.layout.launch_personal] {
            let order = self.layout.visible_order(&self.apps, personal);
            for path in order.iter().take(256) {
                if let Some(group) = self.layout.launch_folders.get(path) {
                    for item in group.items.iter().take(9) {
                        if seen.insert(item.to_lowercase()) {
                            paths.push(item.clone());
                        }
                    }
                } else if seen.insert(path.to_lowercase()) {
                    paths.push(path.clone());
                }
            }
        }
        self.icons.prime(paths, capacity, &self.queue);
    }
    pub fn geometry(&self) -> (usize, usize) {
        let g = self.launch_grid();
        (g.cols, g.cols * g.rows)
    }
    pub(crate) fn launch_keys(
        &mut self,
        event: &KeyDownEvent,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.panel != Panel::Launch || self.menu.is_some() || self.launch.edit_title {
            return;
        }
        let k = &event.keystroke;
        if k.key == "escape" && self.launch.movement.source.is_some() {
            self.cancel_launch_drag();
            cx.stop_active_drag(w);
            cx.stop_propagation();
            return;
        }
        let ctrl = k.modifiers.control || k.modifiers.platform;
        self.navigate_launch(k.key.as_str(), ctrl, w, cx);
    }
    fn navigate_launch(&mut self, key: &str, ctrl: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.menu.is_some() || self.launch.closing.is_some() {
            return;
        }
        if key == "escape" {
            self.back(w, cx);
        } else if matches!(key, "pageup" | "pagedown") || ctrl && matches!(key, "left" | "right") {
            let pages = self.filtered(cx).len().div_ceil(self.geometry().1).max(1);
            let delta = if matches!(key, "left" | "pageup") {
                -1
            } else {
                1
            };
            let page = self.launch_page.saturating_add_signed(delta).min(pages - 1);
            if page != self.launch_page {
                self.dispatch(A::LaunchPage(page), w, cx);
            }
        } else if matches!(key, "up" | "down")
            || (matches!(key, "left" | "right") && self.query(cx).is_empty())
        {
            let (cols, capacity) = self.geometry();
            let delta = match key {
                "left" => -1,
                "right" => 1,
                "up" => -(cols as isize),
                _ => cols as isize,
            };
            self.selected = self
                .selected
                .saturating_add_signed(delta)
                .min(self.filtered(cx).len().saturating_sub(1));
            let page = self.selected / capacity;
            self.launch
                .pager
                .shift(self.launch_page, page, Instant::now());
            self.launch_page = page;
            self.launch.navigated = true;
            w.refresh();
        } else {
            return;
        }
        cx.stop_propagation();
    }

    fn drag_edge(&mut self, direction: isize, pages: usize, w: &Window, cx: &mut Context<Self>) {
        if self.launch.edge == direction {
            return;
        }
        self.launch.edge = direction;
        self.launch.edge_timer = None;
        let Some(handle) = w.window_handle().downcast::<Self>() else {
            return;
        };
        if direction == 0 || pages <= 1 {
            return;
        }
        self.launch.edge_timer = Some(cx.spawn(async move |_, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(480))
                    .await;
                let next = handle.update(cx, |d, w, cx| {
                    if d.panel != Panel::Launch
                        || !cx.has_active_drag()
                        || d.launch.edge != direction
                    {
                        return false;
                    }
                    let n = d
                        .launch_page
                        .saturating_add_signed(direction)
                        .min(pages - 1);
                    if n == d.launch_page {
                        return false;
                    }
                    d.dispatch(A::LaunchPage(n), w, cx);
                    true
                });
                if !matches!(next, Ok(true)) {
                    break;
                }
            }
        }));
    }
    pub(super) fn invalidate_launch_list(&mut self) {
        self.launch.results.clear();
    }
    pub fn filtered(&mut self, cx: &App) -> std::sync::Arc<[Entry]> {
        let view = list::View {
            query: if self.launch.edit_title {
                String::new()
            } else {
                self.query(cx)
            },
            folder: self.launch.folder.clone(),
            personal: self.favorites,
            edit: self.launch.edit,
        };
        self.launch
            .results
            .get(view, &self.layout, &self.apps, &self.app_names)
    }
    pub fn launch_item(&mut self, p: String, w: &mut Window, cx: &mut Context<Self>) {
        if self.launch.closing.is_some() || self.finish_folder_title(true, cx) {
            return;
        }
        if self.layout.launch_folders.contains_key(&p) {
            self.launch.parent_page = self.launch_page;
            self.launch.pager = Default::default();
            self.launch.navigated = false;
            self.launch.movement = Default::default();
            self.launch.opened = None;
            self.launch.folder = Some(p);
            self.launch_page = 0;
            self.selected = 0;
            self.clear(cx);
            cx.notify();
        } else if self.launch.edit {
            self.dispatch(A::Favorite(p), w, cx)
        } else {
            let target = self.dock_target(&p);
            if dock_apps::Messenger::from_path(target).is_some()
                || target.to_ascii_lowercase().ends_with(".lnk")
            {
                self.click_app(
                    usize::MAX,
                    Some(&p),
                    A::Open(p.clone()),
                    dock_apps::AppClick::Launchpad,
                    w,
                    cx,
                );
            } else {
                self.dispatch(A::Open(p), w, cx)
            }
        }
    }
    fn entry_art(&mut self, path: &str) -> Artwork {
        // Share composed artwork with the Dock. No path probes on the UI thread.
        if let Some(group) = self.layout.launch_folders.get(path) {
            let children: Vec<_> = group
                .items
                .iter()
                .filter(|child| {
                    self.favorites || self.app_names.contains_key(&child.to_lowercase())
                })
                .take(9)
                .map(|path| self.icons.request(path, &self.queue))
                .collect();
            if children.is_empty() {
                Artwork::Icon(Some(crate::art::folder::image(0)))
            } else {
                Artwork::Folder(children)
            }
        } else {
            Artwork::Icon(self.icons.request(path, &self.queue))
        }
    }
    pub(crate) fn launch_covers_desktop(&self) -> bool {
        self.panel == Panel::Launch
            && self.launch.closing.is_none()
            && (self.launch.direct_preview || self.launch.reveal >= 1.)
    }
    pub fn launchpad(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        #[cfg(test)]
        {
            self.launch.renders.push(Instant::now());
        }
        let [sw, sh] = self.screen;
        let apps = self.filtered(cx);
        let g = self.launch_grid();
        let capacity = g.cols * g.rows;
        let pages = apps.len().div_ceil(capacity).max(1);
        self.launch_page = self.launch_page.min(pages - 1);
        let start = self.launch_page * capacity;
        let query = self.query(cx);
        let typed = !query.is_empty() && !self.launch.edit_title;
        let folder = self.launch.folder.clone();
        let edit = self.launch.edit;
        let exit = self.launch_exit(w);
        let now = Instant::now();
        self.launch
            .movement
            .prepare(cx.has_active_drag(), self.launch_page);
        if !cx.has_active_drag() {
            self.launch.edge = 0;
            self.launch.edge_timer = None;
        }
        let source = self.launch.movement.source_index(&apps);
        let hit = source.filter(|_| !typed).and_then(|_| {
            g.drop_target(
                self.launch.movement.cursor,
                self.launch_page,
                folder.is_some(),
                apps.len(),
            )
        });
        let (hit, mut animating) = self.launch.movement.preview(hit, folder.is_some(), now);
        let drag_owner = cx.weak_entity();
        let mut root = div()
            .id("launch-root")
            .absolute()
            .inset_0()
            .occlude()
            .overflow_hidden()
            .text_color(rgb(0xffffff))
            .when(
                !self.launch.direct_preview || self.launch.closing.is_some(),
                |node| node.child(glass::launch_backdrop()),
            )
            .on_click(cx.listener(|d, _, w, cx| {
                if !cx.has_active_drag()
                    && d.menu.is_none()
                    && d.panel == Panel::Launch
                    && !d.finish_folder_title(true, cx)
                {
                    d.back(w, cx);
                }
            }))
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|d, e: &MouseDownEvent, _, cx| d.launch_menu(e.position, cx)),
            )
            .on_drag_move::<String>(cx.listener(move |d, e: &DragMoveEvent<String>, w, cx| {
                let source = e.drag(cx);
                if d.launch.movement.source.as_ref() != Some(source) {
                    return;
                }
                d.launch.movement.cursor = [e.event.position.x.into(), e.event.position.y.into()];
                let [x, y] = d.launch.movement.cursor;
                let direction = if (0.0..sw).contains(&x) && (0.0..sh).contains(&y) {
                    g.drag_direction([x, y], sw, d.launch.folder.is_some())
                } else {
                    0
                };
                d.drag_edge(direction, pages, w, cx);
                w.refresh();
            }))
            // A drop outside this window has no hovered GPUI hitbox. Route the
            // captured release exactly once, before clicks or pin reordering.
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, _, w, _| {
                        w.on_mouse_event(move |e: &MouseUpEvent, phase, w, cx| {
                            if phase == DispatchPhase::Capture
                                && e.button == MouseButton::Left
                                && cx.has_active_drag()
                            {
                                let _ = drag_owner.update(cx, |d, cx| {
                                    if let Some(src) = d.launch.movement.source.take() {
                                        d.cancel_launch_drag();
                                        if e.click_count != 0
                                            && d.panel == Panel::Launch
                                            && d.launch.closing.is_none()
                                        {
                                            d.finish_launch_drag(&src, e.position, w, cx);
                                        }
                                        cx.stop_propagation();
                                    }
                                });
                            }
                        });
                    },
                )
                .absolute()
                .inset_0(),
            )
            .on_scroll(cx.listener(move |d, e: &ScrollEvent, w, cx| {
                if pages <= 1
                    || d.launch.edit_title
                    || d.launch.closing.is_some()
                    || d.menu.is_some()
                {
                    return;
                }
                let following = d.launch.pager.following();
                let Some(dir) = d.launch.pager.scroll(e, Instant::now()) else {
                    if following || d.launch.pager.following() {
                        w.refresh();
                    }
                    return;
                };
                let page = d.launch_page.saturating_add_signed(dir).min(pages - 1);
                if page != d.launch_page {
                    d.dispatch(A::LaunchPage(page), w, cx);
                }
            }));
        let search_width = (sw * 0.18).clamp(268., 344.).min(sw - 32.);
        let mut search =
            div()
                .id("launch-search-field")
                .absolute()
                .left(px((sw - search_width) * 0.5))
                .top(px(g.search))
                .w(px(search_width))
                .h(px(SEARCH_HEIGHT))
                .rounded_full()
                .border_1()
                .border_color(rgba(0xffffff45))
                .bg(if typed {
                    rgba(0x101822a6)
                } else {
                    rgba(0x0d141e63)
                })
                .shadow_sm()
                .text_color(rgb(0xffffff))
                .capture_action(cx.listener(|d, _: &text_input::WordLeft, w, cx| {
                    d.navigate_launch("left", true, w, cx)
                }))
                .capture_action(cx.listener(|d, _: &text_input::WordRight, w, cx| {
                    d.navigate_launch("right", true, w, cx)
                }))
                .capture_action(cx.listener(|d, _: &text_input::Left, w, cx| {
                    d.navigate_launch("left", false, w, cx)
                }))
                .capture_action(cx.listener(|d, _: &text_input::Right, w, cx| {
                    d.navigate_launch("right", false, w, cx)
                }))
                .capture_action(cx.listener(|d, _: &text_input::MenuUp, w, cx| {
                    d.navigate_launch("up", false, w, cx)
                }))
                .capture_action(cx.listener(|d, _: &text_input::MenuDown, w, cx| {
                    d.navigate_launch("down", false, w, cx)
                }))
                .flex()
                .items_center()
                .justify_center()
                .px(px(9.))
                .gap(px(7.))
                .cursor_text()
                .on_click(cx.listener(|d, _, w, cx| {
                    cx.stop_propagation();
                    w.focus(&d.input.focus_handle(cx), cx);
                }));
        if !typed {
            search = search.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .text_color(rgba(0xffffffcc))
                    .child(glyph(Icon::Search, 14., rgba(0xffffffd0)))
                    .child("搜索"),
            );
        }
        search = search.child(
            div()
                .flex_1()
                .min_w_0()
                .when(!typed, |n| n.opacity(0.))
                .child(self.input.clone()),
        );
        if typed {
            search = search.child(
                div()
                    .id("launch-clear")
                    .cursor_pointer()
                    .child(glyph(Icon::Close, 14., rgba(0xffffffcc)))
                    .on_click(cx.listener(|d, _, w, cx| {
                        cx.stop_propagation();
                        d.clear(cx);
                        d.reset_launch_input(cx);
                        w.focus(&d.input.focus_handle(cx), cx);
                        cx.notify()
                    })),
            );
        }
        // Keep horizontal paging inside the folder glass, including the outgoing page.
        let [clip_x, clip_y, page_width, page_height] = if folder.is_some() {
            g.folder_bounds()
        } else {
            [0., 0., sw, sh]
        };
        let mut viewport = div()
            .absolute()
            .left(px(clip_x))
            .top(px(clip_y))
            .w(px(page_width))
            .h(px(page_height))
            .overflow_hidden();
        let page_grid = || {
            div()
                .absolute()
                .top_0()
                .w(px(page_width))
                .h(px(page_height))
        };
        let mut grid = page_grid();
        if let Some(ref key) = folder
            && let Some(group) = self.layout.launch_folders.get(key)
        {
            let (name, id) = (group.name.clone(), key.clone());
            let [l, t, width, height] = g.folder_bounds();
            let editing = self.launch.edit_title;
            let title = div()
                .id("folder-title")
                .absolute()
                .top(px(t - 57.))
                .left(px(sw * 0.5 - 153.))
                .w(px(306.))
                .h(px(42.))
                .flex()
                .items_center()
                .justify_center()
                .cursor_text()
                .rounded(px(11.))
                .px(px(10.))
                .when(editing, |v| {
                    v.bg(rgba(0x171b27a0))
                        .border_1()
                        .border_color(rgba(0xffffff70))
                        .child(div().flex_1().min_w_0().child(self.input.clone()))
                })
                .when(!editing, |v| {
                    v.hover(|s| s.bg(rgba(0xffffff1f))).child(
                        div()
                            .text_size(px(24.))
                            .font_weight(FontWeight::MEDIUM)
                            .truncate()
                            .child(name),
                    )
                })
                .on_click(cx.listener(move |d, _, w, cx| {
                    cx.stop_propagation();
                    if !editing {
                        d.begin_folder_title(&id, w, cx);
                    }
                }));
            root = root.child(title);
            if !editing {
                // Keep the text input mounted for type-to-search in a folder.
                root = root.child(
                    div()
                        .absolute()
                        .top_0()
                        .w(px(1.))
                        .h(px(1.))
                        .overflow_hidden()
                        .opacity(0.)
                        .child(self.input.clone()),
                );
            }
            root = root
                .child(div().absolute().inset_0().bg(rgba(0x07112612)))
                .child(
                    glass::material(32., rgba(0x1824385e))
                        .absolute()
                        .left(px(l))
                        .top(px(t))
                        .w(px(width))
                        .h(px(height))
                        .shadow_lg()
                        .map(|d| {
                            let tween = motion::enter("launch-folder-in", 205, w, cx);
                            let k = motion::curve(tween, 0.18, 0.81, 0.18, 1.);
                            let inset = (1. - k) * 0.08;
                            d.opacity(k)
                                .left(px(l + inset * width * 0.5))
                                .top(px(t + inset * height * 0.5))
                                .w(px(width * (1. - inset)))
                                .h(px(height * (1. - inset)))
                        }),
                );
        } else {
            root = root.child(search);
        }
        if folder.is_none() {
            let y = g.search + SEARCH_HEIGHT + HEADER_GAP;
            if edit {
                root = root.child(
                    div()
                        .absolute()
                        .top(px(y))
                        .w_full()
                        .flex()
                        .justify_center()
                        .gap(px(14.))
                        .items_center()
                        .child("勾选要添加的应用")
                        .child(button("完成", A::AllApps(true), cx).bg(rgba(0x087fffe6))),
                );
            } else {
                let selection =
                    animation::selection(w, self.favorites, crate::motion::reduced(cx), now);
                let mut tabs = div()
                    .id("launch-tabs")
                    .absolute()
                    .left(px((sw - TABS_WIDTH) * 0.5))
                    .top(px(y))
                    .w(px(TABS_WIDTH))
                    .h(px(TABS_HEIGHT))
                    .p(px(3.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .bg(rgba(0x10162183))
                    .border_1()
                    .border_color(rgba(0xffffff38))
                    .shadow_sm()
                    .child(
                        div()
                            .absolute()
                            .top(px(3.))
                            .left(px(3. + selection * TAB_WIDTH))
                            .w(px(TAB_WIDTH))
                            .h(px(TABS_HEIGHT - 8.))
                            .rounded_full()
                            .bg(linear_gradient(
                                174.,
                                linear_color_stop(rgba(0xfffffffc), 0.),
                                linear_color_stop(rgba(0xeaf0f9e6), 1.),
                            ))
                            .border_1()
                            .border_color(rgba(0xffffffb0))
                            .shadow_sm(),
                    )
                    .on_click(cx.listener(|_, _, _, cx| cx.stop_propagation()));
                for (personal, label) in [(true, "我的应用"), (false, "全部应用")] {
                    let active = self.favorites == personal;
                    let under_thumb = personal == (selection < 0.5);
                    let ink = if under_thumb {
                        rgb(0x1b2636)
                    } else {
                        rgb(0xf8faff)
                    };
                    tabs = tabs.child(
                        div()
                            .id(label)
                            .cursor_pointer()
                            .w(px(TAB_WIDTH))
                            .h(px(TABS_HEIGHT - 8.))
                            .rounded_full()
                            .text_size(px(13.))
                            .text_color(ink)
                            .flex()
                            .items_center()
                            .justify_center()
                            .gap(px(6.))
                            .when(under_thumb, |d| d.font_weight(FontWeight::SEMIBOLD))
                            .when(!active, |d| d.hover(|d| d.bg(rgba(0xffffff1a))))
                            .when(personal, |d| {
                                d.child(
                                    div()
                                        .font_family("Segoe Fluent Icons")
                                        .text_size(px(14.))
                                        .child(if under_thumb { "\u{e735}" } else { "\u{e734}" }),
                                )
                            })
                            .when(!personal, |d| d.child(glyph(Icon::ViewGrid, 15., ink)))
                            .on_click(cx.listener(move |d, _, w, cx| {
                                cx.stop_propagation();
                                if !active {
                                    d.dispatch(A::AllApps(personal), w, cx);
                                }
                            }))
                            .child(label),
                    );
                }
                root = root.child(tabs);
                if self.favorites {
                    root = root.child(
                        button("＋ 添加", A::ChooseFavorites, cx)
                            .absolute()
                            .h(px(30.))
                            .rounded_full()
                            .top(px(y + 3.))
                            .left(px(sw * 0.5 + TABS_WIDTH * 0.5 + 10.))
                            .bg(rgba(0x10162183))
                            .border_1()
                            .border_color(rgba(0xffffff38))
                            .text_size(px(13.)),
                    );
                }
            }
        }
        if apps.is_empty() {
            grid = grid.child(
                div()
                    .absolute()
                    .top(px(
                        (page_height - 24.) * if folder.is_some() { 0.5 } else { 0.42 }
                    ))
                    .w_full()
                    .text_center()
                    .text_size(px(18.))
                    .child(if folder.is_some() {
                        "文件夹为空"
                    } else if typed {
                        "没有匹配的应用"
                    } else {
                        if self.favorites {
                            "点击「＋ 添加」选择常用应用"
                        } else {
                            if self.scanning_apps {
                                "正在读取应用…"
                            } else {
                                "暂时没有应用"
                            }
                        }
                    }),
            );
        }
        let (departing, incoming) = self.launch.pager.frames(self.launch_page, pages, now);
        if let Some((index, offset)) = departing {
            animating = true;
            let mut previous = page_grid().left(px(offset * page_width));
            for (slot, entry) in apps
                .iter()
                .skip(index * capacity)
                .take(capacity)
                .enumerate()
            {
                if self.launch.movement.source.as_ref() == Some(&entry.path) {
                    continue;
                }
                let [x, y] = g.point(slot);
                if !g.visible(x, offset, clip_x, page_width) {
                    continue;
                }
                let size = g.size;
                let width = g.label_width();
                let h = g.icon_height();
                let art = self.entry_art(&entry.path).paint(size);
                let cell = div()
                    .absolute()
                    .left(px(x - clip_x - width * 0.5))
                    .top(px(y - clip_y - h * 0.5))
                    .w(px(width))
                    .h(px(h + 2.))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap(px(g.icon_gap()))
                    .child(
                        div()
                            .flex_none()
                            .size(px(size))
                            .rounded(px(size * 0.24))
                            .shadow_sm()
                            .child(art),
                    )
                    .child(self.launch.captions.label(&g, &entry.name, false, w).0);
                previous = previous.child(cell);
            }
            viewport = viewport.child(previous);
        }
        // A cold preview can be visible while Windows is still enumerating apps.
        // Let the controls respond immediately, then animate the populated grid.
        let loading = self.launch.opened.is_none()
            && self.scanning_apps
            && self.apps.is_empty()
            && !self.favorites
            && apps.is_empty();
        let age = if loading {
            1.
        } else {
            let entered = self.launch.opened.get_or_insert(now);
            now.saturating_duration_since(*entered).as_secs_f32() / 0.215
        };
        let opening = 1. - motion::curve(age.min(1.), 0.18, 0.76, 0.22, 1.);
        animating |= age < 1.;
        let zoom = 1. - 0.085 * opening - 0.075 * exit;
        for slot in 0..capacity.min(apps.len().saturating_sub(start)) {
            // Map each visible slot back to its source. A move across a page
            // boundary brings in the neighboring page's icon, never a duplicate.
            let idx = match (source, hit) {
                (Some(src), Some(t)) if !t.merge => animation::reflow(start + slot, t.index, src),
                _ => start + slot,
            };
            let entry = &apps[idx];
            let moving = source == Some(idx);
            let merging = hit.is_some_and(|t| t.index == idx && t.merge && !moving);
            let dest = g.point(slot);
            let ([px0, py0], active) = self.launch.movement.position(&entry.path, dest, now);
            animating |= active;
            let x = sw * 0.5 + (px0 - sw * 0.5) * zoom;
            if departing.is_some() && !g.visible(x, incoming, clip_x, page_width) {
                continue;
            }
            let y = sh * 0.5 + (py0 - sh * 0.5) * zoom;
            let size = g.size * zoom;
            let h = g.icon_height();
            let width = g.label_width();
            let p = entry.path.clone();
            let target = p.clone();
            let art = self.entry_art(&p);
            let selected = self.selected == idx && (self.launch.navigated || typed);
            let title = if !merging {
                entry.name.as_str()
            } else if self.layout.launch_folders.contains_key(&p) {
                "加入文件夹"
            } else {
                "新建文件夹"
            };
            let (label, clipped) = self
                .launch
                .captions
                .label(&g, title, selected || merging, w);
            // GPUI retains tooltip and click state by element id. A folder and
            // its parent can have the same icon in slot zero at different points.
            let cell_id = {
                use std::hash::{DefaultHasher, Hash, Hasher};
                let mut id = DefaultHasher::new();
                (
                    self.favorites,
                    &folder,
                    &entry.path,
                    idx,
                    self.menu.is_some(),
                )
                    .hash(&mut id);
                id.finish()
            };
            let mut cell = div()
                .id(("lp-icon", cell_id))
                .when(moving, |d| d.opacity(0.))
                .when(merging, |d| {
                    let pad = (size * 0.14).clamp(4., 12.);
                    d.child(
                        div()
                            .absolute()
                            .left(px((width - size) * 0.5 - pad))
                            .top(px(-pad))
                            .size(px(size + pad * 2.))
                            .rounded(px(size * 0.24 + pad))
                            .bg(rgba(0xffffff47))
                            .border_2()
                            .border_color(rgba(0xffffffcf))
                            .shadow_md(),
                    )
                })
                .absolute()
                .left(px(x - clip_x - width * 0.5))
                .top(px(y - clip_y - h * 0.5))
                .w(px(width))
                .h(px(h + 2.))
                .flex()
                .flex_col()
                .items_center()
                .gap(px(g.icon_gap()))
                .active(|s| s.opacity(0.72))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, w, cx| {
                    cx.stop_propagation();
                    d.launch_item(p.clone(), w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        if d.layout.launch_folders.contains_key(&target) {
                            d.menu = Some(Menu {
                                pos: [e.position.x.into(), e.position.y.into()],
                                items: vec![
                                    ("重命名".into(), A::LaunchName(Some(target.clone()))),
                                    ("解散文件夹".into(), A::Ungroup(target.clone())),
                                ],
                            });
                            cx.notify()
                        } else if let Some(key) = d.launch.folder.clone() {
                            d.menu = Some(Menu {
                                pos: [e.position.x.into(), e.position.y.into()],
                                items: vec![
                                    ("移出文件夹".into(), A::Extract(key, target.clone())),
                                    ("固定到 Dock".into(), A::Pin(target.clone())),
                                ],
                            });
                            cx.notify()
                        } else {
                            d.item_menu(&target, e.position, cx);
                        }
                    }),
                )
                .child(
                    div()
                        .flex_none()
                        .size(px(size))
                        .rounded(px(size * 0.24))
                        .shadow_sm()
                        .when(selected, |d| d.shadow_lg().bg(rgba(0xffffff36)))
                        .child(art.paint(size)),
                )
                .child(label);
            if clipped
                && self.menu.is_none()
                && !cx.has_active_drag()
                && departing.is_none()
                && self.launch.closing.is_none()
            {
                let full = entry.name.clone();
                cell = cell.tooltip(move |_, cx| cx.new(|_| glass::Tip(full.clone())).into());
            }
            if edit {
                let pinned = self.layout.is_favorite(&entry.path);
                cell = cell.child(
                    div()
                        .absolute()
                        .top_0()
                        .right(px((width - size) * 0.5 - 3.))
                        .size(px(21.))
                        .rounded_full()
                        .border_1()
                        .border_color(rgba(0xffffffaa))
                        .flex()
                        .items_center()
                        .justify_center()
                        .when(pinned, |d| d.bg(theme::signal()).child("✓")),
                );
            } else if !self.launch.edit_title {
                let state = cx.weak_entity();
                cell = cell.on_drag(entry.path.clone(), move |src, offset, w, cx| {
                    // The threshold-crossing mouse move starts the drag before
                    // the root can receive its first DragMoveEvent.
                    let pos = w.mouse_position();
                    let _ = state.update(cx, |d, _| {
                        d.launch.movement.source = Some(src.clone());
                        d.launch.movement.cursor = [pos.x.into(), pos.y.into()];
                    });
                    cx.new(|_| Drag {
                        art: art.clone(),
                        size,
                        offset,
                    })
                });
            }
            grid = grid.child(cell);
        }
        let phase = if self.launch.closing.is_some() {
            Some("launch.close")
        } else if loading {
            Some("launch.prepare")
        } else if age < 1. {
            Some(if folder.is_some() {
                "launch.folder"
            } else {
                "launch.enter"
            })
        } else if departing.is_some() {
            Some("launch.page")
        } else if animating {
            Some("launch.reflow")
        } else {
            None
        };
        self.launch.timing.frame(phase, now);
        if animating {
            w.on_next_frame(|w, _| w.refresh());
        }
        root =
            root.child(viewport.child(grid.left(px(incoming * page_width)).opacity(1. - opening)));
        if pages > 1 {
            let mut dots = div()
                .absolute()
                .top(px(g.dots - 11.))
                .w_full()
                .flex()
                .items_center()
                .justify_center();
            let count = pages.min(13);
            let first = self
                .launch_page
                .saturating_sub(count / 2)
                .min(pages - count);
            for i in first..first + count {
                dots = dots.child(
                    div()
                        .id(("launch-dot", i))
                        .size(px(22.))
                        .flex()
                        .items_center()
                        .justify_center()
                        .cursor_pointer()
                        .on_click(cx.listener(move |d, _, w, cx| {
                            cx.stop_propagation();
                            d.dispatch(A::LaunchPage(i), w, cx)
                        }))
                        .child(
                            div()
                                .size(px(
                                    if (i == first && first > 0)
                                        || (i + 1 == first + count && i + 1 < pages)
                                    {
                                        4.
                                    } else {
                                        7.
                                    },
                                ))
                                .rounded_full()
                                .bg(if i == self.launch_page {
                                    rgb(0xffffff)
                                } else {
                                    rgba(0xffffff63)
                                }),
                        ),
                );
            }
            root = root.child(dots);
        }
        if exit > 0. {
            root = root.child(div().absolute().inset_0().occlude());
        }
        root.opacity((1. - exit) * motion::curve(self.launch.reveal, 0.2, 0.78, 0.3, 1.))
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::Layout;
    #[test]
    fn legacy_layout_preserves_favorites_and_discards_display_mode() {
        let layout: Layout = serde_json::from_str(
            r#"{"launch_full":true,"favorites":["a"],"mac_mode":true,"launch_folders":{"f":{"name":"应用","items":["b"]}}}"#,
        ).unwrap();
        assert!(layout.mac_mode);
        assert_eq!(layout.favorites, ["a"]);
        assert_eq!(layout.launch_folders["f"].items, ["b"]);
        assert!(
            serde_json::to_value(&layout)
                .unwrap()
                .get("launch_full")
                .is_none()
        );
    }

    #[test]
    fn combine_and_reorder() {
        let mut l = Layout {
            favorites: vec!["a".into(), "b".into(), "c".into()],
            ..Default::default()
        };
        let mut order = l.favorites.clone();
        l.arrange(&mut order, "a", "b", true);
        let key = order[0].clone();
        assert_eq!(l.launch_folders[&key].items, ["b", "a"]);
        super::reorder(&mut l.launch_folders.get_mut(&key).unwrap().items, "a", "b");
        assert_eq!(l.launch_folders[&key].items, ["a", "b"]);
        l.arrange(&mut order, "c", &key, true);
        assert_eq!(l.launch_folders[&key].items.len(), 3);
    }
}
