//! Stable names are independent of translated labels, ordinals and display DPI.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Control {
    Wifi,
    Media,
    Bluetooth,
    Hotspot,
    Hdr,
    Mic,
    Dark,
    Displays,
    Night,
    Brightness,
    Volume,
    Mute,
    Notifications,
    Tray,
    Launchpad,
    Island,
    Search,
    Quiet,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Size {
    Small,
    Medium,
    Large,
    Wide,
}

impl Size {
    pub(super) fn span(self) -> [usize; 2] {
        match self {
            Self::Small => [1, 1],
            Self::Medium => [2, 1],
            Self::Large => [2, 2],
            Self::Wide => [4, 1],
        }
    }
}

impl Control {
    pub(super) const DEFAULTS: [Self; 11] = [
        Self::Wifi,
        Self::Media,
        Self::Bluetooth,
        Self::Hotspot,
        Self::Hdr,
        Self::Mic,
        Self::Dark,
        Self::Displays,
        Self::Night,
        Self::Brightness,
        Self::Volume,
    ];
    const EXTRAS: [Self; 7] = [
        Self::Mute,
        Self::Notifications,
        Self::Tray,
        Self::Launchpad,
        Self::Island,
        Self::Search,
        Self::Quiet,
    ];

    pub(super) fn all() -> impl Iterator<Item = Self> {
        Self::DEFAULTS.into_iter().chain(Self::EXTRAS)
    }
    fn id(self) -> &'static str {
        match self {
            Self::Wifi => "wifi",
            Self::Media => "media",
            Self::Bluetooth => "bluetooth",
            Self::Hotspot => "hotspot",
            Self::Hdr => "hdr",
            Self::Mic => "mic",
            Self::Dark => "dark",
            Self::Displays => "displays",
            Self::Night => "night",
            Self::Brightness => "brightness",
            Self::Volume => "volume",
            Self::Mute => "mute",
            Self::Notifications => "notifications",
            Self::Tray => "tray",
            Self::Launchpad => "launchpad",
            Self::Island => "island",
            Self::Search => "search",
            Self::Quiet => "focus",
        }
    }
    pub(super) fn slot(self) -> Slot {
        let size = match self {
            Self::Wifi | Self::Bluetooth | Self::Hotspot | Self::Night | Self::Quiet => {
                Size::Medium
            }
            Self::Brightness | Self::Volume => Size::Wide,
            Self::Media => Size::Large,
            _ => Size::Small,
        };
        Slot {
            control: self,
            size,
        }
    }
    pub(super) fn flexible(self) -> bool {
        matches!(
            self,
            Self::Wifi
                | Self::Bluetooth
                | Self::Hotspot
                | Self::Night
                | Self::Dark
                | Self::Hdr
                | Self::Mic
                | Self::Mute
                | Self::Quiet
        )
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Slot {
    pub control: Control,
    pub size: Size,
}

impl Slot {
    fn decode(s: &str) -> Option<Self> {
        let (id, hint) = s.split_once('.').unwrap_or((s, ""));
        let control = Control::all().find(|k| k.id() == id)?;
        let mut slot = control.slot();
        if control.flexible() {
            slot.size = match hint {
                "small" => Size::Small,
                "medium" => Size::Medium,
                "large" => Size::Large,
                _ => slot.size,
            };
        }
        Some(slot)
    }

    fn key(&self) -> String {
        let id = self.control.id();
        if self.size == self.control.slot().size {
            return id.into();
        }
        let tag = match self.size {
            Size::Small => "small",
            Size::Medium => "medium",
            Size::Large => "large",
            Size::Wide => return id.into(),
        };
        format!("{id}.{tag}")
    }
    pub(super) fn resize(&mut self) {
        if self.control.flexible() {
            self.size = match self.size {
                Size::Small => Size::Medium,
                Size::Medium => Size::Large,
                _ => Size::Small,
            };
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Cell {
    pub slot: Slot,
    pub x: usize,
    pub y: usize,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Grid {
    pub cells: Vec<Cell>,
    pub rows: usize,
}

impl Grid {
    pub(super) fn defaults() -> Self {
        Self::pack(Control::DEFAULTS.map(Control::slot))
    }
    pub(super) fn read(keys: Option<&[String]>) -> Self {
        let Some(keys) = keys else {
            return Self::defaults();
        };
        let grid = Self::pack(keys.iter().filter_map(|s| Slot::decode(s)));
        if grid.cells.is_empty() && !keys.is_empty() {
            Self::defaults()
        } else {
            grid
        }
    }
    pub(super) fn save(&self) -> Option<Vec<String>> {
        (self != &Self::defaults()).then(|| self.cells.iter().map(|c| c.slot.key()).collect())
    }

    // Preserve reading order across edits. A two-row card leaves its lower
    // cells occupied even when the next control begins on a fresh row.
    fn pack(slots: impl IntoIterator<Item = Slot>) -> Self {
        let mut result = Self::default();
        let mut bottoms = [0; 4];
        let mut at = 0;
        for slot in slots {
            if result.index(slot.control).is_some() {
                continue;
            }
            let [width, height] = slot.size.span();
            loop {
                let (x, y) = (at % 4, at / 4);
                if x + width <= 4 && bottoms[x..x + width].iter().all(|&floor| floor <= y) {
                    result.cells.push(Cell { slot, x, y });
                    bottoms[x..x + width].fill(y + height);
                    result.rows = result.rows.max(y + height);
                    at += width;
                    break;
                }
                at += 1;
            }
        }
        result
    }
    pub(super) fn index(&self, key: Control) -> Option<usize> {
        self.cells.iter().position(|c| c.slot.control == key)
    }
    pub(super) fn openings(&self) -> Vec<(usize, usize, Option<Control>)> {
        let mut vacant = Vec::new();
        for y in 0..self.rows.max(1) {
            for x in 0..4 {
                if self.cells.iter().any(|cell| {
                    let [w, h] = cell.slot.size.span();
                    (cell.x..cell.x + w).contains(&x) && (cell.y..cell.y + h).contains(&y)
                }) {
                    continue;
                }
                let next = self
                    .cells
                    .iter()
                    .find(|cell| (cell.y, cell.x) > (y, x))
                    .map(|c| c.slot.control);
                vacant.push((x, y, next));
            }
        }
        vacant
    }
    pub(super) fn apply(&self, op: Edit) -> Self {
        let mut items: Vec<_> = self.cells.iter().map(|c| c.slot).collect();
        match op {
            Edit::Reset => return Self::defaults(),
            Edit::Remove(key) => items.retain(|s| s.control != key),
            Edit::Resize(key) => {
                if let Some(i) = self.index(key) {
                    items[i].resize()
                }
            }
            Edit::Place(key, over) | Edit::Before(key, over) => {
                let mut destination = over.and_then(|k| self.index(k)).unwrap_or(items.len());
                if matches!(op, Edit::Before(..))
                    && self.index(key).is_some_and(|i| i < destination)
                {
                    destination -= 1;
                }
                let item = self
                    .index(key)
                    .map_or_else(|| key.slot(), |i| items.remove(i));
                items.insert(destination.min(items.len()), item);
            }
        }
        Self::pack(items)
    }
}

#[derive(Clone, Copy)]
pub(super) enum Edit {
    Reset,
    Remove(Control),
    Resize(Control),
    Place(Control, Option<Control>),
    Before(Control, Option<Control>),
}

#[cfg(test)]
mod tests {
    use super::{Control::*, *};

    #[test]
    fn original_six_rows_and_height_are_stable() {
        let initial = Grid::read(None);
        let anchors: Vec<_> = initial.cells.iter().map(|cell| (cell.x, cell.y)).collect();
        assert_eq!(
            anchors,
            [
                (0, 0),
                (2, 0),
                (0, 1),
                (0, 2),
                (2, 2),
                (3, 2),
                (0, 3),
                (1, 3),
                (2, 3),
                (0, 4),
                (0, 5)
            ]
        );
        assert_eq!(initial.rows, 6);
        assert_eq!(initial.save(), None);
        let keys = [
            "wifi".into(),
            "wifi.small".into(),
            "media.small".into(),
            "unknown".into(),
        ];
        let normalized = Grid::read(Some(&keys));
        assert_eq!(normalized.cells.len(), 2);
        assert_eq!(normalized.cells[0].slot, Wifi.slot());
        assert_eq!(normalized.cells[1].slot, Media.slot());
        assert_eq!(Grid::read(Some(&["future".into()])), initial);
        assert_eq!(Grid::read(Some(&[])).save(), Some(vec![]));
    }

    #[test]
    fn all_controls_can_be_added_removed_and_moved_in_both_directions() {
        let mut grid = Grid::defaults();
        for key in Control::all() {
            grid = grid.apply(Edit::Remove(key));
        }
        assert_eq!(grid.rows, 0);
        for key in Control::all() {
            grid = grid.apply(Edit::Place(key, None));
        }
        assert_eq!(grid.cells.len(), Control::all().count());
        grid = grid.apply(Edit::Place(Volume, Some(Wifi)));
        assert_eq!(grid.index(Volume), Some(0));
        grid = grid.apply(Edit::Place(Volume, Some(Hotspot)));
        assert_eq!(grid.index(Volume), Some(4));
        assert_eq!(grid, grid.apply(Edit::Place(Volume, Some(Volume))));
        assert_eq!(grid.apply(Edit::Reset), Grid::defaults());
    }

    #[test]
    fn a_hole_accepts_a_new_control_before_the_next_wide_row() {
        let grid = Grid::defaults().apply(Edit::Remove(Hotspot));
        assert_eq!(
            grid.openings(),
            [(2, 3, Some(Brightness)), (3, 3, Some(Brightness))]
        );
        let grid = grid.apply(Edit::Before(Mute, Some(Brightness)));
        assert_eq!(grid.openings(), [(3, 3, Some(Brightness))]);
        let grid = grid.apply(Edit::Before(Notifications, Some(Brightness)));
        assert!(grid.openings().is_empty());
        assert_eq!(grid.rows, 6);
        assert_eq!(Grid::default().openings().len(), 4);
    }

    #[test]
    fn dense_mixed_grids_survive_repeated_edits_and_profile_reload() {
        let controls = Control::all().collect::<Vec<_>>();
        let mut seed = 903u32;
        let mut pick = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            controls[(seed as usize) % controls.len()]
        };
        let mut grid = Grid::defaults();
        for i in 0..20_000 {
            grid = grid.apply(match i % 5 {
                0 => Edit::Remove(pick()),
                1 | 2 => Edit::Resize(pick()),
                _ => Edit::Place(pick(), Some(pick())),
            });
            let mut occupied = vec![[false; 4]; grid.rows];
            for (i, c) in grid.cells.iter().enumerate() {
                assert_eq!(grid.index(c.slot.control), Some(i));
                let [w, h] = c.slot.size.span();
                for row in &mut occupied[c.y..c.y + h] {
                    for cell in &mut row[c.x..c.x + w] {
                        assert!(!*cell);
                        *cell = true;
                    }
                }
            }
            assert_eq!(Grid::read(grid.save().as_deref()), grid);
        }
    }
}
