//! Drive the production rails with GPUI events on a private desktop. No
//! Setting backend or physical input is attached to these three controls.
use super::*;
use std::cell::RefCell;

#[derive(Default)]
struct Rail {
    position: Rc<Cell<Option<f32>>>,
    log: Rc<RefCell<Vec<(f32, bool)>>>,
}
#[derive(Default)]
struct Probe {
    rails: [Rail; 3],
    motion: Rc<Cell<channel::Motion>>,
}
impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let mut root = div().relative().size_full();
        for (i, rail) in self.rails.iter().enumerate() {
            let log = rail.log.clone();
            let style = match i {
                0 => Track::Standard,
                1 => Track::Capsule,
                _ => Track::Quick(self.motion.clone()),
            };
            root = root.child(
                track(
                    rail.position.get().unwrap_or(0.5),
                    rail.position.clone(),
                    move |x, end, _| log.borrow_mut().push((x, end)),
                    style,
                )
                .absolute()
                .left(px(32.))
                .top(px(20. + i as f32 * 48.))
                .w(px(256.))
                .h(px(28.)),
            );
        }
        root
    }
}

pub(crate) async fn exercise_sliders(cx: &mut AsyncApp) {
    assert!(crate::native::stress::test_desktop().is_some());
    let handle = cx.update(|cx| {
        cx.open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    point(px(50.), px(60.)),
                    size(px(320.), px(164.)),
                ))),
                titlebar: None,
                focus: false,
                ..Default::default()
            },
            |_, cx| cx.new(|_| Probe::default()),
        )
        .unwrap()
    });
    let timer = cx.background_executor().clone();
    timer.timer(Duration::from_millis(250)).await;
    let send = |event, cx: &mut AsyncApp| {
        handle
            .update(cx, |_, w, cx| {
                w.dispatch_event(event, cx);
            })
            .unwrap()
    };
    let down = |position| {
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        })
    };
    let movement = |position, pressed_button| {
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            pressed_button,
            ..Default::default()
        })
    };
    let mut samples = Vec::new();
    for i in 0..3 {
        let y = px(34. + 48. * i as f32);
        let middle = point(px(160.), y);
        send(movement(middle, None), cx);
        timer.timer(Duration::from_millis(30)).await;
        send(down(middle), cx);
        let held = handle
            .update(cx, |d, _, _| d.rails[i].position.get())
            .unwrap();
        assert_eq!(held, Some(0.5), "thumb {i}");
        for step in 0..1024 {
            let x = 350. - (step as f32 % 512. - 256.).abs() * 1.5;
            let begin = Instant::now();
            send(
                movement(point(px(x), y + px(48.)), Some(MouseButton::Left)),
                cx,
            );
            samples.push(begin.elapsed().as_micros());
            if step % 64 == 0 {
                timer.timer(Duration::from_millis(6)).await;
            }
        }
        send(
            PlatformInput::MouseUp(MouseUpEvent {
                position: point(px(321.), y),
                button: MouseButton::Left,
                click_count: 1,
                ..Default::default()
            }),
            cx,
        );
        send(movement(middle, None), cx);
        send(down(middle), cx);
        // Losing mouse capture while dragging must finalize exactly once.
        send(movement(point(px(180.), y), Some(MouseButton::Left)), cx);
        send(movement(point(px(31.), y), None), cx);
        send(movement(middle, None), cx);
        handle
            .update(cx, |d, _, _| {
                for (j, rail) in d.rails.iter().enumerate() {
                    assert_eq!(rail.position.get(), None);
                    let log = rail.log.borrow();
                    if i != j {
                        assert!(log.is_empty(), "cross-rail updates {i} to {j}");
                        continue;
                    }
                    assert!(log.len() > 620, "too few pointer positions {}", log.len());
                    assert!(log.contains(&(0., false)) && log.contains(&(1., false)));
                    assert!(log.iter().all(|(n, _)| (0.0..=1.0).contains(n)));
                    let release = log
                        .iter()
                        .filter_map(|(n, end)| end.then_some(*n))
                        .collect::<Vec<_>>();
                    assert_eq!(release.len(), 2);
                    assert_eq!(release[0], 1.);
                    assert!(release[1] > 0.57 && release[1] < 0.59);
                }
                d.rails[i].log.borrow_mut().clear();
            })
            .unwrap();
    }
    crate::native::stress::stats("slider_dispatch", samples);
    handle.update(cx, |_, w, _| w.remove_window()).unwrap();
}
