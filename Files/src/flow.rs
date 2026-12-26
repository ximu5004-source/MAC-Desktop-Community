//! List columns and photo strips. Geometry stays in logical pixels and is
//! shared by painting, keyboard reveal and rectangle selection.
use super::*;
use desktop_kit::scrollbar::horizontal_scrollbar;
use std::ops::Range;

const ROW: f32 = 26.;
const GAP: f32 = 6.;
const HEADER: f32 = 32.;
#[derive(Default, Clone, Copy, Debug)]
pub(super) struct Slot {
    pub left: f32,
    pub top: f32,
    pub width: f32,
    pub height: f32,
    band: usize,
}
impl Slot {
    pub fn rect(self) -> Bounds<Pixels> {
        Bounds::new(
            point(px(self.left), px(self.top)),
            size(px(self.width), px(self.height)),
        )
    }
}
struct Band {
    start: f32,
    end: f32,
    range: Range<usize>,
    heading: Option<usize>,
}
#[derive(PartialEq, Eq)]
struct Key {
    table: u64,
    width: u32,
    height: u32,
    side: u16,
    columns: usize,
    horizontal: bool,
    extensions: bool,
}
#[derive(Default)]
pub(super) struct Flow {
    key: Option<Key>,
    bands: Vec<Band>,
    slots: Vec<Slot>,
    length: f32,
    aspect: Vec<f32>,
    dirty: Option<usize>,
    pub reveal: Option<usize>,
    pub handle: ScrollHandle,
}
fn column_label(item: &Item, extensions: bool) -> f32 {
    let value =
        if !item.is_folder() && (!extensions || matches!(item.extension.as_str(), "lnk" | "url")) {
            item.name
                .rsplit_once('.')
                .filter(|(stem, _)| !stem.is_empty())
                .map(|(stem, _)| stem)
                .unwrap_or(&item.name)
        } else {
            &item.name
        };
    value
        .chars()
        .take(96)
        .map(|c| match c {
            'i' | 'l' | 'I' | ' ' | '.' | ',' | ':' | ';' => 4.2,
            'W' | 'M' | 'w' | 'm' | '@' => 11.5,
            _ if c.is_ascii() => 7.4,
            _ => 13.5,
        })
        .sum::<f32>()
        + 53.
}
impl Flow {
    pub fn slot(&self, pos: usize) -> Option<Slot> {
        self.slots.get(pos).copied()
    }
    fn visible_bands(&self, start: f32, end: f32) -> Range<usize> {
        let first = self.bands.partition_point(|v| v.end < start);
        let last = self.bands.partition_point(|v| v.start <= end);
        first..last
    }
    pub fn in_box(&self, selection: Bounds<Pixels>) -> Vec<usize> {
        let horizontal = self.key.as_ref().is_some_and(|k| k.horizontal);
        let base = self.handle.bounds().origin + self.handle.offset();
        let area = Bounds::new(selection.origin - base, selection.size);
        let (a, b) = if horizontal {
            (area.left(), area.right())
        } else {
            (area.top(), area.bottom())
        };
        self.visible_bands(a.into(), b.into())
            .flat_map(|i| self.bands[i].range.clone())
            .filter(|&pos| area.intersects(&self.slots[pos].rect()))
            .collect()
    }
    pub fn neighbor(&self, pos: usize, step: isize) -> Option<usize> {
        let slot = self.slots.get(pos)?;
        let band = &self.bands[slot.band];
        let mut i = slot.band;
        loop {
            i = i.checked_add_signed(step)?;
            let next = self.bands.get(i)?;
            if !next.range.is_empty() {
                return Some(next.range.start + (pos - band.range.start).min(next.range.len() - 1));
            }
        }
    }
    pub fn measure(&mut self, table: &Table, item: &ImageKey, ratio: f32) {
        if !ratio.is_finite() || ratio <= 0. {
            return;
        }
        if let Some(pos) = table.position_of(&item.0)
            && let Some(value) = self.aspect.get_mut(pos)
            && self
                .key
                .as_ref()
                .is_some_and(|k| k.table == table.revision && !k.horizontal)
            && (ratio - *value).abs() > 0.001
        {
            *value = ratio.clamp(0.08, 12.);
            let band = self.slots[pos].band;
            self.dirty = Some(self.dirty.unwrap_or(band).min(band))
        }
    }
    fn horizontal(&mut self, key: &Key, table: &Table) {
        let room = (key.height as f32 - 18.).max(ROW);
        let max_width = (key.width as f32 - 20.).max(94.);
        let count = (room / ROW).floor().max(1.) as usize;
        let mut first = 0;
        let flush = |flow: &mut Self, first: usize, end: usize| {
            for start in (first..end).step_by(count) {
                let range = start..(start + count).min(end);
                let w = range
                    .clone()
                    .map(|pos| column_label(&table.entry(pos).item, key.extensions))
                    .fold(104f32, f32::max)
                    .ceil()
                    .min(max_width);
                for (row, pos) in range.clone().enumerate() {
                    flow.slots[pos] = Slot {
                        left: flow.length,
                        top: 4. + ROW * row as f32,
                        width: w,
                        height: ROW - 1.,
                        band: flow.bands.len(),
                    };
                }
                flow.bands.push(Band {
                    start: flow.length,
                    end: flow.length + w,
                    range,
                    heading: None,
                });
                flow.length += w + GAP;
            }
        };
        // Reserve a label column only for a grouped list.
        let mut end = 0;
        for (i, line) in table.rows.iter().enumerate() {
            match line {
                Line::Items(r) => end = r.end,
                Line::Group { .. } => {
                    flush(self, first, end);
                    first = end;
                    let span = 148f32.min(max_width);
                    self.bands.push(Band {
                        start: self.length,
                        end: self.length + span,
                        range: 0..0,
                        heading: Some(i),
                    });
                    self.length += span + GAP;
                }
            }
        }
        flush(self, first, end)
    }
    fn align(&mut self, from: usize, width: f32, columns: usize) {
        let usable = (width - 23.).max(40.);
        let target = (usable / columns.max(1) as f32).max(44.);
        let mut y = if from == 0 {
            5.
        } else {
            self.bands[from - 1].end + GAP
        };
        for (ix, b) in self.bands.iter_mut().enumerate().skip(from) {
            b.start = y;
            if b.heading.is_some() {
                b.end = y + HEADER
            } else {
                let ratio = b.range.clone().map(|i| self.aspect[i]).sum::<f32>();
                let room = usable - GAP * (b.range.len().saturating_sub(1)) as f32;
                let height = (room / ratio.max(0.01)).min(target * 1.52).max(6.);
                let mut x = 10.;
                for pos in b.range.clone() {
                    let w = (self.aspect[pos] * height).min(usable);
                    self.slots[pos] = Slot {
                        left: x,
                        top: y,
                        width: w,
                        height,
                        band: ix,
                    };
                    x += w + GAP;
                }
                b.end = y + height
            }
            y = b.end + GAP;
        }
        self.length = y + 6.
    }
    fn refresh(&mut self, key: Key, table: &Table, images: &Pictures) {
        let was_horizontal = self.key.as_ref().map(|k| k.horizontal);
        if self.key.as_ref() != Some(&key) {
            self.bands.clear();
            self.slots.clear();
            self.aspect.clear();
            self.slots.resize(table.visible.len(), Slot::default());
            self.length = 8.;
            self.dirty = None;
            if was_horizontal != Some(key.horizontal) {
                self.handle = Default::default()
            }
            if key.horizontal {
                self.horizontal(&key, table)
            } else {
                self.aspect.resize(table.visible.len(), 1.2);
                for (image, art) in &images.images {
                    if let Some(art) = art
                        && let Some(i) = table.position_of(&image.0)
                    {
                        let sz = art.size(0);
                        self.aspect[i] =
                            (sz.width.0 as f32 / sz.height.0.max(1) as f32).clamp(0.08, 12.);
                    }
                }
                for (i, line) in table.rows.iter().enumerate() {
                    let (range, heading) = match line {
                        Line::Items(r) => (r.clone(), None),
                        Line::Group { .. } => (0..0, Some(i)),
                    };
                    self.bands.push(Band {
                        start: 0.,
                        end: 0.,
                        range,
                        heading,
                    })
                }
                self.align(0, key.width as f32, key.columns)
            }
            self.key = Some(key)
        } else if let Some(from) = self.dirty.take() {
            let top = -f32::from(self.handle.offset().y);
            let anchor = self.bands.partition_point(|b| b.end < top);
            let old = self.bands.get(anchor).map(|b| b.start);
            self.align(from, key.width as f32, key.columns);
            if let Some(start) = old
                && from < anchor
            {
                let next = (top + self.bands[anchor].start - start).max(0.);
                self.handle.set_offset(point(px(0.), px(-next)))
            }
        }
        if let Some(pos) = self.reveal.take()
            && let Some(slot) = self.slot(pos)
        {
            let key = self.key.as_ref().unwrap();
            let (start, end, offset, size) = if key.horizontal {
                (
                    slot.left,
                    slot.left + slot.width,
                    self.handle.offset().x,
                    key.width as f32,
                )
            } else {
                (
                    slot.top,
                    slot.top + slot.height,
                    self.handle.offset().y,
                    key.height as f32,
                )
            };
            let top = -f32::from(offset);
            let next = if start < top {
                start - 6.
            } else if end > top + size {
                end - size + 6.
            } else {
                top
            };
            let v = px(-next.clamp(0., (self.length - size).max(0.)));
            self.handle.set_offset(if key.horizontal {
                point(v, px(0.))
            } else {
                point(px(0.), v)
            });
        }
    }
}
impl Pane {
    pub(super) fn use_flow(&self) -> bool {
        matches!(self.layout.view, View::Photos | View::List)
    }
    pub(super) fn compute_flow(&mut self, images: &Pictures, extensions: bool) {
        if !self.use_flow() {
            if self.flow.key.is_some() {
                self.flow = Flow::default()
            }
            return;
        }
        let size = self.flow.handle.bounds().size;
        let h = f32::from(size.height);
        let height = if h > 20. { h } else { self.height };
        let key = Key {
            table: self.table.revision,
            width: self.width.max(20.) as u32,
            height: height.max(20.) as u32,
            side: self.layout.size,
            columns: self.columns(),
            horizontal: self.layout.view == View::List,
            extensions,
        };
        self.flow.refresh(key, &self.table, images);
    }
}

