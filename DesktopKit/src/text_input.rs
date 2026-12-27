//! Local GPUI text field. All key bindings are scoped to this focused control.
//! Text services drive composition, never a global key listener.
mod buffer;
use self::buffer::{Buffer, to_units};
use crate::theme;
use gpui::{prelude::*, *};
use std::{
    cell::RefCell,
    ops::Range,
    rc::Rc,
    time::{Duration, Instant},
};
use unicode_segmentation::UnicodeSegmentation;

gpui::actions!(
    desktop_field,
    [
        Left,
        Right,
        WordLeft,
        WordRight,
        MenuUp,
        MenuDown,
        LineStart,
        LineEnd,
        ExtendLeft,
        ExtendRight,
        ExtendWordLeft,
        ExtendWordRight,
        ExtendStart,
        ExtendEnd,
        Backspace,
        Delete,
        RemoveWordLeft,
        RemoveWordRight,
        SelectAll,
        Copy,
        Cut,
        Paste,
        Accept,
        Cancel,
        Undo,
        Redo
    ]
);
pub fn bind_keys(cx: &mut App) {
    macro_rules! keys{($($key:literal => $a:ident),*)=>{
        cx.bind_keys([$(KeyBinding::new($key,$a,Some("DesktopField"))),*]);
    }}
    keys!(
        "left"=>Left,"right"=>Right,"up"=>MenuUp,"down"=>MenuDown,
        "ctrl-left"=>WordLeft,"ctrl-right"=>WordRight,"home"=>LineStart,"end"=>LineEnd,
        "shift-left"=>ExtendLeft,"shift-right"=>ExtendRight,"shift-home"=>ExtendStart,"shift-end"=>ExtendEnd,
        "ctrl-shift-left"=>ExtendWordLeft,"ctrl-shift-right"=>ExtendWordRight,
        "backspace"=>Backspace,"delete"=>Delete,"ctrl-backspace"=>RemoveWordLeft,"ctrl-delete"=>RemoveWordRight,
        "ctrl-a"=>SelectAll,"ctrl-c"=>Copy,"ctrl-x"=>Cut,"ctrl-v"=>Paste,
        "enter"=>Accept,"escape"=>Cancel,"ctrl-z"=>Undo,"ctrl-y"=>Redo,"ctrl-shift-z"=>Redo
    );
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum InputEvent {
    Changed,
    Confirm,
    Cancel,
}
#[derive(Clone, Default)]
struct Layout {
    line: ShapedLine,
    origin: Point<Pixels>,
    height: Pixels,
    scroll: Pixels,
}
pub struct TextInput {
    focus: FocusHandle,
    hint: String,
    data: Buffer,
    selecting: bool,
    keyboard: bool,
    layout: Rc<RefCell<Layout>>,
    blink: Option<Task<()>>,
    caret: bool,
    edited: Instant,
}
impl Focusable for TextInput {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl EventEmitter<InputEvent> for TextInput {}
impl TextInput {
    pub fn new(hint: impl Into<String>, cx: &mut Context<Self>) -> Self {
        Self {
            focus: cx.focus_handle(),
            hint: hint.into(),
            data: Buffer::default(),
            selecting: false,
            keyboard: false,
            layout: Default::default(),
            blink: None,
            caret: true,
            edited: Instant::now(),
        }
    }
    pub fn key_stop(mut self) -> Self {
        self.keyboard = true;
        self
    }
    pub fn set_masked(&mut self, v: bool, cx: &mut Context<Self>) {
        self.data.mask(v);
        cx.notify();
    }
    pub fn text(&self) -> &str {
        &self.data.line.value
    }
    pub fn committed_text(&self) -> String {
        self.data.committed()
    }
    pub fn is_composing(&self) -> bool {
        self.data.marked.is_some()
    }
    pub fn set_text(&mut self, value: impl AsRef<str>, cx: &mut Context<Self>) {
        self.data.set(value.as_ref());
        self.layout.borrow_mut().scroll = px(0.);
        self.wake(cx);
    }
    pub fn set_placeholder(&mut self, hint: impl Into<String>, cx: &mut Context<Self>) {
        let hint = hint.into();
        if self.hint != hint {
            self.hint = hint;
            cx.notify();
        }
    }
    pub fn select_all_text(&mut self, cx: &mut Context<Self>) {
        self.data.line.select(0, self.text().len());
        self.wake(cx);
    }
    fn wake(&mut self, cx: &mut Context<Self>) {
        self.edited = Instant::now();
        self.caret = true;
        cx.notify();
    }
    fn changed(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.wake(cx);
        w.notify_text_input_changed(&self.focus);
        if !self.is_composing() {
            cx.emit(InputEvent::Changed);
        }
    }
    fn selection(&mut self, a: usize, b: usize, w: &mut Window, cx: &mut Context<Self>) {
        self.data.line.select(a, b);
        w.notify_text_selection_changed(&self.focus);
        self.wake(cx);
    }
    fn index_at(&self, x: Pixels) -> usize {
        let paint = self.layout.borrow();
        self.data.line.source_index(
            paint.line.closest_index_for_x(x - paint.origin.x),
            self.data.secret,
        )
    }
    fn step(
        &mut self,
        right: bool,
        word: bool,
        bound: bool,
        extend: bool,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_composing() {
            cx.propagate();
            return;
        }
        let l = &self.data.line;
        let dest = if bound {
            if right { l.value.len() } else { 0 }
        } else if !extend && !l.range().is_empty() {
            if right {
                l.range().end
            } else {
                l.range().start
            }
        } else {
            l.neighbor(right, word)
        };
        self.selection(if extend { l.anchor } else { dest }, dest, w, cx)
    }
    fn erase(&mut self, right: bool, word: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.is_composing() {
            cx.propagate();
            return;
        }
        let l = &mut self.data.line;
        if l.range().is_empty() {
            l.anchor = l.neighbor(right, word);
        }
        if !l.range().is_empty() {
            self.replace_text_in_range(None, "", w, cx)
        }
    }
    fn copy(&self, cx: &mut Context<Self>) -> bool {
        let r = self.data.line.range();
        if self.data.secret || r.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(self.text()[r].to_owned()));
        true
    }
    fn done(&mut self, event: InputEvent, cx: &mut Context<Self>) {
        if self.is_composing() {
            cx.propagate();
        } else {
            cx.emit(event);
        }
    }
    fn drive_caret(&mut self, w: &Window, cx: &mut Context<Self>, show: bool) {
        if !show {
            self.blink = None;
            self.caret = true;
            return;
        }
        if self.blink.is_some() {
            return;
        }
        self.blink = Some(cx.spawn_in(w, async move |weak, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(530))
                    .await;
                let watching = cx
                    .update(|w, cx| {
                        weak.update(cx, |field, cx| {
                            if !field.focus.is_focused(w) || !w.is_window_active() {
                                field.blink = None;
                                return false;
                            }
                            if field.edited.elapsed() >= Duration::from_millis(480)
                                && field.data.line.range().is_empty()
                            {
                                field.caret = !field.caret;
                                cx.notify();
                            }
                            true
                        })
                        .unwrap_or(false)
                    })
                    .unwrap_or(false);
                if !watching {
                    break;
                }
            }
        }));
    }
}
impl EntityInputHandler for TextInput {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        adjusted: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let bytes = self.data.line.bytes(r);
        *adjusted = Some(self.data.line.units(bytes.clone()));
        Some(self.text()[bytes].to_string())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let l = &self.data.line;
        Some(UTF16Selection {
            range: l.units(l.range()),
            reversed: l.anchor > l.head,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, w: &mut Window, cx: &mut Context<Self>) {
        let b = self.data.line.bytes(r);
        self.selection(b.start, b.end, w, cx);
    }
    fn text_length_utf16(&mut self, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        Some(self.text().encode_utf16().count())
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.data.marked.clone().map(|r| self.data.line.units(r))
    }
    fn unmark_text(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if self.data.marked.take().is_some() {
            self.changed(w, cx)
        }
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.insert(r, text, false, None);
        self.changed(w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.data.insert(r, text, true, selected);
        self.changed(w, cx);
    }
    fn bounds_for_range(
        &mut self,
        units: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let layout = self.layout.borrow();
        let r = self.data.line.bytes(units);
        let x = |i| {
            layout.origin.x
                + layout
                    .line
                    .x_for_index(self.data.line.display_index(i, self.data.secret))
        };
        let left = x(r.start).max(bounds.left()).min(bounds.right());
        Some(Bounds::new(
            point(left, layout.origin.y),
            size((x(r.end) - left).max(px(1.)), layout.height),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        Some(to_units(self.text(), self.index_at(p.x)))
    }
}

impl Render for TextInput {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let focused = self.focus.is_focused(w);
        self.drive_caret(w, cx, focused && w.is_window_active());
        let empty = self.text().is_empty();
        let hidden = self.data.secret;
        let text: SharedString = if empty {
            self.hint.clone()
        } else if hidden {
            "•".repeat(self.text().graphemes(true).count())
        } else {
            self.text().to_string()
        }
        .into();
        let focus = self.focus.clone();
        let field = cx.entity();
        let layout = self.layout.clone();
        let index = |at| self.data.line.display_index(at, hidden);
        let sel = self.data.line.range();
        let selection = index(sel.start)..index(sel.end);
        let head = index(self.data.line.head);
        let mark = self
            .data
            .marked
            .clone()
            .map(|r| index(r.start)..index(r.end));
        let caret = focused && self.caret && selection.is_empty();
        let paint = canvas(
            |_, _, _| (),
            move |bounds, _, w, cx| {
                w.handle_input(&focus, ElementInputHandler::new(bounds, field), cx);
                let style = w.text_style();
                let font_size = style.font_size.to_pixels(w.rem_size());
                let line_height = (font_size * 1.38).min(bounds.size.height);
                let mut color = style.color;
                if empty {
                    color.a *= 0.58
                }
                let run = TextRun {
                    len: text.len(),
                    font: style.font(),
                    color,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let line = w.text_system().shape_line(text, font_size, &[run], None);
                let mut layout = layout.borrow_mut();
                let available = (bounds.size.width - px(2.)).max(px(1.));
                let x = line.x_for_index(head);
                let scroll = if empty {
                    px(0.)
                } else {
                    layout
                        .scroll
                        .min(x)
                        .max(x - available)
                        .min((line.width - available).max(px(0.)))
                        .max(px(0.))
                };
                let origin = point(bounds.left() - scroll, bounds.center().y - line_height / 2.);
                let rect = |r: Range<usize>, y: Pixels, h: Pixels| {
                    let a = line.x_for_index(r.start);
                    let b = line.x_for_index(r.end);
                    Bounds::new(
                        point(origin.x + a.min(b), origin.y + y),
                        size((b - a).abs().max(px(1.)), h),
                    )
                };
                if focused && !selection.is_empty() {
                    w.paint_quad(
                        fill(rect(selection, px(0.), line_height), theme::signal_wash())
                            .corner_radii(px(2.)),
                    );
                }
                let _ = line.paint(origin, line_height, TextAlign::Left, None, w, cx);
                if let Some(r) = mark {
                    w.paint_quad(fill(rect(r, line_height - px(2.), px(1.)), style.color));
                }
                if caret {
                    w.paint_quad(fill(
                        Bounds::new(
                            point(origin.x + x, origin.y + px(1.)),
                            size(px(1.45), (line_height - px(2.)).max(px(1.))),
                        ),
                        theme::signal(),
                    ));
                }
                *layout = Layout {
                    line,
                    origin,
                    height: line_height,
                    scroll,
                };
            },
        )
        .size_full();
        let root = div()
            .id("field")
            .track_focus(&self.focus)
            .key_context("DesktopField")
            .role(if hidden {
                Role::PasswordInput
            } else {
                Role::TextInput
            })
            .aria_label(self.hint.clone())
            .when(!hidden, |b| b.aria_value(self.text().to_string()))
            .when(self.keyboard, |b| b.tab_index(0))
            .flex_1()
            .h_full()
            .min_w_0()
            .overflow_hidden()
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, e: &MouseDownEvent, w, cx| {
                    w.focus(&this.focus, cx);
                    let at = this.index_at(e.position.x);
                    this.selecting = true;
                    let range = match e.click_count {
                        3.. => 0..this.text().len(),
                        2 if this.data.secret => 0..this.text().len(),
                        2 => this.data.line.word(at),
                        _ if e.modifiers.shift => this.data.line.anchor..at,
                        _ => at..at,
                    };
                    this.selection(range.start, range.end, w, cx);
                    cx.stop_propagation();
                }),
            )
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, w, cx| {
                if this.selecting && e.dragging() {
                    this.selection(this.data.line.anchor, this.index_at(e.position.x), w, cx);
                }
                if !e.dragging() {
                    this.selecting = false;
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.selecting = false),
            )
            .on_action(
                cx.listener(|this, _: &SelectAll, w, cx| {
                    this.selection(0, this.text().len(), w, cx)
                }),
            )
            .on_action(cx.listener(|this, _: &Copy, _, cx| {
                this.copy(cx);
            }))
            .on_action(cx.listener(|this, _: &Cut, w, cx| {
                if this.copy(cx) {
                    this.erase(true, false, w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, w, cx| {
                if let Some(item) = cx.read_from_clipboard() {
                    this.paste(item, w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Undo, w, cx| {
                if this.data.history(false) {
                    this.changed(w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Redo, w, cx| {
                if this.data.history(true) {
                    this.changed(w, cx)
                }
            }))
            .on_action(cx.listener(|this, _: &Accept, _, cx| this.done(InputEvent::Confirm, cx)))
            .on_action(cx.listener(|this, _: &Cancel, _, cx| this.done(InputEvent::Cancel, cx)))
            .on_action(cx.listener(|this, _: &Backspace, w, cx| this.erase(false, false, w, cx)))
            .on_action(cx.listener(|this, _: &Delete, w, cx| this.erase(true, false, w, cx)))
            .on_action(
                cx.listener(|this, _: &RemoveWordLeft, w, cx| this.erase(false, true, w, cx)),
            )
            .on_action(
                cx.listener(|this, _: &RemoveWordRight, w, cx| this.erase(true, true, w, cx)),
            );
        macro_rules! movement {
            ($($action:ty:$right:expr,$word:expr,$bound:expr,$extend:expr);*)=>{
                root$(.on_action(cx.listener(|this,_:&$action,w,cx|this.step($right,$word,$bound,$extend,w,cx))))*
            }
        }
        movement!(
            Left:false,false,false,false;Right:true,false,false,false;
            WordLeft:false,true,false,false;WordRight:true,true,false,false;
            LineStart:false,false,true,false;LineEnd:true,false,true,false;
            ExtendLeft:false,false,false,true;ExtendRight:true,false,false,true;
            ExtendWordLeft:false,true,false,true;ExtendWordRight:true,true,false,true;
            ExtendStart:false,false,true,true;ExtendEnd:true,false,true,true
        )
        .child(paint)
    }
}
