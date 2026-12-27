//! Real board clicks and local key events on the private desktop.
use super::*;
use crate::quick_look::{self, Viewer};
use gpui::{KeyDownEvent, Keystroke, MouseButton, PlatformInput, point, px};

fn key(name: &'static str) -> PlatformInput {
    PlatformInput::KeyDown(KeyDownEvent {
        keystroke: Keystroke::parse(name).unwrap(),
        is_held: false,
        prefer_character_input: false,
    })
}

async fn view_state(
    cx: &mut AsyncApp,
    expected: (&str, usize, u32, u32),
    label: &str,
) -> WindowHandle<Viewer> {
    let timer = cx.background_executor().clone();
    let mut state = None;
    for _ in 0..70 {
        timer.timer(Duration::from_millis(60)).await;
        if let Some(h) = cx.update(|cx| quick_look::viewer(cx)) {
            state = h.update(cx, |v, _, _| v.state()).ok();
            if state == Some(expected) {
                timer.timer(Duration::from_millis(235)).await;
                #[cfg(feature = "visual-tests")]
                h.update(cx, |_, w, _| {
                    w.render_to_image()
                        .unwrap()
                        .save(
                            config()
                                .parent()
                                .unwrap()
                                .join(format!("quick-{label}.png")),
                        )
                        .unwrap();
                })
                .unwrap();
                return h;
            }
        }
    }
    panic!("quick look {label} expected {expected:?} got {state:?}")
}

