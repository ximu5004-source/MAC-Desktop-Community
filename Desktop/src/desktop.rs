use super::*;
use workspace::Action as A;
pub(crate) mod captions;
pub(crate) mod folder_colors;
mod folders;
pub(crate) use folders::Folder;
pub struct Move {
    pub key: String,
    pub rect: [f32; 4],
    pub origin: Point<Pixels>,
    pub resize: bool,
}
struct Group {
    key: String,
    title: String,
    items: Vec<Entry>,
    index: Option<usize>,
    collapsed: bool,
    rect: Option<[f32; 4]>,
}
struct IconDrag(String);
impl Render for IconDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .rounded(px(9.))
            .bg(art::surface())
            .p(px(7.))
            .child(self.0.clone())
    }
}
impl Desktop {
    fn groups(&self) -> (Vec<Group>, Vec<Entry>) {
        let mut groups = vec![];
        let mut loose = self.free_files();
        let config = &self.layout.organizer;
        for (i, b) in self.layout.boxes.iter().enumerate() {
            let saved = config.groups.iter().find(|it| it.name == b.name);
            let key = saved.map_or_else(|| format!("user:{}", b.name), |it| it.id.clone());
            let mut items: Vec<_> = b
                .paths
                .iter()
                .filter_map(|p| {
                    self.files
                        .items
                        .iter()
                        .find(|e| e.path.eq_ignore_ascii_case(p))
                        .cloned()
                })
                .collect();
            if let Some(info) = saved
                && let Some(cached) = self.mapped_boxes.get(&info.folder)
            {
                items.extend(cached.entries.items.iter().cloned())
            }
            groups.push(Group {
                key,
                title: b.name.clone(),
                items,
                index: Some(i),
                collapsed: b.collapsed,
                rect: saved.map(|it| it.rect),
            });
        }
        if self.layout.grouped {
            let mut buckets: Vec<Vec<Entry>> = vec![vec![]; 6];
            loose.retain(|e| {
                if e.path.starts_with("::") {
                    return true;
                }
                let dir = self.files.directories.contains(&e.path);
                let slot = if config.deskgo {
                    if dir {
                        4
                    } else if Layout::category(&e.path) == 0 {
                        return true;
                    } else {
                        5
                    }
                } else if dir {
                    4
                } else {
                    Layout::category(&e.path)
                };
                buckets[slot].push(e.clone());
                false
            });
            for (i, items) in buckets.into_iter().enumerate() {
                if items.is_empty() {
                    continue;
                }
                let title = [
                    "应用程序",
                    "照片与媒体",
                    "文稿",
                    "其他项目",
                    "文件夹",
                    "文件",
                ][i]
                    .to_string();
                let key = [
                    "apps",
                    "images",
                    "documents",
                    "other",
                    "deskgo-folders",
                    "deskgo-files",
                ][i]
                    .to_string();
                let saved = config.groups.iter().find(|g| g.id == key);
                let collapsed = self
                    .layout
                    .folded
                    .get(&key)
                    .copied()
                    .unwrap_or_else(|| saved.is_some_and(|g| g.collapsed));
                groups.push(Group {
                    key,
                    title,
                    items,
                    index: None,
                    collapsed,
                    rect: saved.map(|it| it.rect),
                });
            }
        }
        (groups, loose)
    }
    pub fn collection(&mut self, key: &str, w: &mut Window, cx: &mut Context<Self>) {
        if let Some(g) = self.groups().0.into_iter().find(|g| g.key == key) {
            self.folder = g.items;
            self.folder_name = g.title;
            self.folder_path.clear();
            self.stack.parents.clear();
            self.stack.root.clear();
            self.stack.search = false;
            self.stack.revision += 1;
            self.show(Panel::Folder, w, cx)
        }
    }
    pub fn move_panel(
        &mut self,
        key: String,
        rect: [f32; 4],
        resize: bool,
        e: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        if !self.layout.organizer.locked {
            self.move_card = Some(Move {
                key,
                rect,
                origin: e.position,
                resize,
            });
            cx.stop_propagation();
        }
    }
    pub fn drag_panel(&mut self, p: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(op) = &self.move_card else { return };
        let mut rect = op.rect;
        let [sw, sh] = self.screen;
        let dx = f32::from(p.x - op.origin.x);
        let dy = f32::from(p.y - op.origin.y);
        if dx.abs() + dy.abs() < 3. {
            return;
        }
        let snap = |x: f32| {
            if self.layout.organizer.snap {
                (x / 20.).round() * 20.
            } else {
                x
            }
        };
        if op.resize {
            rect[2] = snap(rect[2] + dx).clamp(180., (sw - rect[0]).max(180.));
            rect[3] = snap(rect[3] + dy).clamp(120., (sh - rect[1] - 12.).max(120.));
        } else {
            rect[0] = snap(rect[0] + dx).clamp(0., (sw - rect[2]).max(0.));
            rect[1] = snap(rect[1] + dy).clamp(34., (sh - rect[3]).max(34.));
        }
        if self.layout.card_bounds.get(&op.key) != Some(&rect) {
            self.layout.card_bounds.insert(op.key.clone(), rect);
            self.refresh_board(cx)
        }
    }
    fn group_menu(
        &mut self,
        key: String,
        index: Option<usize>,
        collapsed: bool,
        pos: Point<Pixels>,
        cx: &mut Context<Self>,
    ) {
        let mut items = vec![
            ("打开".to_string(), A::Collection(key.clone())),
            (
                if collapsed {
                    "展开整理盒"
                } else {
                    "折叠整理盒"
                }
                .into(),
                A::Fold(key, index, !collapsed),
            ),
            ("新建整理盒…".into(), A::MakeBox(None)),
            ("整理盒设置".into(), A::Page(Page::Desktop)),
        ];
        if let Some(i) = index {
            items.push(("解散整理盒并保留文件".into(), A::Remove(i)))
        }
        if !self.preview {
            native::popup(self.main_handle, true)
        }
        self.menu = Some(Menu {
            pos: [pos.x.into(), pos.y.into()],
            items,
        });
        cx.notify();
    }
    pub fn organizer(&mut self, mut board: Div, w: &Window, cx: &Context<Self>) -> Div {
        let [sw, sh] = self.screen;
        let (groups, loose) = self.groups();
        let gutter = self.widget_gutter().min((sw - 310.).max(0.));
        let rows = (((sh - 148.) / 100.) as usize).max(1);
        for (i, e) in loose.into_iter().enumerate() {
            let default = [
                gutter.max(12.) + (i / rows) as f32 * 102.,
                54. + (i % rows) as f32 * 100.,
            ];
            let [x, y] = self
                .layout
                .positions
                .get(&e.path)
                .copied()
                .unwrap_or(default);
            board = board.child(self.shortcut(
                e,
                i,
                [
                    if x < gutter { default[0] } else { x }.clamp(0., sw - 102.),
                    y.clamp(36., sh - 102.),
                ],
                w,
                cx,
            ));
        }
        let size = self.layout.organizer.size.clamp(30, 80) as f32;
        let width = size + 38.;
        let step = size + 62.;
        let alpha = ((100 - self.layout.organizer.alpha.min(88)) as f32 * 1.5 + 48.) as u32;
        let tint = if theme::is_dark() {
            0x19223200
        } else {
            0x26324800
        };
        let mut next = [sw - 308., 55.];
        for (i, group) in groups.into_iter().enumerate() {
            let mut rect = self
                .layout
                .card_bounds
                .get(&group.key)
                .copied()
                .or(group.rect)
                .unwrap_or([next[0], next[1], 290., 330.]);
            if rect[0] >= sw || rect[1] >= sh || rect[2] > sw || rect[3] > sh {
                rect = [next[0], next[1], 290., (sh - 143.).min(330.)];
            }
            rect[2] = rect[2].clamp(180., sw - gutter);
            rect[3] = rect[3].clamp(120., sh - 50.);
            rect[0] = rect[0].clamp(gutter, (sw - rect[2]).max(gutter));
            rect[1] = rect[1].clamp(34., (sh - rect[3]).max(34.));
            let [x, y, card_width, mut height] = rect;
            let collapsed = group.collapsed;
            if collapsed {
                height = 48.
            }
            next[1] += height + 12.;
            if next[1] + 320. > sh - 80. {
                next[1] = 55.;
                next[0] = (next[0] - 305.).max(8.)
            }
            let index = group.index;
            let key = group.key;
            let collapse = key.clone();
            let menu = key.clone();
            let menu2 = key.clone();
            let resize = key.clone();
            let scroll_key = key.clone();
            let mut card = glass::material(glass::sheet_radius(), rgba(tint | alpha))
                .id(("box", i))
                .absolute()
                .left(px(x))
                .top(px(y))
                .w(px(card_width))
                .h(px(height))
                .overflow_hidden()
                .text_color(rgb(0xffffff))
                .flex()
                .flex_col()
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        d.group_menu(menu.clone(), index, collapsed, e.position, cx)
                    }),
                )
                .child(
                    div()
                        .h(px(42.))
                        .flex_none()
                        .px(px(10.))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                                d.move_panel(key.clone(), rect, false, e, cx)
                            }),
                        )
                        .child(
                            div()
                                .id(("box-more", i))
                                .size(px(28.))
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(0xffffff22)))
                                .on_click(cx.listener(move |d, e: &ClickEvent, _, cx| {
                                    d.group_menu(menu2.clone(), index, collapsed, e.position(), cx)
                                }))
                                .child(glyph(Icon::More, 16., rgb(0xffffff))),
                        )
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(13.))
                                .child(group.title),
                        )
                        .child(
                            div()
                                .opacity(0.76)
                                .text_size(px(12.))
                                .child(group.items.len().to_string()),
                        )
                        .child(
                            div()
                                .id(("box-fold", i))
                                .size(px(28.))
                                .rounded_full()
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .hover(|d| d.bg(rgba(0xffffff22)))
                                .on_click(cx.listener(move |d, _, w, cx| {
                                    d.dispatch(A::Fold(collapse.clone(), index, !collapsed), w, cx)
                                }))
                                .child(if collapsed { "›" } else { "⌄" }),
                        ),
                );
            if let Some(idx) = index {
                card = card.on_drop(cx.listener(move |d, p: &String, _, cx| {
                    for path in d.selection.batch(p) {
                        d.layout.assign(&path, Some(idx))
                    }
                    d.selection.selected.clear();
                    d.save();
                    d.refresh_board(cx)
                }))
            }
            if !collapsed {
                let cols = (((card_width - 12.) / width) as usize).max(1);
                let cell_width = (card_width - 14.) / cols as f32;
                let scroll = self
                    .selection
                    .scrolls
                    .entry(scroll_key)
                    .or_default()
                    .clone();
                let bounds: Vec<_> = group
                    .items
                    .iter()
                    .enumerate()
                    .map(|(j, e)| {
                        let left = x + 7. + (j % cols) as f32 * cell_width;
                        let top = y + 43. + (j / cols) as f32 * step;
                        (
                            e.path.clone(),
                            [left + 5., top + 3., left + cell_width - 5., top + step - 8.],
                        )
                    })
                    .collect();
                let mut icons = div()
                    .id(("box-scroll", i))
                    .track_scroll(&scroll)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            d.selection.start(
                                e,
                                bounds.clone(),
                                [x + 1., y + 43., x + card_width - 1., y + height - 1.],
                                Some(scroll.clone()),
                            );
                            d.refresh_board(cx);
                        }),
                    )
                    .overflow_y_scroll()
                    .flex_1()
                    .min_h_0()
                    .px(px(6.));
                for (r, entries) in group.items.chunks(cols).enumerate() {
                    let mut line = div().flex().h(px(step));
                    for (c, e) in entries.iter().enumerate() {
                        let p = e.path.clone();
                        let q = p.clone();
                        let select = p.clone();
                        let title = e.name.clone();
                        let icon = if self.board_directory(&p) {
                            picture(self.layout.folder_image(&p), size)
                        } else {
                            self.art(&p, size)
                        };
                        line = line.child(
                            div()
                                .id(("box-item", i * 100000 + r * cols + c))
                                .flex()
                                .flex_col()
                                .items_center()
                                .gap(px(5.))
                                .pt(px(4.))
                                .rounded(px(10.))
                                .mx(px(5.))
                                .mt(px(3.))
                                .w(px(cell_width - 10.))
                                .h(px(step - 11.))
                                .when(self.selection.selected.contains(&p), |s| {
                                    s.bg(rgba(0x2384ee88))
                                        .border_1()
                                        .border_color(rgba(0x98cbffbc))
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        d.selection.select(&select, e);
                                        d.refresh_board(cx)
                                    }),
                                )
                                .cursor_pointer()
                                .hover(|s| s.bg(rgba(0xffffff2c)))
                                .on_drag(p.clone(), move |_, _, _, cx| {
                                    cx.new(|_| IconDrag(title.clone()))
                                })
                                .on_click(cx.listener(move |d, e: &ClickEvent, w, cx| {
                                    if e.click_count() >= 2 {
                                        d.dispatch(A::Open(p.clone()), w, cx)
                                    } else {
                                        d.focus_selected_files(w, cx);
                                    }
                                }))
                                .on_mouse_down(
                                    MouseButton::Right,
                                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                                        cx.stop_propagation();
                                        d.item_menu(&q, e.position, cx)
                                    }),
                                )
                                .child(icon)
                                .child(
                                    div()
                                        .max_w(px(width - 7.))
                                        .h(px(34.))
                                        .text_center()
                                        .text_size(px(12.))
                                        .line_height(px(16.))
                                        .overflow_hidden()
                                        .child(text_clip(&e.name, 20)),
                                ),
                        );
                    }
                    icons = icons.child(line)
                }
                card = card.child(icons).child(
                    div()
                        .absolute()
                        .bottom(px(1.))
                        .right(px(1.))
                        .size(px(14.))
                        .cursor_pointer()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                                cx.stop_propagation();
                                d.move_panel(resize.clone(), rect, true, e, cx)
                            }),
                        )
                        .child("◢"),
                );
            }
            board = board.child(card);
        }
        board
    }
}
