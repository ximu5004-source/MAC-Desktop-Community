use super::*;

const PITCH: f32 = 56.;
const LIMIT: usize = 9;

#[derive(Default)]
pub(super) struct Fan {
    start: Option<Instant>,
    from: f32,
    target: f32,
    moved: Option<Instant>,
}
impl Fan {
    pub(super) fn open(&mut self) {
        *self = Self {
            start: Some(Instant::now()),
            ..Self::default()
        };
    }
    fn sample(&self, now: Instant) -> (f32, bool) {
        let Some(t) = self.moved else {
            return (self.target, false);
        };
        let elapsed = now.saturating_duration_since(t).as_secs_f32();
        let position = if elapsed > 0.22 {
            self.target.round()
        } else {
            self.target
        };
        let ease = |t: f32| 1. - (1. - t.clamp(0., 1.)).powi(3);
        if elapsed > 0.22 {
            return (
                self.target + (position - self.target) * ease((elapsed - 0.22) / 0.13),
                elapsed < 0.35 && position != self.target,
            );
        }
        (
            self.from + (position - self.from) * ease(elapsed / 0.145),
            elapsed < 0.145 || position.fract() != 0.,
        )
    }
    fn scroll(&mut self, delta: f32, limit: f32, now: Instant) {
        let (pos, moving) = self.sample(now);
        let next = (if moving { self.target } else { pos } + delta).clamp(0., limit);
        if next != self.target || !moving {
            self.from = pos;
            self.moved = Some(now);
            self.target = next;
        }
    }
}

fn position(row: f32, bend_limit: f32) -> (f32, f32) {
    let bend = (1.25 * row.clamp(0., 9.).powi(2)).min(bend_limit);
    (bend, row * PITCH)
}