pub(super) async fn run(handle: WindowHandle<Desktop>, cx: &mut AsyncApp) {
    stress::assert_worker_desktop();
    let dir = config().parent().unwrap().join("generated");
    let text = dir.join("设计说明.txt");
    let pdf = dir.join("版式.pdf");
    let artboard = dir.join("双页画板.ai");
    let vector = dir.join("暮色.svg");
    let legacy = dir.join("旧版中文说明.txt");
    fs::write(&vector, quick_look::tests::POSTER).unwrap();
    fs::write(&legacy, [0xd6, 0xd0, 0xce, 0xc4, b'\n', b'1']).unwrap();
    quick_look::tests::fixture_pdf(&artboard);
    let image = dir.join("调色板.png");
    ::image::RgbaImage::from_fn(480, 300, |x, y| {
        let shade = (x * 180 / 480) as u8;
        let band = (y * 150 / 300) as u8;
        ::image::Rgba([30 + shade, 50 + band, 220 - band / 2, 255])
    })
    .save(&image)
    .unwrap();
    let original = fs::read(&image).unwrap();
    let folder = dir.join("归档");
    fs::write(
        &text,
        "快速查看\n\n选中一个或多个文件，按空格键进行预览。\n使用左右方向键切换文件。",
    )
    .unwrap();
    quick_look::tests::fixture_pdf(&pdf);
    fs::create_dir_all(folder.join("参考资料")).unwrap();
    fs::write(folder.join("灵感.txt"), "hello").unwrap();
    let timer = cx.background_executor().clone();
    let wait = |t| timer.timer(Duration::from_millis(t));
    handle
        .update(cx, |d, _, cx| {
            d.files = crate::shell::listing(&dir).unwrap();
            d.layout.stacked = false;
            d.layout.mac_mode = true;
            cx.notify();
        })
        .unwrap();
    wait(420).await;
    let board = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .find_map(|h| {
                let b = h.downcast::<Surface>()?;
                let s = b.read(cx).ok()?;
                (s.screen.primary && s.role == Role::Board).then_some(b)
            })
            .unwrap()
    });
    let press = |path: &std::path::Path, ctrl: bool, button: MouseButton, cx: &mut AsyncApp| {
        let [x, y] = handle
            .update(cx, |d, _, _| {
                d.selection.positions[&path.to_string_lossy().into_owned()]
            })
            .unwrap();
        gpui::AnyWindowHandle::from(board)
            .update(cx, |_, w, cx| {
                crate::test_input::press_using(
                    w,
                    cx,
                    point(px(x + 48.), px(y + 34.)),
                    button,
                    true,
                    gpui::Modifiers {
                        control: ctrl,
                        ..Default::default()
                    },
                );
            })
            .unwrap();
    };
    let click = |path: &std::path::Path, ctrl: bool, cx: &mut AsyncApp| {
        press(path, ctrl, MouseButton::Left, cx);
    };
    let palette = |reset: bool, cx: &mut AsyncApp| {
        use crate::desktop::folder_colors::COLOR_POINT;
        let at = COLOR_POINT
            .with_borrow_mut(|p| p[usize::from(reset)].take())
            .expect("folder colour control");
        gpui::AnyWindowHandle::from(handle)
            .update(cx, |_, w, cx| {
                crate::test_input::press(w, cx, at, MouseButton::Left, true);
            })
            .unwrap();
    };
    let board_key = |name: &'static str, cx: &mut AsyncApp| {
        gpui::AnyWindowHandle::from(board)
            .update(cx, |_, w, cx| {
                w.dispatch_event(key(name), cx);
            })
            .unwrap();
    };
    let preview_key = |h: WindowHandle<Viewer>, name: &'static str, cx: &mut AsyncApp| {
        gpui::AnyWindowHandle::from(h)
            .update(cx, |_, w, cx| {
                w.dispatch_event(key(name), cx);
            })
            .unwrap();
    };
    board_key("space", cx);
    assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
    click(&text, false, cx);
    wait(140).await;
    board
        .update(cx, |s, w, cx| {
            let d = s.state.read(cx);
            assert!(
                d.selection
                    .selected
                    .contains(&text.to_string_lossy().into_owned())
            );
            assert!(d.file_keys.is_focused(w));
            assert_eq!(
                unsafe { GetWindowLongPtrW(HWND(s.raw as _), GWL_EXSTYLE) }
                    & WS_EX_TOPMOST.0 as isize,
                0
            );
            println!(
                "board quick look selected={} focus={} foreground={} z_bottom={}",
                d.selection.selected.len(),
                d.file_keys.is_focused(w),
                unsafe { GetForegroundWindow().0 as isize } == s.raw,
                unsafe { GetWindowLongPtrW(HWND(s.raw as _), GWL_EXSTYLE) }
                    & WS_EX_TOPMOST.0 as isize
                    == 0
            );
        })
        .unwrap();
    board_key("ctrl-space", cx);
    assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
    board_key("space", cx);
    let h = view_state(cx, ("text", 0, 0, 1), "text").await;
    preview_key(h, "space", cx);
    wait(250).await;
    assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
    press(&folder, false, MouseButton::Right, cx);
    wait(420).await;
    #[cfg(feature = "visual-tests")]
    handle
        .update(cx, |_, w, _| {
            w.render_to_image()
                .unwrap()
                .save(config().parent().unwrap().join("quick-palette.png"))
                .unwrap();
        })
        .unwrap();
    palette(false, cx);
    wait(350).await;
    let check_tone = |cx: &mut AsyncApp, tone: u8| {
        handle
            .update(cx, |d, _, _| {
                assert!(d.menu.is_none());
                let path = folder.to_string_lossy();
                let saved: crate::Layout =
                    serde_json::from_slice(&fs::read(config()).unwrap()).unwrap();
                for layout in [&d.layout, &saved] {
                    assert!(std::sync::Arc::ptr_eq(
                        &layout.folder_image(&path),
                        &crate::art::folder::image(tone)
                    ));
                    assert_eq!(layout.folder_tone, 0);
                }
            })
            .unwrap();
    };
    check_tone(cx, 4);
    click(&folder, false, cx);
    wait(150).await;
    board_key("space", cx);
    let h = view_state(cx, ("folder", 0, 0, 1), "folder").await;
    preview_key(h, "escape", cx);
    wait(250).await;
    for (path, kind, pages, label) in [
        (&legacy, "text", 1, "legacy"),
        (&vector, "image", 1, "vector"),
        (&artboard, "image", 2, "artboard"),
    ] {
        let before = fs::read(path).unwrap();
        click(path, false, cx);
        wait(170).await;
        board_key("space", cx);
        let h = view_state(cx, (kind, 0, 0, pages), label).await;
        if path == &vector {
            preview_key(h, "ctrl-=", cx);
            wait(165).await;
            assert_eq!(
                h.update(cx, |v, _, _| v.transform()).unwrap(),
                Some((1.25, [0., 0.], 1536, 896))
            );
        }
        if path == &artboard {
            preview_key(h, "pagedown", cx);
            view_state(cx, ("image", 0, 1, 2), "artboard-2").await;
        }
        preview_key(h, "space", cx);
        wait(280).await;
        assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
        assert_eq!(fs::read(path).unwrap(), before);
    }
    println!("quicklook svg_zoom=true pdf_artboards=2 gb18030=true files_unchanged=3");
    click(&pdf, false, cx);
    wait(150).await;
    board_key("space", cx);
    let h = view_state(cx, ("image", 0, 0, 2), "pdf").await;
    preview_key(h, "right", cx);
    view_state(cx, ("image", 0, 1, 2), "page2").await;
    preview_key(h, "escape", cx);
    wait(250).await;
    click(&folder, false, cx);
    wait(150).await;
    click(&text, true, cx);
    wait(150).await;
    board_key("space", cx);
    let h = view_state(cx, ("text", 0, 0, 1), "selection").await;
    preview_key(h, "ctrl-enter", cx);
    view_state(cx, ("sheet", 0, 0, 1), "sheet").await;
    preview_key(h, "right", cx);
    preview_key(h, "enter", cx);
    view_state(cx, ("folder", 1, 0, 1), "picked").await;
    for _ in 0..11 {
        preview_key(h, "right", cx);
    }
    view_state(cx, ("text", 0, 0, 1), "last").await;
    preview_key(h, "space", cx);
    wait(260).await;
    click(&image, false, cx);
    wait(150).await;
    board_key("space", cx);
    let h = view_state(cx, ("image", 0, 0, 1), "photo").await;
    let transform = |cx: &mut AsyncApp| h.update(cx, |v, _, _| v.transform()).unwrap();
    assert_eq!(transform(cx), Some((1., [0., 0.], 480, 300)));
    preview_key(h, "ctrl-=", cx);
    wait(210).await;
    assert_eq!(transform(cx).unwrap().0, 1.25);
    gpui::AnyWindowHandle::from(h)
        .update(cx, |_, w, cx| {
            let start = point(px(350.), px(258.));
            let end = point(px(364.), px(270.));
            w.dispatch_event(
                PlatformInput::MouseDown(gpui::MouseDownEvent {
                    position: start,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseMove(gpui::MouseMoveEvent {
                    position: end,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            w.dispatch_event(
                PlatformInput::MouseUp(gpui::MouseUpEvent {
                    position: end,
                    button: MouseButton::Left,
                    click_count: 1,
                    modifiers: Default::default(),
                }),
                cx,
            );
        })
        .unwrap();
    wait(150).await;
    assert_eq!(transform(cx).unwrap().1[0], 14.);
    preview_key(h, "ctrl-0", cx);
    preview_key(h, "ctrl-r", cx);
    for _ in 0..60 {
        wait(35).await;
        if transform(cx).is_some() {
            break;
        }
    }
    assert_eq!(transform(cx), Some((1., [0., 0.], 300, 480)));
    view_state(cx, ("image", 0, 0, 1), "rotated").await;
    assert_eq!(fs::read(&image).unwrap(), original);
    println!(
        "quicklook sheet=true selected_last=true zoom=true pan=true rotated=true source_unchanged=true"
    );
    preview_key(h, "escape", cx);
    wait(240).await;
    assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
    // Hiding items in either arrangement must clear the local Space target
    // while retaining the previous layout and the independent widget setting.
    use crate::controls::Toggle::DesktopItems;
    for mac_mode in [true, false] {
        let path = text.to_string_lossy().into_owned();
        handle
            .update(cx, |d, _, cx| {
                d.layout.mac_mode = mac_mode;
                d.layout.grouped = false;
                d.layout.experience.hide_widgets = false;
                cx.notify();
            })
            .unwrap();
        wait(340).await;
        click(&text, false, cx);
        wait(180).await;
        let position = handle
            .update(cx, |d, _, cx| {
                assert!(d.selection.selected.contains(&path));
                let position = d.selection.positions[&path];
                d.toggle(DesktopItems, cx);
                assert!(d.layout.experience.hide_desktop_items);
                assert!(d.selection.selected.is_empty());
                position
            })
            .unwrap();
        wait(220).await;
        board_key("space", cx);
        wait(160).await;
        assert!(cx.update(|cx| quick_look::viewer(cx)).is_none());
        handle
            .update(cx, |d, _, cx| {
                assert!(d.selection.positions.is_empty());
                assert!(!d.layout.experience.hide_widgets);
                d.toggle(DesktopItems, cx);
                assert!(!d.layout.experience.hide_desktop_items);
            })
            .unwrap();
        wait(300).await;
        handle
            .update(cx, |d, _, _| {
                assert_eq!(position, d.selection.positions[&path]);
            })
            .unwrap();
        if !mac_mode {
            check_tone(cx, 4);
            click(&folder, false, cx);
            wait(190).await;
            board_key("space", cx);
            let h = view_state(cx, ("folder", 0, 0, 1), "organizer-color").await;
            preview_key(h, "space", cx);
            wait(250).await;
            crate::desktop::folder_colors::COLOR_POINT.replace([None; 2]);
            press(&folder, false, MouseButton::Right, cx);
            wait(420).await;
            palette(true, cx);
            wait(350).await;
            check_tone(cx, 0);
            println!("folder palette real_click=true organizer=true profile=true reset=true");
            click(&text, false, cx);
            wait(170).await;
            board_key("space", cx);
            let h = view_state(cx, ("text", 0, 0, 1), "organizer").await;
            preview_key(h, "space", cx);
            wait(260).await;
        }
        println!("desktop items mac_mode={mac_mode} hidden=true restored=true widgets=true");
    }
    println!(
        "quicklook selected=true plain_space=true ctrl_space=false folder=true pdf_pages=2 multi=true stale=0"
    );
}
