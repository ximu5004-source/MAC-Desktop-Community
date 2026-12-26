use super::*;
#[derive(Clone, Copy)]
struct MovingColumn {
    pane: PaneId,
    index: usize,
    key: Order,
}
impl Render for MovingColumn {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        row()
            .w(px(112.))
            .h(px(31.))
            .gap(px(6.))
            .px(px(11.))
            .rounded(px(9.))
            .bg(layer())
            .border_1()
            .border_color(t::signal_line())
            .shadow_lg()
            .child(mark(Icon::Columns, 14., t::signal()))
            .child(label(self.key.name()))
    }
}
fn symbol(item: &Item) -> (Icon, Rgba) {
    let (ico, color) = match item.kind {
        Kind::Folder if item.path.parent().is_none() => (Icon::Drive, (0x738498ff, 0xafbacdff)),
        Kind::Folder => (Icon::Folder, (0x158cf2ff, 0x59baffff)),
        Kind::Image => (Icon::Image, (0x00a679ff, 0x3bd097ff)),
        Kind::Code => (Icon::Code, (0x6857dcff, 0xb3a0ffff)),
        Kind::Audio => (Icon::KfMusic, (0xe83c65ff, 0xff678dff)),
        Kind::Video => (Icon::Film, (0x7865dfff, 0xbd98ffff)),
        Kind::Archive => (
            Icon::Package,
            match item.extension.as_str() {
                "7z" => (0x427ae7ff, 0x75b0ffff),
                "rar" => (0xb350a9ff, 0xed80dbff),
                _ => (0xd68816ff, 0xf6b956ff),
            },
        ),
        Kind::App => (Icon::FtApp, (0x297cefff, 0x609effff)),
        Kind::Document if item.extension == "pdf" => (Icon::FtDoc, (0xd94042ff, 0xfe716eff)),
        Kind::Document if item.extension.starts_with("xls") => {
            (Icon::Details, (0x008965ff, 0x5ec482ff))
        }
        Kind::Document if item.extension.starts_with("ppt") => {
            (Icon::ViewList, (0xe16c2aff, 0xffb85fff))
        }
        Kind::Document => (Icon::FtText, (0x2c79e5ff, 0x64adffff)),
        Kind::Font => (Icon::Book, (0x39445aff, 0xe2ebffff)),
        Kind::Other => (Icon::FtDoc, (0x778190ff, 0xacb2bdff)),
    };
    (ico, t::pick(color.0, color.1))
}
fn modified(v: i64) -> String {
    if v == 0 {
        "—".into()
    } else {
        at(v, "%Y/%m/%d  %H:%M")
    }
}
impl Browser {
    pub(super) fn fallback_icon(&self, item: &Item, side: f32) -> Div {
        let (icon, col) = symbol(item);
        let root = row().size(px(side)).flex_none().justify_center();
        if item.is_folder() && item.path.parent().is_some() {
            // Four planes, including the back tab and paper lip. Use the same
            // silhouette at 1x and 2x instead of scaling a small system icon.
            let r = px(side * 0.085);
            return root
                .relative()
                .child(
                    div()
                        .absolute()
                        .left(px(side * 0.04))
                        .top(px(side * 0.116))
                        .w(px(side * 0.42))
                        .h(px(side * 0.25))
                        .rounded(r)
                        .bg(rgb(0x47b1fa)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(side * 0.04))
                        .top(px(side * 0.20))
                        .w(px(side * 0.92))
                        .h(px(side * 0.67))
                        .rounded(r)
                        .bg(rgb(0x2392eb))
                        .when(side >= 40., |d| d.shadow_sm()),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(side * 0.09))
                        .top(px(side * 0.257))
                        .w(px(side * 0.82))
                        .h(px(side * 0.23))
                        .rounded_t(px(side * 0.052))
                        .bg(rgb(0xf1fcff)),
                )
                .child(
                    div()
                        .absolute()
                        .left(px(side * 0.03))
                        .top(px(side * 0.30))
                        .w(px(side * 0.94))
                        .h(px(side * 0.58))
                        .rounded(r)
                        .bg(linear_gradient(
                            180.,
                            linear_color_stop(rgb(0x7ddaff), 0.),
                            linear_color_stop(rgb(0x2d9cf7), 1.),
                        ))
                        .border_t_1()
                        .border_color(rgba(0xffffff55)),
                );
        }
        if side < 32. {
            return root.child(mark(icon, side, col));
        }
        if item.kind == Kind::Folder {
            return root.child(mark(icon, side * 0.88, col));
        }
        let ext = item
            .extension
            .chars()
            .take(6)
            .collect::<String>()
            .to_uppercase();
        root.child(
            column()
                .flex_none()
                .w(px(side * 0.75))
                .h(px(side * 0.92))
                .rounded(px(side * 0.105))
                .bg(t::pick(0xffffffff, 0xf2f5fbff))
                .border_1()
                .border_color(rgba(0x1b253125))
                .shadow_sm()
                .items_center()
                .justify_center()
                .gap(px(side * 0.06))
                .child(mark(icon, side * 0.42, col))
                .when(!ext.is_empty(), |d| {
                    d.child(
                        label(ext)
                            .text_size(px((side * 0.145).clamp(8., 16.)))
                            .font_weight(FontWeight::BOLD)
                            .line_height(px((side * 0.2).clamp(9., 22.)))
                            .text_color(rgb(0x34445c)),
                    )
                }),
        )
    }
    fn queue_picture(&mut self, item: Item, side: u16, cx: &mut Cx) {
        let key = ImageKey(item.path.clone(), item.modified, item.size, side);
        if self.pictures.images.contains_key(&key)
            || self.pictures.requested.len() >= 10
            || !self.pictures.requested.insert(key.clone())
        {
            return;
        }
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(28))
                .await;
            let picture = cx
                .background_spawn(async move { preview::thumbnail(&item, side as i32) })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if let Some(pic) = &picture {
                    let size = pic.size(0);
                    let ratio = size.width.0 as f32 / size.height.0.max(1) as f32;
                    for pane in &mut s.tabs[s.current].panes {
                        pane.flow.measure(&pane.table, &key, ratio)
                    }
                }
                let cache = &mut s.pictures;
                cache.requested.remove(&key);
                let mem = |art: &Arc<RenderImage>| art.as_bytes(0).map_or(0, |b| b.len());
                if let Some(a) = &picture {
                    cache.cost += mem(a)
                }
                cache.order.push_back(key.clone());
                cache.images.insert(key, picture);
                while cache.order.len() > 800 || cache.cost > 92 * 1024 * 1024 {
                    let Some(old) = cache.order.pop_front() else {
                        break;
                    };
                    if let Some(Some(image)) = cache.images.remove(&old) {
                        cache.cost = cache.cost.saturating_sub(mem(&image));
                        cx.drop_image(image, None)
                    }
                }
                cx.notify()
            });
        })
        .detach()
    }
    fn entry_icon(&self, item: &Item, dim: f32, allow: bool, cx: &mut Cx) -> Div {
        let image = self.icon_art(item, dim, allow, cx);
        if item.extension != "lnk" {
            return image;
        }
        let badge = (dim * 0.32).clamp(10., 26.);
        image.relative().child(
            row()
                .absolute()
                .left_0()
                .bottom_0()
                .size(px(badge))
                .justify_center()
                .rounded(px(badge * 0.22))
                .bg(rgb(0xffffff))
                .shadow_sm()
                .text_color(rgb(0x125bb2))
                .text_size(px(badge * 0.90))
                .line_height(px(badge))
                .font_weight(FontWeight::BOLD)
                .child("↗"),
        )
    }
    fn icon_art(&self, item: &Item, dim: f32, allow: bool, cx: &mut Cx) -> Div {
        if self.prefs.thumbnails
            && allow
            && (dim >= 32. || item.kind == Kind::App)
            && matches!(
                item.kind,
                Kind::Image | Kind::App | Kind::Video | Kind::Other | Kind::Document | Kind::Folder
            )
        {
            let res = if dim <= 32. {
                40
            } else if dim <= 76. {
                144
            } else if dim <= 140. {
                256
            } else {
                440
            };
            let key = ImageKey(item.path.clone(), item.modified, item.size, res);
            if let Some(art) = self.pictures.images.get(&key) {
                if let Some(art) = art {
                    return row()
                        .justify_center()
                        .rounded(px(dim * 0.055))
                        .overflow_hidden()
                        .size(px(dim))
                        .flex_none()
                        .child(img(art.clone()).size_full().object_fit(ObjectFit::Contain));
                }
            } else if self.pictures.requested.len() < 10 && !self.pictures.requested.contains(&key)
            {
                let copy = item.clone();
                let weak = cx.weak_entity();
                cx.defer(move |cx| {
                    let _ = weak.update(cx, |s, cx| s.queue_picture(copy, res, cx));
                });
            }
        }
        self.fallback_icon(item, dim)
    }
    fn prepare_columns(&mut self, id: PaneId, range: std::ops::Range<usize>, cx: &mut Cx) {
        let Some(p) = self.by_id_mut(id) else { return };
        if p.loading
            || p.layout.view != View::Details
            || p.place().virtual_files()
            || p.details_in_flight.is_some()
        {
            return;
        }
        let fields = Self::visible_columns(p);
        if !fields.iter().any(|(_, k, _)| k.extra()) {
            return;
        }
        let mut requests = Vec::new();
        for i in range {
            let Some(Line::Items(indices)) = p.table.rows.get(i) else {
                continue;
            };
            for j in indices.clone() {
                let ix = p.table.visible[j];
                let item = &p.table.entries[ix].item;
                if item.details.is_none() && fields.iter().any(|(_, k, _)| k.requires(item)) {
                    requests.push((ix, item.clone()))
                }
            }
            if requests.len() >= 12 {
                break;
            }
        }
        if requests.is_empty() {
            return;
        }
        let epoch = p.epoch;
        p.details_in_flight = Some(epoch);
        cx.spawn(async move |view, cx| {
            let rows = cx
                .background_spawn(async move {
                    native::apartment(|| {
                        requests
                            .into_iter()
                            .map(|(index, mut item)| {
                                let result = desktop_files::columns::Details::read(&item);
                                item.details = Some(Box::new(result));
                                (index, item)
                            })
                            .collect::<Vec<_>>()
                    })
                })
                .await;
            let _ = view.update(cx, |s, cx| {
                let Some(p) = s.by_id_mut(id) else { return };
                if p.details_in_flight != Some(epoch) {
                    return;
                }
                p.details_in_flight = None;
                if p.epoch == epoch {
                    for (i, item) in rows {
                        if let Some(entry) = p.table.entries.get_mut(i)
                            && entry.item.path == item.path
                            && entry.item.modified == item.modified
                            && entry.item.size == item.size
                        {
                            entry.item.details = item.details
                        }
                    }
                }
                cx.notify();
            });
        })
        .detach()
    }
    fn visible_columns(p: &Pane) -> Vec<(usize, Order, f32)> {
        let mut left = p.width - 193.;
        let mut fields = Vec::new();
        for (i, (&key, &width)) in p.layout.columns.iter().zip(&p.layout.widths).enumerate() {
            if left >= width as f32 {
                fields.push((i, key, width as f32));
                left -= width as f32
            }
        }
        fields
    }
    pub(super) fn headers(&self, id: PaneId, cx: &mut Cx) -> Div {
        let p = self.by_id(id).unwrap();
        let mut head = row()
            .w_full()
            .h(px(30.))
            .border_b_1()
            .border_color(t::line())
            .px(px(12.))
            .flex_none();
        let mut columns = vec![(usize::MAX, Order::Name, 0.)];
        columns.extend(Self::visible_columns(p));
        for (index, order, width) in columns {
            let sort = p.layout.sort.iter().find(|s| s.order == order);
            let text = if order == Order::Modified && *p.place() == Place::Recycle {
                "删除日期"
            } else {
                order.name()
            };
            let field = row()
                .id(("sort-title", order as usize))
                .min_w_0()
                .h_full()
                .px(px(7.))
                .gap(px(5.))
                .when(width > 0., |s| s.w(px(width - 5.)).flex_none())
                .when(width == 0., |s| s.flex_1())
                .role(Role::Button)
                .aria_label(text)
                .cursor_pointer()
                .hover(|s| s.bg(t::wash()))
                .child(quiet(text).font_weight(FontWeight::MEDIUM))
                .when_some(sort, |s, c| {
                    s.child(mark(
                        if c.descending {
                            Icon::ChevronDown
                        } else {
                            Icon::ArrowUp
                        },
                        11.,
                        t::text_muted(),
                    ))
                })
                .on_click(cx.listener(move |s, e: &ClickEvent, w, cx| {
                    s.focus_pane(id, w, cx);
                    s.change_layout(id, |a| a.by(order, e.modifiers().shift), cx)
                }))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.menu(MenuKind::Column(index), e.position, w, cx);
                        cx.stop_propagation()
                    }),
                );
            let field = field.when(index != usize::MAX, |d| {
                d.on_drag(
                    MovingColumn {
                        pane: id,
                        index,
                        key: order,
                    },
                    |v, _, _, cx| cx.new(|_| *v),
                )
                .drag_over::<MovingColumn>(|d, _, _, _| {
                    d.bg(t::signal_wash())
                        .border_l_2()
                        .border_color(t::signal())
                })
                .on_drop(cx.listener(move |s, v: &MovingColumn, w, cx| {
                    if v.pane == id
                        && index != v.index
                        && s.by_id(id)
                            .is_some_and(|p| p.layout.columns.get(v.index) == Some(&v.key))
                    {
                        s.focus_pane(id, w, cx);
                        s.perform(super::commands::Act::MoveColumn(v.index, index), w, cx)
                    }
                    cx.stop_propagation()
                }))
            });
            head = head.child(field);
            if width > 0. {
                head = head.child(
                    row()
                        .id(("res-col", index))
                        .w(px(5.))
                        .h_full()
                        .justify_center()
                        .cursor_col_resize()
                        .child(div().h(px(12.)).w(px(1.)).bg(t::line()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, e: &MouseDownEvent, _, cx| {
                                s.drag = Some(Drag::Resize {
                                    start: e.position.x.into(),
                                    width,
                                    which: Width::Column(id, index),
                                });
                                cx.stop_propagation()
                            }),
                        ),
                );
            }
        }
        head
    }
    fn value(&self, e: &Entry, key: Order) -> String {
        let f = &e.item;
        match key {
            Order::Name => f.name.clone(),
            Order::Modified => modified(f.modified),
            Order::Created => modified(f.created),
            Order::Size => {
                if f.is_folder() && f.size == 0 {
                    "—".into()
                } else if self.prefs.show_kb {
                    format!("{} KB", f.size.div_ceil(1024))
                } else {
                    bytes(f.size)
                }
            }
            Order::Kind => f.display_kind(),
            Order::Extension => f.extension.clone(),
            Order::Packed | Order::Ratio | Order::Dimensions | Order::Length | Order::Target => {
                key.detail(f).unwrap_or_else(|| "—".into())
            }
            Order::Location => e
                .bin
                .as_ref()
                .map(|r| r.original_parent.display().to_string())
                .unwrap_or_else(|| {
                    f.path
                        .parent()
                        .map(|p| p.display().to_string())
                        .unwrap_or_default()
                }),
        }
    }
    pub(super) fn entry_cell(&self, p: &Pane, pos: usize, cx: &mut Cx) -> Stateful<Div> {
        let id = p.id;
        let record = p.table.entry(pos);
        let f = &record.item;
        let selected = p.table.chosen.contains(&f.path);
        let photo = p.layout.view == View::Photos;
        let dim = if photo {
            (p.layout.size as f32 * 1.8).clamp(96., 380.)
        } else if p.layout.view.tile() {
            p.layout.size as f32
        } else {
            19.
        };
        let title = record.title(self.prefs.extensions);
        let picture = self
            .entry_icon(f, dim, !p.place().virtual_files(), cx)
            .when(photo, |d| d.size_full().rounded(px(5.)).overflow_hidden());
        let cut = self.location_cut.contains(&f.path);
        let mut content = row()
            .id(("entry", pos))
            .h_full()
            .flex_1()
            .min_w_0()
            .gap(px(7.))
            .px(px(7.))
            .rounded(px(8.))
            .role(Role::ListItem)
            .aria_label(title.clone())
            .aria_selected(selected)
            .tooltip(show_tip(f.name.clone()))
            .tooltip_show_delay(Duration::from_millis(710))
            .when(selected, |d| {
                d.bg(if self.pane().id == id {
                    t::signal()
                } else {
                    t::wash_strong()
                })
                .when(self.pane().id == id, |d| d.text_color(t::on_signal()))
            })
            .when(!selected, |d| d.hover(|d| d.bg(t::wash_strong())))
            .when(cut || f.hidden(), |d| d.opacity(0.60))
            .when(photo, |d| {
                d.p(px(if selected { 3. } else { 0. })).overflow_hidden()
            });
        if p.layout.view.tile() {
            content = content
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(6.))
                .child(picture)
                .when(p.layout.view == View::Icons, |d| {
                    d.child(label(title).max_w_full().text_size(px(12.)).text_center())
                });
        } else {
            if p.layout.view == View::Details
                && !p.place().virtual_files()
                && p.layout.group.is_none()
            {
                let depth = p.table.depth.get(&f.path).copied().unwrap_or(0);
                let mut arrow = row()
                    .w(px(11.))
                    .flex_none()
                    .justify_center()
                    .ml(px((depth.min(12) * 14) as f32));
                if f.is_folder()
                    && !f.link()
                    && *p.place() != Place::Home
                    && *p.place() != Place::Computer
                    && !matches!(p.place(), Place::Search { .. })
                {
                    let path = f.path.clone();
                    let chevron = if p.expanded.contains(&path) {
                        Icon::ChevronDown
                    } else {
                        Icon::ChevronRight
                    };
                    arrow = arrow.child(
                        row()
                            .id(("expand", pos))
                            .size(px(15.))
                            .cursor_pointer()
                            .child(mark(
                                chevron,
                                12.,
                                if selected {
                                    t::on_signal()
                                } else {
                                    t::text_muted()
                                },
                            ))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |s, _, w, cx| {
                                    s.focus_pane(id, w, cx);
                                    let expanded = &mut s.pane_mut().expanded;
                                    if !expanded.remove(&path) {
                                        expanded.insert(path.clone());
                                    }
                                    s.load(id, false, cx);
                                    cx.stop_propagation()
                                }),
                            ),
                    );
                }
                content = content.child(arrow)
            }
            let muted = if selected && self.pane().id == id {
                t::on_signal()
            } else {
                t::text_muted()
            };
            let mut left = row()
                .min_w_0()
                .flex_1()
                .gap(px(7.))
                .child(picture)
                .child(label(title).flex_1());
            if f.details.as_ref().is_some_and(|d| d.encrypted) {
                left = left.child(mark(Icon::Lock, 13., muted));
            }
            if let Some(cloud) = f.cloud() {
                left = left
                    .child(mark(Icon::Cloud, 14., muted))
                    .child(quiet(cloud).text_size(px(10.)).text_color(muted))
            }
            if let Some(diff) = p.diff.get(&f.path) {
                left = left.child(badge(diff.text()).text_color(if selected {
                    muted
                } else {
                    t::signal()
                }))
            }
            if p.layout.view == View::Columns && f.is_folder() {
                left = left.child(mark(Icon::ChevronRight, 13., muted))
            }
            content = content.child(left);
            if p.layout.view == View::Details {
                for (_, key, width) in Self::visible_columns(p) {
                    content = content.child(
                        label(self.value(record, key))
                            .flex_none()
                            .w(px(width - 7.))
                            .px(px(5.))
                            .text_size(px(12.))
                            .text_color(muted),
                    )
                }
            }
        }
        if f.is_folder() && !p.place().virtual_files() {
            let path = f.path.clone();
            content = content
                .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
                .on_drag_move::<ExternalPaths>(drops::feedback)
                .on_drop(cx.listener(move |s, files: &ExternalPaths, w, cx| {
                    s.dropped(files, path.clone(), w, cx)
                }))
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |s, _, w, cx| {
                        s.focus_pane(id, w, cx);
                        s.open_entry(pos, true, w, cx);
                        cx.stop_propagation()
                    }),
                )
        } else if !p.place().virtual_files() && matches!(f.extension.as_str(), "lnk" | "exe") {
            let path = f.path.clone();
            content = content
                .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
                .on_drag_move::<ExternalPaths>(drops::feedback)
                .on_drop(cx.listener(move |s, files: &ExternalPaths, w, cx| {
                    s.drop_onto_item(path.clone(), files, w, cx)
                }));
        }
        content
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| s.begin_select(id, pos, e, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    s.context_at(id, Some(pos), e, w, cx)
                }),
            )
    }
    pub(super) fn line(&self, p: &Pane, i: usize, cx: &mut Cx) -> Div {
        let id = p.id;
        let h = if p.use_flow() { 32. } else { p.row_height() };
        let base = row()
            .h(px(h))
            .min_w_0()
            .w_full()
            .px(px(10.))
            .py(px(1.))
            .flex_none();
        let Some(line) = p.table.rows.get(i) else {
            return base;
        };
        match line {
            Line::Group { title, count } => {
                let closed = p.table.collapsed.contains(title);
                let group = title.clone();
                base.child(
                    row()
                        .id(("category", i))
                        .w_full()
                        .h(px(27.))
                        .gap(px(7.))
                        .px(px(6.))
                        .rounded(px(7.))
                        .cursor_pointer()
                        .hover(|d| d.bg(t::wash()))
                        .role(Role::Button)
                        .aria_expanded(!closed)
                        .child(mark(
                            if closed {
                                Icon::ChevronRight
                            } else {
                                Icon::ChevronDown
                            },
                            13.,
                            t::text_muted(),
                        ))
                        .child(
                            label(title.clone())
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(12.)),
                        )
                        .child(quiet(count.to_string()))
                        .on_mouse_down(
                            MouseButton::Right,
                            cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                                s.focus_pane(id, w, cx);
                                s.menu(MenuKind::Section, e.position, w, cx);
                                cx.stop_propagation()
                            }),
                        )
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |s, _, _, cx| {
                                let Some(p) = s.by_id_mut(id) else { return };
                                if !p.table.collapsed.remove(&group) {
                                    p.table.collapsed.insert(group.clone());
                                }
                                p.table.reflow(&p.layout, p.columns());
                                p.table.prune();
                                s.ensure_preview(cx);
                                cx.stop_propagation();
                                cx.notify()
                            }),
                        ),
                )
            }
            Line::Items(range) => {
                let mut line = base.when(p.layout.view == View::Details && i % 2 == 1, |s| {
                    s.child(
                        div()
                            .absolute()
                            .left(px(10.))
                            .right(px(10.))
                            .top(px(1.))
                            .bottom(px(1.))
                            .rounded(px(8.))
                            .bg(t::wash()),
                    )
                });
                for pos in range.clone() {
                    line = line.child(self.entry_cell(p, pos, cx))
                }
                for _ in range.len()..p.table.columns {
                    line = line.child(space())
                }
                line
            }
        }
    }
    pub(super) fn items(&self, p: &Pane, cx: &mut Cx) -> Stateful<Div> {
        let id = p.id;
        let mut view = column()
            .id(("files", id))
            .flex_1()
            .relative()
            .h_full()
            .overflow_hidden()
            .role(Role::List)
            .aria_label(p.place().label())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| s.background(id, e, w, cx)),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| s.context_at(id, None, e, w, cx)),
            )
            .on_scroll(cx.listener(move |s, e: &ScrollEvent, _, cx| {
                if e.modifiers.control {
                    let d = e.delta.pixel_delta(px(20.)).y;
                    if d != px(0.) {
                        s.zoom_items(id, if d > px(0.) { 1 } else { -1 }, cx)
                    }
                    cx.stop_propagation()
                } else if let Some(p) = s.by_id(id)
                    && p.layout.view == View::List
                {
                    let handle = &p.flow.handle;
                    let delta = e.delta.pixel_delta(px(36.));
                    if delta.y != px(0.) && delta.x == px(0.) {
                        let x = (handle.offset().x + delta.y).clamp(-handle.max_offset().x, px(0.));
                        handle.set_offset(point(x, px(0.)));
                        cx.stop_propagation();
                        cx.notify()
                    }
                }
            }));
        if let Some(dir) = p.place().writable() {
            let to = dir.to_path_buf();
            view = view
                .on_drag_move::<ExternalPaths>(drops::feedback)
                .on_drop(cx.listener(move |s, files: &ExternalPaths, w, cx| {
                    s.dropped(files, to.clone(), w, cx)
                }))
        }
        if !p.fail
            && let Place::Archive { file, sub } = p.place()
            && archives::editable(file)
        {
            let (file, sub) = (file.clone(), sub.clone());
            view = view
                .drag_over::<ExternalPaths>(|d, _, _, _| d.bg(t::signal_wash()))
                .on_drop(cx.listener(move |s, files: &ExternalPaths, _, cx| {
                    cx.stop_propagation();
                    s.drag = None;
                    if !files.paths().is_empty()
                        && gpui_windows::drop_allows(gpui_windows::DropEffect::Copy)
                        && files.paths().iter().all(|p| p.is_absolute())
                    {
                        s.submit(
                            Job::AddToZip {
                                file: file.clone(),
                                sub: sub.clone(),
                                paths: files.paths().to_vec(),
                            },
                            cx,
                        )
                    }
                }))
        }
        if p.fail {
            return view.child(empty(Icon::Info, "无法读取此位置", p.notice.clone()));
        }
        if p.table.rows.is_empty() {
            return view.child(if p.loading {
                empty(
                    Icon::Search,
                    "正在读取…",
                    if p.notice.is_empty() {
                        format!("已检查 {} 项", p.summary.examined)
                    } else {
                        p.notice.clone()
                    },
                )
                .child(
                    desktop_kit::components::Button::new(("cancel-list", id), "停止读取")
                        .on_click(cx.listener(move |s, _, _, cx| s.stop_reading(id, cx))),
                )
            } else if !p.table.filter.is_empty() || matches!(p.place(), Place::Search { .. }) {
                empty(
                    Icon::Search,
                    "没有匹配的项目",
                    "试试更短的名称，或扩大搜索范围",
                )
            } else if p.place() == &Place::Recycle {
                empty(Icon::Trash, "回收站为空", "")
            } else if p.place() == &Place::Shelf {
                empty(Icon::Tray, "暂存架为空", "拖入文件，从多个文件夹集中收集")
            } else {
                empty(Icon::Folder, "这里是空的", "")
            });
        }
        if p.use_flow() {
            return view.child(self.flow_view(p, cx));
        }
        let rows = uniform_list(
            ("directory-rows", id),
            p.table.rows.len(),
            cx.processor(move |s, range: std::ops::Range<usize>, _, cx| {
                s.prepare_columns(id, range.clone(), cx);
                let Some(p) = s.by_id(id) else {
                    return Vec::new();
                };
                range.map(|i| s.line(p, i, cx)).collect::<Vec<Div>>()
            }),
        )
        .track_scroll(&p.scroll)
        .size_full();
        view.child(rows)
            .child(scrollbar(p.handle(), p.thumb.clone()))
    }
}
