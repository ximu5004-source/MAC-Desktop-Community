use super::commands::Act;
use super::*;
use std::fs;

#[::core::prelude::v1::test]
#[ignore = "launches a GPU window on a disposable Win32 desktop"]
fn live_files() {
    let profile =
        PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").expect("fresh test profile"));
    assert!(profile.is_absolute() && !profile.exists());
    desktop_kit::test_host::isolated(move || {
        desktop_kit::test_host::assert_worker_desktop();
        fs::create_dir_all(&profile).unwrap();
        let root = profile.join("创作空间");
        fs::create_dir(&root).unwrap();
        let mut prefs = Settings::default();
        prefs.look.dark = Some(false);
        prefs.favorites.clear();
        prefs.preview = false;
        for name in ["产品设计", "存档", "照片", "灵感库"] {
            let folder = root.join(name);
            fs::create_dir(&folder).unwrap();
            prefs.favorites.push(Bookmark::new(folder));
        }
        prefs.write().unwrap();
        for n in 1..=160 {
            fs::write(root.join(format!("项目日志 {n:03}.md")),format!("# 设计工作室\n\n记录 {n}\n\n• 动态排版\n• 键盘导航\n• 颜色管理\n\nLive preview · 文件预览")).unwrap();
        }
        for n in 0..32 {
            let colors = [
                "#635BF1", "#0181FE", "#02BB8B", "#FFA442", "#ED4661", "#FA83C4", "#02B9C9",
            ];
            let svg = format!(
                r#"<svg xmlns="http://www.w3.org/2000/svg" width="300" height="240"><rect width="300" height="240" rx="40" fill="{}"/><circle cx="{}" cy="82" r="66" fill="{}"/><rect x="90" y="140" width="170" height="26" rx="13" fill="white"/></svg>"#,
                colors[n % 7],
                80 + n * 3,
                colors[(n + 2) % 7]
            );
            let (width, height) =
                [(300, 240), (170, 250), (380, 205), (230, 230), (340, 240)][n % 5];
            let svg = svg.replace(
                "width=\"300\" height=\"240\"",
                &format!("width=\"{width}\" height=\"{height}\""),
            );
            fs::write(
                root.join("照片").join(format!("配色 {:02}.svg", n + 1)),
                svg,
            )
            .unwrap()
        }
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        gpui_platform::application()
            .with_assets(Assets)
            .run(move |cx| {
                ui::setup(cx);
                bridge::serve(desktop_kit::instance::listen(bridge::ENDPOINT).unwrap(), cx);
                let h = open_window(
                    Start {
                        place: Some(Place::Folder(root.clone())),
                        ..Default::default()
                    },
                    cx,
                )
                .unwrap();
                cx.spawn(async move |cx| {
                    exercise(h, root, profile, cx).await;
                    tx.send(()).unwrap();
                    cx.update(|cx| cx.quit());
                })
                .detach();
            });
        rx.try_recv().expect("files exercise did not complete");
    })
}

