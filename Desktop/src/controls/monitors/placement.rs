use super::*;
use crate::display::{Align, Arrangement, Device, Projection, Side};

fn strip() -> Div {
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .gap(px(2.))
        .bg(theme::wash_strong())
        .rounded(px(9.))
}

fn reference(
    plan: &Arrangement,
    selected: Device,
    last: Option<Device>,
) -> Option<(usize, Device)> {
    let mut peers = plan
        .screens
        .iter()
        .enumerate()
        .filter(|(_, s)| s.device != selected);
    peers
        .clone()
        .find(|(_, s)| Some(s.device) == last)
        .or_else(|| peers.clone().find(|(_, s)| s.primary))
        .or_else(|| peers.next())
        .map(|(i, s)| (i, s.device))
}

impl Desktop {
    fn edit_screens(
        &mut self,
        edit: impl FnOnce(&mut Arrangement) -> Result<(), String>,
        cx: &mut Context<Self>,
    ) {
        if self.trial.is_some() {
            return;
        }
        if let Some(plan) = self.hardware.screen_plan.as_mut()
            && let Err(error) = edit(plan)
        {
            self.report(error);
        }
        cx.emit(crate::Redraw::Settings);
    }

    fn preview_arrangement(&mut self, cx: &mut Context<Self>) {
        if self.trial.is_some() {
            return;
        }
        let Some(plan) = self.hardware.screen_plan.clone() else {
            return;
        };
        if plan.screens == plan.original {
            return;
        }
        match display::Trial::arrange(plan) {
            Ok(trial) => {
                self.hardware.screen_plan = None;
                self.trial = Some(trial);
            }
            Err(error) => self.report(error),
        }
        cx.emit(crate::Redraw::Settings);
    }

    pub(super) fn projection_choice(&self, current: Mode, cx: &Context<Self>) -> Option<Div> {
        let active = Projection::from_counts(
            self.monitors.len(),
            self.monitors.iter().map(|m| m.copies).sum(),
        )?;
        let other = if active == Projection::Mirror {
            Projection::Extend
        } else {
            Projection::Mirror
        };
        let can_preview = self.trial.is_none()
            && self.hardware.screen_plan.is_none()
            && self.hardware.active_mode == Some(current);
        let selector = div()
            .flex()
            .gap(px(10.))
            .items_center()
            .child(sub(active.name()))
            .child(
                Button::new(
                    "preview-projection",
                    format!("预览{} · 15 秒", other.name()),
                )
                .disabled(!can_preview)
                .on_click(cx.listener(move |d, _, _, cx| {
                    if d.trial.is_some()
                        || d.hardware.screen_plan.is_some()
                        || d.hardware.active_mode != Some(current)
                    {
                        return;
                    }
                    match display::Trial::project(active, other) {
                        Ok(trial) => d.trial = Some(trial),
                        Err(error) => d.report(error),
                    }
                    cx.emit(crate::Redraw::Settings);
                })),
            );
        Some(row("显示方式", selector))
    }

    pub(super) fn arrangement_button(&self, current: Mode, cx: &Context<Self>) -> Div {
        let count: usize = self.monitors.iter().map(|m| m.copies).sum();
        let mut bar = div().flex().items_center().gap(px(9.));
        let extended = count > 1 && count == self.monitors.len();
        if let Some(plan) = &self.hardware.screen_plan {
            bar = bar.child(Button::new("cancel-arrange", "取消").on_click(cx.listener(
                |d, _, _, cx| {
                    d.hardware.screen_plan = None;
                    cx.emit(crate::Redraw::Settings);
                },
            )));
            if plan.screens != plan.original {
                bar = bar.child(
                    Button::new("preview-arrange", "预览 15 秒")
                        .variant(ButtonVariant::Primary)
                        .on_click(cx.listener(|d, _, _, cx| d.preview_arrangement(cx))),
                );
            }
            return bar;
        }
        bar = bar.child(sub(format!("已连接 {count} 台")));
        if extended && self.trial.is_none() && self.hardware.active_mode == Some(current) {
            bar = bar.child(
                Button::new("arrange-displays", "排列…").on_click(cx.listener(|d, _, _, cx| {
                    if d.trial.is_none()
                        && d.monitors.len() > 1
                        && d.monitors.iter().all(|m| m.copies == 1)
                    {
                        d.hardware.reference_screen = None;
                        d.hardware.screen_plan = Some(Arrangement::new(
                            &d.monitors.iter().map(|m| m.screen).collect::<Vec<_>>(),
                        ));
                        cx.emit(crate::Redraw::Settings);
                    }
                })),
            );
        }
        bar
    }

