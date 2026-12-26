//! Screen-corner controls. Edits belong to the saved desktop profile.
use super::*;
use crate::corners::{self, KEYS, Target};
const TITLES: [&str; 4] = ["左上角", "右上角", "左下角", "右下角"];

#[cfg(all(test, feature = "visual-tests"))]
thread_local! {
    pub(crate) static PICK_NOTICE: Cell<Option<Point<Pixels>>> = const { Cell::new(None) };
}

impl Desktop {
    fn corner_cell(&self, index: usize, cx: &Context<Self>) -> Stateful<Div> {
        let active = index == self.hardware.corner;
        let binding = self.layout.corners[index];
        let right = !index.is_multiple_of(2);
        let arrow = ["↖", "↗", "↙", "↘"][index];
        let label = div()
            .flex()
            .items_center()
            .gap(px(6.))
            .child(arrow)
            .child(TITLES[index])
            .text_size(px(12.));
        div()
            .id(("corner-at", index))
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .when(right, |d| d.items_end())
            .px(px(13.))
            .py(px(9.))
            .gap(px(3.))
            .rounded(px(12.))
            .cursor_pointer()
            .when(active, |d| d.bg(theme::signal()).text_color(rgb(0xffffff)))
            .when(!active, |d| {
                d.bg(theme::wash()).hover(|d| d.bg(theme::wash_strong()))
            })
            .child(label.opacity(if active { 0.95 } else { 0.72 }))
            .child(
                div()
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(binding.label()),
            )
            .on_click(cx.listener(move |d, _, _, cx| {
                d.hardware.corner = index;
                cx.emit(Redraw::Settings);
            }))
    }
    pub(super) fn hot_corners(&self, cx: &Context<Self>) -> Div {
        let selected = self.hardware.corner;
        let binding = self.layout.corners[selected];
        let line = |from| {
            div()
                .flex()
                .gap(px(12.))
                .child(self.corner_cell(from, cx))
                .child(self.corner_cell(from + 1, cx))
        };
        let board = div()
            .flex()
            .flex_col()
            .gap(px(12.))
            .p(px(8.))
            .border_1()
            .rounded(px(19.))
            .border_color(theme::wash_strong())
            .child(line(0))
            .child(line(2));
        let mut targets = div().flex().gap(px(5.)).flex_wrap();
        for (id, target) in Target::ALL.into_iter().enumerate() {
            let chosen = binding.target == target;
            let button = Button::new(("corner-panel", id), target.name())
                .variant(if chosen {
                    ButtonVariant::Primary
                } else {
                    ButtonVariant::Standard
                })
                .on_click(cx.listener(move |d, e: &ClickEvent, _, cx| {
                    let m = e.modifiers();
                    let bits =
                        u8::from(m.control) | (u8::from(m.alt) << 1) | (u8::from(m.shift) << 2);
                    let b = &mut d.layout.corners[selected];
                    b.target = target;
                    if target == Target::Off {
                        b.keys = 0;
                    } else if bits != 0 {
                        b.keys = bits;
                    }
                    d.save();
                    cx.emit(Redraw::Settings)
                }));
            #[cfg(all(test, feature = "visual-tests"))]
            let button = div()
                .child(button)
                .on_children_prepainted(move |bounds, _, _| {
                    if target == Target::Notifications {
                        PICK_NOTICE.set(bounds.first().map(|b| b.center()))
                    }
                });
            targets = targets.child(button);
        }
        let mut keys = div().flex().items_center().gap(px(6.));
        for (bit, label) in KEYS {
            let enabled = binding.keys & bit != 0;
            keys = keys.child(
                Button::new(("corner-mod", bit as usize), label)
                    .disabled(binding.target == Target::Off)
                    .variant(if enabled {
                        ButtonVariant::Primary
                    } else {
                        ButtonVariant::Standard
                    })
                    .on_click(cx.listener(move |d, _, _, cx| {
                        d.layout.corners[selected].keys ^= bit;
                        d.save();
                        cx.emit(Redraw::Settings)
                    })),
            );
        }
        let clear = Button::new("reset-corners", "全部关闭")
            .disabled(corners::disabled(&self.layout.corners))
            .on_click(cx.listener(|d, _, _, cx| {
                d.layout.corners = Default::default();
                d.save();
                cx.emit(Redraw::Settings)
            }));
        div().flex().flex_none().flex_col().gap(px(9.))
            .child(div().flex().justify_between().items_center().child(heading("触发角")).child(clear))
            .child(board)
            .child(settings_group()
                .child(div().flex().flex_col().gap(px(9.)).px(px(14.)).py(px(12.)).child(sub(format!("{}的操作",TITLES[selected]))).child(targets))
                .child(row("同时按住",keys)))
            .child(sub("选择屏幕的一角和操作。移入该角并停留片刻即可打开。可组合使用辅助键。拖放和全屏时停用。"))
    }
}
