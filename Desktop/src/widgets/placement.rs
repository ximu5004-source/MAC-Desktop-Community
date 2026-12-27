use super::*;

pub(super) const SIDE: f32 = 168.;
pub(super) const GAP: f32 = 14.;
pub(super) const WIDE: f32 = 2. * SIDE + GAP;
pub(super) const RADIUS: f32 = 25.;
type Rect = [f32; 4];

pub(super) fn wide(data: &Value, kind: &str) -> bool {
    data["wide"][kind]
        .as_bool()
        .unwrap_or(matches!(kind, "weather" | "tasks"))
}

pub(super) const EDGE: f32 = 20.;
pub(super) const TOP: f32 = 33. + EDGE;
pub(super) fn frames(layout: &Layout) -> Vec<(&'static str, Rect)> {
    if layout.experience.hide_widgets {
        return vec![];
    }
    let data = &layout.organizer.widgets;
    let mut placed = vec![];
    let mut slot = 0usize;
    for kind in ["weather", "calendar", "clock", "tasks"] {
        if data[kind] != true {
            continue;
        }
        let large = wide(data, kind);
        if large && slot % 2 == 1 {
            slot += 1;
        }
        let x = (slot % 2) as f32 * (SIDE + GAP);
        let y = (slot / 2) as f32 * (SIDE + GAP);
        placed.push((kind, [x, y, if large { WIDE } else { SIDE }, SIDE]));
        slot += if large { 2 } else { 1 };
    }
    placed
}

pub(super) fn editor_position(
    screen: [f32; 2],
    card: Rect,
    size: [f32; 2],
    inline: bool,
) -> [f32; 2] {
    let [x, y, width, _] = card;
    let [w, h] = size;
    let right = EDGE + x + width;
    let (left, top) = if inline {
        (right - 12. - w, TOP + y + 43.)
    } else {
        (right + GAP, TOP + y)
    };
    [
        left.clamp(EDGE, (screen[0] - w - EDGE).max(EDGE)),
        top.clamp(TOP, (screen[1] - h - 16.).max(TOP)),
    ]
}

#[cfg(test)]
mod tests {
    use super::{EDGE, GAP, Layout, SIDE, TOP, WIDE, frames};
    use serde_json::json;
    #[test]
    fn editors_follow_the_button_and_scrolled_card_within_the_display() {
        let pos = super::editor_position;
        let screen = [1920., 1080.];
        let task = [0., 364., WIDE, SIDE];
        assert_eq!(pos(screen, task, [278., 36.], true), [80., 460.]);
        assert_eq!(
            pos(screen, [0., 164., WIDE, SIDE], [278., 36.], true),
            [80., 260.]
        );
        assert_eq!(
            pos(screen, [0., 0., WIDE, SIDE], [372., 192.], false),
            [384., TOP]
        );
        assert_eq!(pos([690., 460.], task, [372., 336.], false), [298., 108.]);
        assert_eq!(
            pos(screen, [0., 0., SIDE, SIDE], [278., 36.], true)[0],
            EDGE
        );
    }

    #[test]
    fn left_column_uses_equal_margins_and_ignores_saved_coordinates() {
        let mut layout = Layout::default();
        layout.organizer.widgets = json!({"weather":true,"tasks":true,"clock":true,"calendar":true,
            "positions":{"calendar":{"x":523,"y":88}}});
        layout
            .card_bounds
            .insert("widget:clock".into(), [523., 88., 168., 168.]);
        let list = frames(&layout);
        assert_eq!(TOP - 33., EDGE);
        assert_eq!(list[0].1, [0., 0., WIDE, SIDE]);
        assert_eq!(list[1].1, [0., SIDE + GAP, SIDE, SIDE]);
        assert_eq!(list[2].1, [SIDE + GAP, SIDE + GAP, SIDE, SIDE]);
        assert_eq!(list[3].1, [0., 2. * (SIDE + GAP), WIDE, SIDE]);
    }
    #[test]
    fn all_sizes_stay_in_two_columns_without_overlapping() {
        for enabled in 0u32..16 {
            for mask in 0..16 {
                let mut layout = Layout::default();
                layout.organizer.widgets = json!({"weather":true,"tasks":true,"calendar":true,"clock":true,
                    "wide":{"weather":mask&1!=0,"tasks":mask&2!=0,"clock":mask&4!=0,"calendar":mask&8!=0}});
                for (i, k) in ["weather", "tasks", "clock", "calendar"].iter().enumerate() {
                    layout.organizer.widgets[*k] = json!(enabled & (1 << i) != 0);
                }
                let list = frames(&layout);
                assert_eq!(list.len(), enabled.count_ones() as usize);
                for (i, (_, rect)) in list.iter().enumerate() {
                    assert!(rect[0] + rect[2] <= WIDE);
                    assert!(
                        list[..i]
                            .iter()
                            .all(|(_, prev)| prev[1] + prev[3] + GAP <= rect[1]
                                || prev[0] + prev[2] + GAP <= rect[0])
                    );
                }
            }
        }
    }
}