    pub(super) fn arrange_rows(
        &self,
        plan: &Arrangement,
        selected: Device,
        cx: &Context<Self>,
    ) -> Div {
        let Some((idx, anchor)) = reference(plan, selected, self.hardware.reference_screen) else {
            return div();
        };
        let Some(target) = plan.screens.iter().find(|s| s.device == selected) else {
            return div();
        };
        let main = plan
            .screens
            .iter()
            .position(|a| a.primary)
            .unwrap_or_default();
        let selected_id = plan
            .screens
            .iter()
            .position(|a| a.device == selected)
            .unwrap_or_default();
        let mut rows = settings_group();
        let mut primary = div()
            .flex()
            .items_center()
            .gap(px(10.))
            .child(sub(format!("显示器 {}", main + 1)));
        if !target.primary {
            primary = primary.child(
                Button::new("set-primary", format!("改为显示器 {}", selected_id + 1)).on_click(
                    cx.listener(move |d, _, _, cx| d.edit_screens(|p| p.set_primary(selected), cx)),
                ),
            );
        }
        rows = rows.child(row("主显示器", primary));
        if plan.screens.len() > 2 {
            let mut peers = div().flex().flex_wrap().gap(px(3.));
            for (j, s) in plan.screens.iter().enumerate() {
                if s.device == selected {
                    continue;
                }
                let reference = s.device;
                let mut b = Button::new(("arrange-anchor", j), format!("{}", j + 1));
                if j == idx {
                    b = b.variant(ButtonVariant::Primary)
                }
                peers = peers.child(b.on_click(cx.listener(move |d, _, _, cx| {
                    d.hardware.reference_screen = Some(reference);
                    cx.emit(crate::Redraw::Settings);
                })));
            }
            rows = rows.child(row("参考显示器", peers));
        }
        let current = plan.side(selected, anchor);
        let mut directions = strip();
        for (i, (v, label)) in [
            (Side::Left, "左侧"),
            (Side::Right, "右侧"),
            (Side::Above, "上方"),
            (Side::Below, "下方"),
        ]
        .into_iter()
        .enumerate()
        {
            directions = directions.child(
                segment("arrange-side", i, label, current == Some(v)).on_click(cx.listener(
                    move |d, _, _, cx| {
                        d.edit_screens(|p| p.beside(selected, anchor, v, Align::Center), cx)
                    },
                )),
            );
        }
        rows = rows.child(row(format!("相对显示器 {}", idx + 1), directions));
        if let Some(side) = current {
            let b = plan.screens[idx];
            let vertical = matches!(side, Side::Left | Side::Right);
            let labels = if vertical {
                ["顶部", "居中", "底部"]
            } else {
                ["左侧", "居中", "右侧"]
            };
            let (length, other) = if vertical {
                (target.height, b.height)
            } else {
                (target.width, b.width)
            };
            if length != other {
                let mut align = strip();
                for (i, alignment) in [Align::Start, Align::Center, Align::End]
                    .into_iter()
                    .enumerate()
                {
                    let mut copy = plan.clone();
                    let active = copy.beside(selected, anchor, side, alignment).is_ok()
                        && copy.screens == plan.screens;
                    align = align.child(segment("arrange-align", i, labels[i], active).on_click(
                        cx.listener(move |d, _, _, cx| {
                            d.edit_screens(|p| p.beside(selected, anchor, side, alignment), cx)
                        }),
                    ));
                }
                rows = rows.child(row("边缘对齐", align));
            }
        }
        rows
    }
}
