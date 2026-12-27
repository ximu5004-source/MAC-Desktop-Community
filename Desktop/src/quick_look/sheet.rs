//! Contact sheet for the current selection. Decode only the visible page and
//! stop processing stale requests when the user leaves or changes pages.
use super::*;
use std::ops::Range;

pub(super) struct Sheet {
    pub picked: usize,
    range: Range<usize>,
    thumbnails: HashMap<usize, Picture>,
}

impl Sheet {
    fn discard(&mut self, cx: &mut App) {
        for (_, thumb) in self.thumbnails.drain() {
            cx.drop_image(thumb, None);
        }
    }
}

fn grid(view: Size<Pixels>) -> (usize, usize) {
    let columns = (((f32::from(view.width) - 40.) / 138.) as usize).clamp(2, 6);
    let rows = (((f32::from(view.height) - 114.) / 118.) as usize).clamp(1, 4);
    (columns, rows)
}

impl Viewer {
    pub(super) fn dismiss_sheet(&mut self, cx: &mut App) {
        if let Some(mut sheet) = self.sheet.take() {
            sheet.discard(cx);
            self.sheet_epoch = self.sheet_epoch.wrapping_add(1);
        }
    }

    pub(super) fn toggle_sheet(&mut self, cx: &mut Context<Self>) {
        if let Some(sheet) = &self.sheet {
            self.choose(sheet.picked, cx);
        } else if self.files.len() > 1 {
            self.sheet = Some(Sheet {
                picked: self.index,
                range: 0..0,
                thumbnails: HashMap::new(),
            });
            cx.notify();
        }
    }

    fn choose(&mut self, index: usize, cx: &mut Context<Self>) {
        self.dismiss_sheet(cx);
        if index != self.index && index < self.files.len() {
            self.index = index;
            self.page = 0;
            self.pages = 1;
            self.load(cx);
        } else {
            cx.notify();
        }
    }

    pub(super) fn step_sheet(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some(sheet) = &mut self.sheet {
            let next = sheet
                .picked
                .saturating_add_signed(by)
                .min(self.files.len() - 1);
            if sheet.picked != next {
                sheet.picked = next;
                cx.notify();
            }
        }
    }

    pub(super) fn sheet_key(&mut self, key: &str, w: &Window, cx: &mut Context<Self>) -> bool {
        let (cols, rows) = grid(w.viewport_size());
        let stride = cols as isize;
        let step = match key {
            "left" => -1,
            "right" => 1,
            "up" => -stride,
            "down" => stride,
            "pageup" => -(rows as isize) * stride,
            "pagedown" => rows as isize * stride,
            "home" => -(self.files.len() as isize),
            "end" => self.files.len() as isize,
            "enter" => {
                self.toggle_sheet(cx);
                return true;
            }
            "escape" => {
                self.dismiss_sheet(cx);
                cx.notify();
                return true;
            }
            _ => return false,
        };
        self.step_sheet(step, cx);
        true
    }

    // The sheet never follows shortcuts or walks a folder to create a tile.
    fn prepare_tiles(&mut self, range: Range<usize>, cx: &mut Context<Self>) {
        let sheet = self.sheet.as_mut().unwrap();
        if sheet.range == range {
            return;
        }
        sheet.discard(cx);
        sheet.range = range.clone();
        self.sheet_epoch = self.sheet_epoch.wrapping_add(1);
        let epoch = self.sheet_epoch;
        let paths: Vec<_> = range.map(|idx| (idx, self.files[idx].clone())).collect();
        cx.spawn(async move |weak, cx| {
            for (idx, path) in paths {
                let thumb = cx
                    .background_spawn(async move { data::thumbnail(&path) })
                    .await;
                let changed = weak.update(cx, |v, cx| {
                    if v.sheet_epoch != epoch {
                        return false;
                    }
                    if let Some(thumb) = thumb
                        && let Some(sheet) = &mut v.sheet
                    {
                        sheet.thumbnails.insert(idx, thumb);
                        cx.notify();
                    }
                    true
                });
                if !matches!(changed, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
    }

    pub(super) fn sheet_view(&mut self, w: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let viewport = w.viewport_size();
        let (cols, rows) = grid(viewport);
        let slots = cols * rows;
        let current = self.sheet.as_ref().unwrap().picked;
        let start = current / slots * slots;
        let end = (start + slots).min(self.files.len());
        self.prepare_tiles(start..end, cx);
        let sheet = self.sheet.as_ref().unwrap();
        // Small selections form one centred group. Keep all labels on the same
        // baseline even when a picture, folder and document share a row.
        let count = end - start;
        let used_cols = cols.min(count);
        let used_rows = count.div_ceil(cols);
        let area_w = (f32::from(viewport.width) - 44.).max(1.);
        let area_h = (f32::from(viewport.height) - 118.).max(1.);
        let width = (area_w / used_cols as f32).min(206.);
        let height = (area_h / used_rows as f32).min(206.);
        let dx = (area_w - width * used_cols as f32) * 0.5;
        let dy = (area_h - height * used_rows as f32) * 0.5;
        let side = (height - 48.).clamp(48., 144.).min((width - 24.).max(1.));
        let animation = motion::enter(("quick-sheet", self.sheet_epoch), 145, w, cx);
        let mut node = div()
            .size_full()
            .relative()
            .overflow_hidden()
            .opacity(0.42 + 0.58 * animation);
        let owner = self.owner.upgrade();
        for i in start..end {
            let path = &self.files[i];
            let filename = path
                .file_name()
                .unwrap_or(path.as_os_str())
                .to_string_lossy()
                .into_owned();
            let tip = filename.clone();
            let folder = owner
                .as_ref()
                .is_some_and(|o| o.read(cx).board_directory(&path.to_string_lossy()));
            let icon = if let Some(picture) = sheet.thumbnails.get(&i) {
                img(picture.clone())
                    .size(px(side))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else if folder {
                img(self.folder_picture(path, cx))
                    .size(px(side))
                    .object_fit(ObjectFit::Contain)
                    .into_any_element()
            } else {
                let (mark, color) = super::view::file_mark(&filename);
                glyph(mark, side * 0.70, color).into_any_element()
            };
            node = node.child(
                div()
                    .id(("sheet-tile", i))
                    .absolute()
                    .left(px(14. + dx + ((i - start) % cols) as f32 * width))
                    .top(px(15.
                        + dy
                        + ((i - start) / cols) as f32 * height
                        + 6. * (1. - animation)))
                    .w(px(width - 6.))
                    .h(px(height - 6.))
                    .flex()
                    .flex_col()
                    .gap(px(7.))
                    .items_center()
                    .justify_center()
                    .p(px(6.))
                    .rounded(px(13.))
                    .cursor_pointer()
                    .when(i == current, |d| {
                        d.bg(theme::signal().opacity(0.13))
                            .border_1()
                            .border_color(theme::signal().opacity(0.55))
                    })
                    .hover(|d| d.bg(theme::wash_strong()))
                    .child(
                        div()
                            .size(px(side))
                            .flex_none()
                            .flex()
                            .items_center()
                            .justify_center()
                            .child(icon),
                    )
                    .child(
                        div()
                            .w_full()
                            .text_center()
                            .text_size(px(13.))
                            .truncate()
                            .child(filename),
                    )
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(tip.clone())).into())
                    .on_click(cx.listener(move |v, _, _, cx| v.choose(i, cx))),
            );
        }
        node.into_any_element()
    }

    pub(super) fn sheet_step(viewport: Size<Pixels>) -> isize {
        let (cols, rows) = grid(viewport);
        (cols * rows) as isize
    }
}