impl Browser {
    pub(super) fn flow_view(&self, p: &Pane, cx: &mut Cx) -> Div {
        let flow = &p.flow;
        let id = p.id;
        let horizontal = p.layout.view == View::List;
        let offset = flow.handle.offset();
        let (start, extent) = if horizontal {
            (-f32::from(offset.x), p.width)
        } else {
            (-f32::from(offset.y), p.height)
        };
        let overscan = if horizontal { 360. } else { 440. };
        let mut content = div()
            .flex_none()
            .relative()
            .when(horizontal, |d| d.w(px(flow.length)).h_full())
            .when(!horizontal, |d| d.h(px(flow.length)).w_full());
        let mut month = None;
        for b in &flow.bands[flow.visible_bands(start - overscan, start + extent + overscan)] {
            if let Some(i) = b.heading {
                let (left, top, width) = if horizontal {
                    (b.start, 4., b.end - b.start)
                } else {
                    (0., b.start, p.width - 12.)
                };
                content = content.child(
                    div()
                        .absolute()
                        .left(px(left))
                        .top(px(top))
                        .w(px(width))
                        .h(px(HEADER))
                        .child(self.line(p, i, cx)),
                );
            }
            for pos in b.range.clone() {
                let slot = flow.slots[pos];
                if !horizontal && month.is_none() && b.end >= start {
                    let when = p.table.entry(pos).item.modified;
                    if when > 0 {
                        month = Some(at(when, "%Y"))
                    }
                }
                content = content.child(
                    row()
                        .absolute()
                        .left(px(slot.left))
                        .top(px(slot.top))
                        .w(px(slot.width))
                        .h(px(slot.height))
                        .overflow_hidden()
                        .child(self.entry_cell(p, pos, cx)),
                )
            }
        }
        let list = div()
            .id(("columns-or-strips", id))
            .size_full()
            .relative()
            .when(horizontal, |d| d.overflow_x_scroll())
            .when(!horizontal, |d| d.overflow_y_scroll())
            .track_scroll(&flow.handle)
            .child(content);
        let wrap = div().relative().size_full().child(list);
        if horizontal {
            wrap.child(horizontal_scrollbar(flow.handle.clone(), p.thumb.clone()))
        } else {
            let thumb = f32::from(flow.handle.max_offset().y);
            wrap.when_some(month.filter(|_| thumb > 150. && start > 32.), |d, year| {
                d.child(
                    div()
                        .absolute()
                        .right(px(14.))
                        .top(
                            px(6.) + (px((p.height - 44.).max(0.)) * (start / thumb).clamp(0., 1.)),
                        )
                        .rounded(px(12.))
                        .shadow_sm()
                        .bg(layer())
                        .px(px(8.))
                        .py(px(2.))
                        .child(quiet(year)),
                )
            })
            .child(scrollbar(flow.handle.clone(), p.thumb.clone()))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn large_list_has_bounded_visible_work_and_stable_alignment() {
        let mut table = Table::default();
        for n in 0..10000 {
            let title = format!("样张{n}.jpg");
            table
                .entries
                .push(Entry::virtual_entry((&title).into(), title, false, 0, 400))
        }
        let mut a = Arrangement {
            view: View::List,
            ..Default::default()
        };
        let mut f = Flow::default();
        table.recalc(&a, 4);
        let key = |horizontal| Key {
            table: table.revision,
            width: 780,
            height: 410,
            side: 70,
            columns: 4,
            horizontal,
            extensions: true,
        };
        f.refresh(key(true), &table, &Default::default());
        assert!(f.visible_bands(5000., 5800.).len() < 11);
        assert_eq!(f.slots[0].left, f.slots[2].left);
        let end = f.neighbor(1, 1).unwrap();
        assert_eq!(f.neighbor(end, -1), Some(1));
        assert_eq!(f.in_box(f.slots[1].rect()), [1]);
        a.view = View::Photos;
        table.recalc(&a, 4);
        f.refresh(
            Key {
                table: table.revision,
                width: 780,
                height: 410,
                side: 70,
                columns: 4,
                horizontal: false,
                extensions: true,
            },
            &table,
            &Default::default(),
        );
        for (n, v) in f.aspect.iter_mut().enumerate() {
            *v = [1.82, 0.6, 1., 1.333, 0.5, 2.4][n % 6]
        }
        f.align(0, 780., 4);
        for (i, pair) in f.slots.windows(2).enumerate() {
            assert!(!pair[0].rect().intersects(&pair[1].rect()));
            assert!(pair[0].left + pair[0].width < 780.);
            assert!((pair[0].width / pair[0].height - f.aspect[i]).abs() < 0.01)
        }
    }
}
