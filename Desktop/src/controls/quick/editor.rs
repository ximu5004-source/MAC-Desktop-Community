//! Editing has its own input targets. A drag on a mock switch or slider must
//! never pass through to a real device control.
use super::*;
use grid::Edit;

pub(crate) struct Editor {
    draft: Grid,
    previous: Grid,
    revision: usize,
    scroll: ScrollRegion,
}

impl Editor {
    fn new(layout: &Layout) -> Self {
        let draft = Grid::read(layout.quick_controls.as_deref());
        Self {
            previous: draft.clone(),
            draft,
            revision: 0,
            scroll: Default::default(),
        }
    }
    fn apply(&mut self, edit: Edit) {
        let next = self.draft.apply(edit);
        if self.draft != next {
            self.previous = std::mem::replace(&mut self.draft, next);
            self.revision = self.revision.wrapping_add(1);
        }
    }
}

#[derive(Clone, Copy)]
struct Moving(Control);
impl Render for Moving {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .flex()
            .items_center()
            .h(px(41.))
            .gap(px(8.))
            .px(px(14.))
            .rounded_full()
            .bg(if theme::is_dark() {
                rgba(0x313139ef)
            } else {
                rgba(0xfffffff4)
            })
            .text_color(theme::text())
            .shadow_lg()
            .text_size(px(13.))
            .font_weight(FontWeight::MEDIUM)
            .child(symbol(self.0.icon(), 18.).text_color(theme::signal()))
            .child(self.0.caption())
    }
}

fn editor_button(label: &'static str) -> Stateful<Div> {
    div()
        .id(label)
        .h(px(30.))
        .flex_none()
        .px(px(13.))
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .bg(theme::wash_strong())
        .cursor_pointer()
        .hover(|a| a.opacity(0.8))
        .active(|a| a.opacity(0.62))
        .child(label)
}

fn badge(key: Control, resize: bool, cx: &Context<Desktop>) -> Stateful<Div> {
    let (name, cmd, code) = if resize {
        ("调整大小", Edit::Resize(key), "\u{e740}")
    } else {
        ("移除", Edit::Remove(key), "\u{e738}")
    };
    div()
        .id((name, key as usize))
        .absolute()
        .size(px(22.))
        .rounded_full()
        .flex()
        .items_center()
        .justify_center()
        .shadow_sm()
        .cursor_pointer()
        .bg(if resize { rgb(0x396cce) } else { rgb(0xffffff) })
        .text_color(if resize { rgb(0xffffff) } else { rgb(0x1c1c1e) })
        .when(resize, |b| b.right(px(-3.)).bottom(px(-3.)))
        .when(!resize, |b| b.left(px(-3.)).top(px(-3.)))
        .hover(|s| s.opacity(0.87))
        .active(|s| s.opacity(0.65))
        .tooltip(move |_, cx| {
            cx.new(|_| glass::Tip(format!("{name} · {}", key.caption())))
                .into()
        })
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(cx.listener(move |d, _, w, cx| {
            cx.stop_propagation();
            d.adjust_control(cmd, w)
        }))
        .child(symbol(code, 12.))
}

