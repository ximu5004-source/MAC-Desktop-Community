use super::{DockItem, Icon, motion};
use std::time::Instant;

const DURATION_MS: f32 = 200.;

#[derive(Default)]
pub(crate) struct DockRow {
    pub(super) slots: Vec<Slot>,
    pub(super) divider: usize,
    next_id: usize,
    paused: Option<Instant>,
}

pub(super) struct Slot {
    pub item: DockItem,
    pub id: usize,
    pub index: Option<usize>,
    pub fraction: f32,
    transition: Option<(Instant, f32)>,
    waiting: Option<Instant>,
}

impl Slot {
    fn matches(&self, other: &DockItem) -> bool {
        match (&self.item.path, &other.path) {
            (Some(a), Some(b)) => a.eq_ignore_ascii_case(b),
            (None, None) => self.item.icon == other.icon,
            _ => false,
        }
    }

    fn retarget(&mut self, index: Option<usize>, now: Instant) {
        if self.index.is_some() != index.is_some() {
            self.transition = Some((now, self.fraction));
        }
        self.index = index;
    }

    fn sample(&mut self, now: Instant) {
        let Some((start, from)) = self.transition else {
            return;
        };
        let to = if self.index.is_some() { 1.0_f32 } else { 0. };
        let duration = DURATION_MS * (to - from).abs();
        let ms = now.saturating_duration_since(start).as_secs_f32() * 1000.;
        if ms >= duration {
            self.fraction = to;
            self.transition = None;
        } else {
            let k = motion::curve(ms / duration, 0.25, 0.1, 0.25, 1.);
            self.fraction = from + (to - from) * k;
        }
    }
}

pub(super) struct Remap {
    pub cells: Vec<Option<usize>>,
    pub items: Vec<Option<usize>>,
}

impl DockRow {
    pub(super) fn moving(&self) -> bool {
        self.paused.is_none() && self.slots.iter().any(|s| s.transition.is_some())
    }

    pub(super) fn hold(&mut self, now: Instant) {
        self.paused.get_or_insert(now);
    }

    // A departing icon keeps its artwork and space, but is absent from the live action list.
    pub(super) fn update(
        &mut self,
        items: Vec<DockItem>,
        divider: usize,
        now: Instant,
        mut ready: impl FnMut(&str) -> bool,
    ) -> Option<Remap> {
        let pause = self
            .paused
            .take()
            .map(|at| now.saturating_duration_since(at));
        for slot in &mut self.slots {
            if let Some(delay) = pause
                && let Some((start, _)) = &mut slot.transition
            {
                *start += delay;
            }
            if let Some(since) = slot.waiting {
                slot.transition = Some((now, 0.));
                if now.saturating_duration_since(since).as_millis() >= 80
                    || slot.item.path.as_deref().is_none_or(&mut ready)
                {
                    slot.waiting = None;
                }
            }
            slot.sample(now);
        }
        let same = self
            .slots
            .iter()
            .all(|slot| slot.index.is_some() || slot.transition.is_some())
            && self.slots.iter().filter(|s| s.index.is_some()).count() == items.len()
            && self
                .slots
                .iter()
                .filter(|s| s.index.is_some())
                .zip(&items)
                .all(|(slot, item)| slot.matches(item))
            && self.slots[..self.divider]
                .iter()
                .filter(|s| s.index.is_some())
                .count()
                == divider;
        if same {
            for (slot, item) in self
                .slots
                .iter_mut()
                .filter(|s| s.index.is_some())
                .zip(items)
            {
                slot.item = item;
            }
            return None;
        }

        let first = self.slots.is_empty();
        let old_divider = self.divider;
        let old = std::mem::take(&mut self.slots);
        let mut map = Remap {
            cells: Vec::with_capacity(items.len() + 1),
            items: vec![None; old.iter().filter(|s| s.index.is_some()).count()],
        };
        let mut prior = old.into_iter().enumerate().collect::<Vec<_>>();
        let mut next = Vec::with_capacity(items.len());
        for (i, item) in items.into_iter().enumerate() {
            if let Some(at) = prior.iter().position(|(_, s)| s.matches(&item)) {
                let (previous, mut slot) = prior.remove(at);
                if let Some(old_index) = slot.index {
                    map.items[old_index] = Some(i);
                }
                slot.item = item;
                slot.retarget(Some(i), now);
                next.push((Some(previous), slot));
            } else {
                self.next_id += 1;
                let wait = !first
                    && item.icon == Icon::FtApp
                    && item.path.as_deref().is_some_and(|path| !ready(path));
                next.push((
                    None,
                    Slot {
                        item,
                        id: self.next_id,
                        index: Some(i),
                        fraction: if first { 1. } else { 0. },
                        transition: (!first).then_some((now, 0.)),
                        waiting: wait.then_some(now),
                    },
                ));
            }
        }
        for (previous, mut slot) in prior {
            if slot.fraction <= 0. {
                continue;
            }
            slot.retarget(None, now);
            let at = next
                .iter()
                .position(|(old, _)| old.is_some_and(|i| i > previous))
                .unwrap_or(next.len());
            next.insert(at, (Some(previous), slot));
        }

        self.divider = next
            .iter()
            .position(|(_, slot)| slot.index.is_some_and(|idx| idx + 1 == divider))
            .map_or(0, |i| i + 1);
        for (index, (previous, slot)) in next.into_iter().enumerate() {
            if index == self.divider {
                map.cells.push((!first).then_some(old_divider));
            }
            map.cells
                .push(previous.map(|i| i + usize::from(i >= old_divider)));
            self.slots.push(slot);
        }
        Some(map)
    }

    pub(super) fn cells(&self, size: f32, gap: f32) -> (Vec<motion::Cell>, f32) {
        let mut cells = Vec::with_capacity(self.slots.len() + 1);
        let mut x = 8.;
        for (i, slot) in self.slots.iter().enumerate() {
            if i == self.divider {
                cells.push(motion::Cell {
                    center: x + 13.,
                    width: 2.,
                    icon: false,
                });
                x += 34.;
            }
            let stride = (size + gap) * slot.fraction;
            cells.push(motion::Cell {
                center: x + (stride - gap) * 0.5,
                width: size * slot.fraction,
                icon: true,
            });
            x += stride;
        }
        (cells, x - gap + 8.)
    }
}
