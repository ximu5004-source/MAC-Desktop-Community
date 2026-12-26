//! Direct GPUI event delivery for the private desktop workload. This driver
//! cannot position the system pointer or type into another application.
use gpui::{
    App, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, PlatformInput, Point,
    Window,
};
pub(crate) fn press(
    w: &mut Window,
    cx: &mut App,
    at: Point<Pixels>,
    key: MouseButton,
    move_first: bool,
) {
    press_using(w, cx, at, key, move_first, Default::default());
}
pub(crate) fn press_using(
    w: &mut Window,
    cx: &mut App,
    at: Point<Pixels>,
    key: MouseButton,
    move_first: bool,
    modifiers: gpui::Modifiers,
) {
    if move_first {
        let motion = MouseMoveEvent {
            position: at,
            ..Default::default()
        };
        w.dispatch_event(PlatformInput::MouseMove(motion), cx);
    }
    let down = MouseDownEvent {
        click_count: 1,
        button: key,
        modifiers,
        position: at,
        ..Default::default()
    };
    let up = MouseUpEvent {
        click_count: down.click_count,
        button: down.button,
        modifiers,
        position: down.position,
        ..Default::default()
    };
    w.dispatch_event(PlatformInput::MouseDown(down), cx);
    w.dispatch_event(PlatformInput::MouseUp(up), cx);
}
