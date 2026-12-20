use super::*;
use windows::Win32::{
    Foundation::{HWND, RECT},
    Graphics::Dwm::*,
};
struct Thumb(isize);
impl Drop for Thumb {
    fn drop(&mut self) {
        unsafe {
            let _ = DwmUnregisterThumbnail(self.0);
        }
    }
}
impl Thumb {
    fn new(window: &Window, app: &shell::Task, bounds: [f32; 4]) -> Option<Self> {
        let dest = shell::hwnd(window)?;
        let scale = window.scale_factor();
        let [x, y, width, height] = bounds.map(|n| n * scale);
        unsafe {
            let result = Self(DwmRegisterThumbnail(dest, HWND(app.handle as _)).ok()?);
            let s = DwmQueryThumbnailSourceSize(result.0).ok()?;
            if s.cx <= 0 || s.cy <= 0 {
                return None;
            }
            let ratio = (width / s.cx as f32).min(height / s.cy as f32);
            let dx = (width - s.cx as f32 * ratio) * 0.5;
            let dy = (height - s.cy as f32 * ratio) * 0.5;
            let props = DWM_THUMBNAIL_PROPERTIES {
                dwFlags: DWM_TNP_RECTDESTINATION | DWM_TNP_VISIBLE | DWM_TNP_OPACITY,
                rcDestination: RECT {
                    left: (x + dx).round() as i32,
                    top: (y + dy).round() as i32,
                    right: (x + width - dx).round() as i32,
                    bottom: (y + height - dy).round() as i32,
                },
                opacity: 255,
                fVisible: true.into(),
                ..Default::default()
            };
            DwmUpdateThumbnailProperties(result.0, &props).ok()?;
            Some(result)
        }
    }
}
pub struct Preview {
    index: usize,
    path: String,
    center: f32,
    from: Instant,
    leave: Option<Instant>,
    held: bool,
    visible: bool,
    targets: Vec<isize>,
    placement: Option<[i32; 4]>,
    thumbs: Vec<Option<Thumb>>,
}
impl Preview {
    pub fn remap(&mut self, indices: &[Option<usize>]) -> bool {
        let Some(index) = indices.get(self.index).copied().flatten() else {
            return false;
        };
        self.index = index;
        true
    }
    pub fn follow_icon(&mut self, index: usize, center: f32) {
        if self.index == index && !self.visible {
            self.center = center;
        }
    }
    pub fn visible(&self) -> bool {
        self.visible
    }
    pub fn new(index: usize, path: String, center: f32, immediate: bool) -> Self {
        Self {
            index,
            path,
            center,
            from: Instant::now(),
            leave: None,
            held: false,
            visible: immediate,
            targets: vec![],
            placement: None,
            thumbs: vec![],
        }
    }
}
impl Desktop {
    pub fn previews(&mut self, left: f32, w: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let mut preview = self.previews.take()?;
        if self.panel != Panel::Home || self.menu.is_some() {
            return None;
        }
        let active = self
            .hovered
            .as_ref()
            .is_some_and(|(_, i)| *i == preview.index as f32);
        if active || preview.held {
            preview.leave = None
        } else {
            if !preview.visible
                || preview.leave.get_or_insert_with(Instant::now).elapsed()
                    >= Duration::from_millis(240)
            {
                return None;
            }
            w.on_next_frame(|w, _| w.refresh());
        }
        if !preview.visible {
            if preview.from.elapsed() < Duration::from_millis(260) {
                w.on_next_frame(|w, _| w.refresh());
                self.previews = Some(preview);
                return None;
            }
            preview.visible = true;
        }
        let tasks = self.tasks_for(&preview.path);
        if tasks.is_empty() {
            return None;
        }
        let width = f32::from(w.viewport_size().width);
        let height = f32::from(w.viewport_size().height);
        let n = tasks.len().min(4);
        let card = ((width - 48.) / n as f32).min(242.);
        let span = card * n as f32 + 16.;
        let x = (preview.center - span * 0.5).clamp(8., (width - span - 8.).max(8.));
        let bottom = self.layout.dock_size as f32 + 58.;
        self.motion.floating = Some([x, height - bottom - 176., x + span, height - bottom]);
        let placement =
            [x, height - bottom, card, 122.].map(|v| (v * w.scale_factor()).round() as i32);
        let targets = tasks.iter().take(n).map(|t| t.handle).collect::<Vec<_>>();
        if preview.targets != targets || preview.placement != Some(placement) {
            preview.placement = Some(placement);
            preview.thumbs.clear();
            for (i, task) in tasks.iter().take(n).enumerate() {
                preview.thumbs.push(Thumb::new(
                    w,
                    task,
                    [
                        x + 14. + i as f32 * card,
                        height - bottom - 135.,
                        card - 12.,
                        122.,
                    ],
                ));
            }
            preview.targets = targets;
        }
        let mut row = glass::dock_material(glass::sheet_radius(), glass::panel_color())
            .occlude()
            .id("dock-windows")
            .absolute()
            .left(px(x - left))
            .bottom(px(bottom - 8.))
            .h(px(176.))
            .w(px(span))
            .flex()
            .p(px(7.))
            .rounded(px(17.))
            .on_hover(cx.listener(|d, over: &bool, w, _| {
                if let Some(s) = d.previews.as_mut() {
                    s.held = *over;
                    w.refresh()
                }
            }));
        for (i, task) in tasks.iter().take(n).enumerate() {
            let open = task.clone();
            let close = task.clone();
            let middle = task.clone();
            row = row.child(
                div()
                    .id(("window-thumb", i))
                    .w(px(card))
                    .h_full()
                    .rounded(px(11.))
                    .flex()
                    .flex_col()
                    .p(px(6.))
                    .cursor_pointer()
                    .hover(|s| s.bg(theme::wash_strong()))
                    .on_click(cx.listener(move |d, _, w, cx| {
                        d.previews = None;
                        d.dispatch(Action::Task(open.clone(), false), w, cx)
                    }))
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |d, _, w, cx| {
                            d.dispatch(Action::CloseWindow(middle.clone()), w, cx)
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(self.art(&task.path, 17.))
                            .child(
                                div()
                                    .truncate()
                                    .flex_1()
                                    .text_size(px(12.))
                                    .child(task.title.clone()),
                            )
                            .child(
                                div()
                                    .id(("close-thumb", i))
                                    .cursor_pointer()
                                    .size(px(20.))
                                    .rounded_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(rgb(0xf55350)).text_color(rgb(0xffffff)))
                                    .on_click(cx.listener(move |d, _, w, cx| {
                                        cx.stop_propagation();
                                        d.dispatch(Action::CloseWindow(close.clone()), w, cx)
                                    }))
                                    .child("×"),
                            ),
                    )
                    .child(
                        div()
                            .flex_1()
                            .flex()
                            .items_center()
                            .justify_center()
                            .when(preview.thumbs[i].is_none(), |s| {
                                s.child(self.art(&task.path, 51.))
                            }),
                    ),
            );
        }
        self.previews = Some(preview);
        Some(row.into_any_element())
    }
}
