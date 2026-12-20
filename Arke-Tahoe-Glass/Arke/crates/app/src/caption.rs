//! Hit targets for the leading window controls.

use gpui::{
    Bounds, HitboxBehavior, IntoElement, Pixels, Styled, WindowControlArea, canvas, point, px,
};

/// Match the horizontal distance to the first light with its vertical center.
pub(crate) fn inset() -> Pixels {
    crate::theme::r_sheet() - crate::theme::s_20() / 2.
}

/// The available width at the leading edge, including the inset before Close.
pub(crate) fn width() -> Pixels {
    inset() + crate::theme::s_20() * 3.
}

/// The full sidebar hosts the lights. In the narrow rail and hidden layouts they
/// travel with the title row. Layout editing leaves room for all navigation buttons.
pub(crate) fn in_title() -> bool {
    crate::theme::sidebar_gone() || crate::theme::sidebar_collapsed() || crate::layout::marks::on()
}

/// Extend the targets to the top edge of a maximized window. Close also reaches
/// the left edge when it is adjacent to it. A collapsed sidebar keeps its toggle.
fn edge_hit_bounds(button: Bounds<Pixels>, maximized: bool, close: bool) -> Option<Bounds<Pixels>> {
    let reach = inset() + px(1.);
    if !maximized || button.top() > reach {
        return None;
    }
    let left = if close && button.left() <= reach {
        px(0.)
    } else {
        button.left()
    };
    Some(Bounds::from_corners(
        point(left, px(0.)),
        button.bottom_right(),
    ))
}

/// Register the same native action above a button as on the button itself.
pub(crate) fn edge_hit(area: WindowControlArea) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            edge_hit_bounds(
                bounds,
                window.is_maximized(),
                area == WindowControlArea::Close,
            )
            .map(|b| window.insert_hitbox(b, HitboxBehavior::Normal))
        },
        move |_, hitbox, window, _| {
            if let Some(hitbox) = hitbox {
                window.insert_window_control_hitbox(area, hitbox);
            }
        },
    )
    .absolute()
    .inset_0()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::{h_bar, h_ctl, s_8, s_20};
    use gpui::size;

    #[test]
    fn maximized_targets_reach_the_top_and_left_edges() {
        let top = (h_bar() - h_ctl()) / 2.;
        for index in 0..3 {
            let left = inset() + s_20() * index as f32;
            let button = Bounds::new(point(left, top), size(s_20(), h_ctl()));
            let close = index == 0;
            let hit = edge_hit_bounds(button, true, close).expect("top row");
            assert_eq!(hit.top(), px(0.));
            assert_eq!(hit.left(), if close { px(0.) } else { left });
            assert_eq!(hit.right(), button.right());
            assert_eq!(hit.bottom(), button.bottom());
            assert!(edge_hit_bounds(button, false, close).is_none());
        }
    }

    #[test]
    fn controls_leave_the_sidebar_rail_and_lower_rows_alone() {
        let left = crate::theme::rail_w() + inset();
        let button = Bounds::new(point(left, s_8()), size(s_20(), h_ctl()));
        assert_eq!(
            edge_hit_bounds(button, true, true).expect("top row").left(),
            left
        );
        let below = Bounds::new(point(left, h_bar()), button.size);
        assert!(edge_hit_bounds(below, true, true).is_none());
    }
}