impl Desktop {
    pub(super) fn fan_view(
        &mut self,
        x: f32,
        bottom: f32,
        w: &Window,
        cx: &Context<Self>,
    ) -> AnyElement {
        let [sw, sh] = self.screen;
        let search = self.stack.search;
        let back = !self.stack.parents.is_empty();
        let header = if search || back { 46. } else { 0. } + if search { 42. } else { 0. };
        let available = (sh - bottom - 79. - header).max(PITCH);
        let query = self.query(cx).to_lowercase();
        let filter = (!query.is_empty()).then(|| {
            self.folder
                .iter()
                .enumerate()
                .filter_map(|(i, e)| e.name.to_lowercase().contains(&query).then_some(i))
                .collect::<Vec<_>>()
        });
        let count = filter.as_ref().map_or(self.folder.len(), Vec::len);
        let rows = count.clamp(1, LIMIT).min((available / PITCH) as usize);
        let height = rows as f32 * PITCH;
        let max_scroll = count.saturating_sub(rows) as f32;
        let now = Instant::now();
        let (scroll, moving) = self.stack.fan.sample(now);
        let scroll = scroll.min(max_scroll);
        let elapsed = self.stack.fan.start.map_or(999., |start| {
            now.saturating_duration_since(start).as_secs_f32() * 1000.
        });
        if moving || elapsed < 430. {
            w.on_next_frame(|w, _| w.refresh());
        }
        let x = x.clamp(82., sw - 38.);
        let label_width = (x - 40.).clamp(38., 204.);
        let bend_limit = (sw - x - 36.).clamp(0., 102.);
        let origin = label_width + 30.;
        let width = origin + bend_limit + 30.;
        let left = x - origin;
        let mut list = div()
            .id(("stack-fan", self.stack.revision))
            .relative()
            .w(px(width))
            .h(px(height))
            .overflow_hidden()
            .flex_none()
            .on_scroll(cx.listener(move |d, e: &ScrollEvent, w, cx| {
                let delta = match e.delta {
                    ScrollDelta::Lines(p) => {
                        let lines = p.y + p.x;
                        if lines.abs() < 1. {
                            lines
                        } else {
                            lines.signum() * (lines.abs() / 3.).round().max(1.)
                        }
                    }
                    ScrollDelta::Pixels(p) => f32::from(p.y + p.x) / PITCH,
                };
                if delta.is_finite() && delta != 0. && max_scroll > 0. {
                    d.stack.fan.scroll(delta, max_scroll, Instant::now());
                    cx.stop_propagation();
                    w.refresh();
                }
            }));
        if count == 0 {
            let prompt = if self.stack.loading {
                "正在读取文件夹…"
            } else if self.stack.unavailable {
                "无法访问这个文件夹"
            } else if !query.is_empty() {
                "没有匹配的项目"
            } else {
                "此处还没有项目"
            };
            list = list.child(
                glass::panel(14.)
                    .absolute()
                    .right(px(bend_limit + 4.))
                    .bottom(px(10.))
                    .px(px(14.))
                    .py(px(8.))
                    .child(prompt),
            );
        }
        for i in (scroll.floor() as usize..count.min(scroll.ceil() as usize + rows)).rev() {
            let index = filter.as_ref().map_or(i, |v| v[i]);
            let entry = self.folder[index].clone();
            let dir = self.stack.directories.contains(&entry.path);
            let row = i as f32 - scroll;
            let t = ((elapsed - 16. * (i.min(7) as f32)) / 310.).clamp(0., 1.);
            let k = motion::curve(t, 0.2, 0.8, 0.28, 1.);
            let (bend, rise) = position((row + 1.) * k - 1., bend_limit);
            let size = 48. * (0.62 + 0.38 * k);
            let art = if dir {
                picture(self.layout.folder_image(&entry.path), size)
            } else {
                self.art(&entry.path, size)
            };
            let target = entry.path.clone();
            let action = if dir {
                A::StackEnter(entry.path)
            } else {
                A::Open(entry.path)
            };
            let group: SharedString = format!("fan-{index}").into();
            let label = glass::material(
                13.,
                if theme::is_dark() {
                    rgba(0x17191ec9)
                } else {
                    rgba(0xffffff9c)
                },
            )
            .max_w(px(label_width))
            .rounded(px(13.))
            .child(
                div()
                    .px(px(11.))
                    .py(px(5.))
                    .truncate()
                    .text_size(px(13.))
                    .line_height(px(20.))
                    .rounded(px(13.))
                    .group_hover(group.clone(), |s| {
                        s.bg(rgb(0x247be7)).text_color(rgb(0xffffff))
                    })
                    .child(entry.name),
            );
            list = list.child(
                div()
                    .id(("fan-item", index))
                    .group(group)
                    .absolute()
                    .opacity(k)
                    .right(px(width - origin - bend - size * 0.5))
                    .bottom(px(rise))
                    .h(px(PITCH))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            d.item_menu(&target, e.position, cx)
                        }),
                    )
                    .child(label)
                    .child(art),
            );
        }
        let mut body = div()
            .absolute()
            .occlude()
            .bottom(px(bottom))
            .left(px(left))
            .w(px(width))
            .flex()
            .flex_col()
            .gap(px(4.))
            .items_center();
        if back || search {
            body = body.child(
                glass::panel(18.)
                    .w_full()
                    .p(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .when(back, |d| d.child(cmd("‹", A::StackBack, cx)))
                    .child(div().flex_1().truncate().child(self.folder_name.clone()))
                    .child(
                        div()
                            .id("fan-find")
                            .p(px(6.))
                            .cursor_pointer()
                            .child(glyph(Icon::Search, 16., theme::text()))
                            .on_click(cx.listener(|d, _, w, cx| d.stack_find(w, cx))),
                    ),
            );
        }
        if search {
            body = body.child(self.search_field(w, cx));
        }
        body.child(
            div()
                .opacity(((elapsed - 140.) / 200.).clamp(0., 1.))
                .child(cmd(
                    format!("{}  ↗", self.layout.open_manager_label()),
                    A::CurrentFolder,
                    cx,
                )),
        )
        .child(list)
        .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Fan, Instant, position};
    #[test]
    fn bend_follows_screen_position() {
        assert_eq!(position(0., 102.), (0., 0.));
        assert_eq!(position(8., 102.), (80., 448.));
        assert_eq!(position(21. - 13., 102.), position(8., 102.));
        assert_eq!(position(4., 12.), (12., 224.));
    }
    #[test]
    fn scrolling_snaps_and_reopens_at_the_folder() {
        let mut fan = Fan::default();
        let now = Instant::now();
        fan.scroll(1.6, 19., now);
        assert!((0.0..1.6).contains(&fan.sample(now + Duration::from_millis(42)).0));
        assert_eq!(fan.sample(now + Duration::from_millis(390)), (2., false));
        fan.scroll(60., 19., now + Duration::from_secs(1));
        assert_eq!(fan.sample(now + Duration::from_secs(2)), (19., false));
        fan.open();
        assert_eq!(fan.sample(now), (0., false));
    }
}