impl Desktop {
    pub(super) fn edit_controls(&mut self, w: &mut Window) {
        if self.panel != Panel::Quick || self.quick_editor.is_some() {
            return;
        }
        self.dragging_slider.reset();
        self.quick_editor = Some(Editor::new(&self.layout));
        w.refresh();
    }
    fn adjust_control(&mut self, edit: Edit, w: &mut Window) {
        if self.panel == Panel::Quick
            && let Some(editor) = self.quick_editor.as_mut()
        {
            editor.apply(edit);
            w.refresh();
        }
    }
    fn finish_controls(&mut self, commit: bool, w: &mut Window) {
        if let Some(editor) = self.quick_editor.take() {
            if commit
                && self.panel == Panel::Quick
                && editor.draft != Grid::read(self.layout.quick_controls.as_deref())
            {
                self.layout.quick_controls = editor.draft.save();
                self.save();
            }
            w.refresh();
        }
    }
    fn edit_cell(
        &self,
        m: Metrics,
        cell: &grid::Cell,
        editor: &Editor,
        k: f32,
        cx: &Context<Self>,
    ) -> Div {
        let key = cell.slot.control;
        let [cols, rows] = cell.slot.size.span();
        let old = editor
            .previous
            .index(key)
            .map(|i| &editor.previous.cells[i]);
        let blend = |a, b| a + (b - a) * k;
        let (x, y, opacity) = if let Some(from) = old {
            (
                blend(m.at(from.x), m.at(cell.x)),
                blend(m.at(from.y), m.at(cell.y)),
                1.,
            )
        } else {
            (m.at(cell.x), m.at(cell.y) + (1. - k) * 8., k)
        };
        let disc = cols == 1;
        let tile = div()
            .id(("edit-tile", key as usize))
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .gap(px(8.))
            .px(px(6.))
            .when(rows > 1, |n| n.flex_col())
            .rounded(px(if rows > 1 { 23. } else { m.unit * 0.5 }))
            .border_1()
            .border_color(if theme::is_dark() {
                rgba(0xffffff34)
            } else {
                rgba(0xffffffbc)
            })
            .bg(if theme::is_dark() {
                rgba(0xffffff1e)
            } else {
                rgba(0xffffff84)
            })
            .cursor(CursorStyle::OpenHand)
            .hover(|s| s.bg(theme::wash_strong()))
            .drag_over::<Moving>(|s, _, _, _| {
                s.border_2()
                    .border_color(theme::signal())
                    .bg(theme::signal_wash())
            })
            .tooltip(move |_, cx| cx.new(|_| glass::Tip(key.caption().into())).into())
            .on_drag(Moving(key), move |moving, _, _, cx| cx.new(|_| *moving))
            .on_drop(cx.listener(move |d, src: &Moving, w, cx| {
                cx.stop_propagation();
                d.adjust_control(Edit::Place(src.0, Some(key)), w);
            }))
            .when(key.flexible(), |n| {
                n.on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, _, w, cx| {
                        cx.stop_propagation();
                        d.adjust_control(Edit::Resize(key), w)
                    }),
                )
            })
            .child(symbol(key.icon(), if disc || rows > 1 { 24. } else { 19. }))
            .when(!disc, |n| {
                n.child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .truncate()
                        .child(key.caption()),
                )
            });
        div()
            .absolute()
            .opacity(opacity)
            .left(px(x))
            .top(px(y))
            .w(px(m.span(cols)))
            .h(px(m.span(rows)))
            .child(tile)
            .child(badge(key, false, cx))
            .when(key.flexible(), |n| n.child(badge(key, true, cx)))
    }

    pub(super) fn control_editor(
        &self,
        editor: &Editor,
        w: &mut Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let width = (self.screen[0] - 68.).clamp(248., 304.);
        let m = Metrics {
            unit: ((width - 3. * 12.) / 4.).floor(),
            gap: 12.,
        };
        let cols = m.width();
        let draft = &editor.draft;
        let smooth = motion::enter(("control-reorder", editor.revision), 190, w, cx);
        let k = motion::curve(smooth, 0.2, 0.82, 0.32, 1.);
        let mut tiles = div()
            .relative()
            .flex_none()
            .w(px(cols))
            .h(px(m.span(draft.rows).max(57.)));
        for item in &draft.cells {
            tiles = tiles.child(self.edit_cell(m, item, editor, k, cx));
        }
        if cx.has_active_drag() {
            for (x, y, next) in draft.openings() {
                tiles = tiles.child(
                    div()
                        .id(("control-hole", 4 * y + x))
                        .absolute()
                        .left(px(m.at(x)))
                        .top(px(m.at(y)))
                        .size(px(m.unit))
                        .rounded(px(19.))
                        .border_1()
                        .border_color(theme::wash_strong())
                        .flex()
                        .justify_center()
                        .items_center()
                        .drag_over::<Moving>(|s, _, _, _| {
                            s.bg(theme::signal_wash())
                                .border_2()
                                .border_color(theme::signal())
                        })
                        .on_drop(cx.listener(move |d, src: &Moving, w, cx| {
                            cx.stop_propagation();
                            d.adjust_control(Edit::Before(src.0, next), w);
                        }))
                        .child(glyph(Icon::Plus, 17., theme::text_muted())),
                );
            }
        } else if draft.cells.is_empty() {
            tiles = tiles.child(
                div()
                    .size_full()
                    .rounded(px(21.))
                    .bg(theme::wash())
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(theme::text_muted())
                    .text_size(px(13.))
                    .child("点按下方的控制来添加"),
            );
        }
        let mut picker = div().flex().flex_col().flex_none().gap(px(8.));
        let available: Vec<_> = Control::all()
            .filter(|&key| draft.index(key).is_none())
            .collect();
        if !available.is_empty() {
            picker = picker.child(
                div()
                    .text_size(px(14.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("添加控制"),
            );
        }
        for pair in available.chunks(2) {
            let mut line = div().flex().gap(px(10.)).h(px(40.)).flex_none();
            for &key in pair {
                line = line.child(
                    div()
                        .id(("add-tile", key as usize))
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .px(px(11.))
                        .h_full()
                        .w(px((cols - 10.) / 2.))
                        .rounded_full()
                        .cursor_pointer()
                        .bg(theme::wash())
                        .hover(|s| s.bg(theme::wash_strong()))
                        .active(|s| s.opacity(0.67))
                        .on_click(cx.listener(move |d, _, w, _| {
                            d.adjust_control(Edit::Place(key, None), w);
                        }))
                        .on_drag(Moving(key), move |moving, _, _, cx| cx.new(|_| *moving))
                        .child(symbol(key.icon(), 15.))
                        .child(
                            div()
                                .text_size(px(12.))
                                .flex_1()
                                .truncate()
                                .child(key.caption()),
                        )
                        .child(glyph(Icon::Plus, 14., theme::signal())),
                );
            }
            picker = picker.child(line);
        }
        let header = div()
            .flex()
            .h(px(36.))
            .flex_none()
            .items_center()
            .justify_between()
            .child(
                editor_button("取消")
                    .on_click(cx.listener(|d, _, w, _| d.finish_controls(false, w))),
            )
            .child(
                div()
                    .text_size(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child("编辑控制"),
            )
            .child(
                editor_button("完成")
                    .bg(rgb(0x0878ed))
                    .text_color(rgb(0xffffff))
                    .on_click(cx.listener(|d, _, w, _| d.finish_controls(true, w))),
            );
        let enter = motion::enter("control-editor", 175, w, cx);
        let enter = motion::curve(enter, 0.18, 0.8, 0.28, 1.);
        let outer = cols + 40.;
        let body = div()
            .id("control-editor-list")
            .w_full()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .items_center()
            .gap(px(19.))
            .pt(px(10.))
            .pb(px(19.))
            .child(tiles)
            .child(
                div()
                    .h(px(1.))
                    .w(px(cols))
                    .flex_none()
                    .bg(theme::wash_strong()),
            )
            .child(picker.w(px(cols)))
            .child(
                editor_button("恢复默认")
                    .on_click(cx.listener(|d, _, w, _| d.adjust_control(Edit::Reset, w))),
            );
        glass::panel(32.)
            .absolute()
            .top(px(40. - 6. * (1. - enter)))
            .right(px(12.))
            .opacity(enter)
            .flex()
            .flex_col()
            .w(px(outer))
            .max_h(px((self.screen[1] - 54.).max(210.)))
            .overflow_hidden()
            .text_color(theme::text())
            .child(
                div()
                    .px(px(18.))
                    .pt(px(12.))
                    .pb(px(9.))
                    .flex_none()
                    .child(header)
                    .child(
                        div()
                            .flex()
                            .justify_center()
                            .mt(px(9.))
                            .text_size(px(12.))
                            .text_color(theme::text_muted())
                            .child("拖移来排列，点按右下角调整大小"),
                    ),
            )
            .child(editor.scroll.wrap(body, 0, false).w_full())
            .into_any_element()
    }
}