type Handle = WindowHandle<Browser>;
fn action(h: Handle, act: Act, cx: &mut AsyncApp) {
    h.update(cx, |s, w, cx| s.perform(act, w, cx)).unwrap()
}
async fn ready(h: Handle, count: usize, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    for _ in 0..160 {
        let ok = h
            .update(cx, |s, _, _| {
                !s.pane().loading && s.pane().table.visible.len() == count
            })
            .unwrap();
        if ok {
            timer.timer(Duration::from_millis(210)).await;
            return;
        }
        timer.timer(Duration::from_millis(35)).await;
    }
    h.update(cx, |s, _, _| {
        panic!(
            "expected {count}, got {} at {:?} loading={} note={} err={}",
            s.pane().table.visible.len(),
            s.pane().place(),
            s.pane().loading,
            s.pane().notice,
            s.err
        )
    })
    .unwrap()
}
// A fixed delay races the worker when an archive is first extracted or
// another process is compiling. Keep both the selected member and the request
// generation pinned so a later preview cannot make the original check pass.
async fn text_preview(h: Handle, label: &str, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let (generation, selected) = h
        .update(cx, |s, _, _| {
            let focused = s.pane().table.focused().expect("focused text document");
            assert!(s.inspector.quick);
            (s.inspector.generation, focused.item.path.clone())
        })
        .unwrap();
    let start = std::time::Instant::now();
    loop {
        let ready = h
            .update(cx, |s, _, _| {
                let view = &s.inspector;
                assert!(view.quick, "{label} closed unexpectedly");
                assert_eq!(generation, view.generation, "{label} preview was replaced");
                assert!(
                    view.source
                        .as_ref()
                        .is_some_and(|item| item.path == selected),
                    "{label} preview switched source"
                );
                assert!(
                    s.pane()
                        .table
                        .focused()
                        .is_some_and(|e| e.item.path == selected),
                    "{label} lost selection"
                );
                if view.busy {
                    return false;
                }
                assert!(
                    view.preview.text.contains("设计工作室"),
                    "{label} completed without expected text, {} bytes, note={:?}",
                    view.preview.text.len(),
                    view.preview.note,
                );
                true
            })
            .unwrap();
        if ready {
            eprintln!(
                "text_preview={label} elapsed_ms={} selection_verified=true",
                start.elapsed().as_millis()
            );
            return;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "{label} still loading after 5s"
        );
        timer.timer(Duration::from_millis(16)).await;
    }
}
fn capture(h: Handle, path: &Path, name: &str, cx: &mut AsyncApp) {
    h.update(cx, |s, w, _| {
        let pic = w.render_to_image().expect("GPU readback");
        desktop_kit::test_host::check_frame(w, &pic, name);
        eprintln!(
            "{name} {:?} pane=({},{}) visible={} thumb={}",
            pic.dimensions(),
            s.pane().width,
            s.pane().height,
            s.pane().table.visible.len(),
            s.pictures.images.len()
        );
        pic.save(path.join(format!("{name}.png"))).unwrap()
    })
    .unwrap()
}
fn send(h: Handle, event: PlatformInput, cx: &mut AsyncApp) {
    let window: AnyWindowHandle = h.into();
    window
        .update(cx, |_, w, cx| {
            w.dispatch_event(event, cx);
        })
        .unwrap()
}
fn key(h: Handle, key: &'static str, cx: &mut AsyncApp) {
    let k = Keystroke::parse(key).unwrap();
    send(
        h,
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: k.clone(),
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
    send(h, PlatformInput::KeyUp(KeyUpEvent { keystroke: k }), cx);
}
fn input(h: Handle, value: &str, cx: &mut AsyncApp) {
    h.update(cx, |s, w, cx| {
        assert!(
            s.text.focus_handle(cx).is_focused(w),
            "expected focused {:?}",
            s.field
        );
        s.text
            .update(cx, |v, cx| v.replace_text_in_range(None, value, w, cx))
    })
    .unwrap();
}
fn drag_left(h: Handle, x: f32, y: f32, ex: f32, ey: f32, cx: &mut AsyncApp) {
    let position = point(px(x), px(y));
    send(
        h,
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }),
        cx,
    );
    send(
        h,
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    for i in 1..=24 {
        let u = i as f32 / 24.;
        let position = point(px(x + (ex - x) * u), px(y + (ey - y) * u));
        send(
            h,
            PlatformInput::MouseMove(MouseMoveEvent {
                position,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
    }
    send(
        h,
        PlatformInput::MouseUp(MouseUpEvent {
            position: point(px(ex), px(ey)),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
}
fn click(h: Handle, x: f32, y: f32, button: MouseButton, cx: &mut AsyncApp) {
    let position = point(px(x), px(y));
    send(
        h,
        PlatformInput::MouseMove(MouseMoveEvent {
            position,
            ..Default::default()
        }),
        cx,
    );
    send(
        h,
        PlatformInput::MouseDown(MouseDownEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    send(
        h,
        PlatformInput::MouseUp(MouseUpEvent {
            position,
            button,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    )
}
async fn rpc(v: serde_json::Value, cx: &mut AsyncApp) -> serde_json::Value {
    cx.background_spawn(async move {
        let reply = desktop_kit::instance::request(
            bridge::ENDPOINT,
            &serde_json::to_vec(&v).unwrap(),
            false,
        )
        .unwrap();
        serde_json::from_slice(&reply).unwrap()
    })
    .await
}
async fn exercise(h: Handle, root: PathBuf, profile: PathBuf, cx: &mut AsyncApp) {
    let timer = cx.background_executor().clone();
    let delay = |ms| timer.timer(Duration::from_millis(ms));
    ready(h, 164, cx).await;
    delay(400).await;
    capture(h, &profile, "list", cx);
    h.update(cx, |s, w, _| {
        use desktop_kit::transfer::TransferState;
        let handle = ui::hwnd(w).unwrap();
        assert_eq!(TransferState::read(handle), None);
        let control = Progress::default();
        s.ops.history.push_back(Work {
            id: 0,
            title: "进度".into(),
            control: control.clone(),
            done: false,
            err: None,
            outputs: vec![],
            inspectable: vec![],
            started: Instant::now() - Duration::from_secs(2),
        });
        s.feedback.sync(&s.ops);
        assert_eq!(TransferState::read(handle), Some(TransferState::default()));
        control.pause(true);
        s.feedback.sync(&s.ops);
        assert!(TransferState::read(handle).unwrap().paused);
        s.ops.history.clear();
        s.feedback.sync(&s.ops);
        assert_eq!(TransferState::read(handle), None);
    })
    .unwrap();
    h.update(cx, |s, _, cx| {
        s.pane_mut().table.pick(4, false, false);
        cx.notify()
    })
    .unwrap();
    key(h, "alt-enter", cx);
    delay(420).await;
    h.update(cx, |s, _, cx| {
        assert!(s.inspector.info && s.inspector.detail.facts.is_some());
        s.inspect_content(cx)
    })
    .unwrap();
    delay(250).await;
    capture(h, &profile, "facts", cx);
    h.update(cx, |s, _, _| {
        assert_eq!(s.inspector.detail.digest.as_ref().unwrap().len(), 64)
    })
    .unwrap();
    key(h, "escape", cx);
    delay(80).await;
    h.update(cx, |s, _, _| {
        let table = &mut s.pane_mut().table;
        let n = (0..table.visible.len())
            .find(|&i| table.entry(i).item.name == "照片")
            .unwrap();
        table.pick(n, false, false)
    })
    .unwrap();
    action(h, Act::Info, cx);
    delay(310).await;
    h.update(cx, |s, _, cx| s.inspect_content(cx)).unwrap();
    delay(320).await;
    capture(h, &profile, "space", cx);
    h.update(cx, |s, _, _| {
        assert_eq!(s.inspector.detail.folder.as_ref().unwrap().files, 32)
    })
    .unwrap();
    key(h, "escape", cx);
    delay(70).await;
    h.update(cx, |s, _, _| s.pane_mut().table.pick(4, false, false))
        .unwrap();
    action(h, Act::Preview, cx);
    text_preview(h, "local", cx).await;
    delay(100).await;
    key(h, "ctrl-space", cx);
    let mut win_space = Keystroke::parse("space").unwrap();
    win_space.modifiers.platform = true;
    send(
        h,
        PlatformInput::KeyDown(KeyDownEvent {
            keystroke: win_space.clone(),
            is_held: false,
            prefer_character_input: false,
        }),
        cx,
    );
    send(
        h,
        PlatformInput::KeyUp(KeyUpEvent {
            keystroke: win_space,
        }),
        cx,
    );
    h.update(cx, |s, _, _| assert!(s.inspector.quick)).unwrap();
    capture(h, &profile, "quick", cx);
    for (pass, end) in [239., 258.].into_iter().enumerate() {
        drag_left(h, 95., 135., 325., end, cx);
        delay(100).await;
        capture(
            h,
            &profile,
            if pass == 0 {
                "text-selected"
            } else {
                "text-zoom"
            },
            cx,
        );
        h.update(cx, |s, _, _| {
            let v = &s.inspector;
            assert!(!v.selection.held && v.selection.focused);
            let slice = v.selection.selected(&v.preview.text).unwrap();
            assert!(
                slice.contains("设计工作室")
                    && slice.contains("记录")
                    && slice.contains("动态排版"),
                "{pass} {slice:?}"
            );
            assert_eq!(v.zoom, pass as i16);
        })
        .unwrap();
        if pass == 0 {
            key(h, "ctrl-a", cx);
            h.update(cx, |s, _, _| {
                assert_eq!(
                    s.inspector.selection.selected(&s.inspector.preview.text),
                    Some(s.inspector.preview.text.as_str())
                )
            })
            .unwrap();
            click(h, 1008., 680., MouseButton::Left, cx);
            delay(120).await;
        }
    }
    key(h, "ctrl-0", cx);
    h.update(cx, |s, _, _| {
        assert!(s.inspector.quick);
        assert_eq!(s.inspector.zoom, 0);
        assert!(
            s.inspector.preview.text.contains("设计工作室"),
            "preview note {}",
            s.inspector.preview.note
        )
    })
    .unwrap();
    key(h, "escape", cx);
    delay(120).await;
    h.update(cx, |s, w, cx| {
        assert!(!s.inspector.quick);
        s.split(Some(Place::Folder(root.join("照片"))), w, cx)
    })
    .unwrap();
    ready(h, 32, cx).await;
    action(h, Act::View(View::Icons), cx);
    delay(850).await;
    capture(h, &profile, "split", cx);
    action(h, Act::View(View::Photos), cx);
    delay(550).await;
    capture(h, &profile, "photos", cx);
    h.update(cx, |s, _, _| {
        let p = s.pane();
        let a = p.flow.slot(0).unwrap();
        let b = p.flow.slot(1).unwrap();
        assert!((a.width - b.width).abs() > 12., "{a:?} {b:?}");
        assert!(!a.rect().intersects(&b.rect()))
    })
    .unwrap();
    h.update(cx, |s, w, cx| {
        s.prefs.look.dark = Some(true);
        s.refresh_theme(cx);
        w.resize(size(px(730.), px(480.)))
    })
    .unwrap();
    delay(550).await;
    capture(h, &profile, "narrow", cx);
    action(h, Act::Settings, cx);
    delay(300).await;
    capture(h, &profile, "prefs", cx);
    key(h, "escape", cx);
    delay(160).await;
    action(h, Act::Split, cx);
    h.update(cx, |s, w, cx| {
        s.go(Place::Folder(root.clone()), None, false, w, cx);
        w.resize(size(px(1148.), px(742.)))
    })
    .unwrap();
    ready(h, 164, cx).await;
    action(h, Act::View(View::Details), cx);
    delay(280).await;
    capture(h, &profile, "dark", cx);
    key(h, "ctrl-shift-5", cx);
    delay(370).await;
    capture(h, &profile, "horizontal", cx);
    h.update(cx, |s, _, _| {
        let p = s.pane_mut();
        p.table.pick(0, false, false);
        assert_eq!(p.layout.view, View::List);
        assert!(
            p.flow.handle.max_offset().x > px(0.),
            "{:?}",
            p.flow.handle.bounds()
        );
        let a = p.flow.slot(0).unwrap();
        let b = p.flow.slot(1).unwrap();
        assert!(a.left == b.left && b.top > a.top)
    })
    .unwrap();
    key(h, "right", cx);
    delay(70).await;
    h.update(cx, |s, _, _| {
        assert!(s.pane().table.cursor_position().unwrap() > 10)
    })
    .unwrap();
    key(h, "down", cx);
    key(h, "end", cx);
    delay(190).await;
    capture(h, &profile, "horizontal-end", cx);
    h.update(cx, |s, _, _| {
        let p = s.pane();
        assert_eq!(p.table.cursor_position(), Some(163));
        assert!(
            p.flow.handle.offset().x < px(-30.),
            "{:?}",
            p.flow.handle.offset()
        );
    })
    .unwrap();
    key(h, "home", cx);
    key(h, "ctrl-shift-6", cx);
    delay(200).await;
    click(h, 375., 265., MouseButton::Right, cx);
    delay(300).await;
    capture(h, &profile, "menu", cx);
    key(h, "escape", cx);
    delay(100).await;
    action(h, Act::Filter, cx);
    delay(140).await;
    input(h, "项目日志 013", cx);
    ready(h, 1, cx).await;
    capture(h, &profile, "filter", cx);
    key(h, "escape", cx);
    ready(h, 164, cx).await;
    click(h, 1010., 27., MouseButton::Left, cx);
    delay(160).await;
    h.update(cx, |s, _, _| assert_eq!(s.field, Field::Search))
        .unwrap();
    input(h, "ext:svg", cx);
    ready(h, 32, cx).await;
    capture(h, &profile, "search", cx);
    action(h, Act::ToggleColumn(Order::Dimensions), cx);
    delay(450).await;
    capture(h, &profile, "dimensions", cx);
    h.update(cx, |s, _, _| {
        let p = s.pane();
        assert_eq!(p.layout.columns.first(), Some(&Order::Dimensions));
        assert_eq!(
            Order::Dimensions.detail(&p.table.entry(0).item).as_deref(),
            Some("300 × 240")
        );
        assert_eq!(
            Order::Dimensions.detail(&p.table.entry(1).item).as_deref(),
            Some("170 × 250")
        );
    })
    .unwrap();
    drag_left(h, 654., 190., 790., 190., cx);
    delay(220).await;
    capture(h, &profile, "columns", cx);
    h.update(cx, |s, _, _| {
        let a = &s.pane().layout;
        assert_eq!(
            a.columns.get(1),
            Some(&Order::Dimensions),
            "{:?}",
            a.columns
        );
        assert_eq!(a.widths[1], 120);
    })
    .unwrap();
    action(h, Act::Sort(Order::Dimensions), cx);
    ready(h, 32, cx).await;
    action(h, Act::Group(Some(Order::Dimensions)), cx);
    delay(220).await;
    click(h, 342., 221., MouseButton::Right, cx);
    delay(150).await;
    capture(h, &profile, "sections", cx);
    h.update(cx, |s, _, _| {
        assert_eq!(s.popup.as_ref().map(|m| m.kind), Some(MenuKind::Section));
        assert!(
            s.pane()
                .table
                .entries
                .iter()
                .all(|e| e.item.details.is_some())
        );
    })
    .unwrap();
    key(h, "down", cx);
    key(h, "enter", cx);
    delay(120).await;
    h.update(cx, |s, _, _| {
        assert!(s.pane().table.visible.is_empty());
        assert_eq!(s.pane().table.collapsed.len(), 5)
    })
    .unwrap();
    action(h, Act::CollapseGroups(false), cx);
    ready(h, 32, cx).await;
    action(h, Act::Group(None), cx);
    action(h, Act::Sort(Order::Name), cx);
    action(h, Act::ToggleColumn(Order::Dimensions), cx);
    delay(120).await;
    key(h, "escape", cx);
    ready(h, 164, cx).await;
    let loose = profile.join("外部资料.txt");
    fs::write(&loose, "隐私示例 · 拖放").unwrap();
    let position = point(px(714.), px(386.));
    for submit in [false, true] {
        let paths = ExternalPaths([loose.clone()].into_iter().collect());
        send(
            h,
            PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }),
            cx,
        );
        send(
            h,
            PlatformInput::FileDrop(FileDropEvent::Pending { position }),
            cx,
        );
        delay(100).await;
        if submit {
            send(
                h,
                PlatformInput::FileDrop(FileDropEvent::Submit { position }),
                cx,
            );
        } else {
            send(h, PlatformInput::FileDrop(FileDropEvent::Exited), cx);
        }
        delay(230).await;
        if submit {
            ready(h, 165, cx).await;
            assert_eq!(
                fs::read_to_string(root.join("外部资料.txt")).unwrap(),
                "隐私示例 · 拖放"
            );
            key(h, "ctrl-z", cx);
            ready(h, 164, cx).await;
        }
        assert!(!root.join("外部资料.txt").exists() && loose.is_file());
    }
    for dest in [root.clone(), profile.join("资料预览.exe")] {
        let app = dest != root;
        let link = profile.join(if app { "应用.lnk" } else { "目录.lnk" });
        if app {
            fs::write(&dest, "temporary fixture for the confirmation UI").unwrap()
        }
        native::make_shortcut(&dest, &link).unwrap();
        h.update(cx, |s, w, cx| {
            s.drop_onto_item(
                link,
                &ExternalPaths([loose.clone()].into_iter().collect()),
                w,
                cx,
            );
        })
        .unwrap();
        delay(360).await;
        if app {
            capture(h, &profile, "open-in", cx);
            h.update(cx, |s, _, _| {
                assert!(matches!(s.prompt, Some(Prompt::OpenIn(..))))
            })
            .unwrap();
            key(h, "escape", cx);
        } else {
            ready(h, 165, cx).await;
            key(h, "ctrl-z", cx);
            ready(h, 164, cx).await;
            assert!(!root.join("外部资料.txt").exists() && loose.is_file());
        }
    }
    for cancel in [true, false] {
        h.update(cx, |s, w, cx| {
            s.exercise_drop_request(loose.clone(), root.clone(), w, cx)
        })
        .unwrap();
        delay(140).await;
        if cancel {
            capture(h, &profile, "drop", cx);
            key(h, "escape", cx);
            h.update(cx, |s, _, _| assert!(s.popup.is_none())).unwrap();
            continue;
        }
        key(h, "down", cx);
        key(h, "down", cx);
        key(h, "enter", cx);
        ready(h, 165, cx).await;
        let link = root.join("外部资料.txt - 快捷方式.lnk");
        let out = native::shortcut(&link).unwrap().target;
        assert_eq!(out.canonicalize().unwrap(), loose.canonicalize().unwrap());
        key(h, "ctrl-z", cx);
        ready(h, 164, cx).await;
        assert!(!link.exists() && loose.is_file());
    }
    h.update(cx, |s, w, cx| {
        let item = ClipboardItem::new_string("文稿一 · 摘录".into());
        s.ask(
            Prompt::Paste(
                root.clone(),
                desktop_files::paste::Paste::read(&item).unwrap(),
            ),
            w,
            cx,
        );
    })
    .unwrap();
    delay(210).await;
    input(h, "创作节选", cx);
    delay(90).await;
    capture(h, &profile, "paste", cx);
    key(h, "enter", cx);
    ready(h, 165, cx).await;
    assert_eq!(
        fs::read_to_string(root.join("创作节选.txt")).unwrap(),
        "文稿一 · 摘录"
    );
    key(h, "ctrl-z", cx);
    ready(h, 164, cx).await;
    h.update(cx, |s, _, _| {
        s.pane_mut().table.pick(4, false, false);
        s.pane_mut().table.pick(5, true, false);
    })
    .unwrap();
    key(h, "ctrl-shift-g", cx);
    delay(155).await;
    input(h, "成组", cx);
    key(h, "enter", cx);
    ready(h, 163, cx).await;
    assert_eq!(fs::read_dir(root.join("成组")).unwrap().count(), 2);
    key(h, "ctrl-z", cx);
    ready(h, 164, cx).await;
    key(h, "ctrl-y", cx);
    ready(h, 163, cx).await;
    key(h, "ctrl-z", cx);
    ready(h, 164, cx).await;
    key(h, "ctrl-alt-c", cx);
    key(h, "ctrl-alt-n", cx);
    h.update(cx, |s, _, _| {
        assert!(s.prompt.is_none() && s.popup.is_none())
    })
    .unwrap();
    key(h, "ctrl-shift-l", cx);
    h.update(cx, |s, _, _| assert!(s.popup.is_some())).unwrap();
    key(h, "escape", cx);
    delay(100).await;
    key(h, "ctrl-shift-m", cx);
    h.update(cx, |s, _, _| {
        assert!(matches!(s.prompt, Some(Prompt::New(false))))
    })
    .unwrap();
    key(h, "escape", cx);
    delay(100).await;
    println!("File shortcuts distinct from desktop, Ctrl+Space and Win+Space kept Quick Look open");
    key(h, "ctrl-shift-n", cx);
    delay(180).await;
    capture(h, &profile, "create", cx);
    input(h, "文稿 2026", cx);
    key(h, "enter", cx);
    ready(h, 165, cx).await;
    assert!(root.join("文稿 2026").is_dir());
    key(h, "ctrl-z", cx);
    ready(h, 164, cx).await;
    assert!(!root.join("文稿 2026").exists());
    key(h, "ctrl-y", cx);
    ready(h, 165, cx).await;
    assert!(root.join("文稿 2026").is_dir());
    use serde_json::json;
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    h.update(cx, |_, w, _| w.minimize_window()).unwrap();
    delay(320).await;
    assert!(
        h.update(cx, |_, w, _| unsafe {
            IsIconic(ui::hwnd(w).unwrap()).as_bool()
        })
        .unwrap()
    );
    let target = root.join("照片");
    let start = Start::arguments(vec![target.clone().into_os_string()]);
    assert!(
        cx.background_spawn(async move { bridge::forward(&start) })
            .await
    );
    ready(h, 32, cx).await;
    delay(250).await;
    h.update(cx, |s, w, _| {
        assert!(!unsafe { IsIconic(ui::hwnd(w).unwrap()).as_bool() });
        assert_eq!(s.tabs.len(), 2);
        assert_eq!(s.current, 1)
    })
    .unwrap();
    let response = rpc(
        json!({"v":1,"cmd":"open","path":target,"select":["配色 01.svg","配色 07.svg"]}),
        cx,
    )
    .await;
    assert_eq!(response["ok"], true, "{response:?}");
    ready(h, 32, cx).await;
    let response = rpc(json!({"v":1,"cmd":"state"}), cx).await;
    let state = &response["windows"][0];
    assert_eq!(
        state["tabs"][1]["panes"][0]["selection"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let tab = &state["tabs"][1];
    let p = &tab["panes"][0];
    assert_eq!(state["active"], true);
    assert!(state["hwnd"].as_str().unwrap().starts_with("0x"));
    assert_eq!(tab["active"], true);
    assert_eq!(p["active"], true);
    assert_eq!(p["location"]["path"], json!(target));
    let r = rpc(json!({"v":1,"cmd":"state","selection":false}), cx).await;
    assert!(
        r["windows"][0]["tabs"][1]["panes"][0]
            .get("selection")
            .is_none()
    );
    let r = rpc(
        json!({"v":1,"cmd":"open","path":target.join("无此文件.txt")}),
        cx,
    )
    .await;
    assert_eq!(r["error"]["code"], "not_found");
    let chosen = target.join("配色 07.svg");
    let r = rpc(json!({"v":1,"cmd":"open","path":chosen}), cx).await;
    assert_eq!(r["ok"], true);
    ready(h, 32, cx).await;
    let check = rpc(json!({"v":1,"cmd":"state"}), cx).await;
    assert_eq!(
        check["windows"][0]["tabs"][1]["panes"][0]["selection"],
        json!([chosen])
    );
    let send_message = |cx: &mut AsyncApp, cmd: &str| {
        h.update(cx, |_, w, _| {
            use windows::Win32::{
                Foundation::{LPARAM, WPARAM},
                System::DataExchange::COPYDATASTRUCT,
                UI::WindowsAndMessaging::{SendMessageW, WM_COPYDATA},
            };
            let body = serde_json::to_vec(&json!({"v":1,"cmd":"run","id":cmd})).unwrap();
            let data = COPYDATASTRUCT {
                dwData: gpui_windows::COPYDATA_ID,
                cbData: body.len() as u32,
                lpData: body.as_ptr() as *mut _,
            };
            unsafe {
                SendMessageW(
                    ui::hwnd(w).unwrap(),
                    WM_COPYDATA,
                    Some(WPARAM(0)),
                    Some(LPARAM((&raw const data) as isize)),
                )
            }
            .0
        })
        .unwrap()
    };
    assert_eq!(send_message(cx, "select_all"), 0);
    h.update(cx, |s, _, cx| {
        s.prefs.window_api = true;
        cx.notify()
    })
    .unwrap();
    delay(180).await;
    assert_eq!(send_message(cx, "select_all"), 1);
    delay(180).await;
    h.update(cx, |s, _, cx| {
        assert_eq!(s.pane().table.chosen.len(), 32);
        s.prefs.window_api = false;
        cx.notify()
    })
    .unwrap();
    delay(160).await;
    assert_eq!(send_message(cx, "invert_selection"), 0);
    eprintln!("Script API file reveal, pane state, opt-in WM_COPYDATA and opt-out verified");
    // A reveal from the dock must reset an incompatible tab filter.
    h.update(cx, |s, _, _| {
        let table = &mut s.pane_mut().table;
        table.filter = "does not exist".to_owned();
        table.collapsed.insert("svg".into());
    })
    .unwrap();
    for cmd in ["--select", "--properties"] {
        let selected = target.join("配色 02.svg");
        let start = Start::arguments(vec![cmd.into(), selected.clone().into_os_string()]);
        assert!(
            cx.background_spawn(async move { bridge::forward(&start) })
                .await
        );
        ready(h, 32, cx).await;
        h.update(cx, |s, _, _| {
            let table = &s.pane().table;
            assert!(table.filter.is_empty() && table.collapsed.is_empty());
            assert_eq!(table.focused().unwrap().item.path, selected);
            assert_eq!(table.chosen.len(), 1);
            assert_eq!(s.inspector.info, cmd == "--properties");
        })
        .unwrap();
    }
    key(h, "escape", cx);
    delay(160).await;
    for k in ["windows", "search", "general"] {
        let start = Start::arguments(vec!["--settings".into(), k.into()]);
        assert!(
            cx.background_spawn(async move { bridge::forward(&start) })
                .await
        );
        delay(250).await;
        let resp = rpc(json!({"v":1,"cmd":"state"}), cx).await;
        assert_eq!(resp["windows"].as_array().unwrap().len(), 1);
        assert_eq!(resp["windows"][0]["settings"], k);
        h.update(cx, |s, _, _| {
            assert_eq!(s.config.unwrap().key(), k);
            assert_eq!(s.current, 1);
            assert_eq!(s.tabs.len(), 2);
            assert_eq!(s.pane().table.chosen.len(), 1)
        })
        .unwrap();
    }
    key(h, "escape", cx);
    delay(120).await;
    eprintln!(
        "Desktop reveal recovered filtered selection, properties and three direct settings kept the same tabs"
    );
    let response = rpc(json!({"v":1,"cmd":"run","id":"files.delete"}), cx).await;
    assert_eq!(response["ok"], false);
    let response = rpc(
        json!({"v":1,"cmd":"open","path":root,"select":["../x"]}),
        cx,
    )
    .await;
    assert_eq!(response["ok"], false);
    key(h, "ctrl-k", cx);
    delay(280).await;
    h.update(cx, |s, _, _| assert!(s.server.is_some())).unwrap();
    capture(h, &profile, "server", cx);
    key(h, "escape", cx);
    delay(150).await;
    h.update(cx, |s, _, _| assert!(s.server.is_none())).unwrap();
    action(h, Act::Settings, cx);
    delay(140).await;
    h.update(cx, |s, _, cx| {
        s.config = Some(Section::Customize);
        cx.notify()
    })
    .unwrap();
    delay(210).await;
    capture(h, &profile, "layout", cx);
    let start = point(px(401.), px(263.));
    send(
        h,
        PlatformInput::MouseMove(MouseMoveEvent {
            position: start,
            ..Default::default()
        }),
        cx,
    );
    send(
        h,
        PlatformInput::MouseDown(MouseDownEvent {
            position: start,
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    for t in 1..=12 {
        send(
            h,
            PlatformInput::MouseMove(MouseMoveEvent {
                position: start + point(px(7. * t as f32), px(7. * t as f32)),
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }),
            cx,
        );
        delay(18).await;
    }
    capture(h, &profile, "layout-moving", cx);
    send(
        h,
        PlatformInput::MouseUp(MouseUpEvent {
            position: point(px(485.), px(347.)),
            button: MouseButton::Left,
            click_count: 1,
            ..Default::default()
        }),
        cx,
    );
    delay(175).await;
    capture(h, &profile, "layout-moved", cx);
    h.update(cx, |s, _, _| {
        assert_eq!(customize::chosen(&s.prefs, 0)[2].id, "new-folder")
    })
    .unwrap();
    click(h, 890., 161., MouseButton::Left, cx);
    delay(150).await;
    h.update(cx, |s, _, _| assert!(s.prefs.parts[0].is_none()))
        .unwrap();
    h.update(cx, |s, _, cx| {
        s.config = Some(Section::Windows);
        s.integration_action(None, cx);
        cx.notify()
    })
    .unwrap();
    delay(300).await;
    capture(h, &profile, "integrate", cx);
    {
        use desktop_files::library::Edit;
        let test = tempfile::tempdir_in(profile.parent().unwrap()).unwrap();
        let folder = test.path().join("作品素材");
        fs::create_dir(&folder).unwrap();
        fs::write(folder.join("插画 草图.png"), "sample").unwrap();
        h.update(cx, |s, _, cx| {
            s.config = Some(Section::Search);
            s.panel_scroll = Default::default();
            s.index_action(Some(Edit::Include(folder)), cx);
        })
        .unwrap();
        for _ in 0..80 {
            delay(50).await;
            if h.update(cx, |s, _, _| s.index.running.is_none()).unwrap() {
                break;
            }
        }
        delay(120).await;
        h.update(cx, |s, _, _| {
            assert_eq!(
                s.index.status.as_ref().map(|v| v.entries),
                Some(1),
                "{}",
                s.index.notice
            )
        })
        .unwrap();
        capture(h, &profile, "index", cx);
        h.update(cx, |s, _, cx| s.index_action(Some(Edit::Clear), cx))
            .unwrap();
        for _ in 0..80 {
            delay(50).await;
            if h.update(cx, |s, _, _| s.index.running.is_none()).unwrap() {
                break;
            }
        }
        h.update(cx, |s, _, _| {
            assert!(s.index.status.as_ref().unwrap().roots.is_empty())
        })
        .unwrap();
        eprintln!("Search preferences: created, loaded and cleared disposable index");
    }
    h.update(cx, |s, _, cx| {
        s.config = Some(Section::Transfer);
        cx.notify()
    })
    .unwrap();
    delay(180).await;
    capture(h, &profile, "backup", cx);
    key(h, "escape", cx);
    delay(120).await;
    key(h, "ctrl-shift-p", cx);
    delay(140).await;
    input(h, "分组", cx);
    delay(160).await;
    key(h, "down", cx);
    delay(100).await;
    capture(h, &profile, "commands", cx);
    h.update(cx, |s, _, _| assert_eq!(s.command_index, 1))
        .unwrap();
    key(h, "ctrl-a", cx);
    input(h, "键盘快捷键", cx);
    delay(100).await;
    key(h, "enter", cx);
    delay(180).await;
    h.update(cx, |s, w, cx| {
        assert_eq!(s.config, Some(Section::Shortcuts));
        s.ask(Prompt::Shortcut("输入压缩包密码".into()), w, cx);
    })
    .unwrap();
    delay(160).await;
    key(h, "ctrl-k", cx);
    key(h, "enter", cx);
    delay(100).await;
    h.update(cx, |s, _, _| assert!(s.err.contains("已使用"), "{}", s.err))
        .unwrap();
    key(h, "ctrl-alt-u", cx);
    key(h, "enter", cx);
    delay(150).await;
    h.update(cx, |s, _, _| {
        assert_eq!(
            s.prefs.shortcuts.get("输入压缩包密码").unwrap(),
            "ctrl+alt+u"
        )
    })
    .unwrap();
    key(h, "escape", cx);
    delay(120).await;
    let bundle = profile.join("版本记录.zip");
    archives::pack(
        &[root.join("项目日志 001.md")],
        &bundle,
        &Progress::default(),
    )
    .unwrap();
    h.update(cx, |s, w, cx| {
        s.navigate(
            Place::Archive {
                file: bundle.clone(),
                sub: String::new(),
            },
            w,
            cx,
        )
    })
    .unwrap();
    ready(h, 1, cx).await;
    h.update(cx, |s, _, _| s.pane_mut().table.pick(0, false, false))
        .unwrap();
    action(h, Act::Preview, cx);
    text_preview(h, "zip", cx).await;
    key(h, "escape", cx);
    // Cancel pending extractions while rapidly reopening the same entry.
    for _ in 0..6 {
        action(h, Act::Preview, cx);
        key(h, "escape", cx);
    }
    action(h, Act::Preview, cx);
    text_preview(h, "zip-reopen", cx).await;
    key(h, "escape", cx);
    key(h, "ctrl-alt-u", cx);
    delay(180).await;
    input(h, "DemoKey.142", cx);
    delay(140).await;
    capture(h, &profile, "zip-pass", cx);
    key(h, "escape", cx);
    h.update(cx, |s, _, cx| {
        assert!(s.text.read(cx).committed_text().is_empty());
        let paths = ExternalPaths([bundle.clone()].into_iter().collect());
        s.dropped_zip(bundle.clone(), String::new(), &paths, cx);
        assert!(s.status.contains("自身"));
    })
    .unwrap();
    let position = point(px(678.), px(370.));
    let paths = ExternalPaths([root.join("项目日志 002.md")].into_iter().collect());
    send(
        h,
        PlatformInput::FileDrop(FileDropEvent::Entered { position, paths }),
        cx,
    );
    send(
        h,
        PlatformInput::FileDrop(FileDropEvent::Pending { position }),
        cx,
    );
    delay(120).await;
    send(
        h,
        PlatformInput::FileDrop(FileDropEvent::Submit { position }),
        cx,
    );
    ready(h, 2, cx).await;
    delay(260).await;
    capture(h, &profile, "zip", cx);
    h.update(cx, |s, _, _| {
        let p = s.pane();
        assert!(p.layout.columns.contains(&Order::Packed));
        let item = &p.table.entry(0).item;
        assert!(Order::Packed.detail(item).is_some() && Order::Ratio.detail(item).is_some());
    })
    .unwrap();
    key(h, "ctrl-z", cx);
    ready(h, 1, cx).await;
    key(h, "ctrl-y", cx);
    ready(h, 2, cx).await;
    key(h, "ctrl-shift-n", cx);
    delay(130).await;
    input(h, "发布资料", cx);
    key(h, "enter", cx);
    ready(h, 3, cx).await;
    h.update(cx, |s, _, _| {
        assert_eq!(s.pane().table.entry(0).item.name, "发布资料");
        s.pane_mut().table.pick(0, false, false)
    })
    .unwrap();
    key(h, "f2", cx);
    delay(150).await;
    input(h, "定稿", cx);
    key(h, "enter", cx);
    for _ in 0..100 {
        if h.update(cx, |s, _, _| {
            !s.pane().loading
                && !s.pane().table.visible.is_empty()
                && s.pane().table.entry(0).item.name == "定稿"
        })
        .unwrap()
        {
            break;
        }
        delay(40).await;
    }
    h.update(cx, |s, _, _| {
        assert_eq!(s.pane().table.entry(0).item.name, "定稿");
        s.pane_mut().table.pick(0, false, false)
    })
    .unwrap();
    action(h, Act::Trash, cx);
    delay(150).await;
    capture(h, &profile, "zip-change", cx);
    key(h, "enter", cx);
    ready(h, 2, cx).await;
    key(h, "ctrl-z", cx);
    ready(h, 3, cx).await;
    h.update(cx, |s, _, _| {
        assert_eq!(s.pane().table.entry(0).item.name, "定稿")
    })
    .unwrap();
    let start = Start {
        new_window: true,
        place: Some(Place::Folder(root)),
        ..Default::default()
    };
    assert!(
        cx.background_spawn(async move { bridge::forward(&start) })
            .await
    );
    delay(300).await;
    let response = rpc(json!({"v":1,"cmd":"state","selection":false}), cx).await;
    assert_eq!(response["windows"].as_array().unwrap().len(), 2);
    let other = cx.update(|cx| {
        cx.windows()
            .into_iter()
            .filter_map(|x| x.downcast::<Browser>())
            .find(|x| *x != h)
            .unwrap()
    });
    h.update(cx, |s, _, cx| {
        s.prefs.hidden = true;
        s.prefs.sidebar_width = 186;
        s.save(cx)
    })
    .unwrap();
    delay(130).await;
    other
        .update(cx, |s, w, cx| {
            assert!(s.prefs.hidden);
            assert_eq!(s.prefs.sidebar_width, 186);
            s.prefs.sidebar_width = 197;
            s.save(cx);
            s.close(w, cx)
        })
        .unwrap();
    delay(680).await;
    h.update(cx, |s, _, _| assert_eq!(s.prefs.sidebar_width, 197))
        .unwrap();
    assert_eq!(Settings::load().unwrap().sidebar_width, 197);
    h.update(cx, |s, w, cx| {
        s.prefs.look.dark = Some(false);
        s.refresh_theme(cx);
        s.go(Place::Home, None, false, w, cx);
        w.resize(size(px(1575.), px(1073.)));
    })
    .unwrap();
    delay(600).await;
    action(h, Act::View(View::Icons), cx);
    delay(350).await;
    capture(h, &profile, "home", cx);
    for _ in 0..3 {
        desktop_kit::test_host::zoom_cycle(h.into(), cx, "Files", |w| w.render_to_image().unwrap())
            .await;
    }
    capture(h, &profile, "home-restored", cx);
    eprintln!(
        "RPC resumed minimized window, opened tab, selected 2, refused invalid command/path, opened detached window"
    );
}
