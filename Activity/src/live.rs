use super::*;
use std::fs;
#[::core::prelude::v1::test]
#[ignore = "disposable Windows desktop and local GPU readback"]
fn live_activity() {
    let root = PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").expect("test profile"));
    assert!(root.is_absolute() && !root.exists());
    desktop_kit::test_host::isolated(move || {
        desktop_kit::test_host::assert_worker_desktop();
        fs::create_dir_all(&root).unwrap();
        let mut options = Preferences::default();
        options.look.dark = Some(false);
        options.interval_ms = 500;
        profile::save(&prefs::location(), &options).unwrap();
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        gpui_platform::application()
            .with_assets(Assets)
            .run(move |cx| {
                ui::setup(cx);
                let h = open(cx, false).unwrap();
                bridge::serve(instance::listen(ID).unwrap(), h, cx);
                cx.spawn(async move |cx| {
                    exercise(h, &root, cx).await;
                    tx.send(()).unwrap();
                    cx.update(|cx| cx.quit())
                })
                .detach()
            });
        rx.try_recv().expect("live UI exercise incomplete")
    })
}
#[::core::prelude::v1::test]
#[ignore = "child window pair for integration test"]
fn window_pair() {
    window_list::fixture::window_pair()
}
type Handle = WindowHandle<Monitor>;
fn shot(h: Handle, path: &Path, name: &str, cx: &mut AsyncApp) {
    h.update(cx, |s, w, _| {
        let img = w.render_to_image().expect("GPU capture");
        desktop_kit::test_host::check_frame(w, &img, name);
        eprintln!(
            "{name} {:?}  ·  processes={} selected={} paused={} menu={} sheet={} alerts={}",
            img.dimensions(),
            s.grid.rows.len(),
            s.grid.selected.len(),
            s.paused,
            s.menu.is_some(),
            s.panel.is_some(),
            s.alert.is_some()
        );
        img.save(path.join(format!("{name}.png"))).unwrap()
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

async fn exercise(h: Handle, path: &Path, cx: &mut AsyncApp) {
    let clock = cx.background_executor().clone();
    let wait = |n| clock.timer(Duration::from_millis(n));
    macro_rules! until {
        ($test:expr) => {{
            let mut ok = false;
            for _ in 0..160 {
                if h.update(cx, |s, _, _| ($test)(s)).unwrap() {
                    ok = true;
                    break;
                }
                wait(50).await
            }
            assert!(ok, "timeout at line {}", line!());
            wait(280).await;
        }};
    }
    until!(|s: &Monitor| s.frame.tasks.len() > 1 && s.data.timeline.live.len() >= 2);
    shot(h, path, "tasks", cx);
    desktop_kit::test_host::zoom_cycle(h.into(), cx, "Activity", |w| w.render_to_image().unwrap())
        .await;
    key(h, "ctrl-n", cx);
    wait(260).await;
    for (i, text) in [
        r"C:\项目文件\图标检查.exe",
        r#""单个参数 也有空格" 26"#,
        r"C:\项目文件",
    ]
    .into_iter()
    .enumerate()
    {
        if i != 0 {
            key(h, "tab", cx);
            wait(90).await;
        }
        h.update(cx, |s, w, cx| {
            assert!(matches!(s.panel, Some(Panel::Run)));
            let field = &s.draft.fields[i];
            assert!(field.focus_handle(cx).is_focused(w), "run field {i}");
            field.update(cx, |f, cx| f.replace_text_in_range(None, text, w, cx));
        })
        .unwrap();
    }
    wait(150).await;
    shot(h, path, "launch", cx);
    key(h, "shift-tab", cx);
    wait(100).await;
    h.update(cx, |s, w, cx| {
        assert!(s.draft.fields[1].focus_handle(cx).is_focused(w))
    })
    .unwrap();
    key(h, "escape", cx);
    wait(200).await;
    h.update(cx, |s, _, cx| {
        assert!(s.panel.is_none());
        assert!(s.draft.fields.iter().all(|f| f.read(cx).text().is_empty()));
        assert!(s.search.is_empty());
    })
    .unwrap();
    {
        let mut child = window_list::fixture::launch("live::window_pair");
        let app = native::identity(child.0.id()).unwrap();
        until!(|s: &Monitor| s.get(app).is_some_and(|p| p.window.is_some()));
        let dest = h
            .update(cx, |_, w, _| {
                let mut p = windows::Win32::Foundation::POINT { x: 109, y: 191 };
                assert!(
                    unsafe {
                        windows::Win32::Graphics::Gdi::ScreenToClient(ui::hwnd(w).unwrap(), &mut p)
                    }
                    .as_bool()
                );
                point(
                    px(p.x as f32 / w.scale_factor()),
                    px(p.y as f32 / w.scale_factor()),
                )
            })
            .unwrap();
        for cancel in [true, false] {
            let start = point(px(1074.), px(27.));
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
            wait(110).await;
            h.update(cx, |s, _, _| assert!(s.picking)).unwrap();
            send(
                h,
                PlatformInput::MouseMove(MouseMoveEvent {
                    position: dest,
                    pressed_button: Some(MouseButton::Left),
                    ..Default::default()
                }),
                cx,
            );
            if cancel {
                key(h, "escape", cx);
                wait(80).await;
            }
            send(
                h,
                PlatformInput::MouseUp(MouseUpEvent {
                    position: dest,
                    button: MouseButton::Left,
                    click_count: 1,
                    ..Default::default()
                }),
                cx,
            );
            wait(140).await;
            h.update(cx, |s, _, _| {
                assert!(!s.picking && !s.grid.pressed);
                assert_eq!(s.grid.selected.contains(&app), !cancel);
            })
            .unwrap();
        }
        click(h, 350., 240., MouseButton::Right, cx);
        until!(|s: &Monitor| s.menu.is_some());
        click(h, 429., 347., MouseButton::Left, cx);
        wait(260).await;
        shot(h, path, "documents", cx);
        h.update(cx, |s, _, _| {
            assert!(matches!(&s.panel,Some(Panel::Windows(id,rows)) if *id==app&&rows.len()==2))
        })
        .unwrap();
        click(h, 720., 370., MouseButton::Left, cx);
        until!(
            |s: &Monitor| matches!(&s.panel,Some(Panel::Windows(_,rows)) if rows[0].state==window_list::State::Minimized)
        );
        click(h, 753., 370., MouseButton::Left, cx);
        until!(
            |s: &Monitor| matches!(&s.panel,Some(Panel::Windows(_,rows)) if rows[0].state==window_list::State::Standard)
        );
        click(h, 786., 370., MouseButton::Left, cx);
        until!(
            |s: &Monitor| matches!(&s.panel,Some(Panel::Confirm(Confirm::CloseWindow(target))) if target.title()=="Document A")
        );
        key(h, "escape", cx);
        wait(70).await;
        assert_eq!(window_list::list(app).unwrap().len(), 2);
        for row in window_list::list(app).unwrap() {
            row.apply(WindowCommand::Close).unwrap();
        }
        until!(|s: &Monitor| s.get(app).is_none());
        assert!(child.0.wait().unwrap().success());
        h.update(cx, |s, w, cx| s.clear_find(w, cx)).unwrap();
    }
    key(h, "ctrl-a", cx);
    wait(80).await;
    h.update(cx, |s, _, _| {
        assert!(!s.grid.selected.is_empty());
        assert!(
            s.grid
                .rows
                .iter()
                .flat_map(|r| r.members.iter())
                .all(|i| s.grid.selected.contains(i))
        )
    })
    .unwrap();
    key(h, "ctrl-shift-c", cx);
    until!(
        |s: &Monitor| matches!(&s.panel,Some(Panel::Copy(ids))if ids.len()==s.grid.selected.len())
    );
    key(h, "escape", cx);
    wait(80).await;
    key(h, "escape", cx);
    key(h, "ctrl-f", cx);
    wait(60).await;
    key(h, "ctrl-a", cx);
    h.update(cx, |s, _, _| assert!(s.grid.selected.is_empty()))
        .unwrap();
    h.update(cx, |s, w, cx| {
        assert!(s.find.focus_handle(cx).is_focused(w));
        s.find.update(cx, |f, cx| {
            f.replace_text_in_range(None, "测试 搜索 两 个 空 格", w, cx)
        });
    })
    .unwrap();
    wait(180).await;
    h.update(cx, |s, _, _| {
        assert_eq!(s.search, "测试 搜索 两 个 空 格");
        assert!(s.grid.rows.is_empty());
        assert!(!s.paused)
    })
    .unwrap();
    key(h, "escape", cx);
    wait(170).await;
    h.update(cx, |s, _, _| {
        assert!(s.search.is_empty());
        assert!(!s.grid.rows.is_empty())
    })
    .unwrap();
    key(h, "space", cx);
    wait(90).await;
    let stamp = h
        .update(cx, |s, _, _| {
            assert!(s.paused);
            s.frame.time
        })
        .unwrap();
    wait(1340).await;
    h.update(cx, |s, _, _| {
        assert_eq!(s.frame.time, stamp);
        assert!(s.data.latest.time > stamp)
    })
    .unwrap();
    key(h, "space", cx);
    wait(130).await;
    h.update(cx, |s, _, _| assert!(!s.paused && s.frame.time > stamp))
        .unwrap();
    let me = native::identity(std::process::id()).unwrap();
    h.update(cx, |s, w, cx| s.route(bridge::Open::Pid(me.pid), w, cx))
        .unwrap();
    wait(170).await;
    h.update(cx, |s, _, _| {
        assert!(s.grid.selected.contains(&me));
        assert_eq!(s.grid.rows.len(), 1);
        assert!(s.frame.errors.is_empty())
    })
    .unwrap();
    click(h, 350., 240., MouseButton::Right, cx);
    until!(
        |s: &Monitor| matches!(&s.menu,Some(Popup{target:Menu::Process(id,ids),..})if *id==me && ids==&vec![me])
    );
    let (stamp, own_window) = h
        .update(cx, |s, _, _| {
            (s.frame.time, s.get(me).unwrap().window.is_some())
        })
        .unwrap();
    wait(1320).await;
    h.update(cx, |s, _, _| {
        assert_eq!(s.frame.time, stamp);
        assert!(s.data.latest.time > stamp && s.menu.is_some())
    })
    .unwrap();
    shot(h, path, "process-menu", cx);
    click(
        h,
        429.,
        if own_window { 318. } else { 289. },
        MouseButton::Left,
        cx,
    );
    until!(|s: &Monitor| matches!(s.panel, Some(Panel::Inspect(_))) && !s.details.pending);
    shot(h, path, "details", cx);
    h.update(cx, |s, _, _| assert!(s.details.info.is_some()))
        .unwrap();
    key(h, "escape", cx);
    wait(110).await;
    key(h, "delete", cx);
    wait(160).await;
    h.update(cx,|s,_,_|assert!(matches!(&s.panel,Some(Panel::Confirm(Confirm::Tasks(ids,Operation::End)))if ids==&vec![me]))).unwrap();
    key(h, "escape", cx);
    wait(110).await;
    click(h, 370., 80., MouseButton::Left, cx);
    wait(240).await;
    h.update(cx, |s, _, _| {
        assert!(s.prefs.outline.watched_only);
        assert!(s.grid.rows.is_empty() && s.grid.selected.is_empty());
    })
    .unwrap();
    click(h, 370., 80., MouseButton::Left, cx);
    wait(240).await;
    key(h, "escape", cx);
    wait(120).await;
    key(h, "down", cx);
    wait(80).await;
    key(h, "shift-down", cx);
    wait(130).await;
    h.update(cx, |s, _, _| assert!(s.grid.selected.len() >= 2))
        .unwrap();
    key(h, "escape", cx);
    wait(130).await;
    key(h, "ctrl-f", cx);
    wait(120).await;
    key(h, "ctrl-tab", cx);
    wait(220).await;
    h.update(cx, |s, _, _| assert!(s.page == Page::Performance))
        .unwrap();
    key(h, "ctrl-shift-tab", cx);
    wait(210).await;
    h.update(cx, |s, _, _| assert!(s.page == Page::Tasks))
        .unwrap();
    for (i, (p, name)) in [
        (Page::Performance, "performance"),
        (Page::Services, "services"),
        (Page::Startup, "startup"),
        (Page::Connections, "network"),
        (Page::History, "history"),
        (Page::Widgets, "widgets"),
        (Page::Settings, "settings"),
        (Page::About, "about"),
    ]
    .into_iter()
    .enumerate()
    {
        key(
            h,
            [
                "ctrl-2", "ctrl-3", "ctrl-4", "ctrl-5", "ctrl-6", "ctrl-7", "ctrl-8", "ctrl-9",
            ][i],
            cx,
        );
        until!(|s: &Monitor| s.page == p && !s.sys.fetching.contains(&p.index()));
        shot(h, path, name, cx);
        match p {
            Page::Performance => {
                for (metric, slug) in [
                    (Metric::Disk, "drives"),
                    (Metric::Gpu, "gpu"),
                    (Metric::Network, "adapters"),
                    (Metric::Memory, "ram"),
                ] {
                    let x = match metric {
                        Metric::Memory => 457.,
                        Metric::Disk => 659.,
                        Metric::Network => 838.,
                        Metric::Gpu => 1027.,
                        _ => 272.,
                    };
                    click(h, x, 108., MouseButton::Left, cx);
                    wait(270).await;
                    h.update(cx,|s,_,_|{
                        assert_eq!(s.data.metric,metric);
                        if metric==Metric::Gpu&&let Some(d)=&s.data.devices{
                            let mapped=s.frame.engines.iter().filter(|(key,_)|d.adapters.iter().any(|a|a.owns(key))).count();
                            eprintln!("GPU engines matched by adapter {mapped} / {}, memory adapters={} clients={} software={}",s.frame.engines.len(),s.frame.gpu_memory.len(),s.frame.video_clients.len(),d.adapters.iter().filter(|a|a.software).count());
                            let groups=resources::adapter_groups(&s.frame,d.adapters.as_slice());
                            assert_eq!(groups.iter().map(|(_,engines)|engines.len()).sum::<usize>(),s.frame.engines.len());
                        }
                    }).unwrap();
                    shot(h, path, slug, cx)
                }
            }
            Page::Services => h
                .update(cx, |s, _, _| assert!(!s.sys.service_rows.is_empty()))
                .unwrap(),
            Page::Startup => {
                for (x, loc) in [
                    (302., startup::Location::Registry),
                    (366., startup::Location::Folder),
                    (440., startup::Location::Scheduler),
                    (505., startup::Location::Package),
                    (233., startup::Location::All),
                ] {
                    click(h, x, 79., MouseButton::Left, cx);
                    wait(170).await;
                    h.update(cx, |s, _, _| {
                        assert!(s.sys.startup.warnings.is_empty());
                        assert_eq!(s.prefs.startup_location, loc);
                        let expected = s
                            .sys
                            .startup
                            .items
                            .iter()
                            .filter(|it| loc == startup::Location::All || it.location() == loc)
                            .count();
                        assert_eq!(s.sys.start_rows.len(), expected);
                    })
                    .unwrap();
                }
                h.update(cx, |s, w, cx| {
                    let fixture = Entry {
                        title: "日程 · 界面测试".into(),
                        key: format!("Synthetic-{}", std::process::id()),
                        enabled: Some(true),
                        source: startup::Source::Classic {
                            user: true,
                            kind: "Run",
                            revision: 0,
                        },
                        target: None,
                    };
                    s.popup(Menu::Startup(fixture), point(px(300.), px(224.)), w, cx)
                })
                .unwrap();
                wait(260).await;
                click(h, 380., 301., MouseButton::Left, cx);
                until!(|s: &Monitor| matches!(
                    s.panel,
                    Some(Panel::Confirm(Confirm::RemoveStartup(_)))
                ));
                shot(h, path, "remove-login", cx);
                key(h, "escape", cx);
                wait(200).await;
                h.update(cx, |s, _, _| {
                    assert!(s.panel.is_none() && s.sys.removed.is_empty() && !s.working)
                })
                .unwrap();
            }
            Page::Connections => h
                .update(cx, |s, _, _| assert!(!s.sys.endpoints.is_empty()))
                .unwrap(),
            Page::History => {
                let (x, y) = h
                    .update(cx, |s, _, _| {
                        let r = s.chart_bounds.get();
                        assert!(r.size.width > px(50.));
                        (f32::from(r.center().x), f32::from(r.center().y))
                    })
                    .unwrap();
                click(h, x, y, MouseButton::Left, cx);
                wait(200).await;
                h.update(cx, |s, _, _| assert!(s.data.at.is_some()))
                    .unwrap();
                shot(h, path, "history-point", cx);
                key(h, "home", cx);
                wait(90).await;
                let first = h.update(cx, |s, _, _| s.data.at.unwrap()).unwrap();
                key(h, "right", cx);
                wait(90).await;
                h.update(cx, |s, _, _| assert!(s.data.at.unwrap() > first))
                    .unwrap();
                key(h, "left", cx);
                wait(90).await;
                h.update(cx, |s, _, _| assert_eq!(s.data.at, Some(first)))
                    .unwrap();
                key(h, "escape", cx);
                wait(115).await;
                h.update(cx, |s, _, _| {
                    assert!(s.data.at.is_none() && s.data.held.is_none())
                })
                .unwrap();
                let pos = point(px(x), px(y));
                send(
                    h,
                    PlatformInput::MouseDown(MouseDownEvent {
                        position: pos,
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                wait(90).await;
                let before = h.update(cx, |s, _, _| s.data.at.unwrap()).unwrap();
                for n in 1..=120 {
                    send(
                        h,
                        PlatformInput::MouseMove(MouseMoveEvent {
                            position: point(pos.x + px(n as f32 * 2.), pos.y),
                            pressed_button: Some(MouseButton::Left),
                            ..Default::default()
                        }),
                        cx,
                    )
                }
                send(
                    h,
                    PlatformInput::MouseUp(MouseUpEvent {
                        position: point(pos.x + px(240.), pos.y),
                        button: MouseButton::Left,
                        click_count: 1,
                        ..Default::default()
                    }),
                    cx,
                );
                wait(140).await;
                h.update(cx, |s, _, _| {
                    assert!(!s.grid.pressed && s.data.at.unwrap() > before)
                })
                .unwrap();
                shot(h, path, "history-drag", cx)
            }
            Page::Settings => {
                h.update(cx, |s, _, _| assert!(s.sys.login.is_some()))
                    .unwrap();
                click(h, 1080., 687., MouseButton::Left, cx);
                wait(200).await;
                h.update(cx, |s, _, _| {
                    assert_eq!(s.prefs.first_page, Page::History.index())
                })
                .unwrap();
            }
            _ => (),
        }
    }
    h.update(cx, |s, w, cx| {
        s.prefs.look.dark = Some(true);
        s.settings_refresh(w, cx);
        s.go(Page::Widgets, w, cx)
    })
    .unwrap();
    until!(|s: &Monitor| s.palette.dark);
    // A failed registration must never leave our own handler active.
    desktop_kit::test_host::assert_worker_desktop();
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, RegisterHotKey, UnregisterHotKey, VK_F10,
    };
    h.update(cx, |s, w, cx| s.start_binding(w, cx)).unwrap();
    wait(140).await;
    key(h, "space", cx);
    wait(70).await;
    h.update(cx, |s, _, _| {
        assert!(matches!(
            s.panel,
            Some(Panel::Bind {
                key: None,
                error: true,
                ..
            })
        ));
        assert!(!s.prefs.hotkey && !s.paused)
    })
    .unwrap();
    key(h, "ctrl-shift-f10", cx);
    wait(170).await;
    shot(h, path, "shortcut", cx);
    key(h, "escape", cx);
    wait(100).await;
    h.update(cx, |s, w, cx| {
        assert_eq!(s.prefs.chord, prefs::Binding::default());
        assert!(s.panel.is_none() && !s.prefs.hotkey);
        s.start_binding(w, cx);
        s.hide(w, cx);
        assert!(s.panel.is_none() && s.hidden);
    })
    .unwrap();
    wait(180).await;
    h.update(cx, |s, w, cx| s.show(w, cx)).unwrap();
    wait(240).await;
    let blocked = unsafe {
        RegisterHotKey(
            None,
            0x2217,
            MOD_SHIFT | MOD_CONTROL | MOD_NOREPEAT,
            VK_F10.0 as u32,
        )
    }
    .is_ok();
    h.update(cx, |s, w, cx| s.start_binding(w, cx)).unwrap();
    wait(130).await;
    key(h, "ctrl-shift-f10", cx);
    wait(80).await;
    key(h, "enter", cx);
    until!(|s: &Monitor| !s.prefs.hotkey
        && s.alert
            .as_ref()
            .is_some_and(|a| a.text.contains("快捷键已被占用")));
    if blocked {
        unsafe { UnregisterHotKey(None, 0x2217) }.unwrap()
    }
    h.update(cx, |s, _, _| {
        assert_eq!(s.prefs.chord.text(), "Ctrl + Shift + F10")
    })
    .unwrap();
    eprintln!(
        "isolated reserved chord: blocked={}, cancel, hide, registration conflict and release passed",
        blocked
    );
    click(h, 1086., 357., MouseButton::Left, cx);
    wait(220).await;
    click(h, 1086., 414., MouseButton::Left, cx);
    until!(|s: &Monitor| s.palette.dark && s.meter.is_some() && s.hud.is_some());
    wait(600).await;
    let widgets = h
        .update(cx, |s, _, _| [s.meter.unwrap(), s.hud.unwrap()])
        .unwrap();
    for (i, v) in widgets.iter().enumerate() {
        v.update(cx, |_, w, _| {
            w.render_to_image()
                .unwrap()
                .save(path.join(format!("widget-{i}.png")))
                .unwrap()
        })
        .unwrap();
    }
    h.update(cx, |s, w, cx| {
        s.prefs.floating = false;
        s.prefs.hud = false;
        s.settings_refresh(w, cx);
        w.resize(size(px(738.), px(500.)));
        s.go(Page::Tasks, w, cx)
    })
    .unwrap();
    wait(550).await;
    shot(h, path, "compact", cx);
    h.update(cx, |s, w, cx| {
        assert!(s.meter.is_none() && s.hud.is_none());
        s.go(Page::Settings, w, cx)
    })
    .unwrap();
    wait(270).await;
    shot(h, path, "narrow-prefs", cx);
    use windows::Win32::UI::WindowsAndMessaging::IsIconic;
    let original = h
        .update(cx, |_, w, _| {
            w.minimize_window();
            ui::hwnd(w).unwrap().0 as usize
        })
        .unwrap();
    wait(350).await;
    assert!(
        h.update(cx, |_, w, _| unsafe {
            IsIconic(ui::hwnd(w).unwrap()).as_bool()
        })
        .unwrap()
    );
    {
        use std::os::windows::fs::OpenOptionsExt;
        let item = path.join("项目记录 & 发布.txt");
        let mut held = Some(
            std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .share_mode(0)
                .open(&item)
                .unwrap(),
        );
        let id = native::identity(std::process::id()).unwrap();
        for locked in [true, false] {
            let args = desktop_kit::shell::lock_arguments(std::slice::from_ref(&item)).unwrap();
            let request = bridge::Open::args(&args);
            assert!(matches!(request, bridge::Open::Files(_)));
            let sent = cx
                .background_spawn(async move { bridge::forward(&request) })
                .await;
            assert!(sent);
            until!(|s: &Monitor| matches!(s.panel, Some(Panel::Locks(_))) && !s.details.pending);
            h.update(cx, |s, w, cx| {
                assert_eq!(ui::hwnd(w).unwrap().0 as usize, original);
                assert!(!unsafe { IsIconic(ui::hwnd(w).unwrap()).as_bool() });
                let report = s
                    .details
                    .locks
                    .as_ref()
                    .expect("file ownership response missing");
                assert_eq!(report.checked, 1);
                assert_eq!(report.owners.iter().any(|(p, _)| *p == id), locked);
                s.escape(w, cx)
            })
            .unwrap();
            if locked {
                drop(held.take());
            }
        }
        eprintln!("File manager owner requests: same minimized monitor, locked then released");
    }
    for (i, page) in Page::ALL.iter().copied().take(6).enumerate() {
        let request = bridge::Open::args(&["--page".into(), (i + 1).to_string().into()]);
        let sent = cx
            .background_spawn(async move { bridge::forward(&request) })
            .await;
        assert!(sent);
        until!(|s: &Monitor| s.page == page);
        h.update(cx, |_, w, _| {
            assert_eq!(ui::hwnd(w).unwrap().0 as usize, original)
        })
        .unwrap();
        if page == Page::Startup {
            shot(h, path, "narrow-startup", cx)
        }
    }
    for valid in [true, false] {
        let stamp = if valid { me.created } else { me.created + 1 };
        let request =
            bridge::Open::args(&["--process".into(), format!("{}@{stamp}", me.pid).into()]);
        assert!(matches!(request, bridge::Open::Process(_)));
        assert!(
            cx.background_spawn(async move { bridge::forward(&request) })
                .await
        );
        until!(|s: &Monitor| s.page == Page::Tasks && s.grid.follow.is_none());
        h.update(cx, |s, _, _| {
            assert_eq!(s.grid.selected.contains(&me), valid);
            assert_eq!(s.grid.rows.len(), usize::from(valid));
        })
        .unwrap()
    }
    eprintln!(
        "Settings links: six routes in the same window, exact identity accepted and reused PID rejected"
    );
    let sent = cx
        .background_spawn(async { bridge::forward(&bridge::Open::Page(2)) })
        .await;
    assert!(sent);
    until!(|s: &Monitor| s.page == Page::Performance);
    h.update(cx, |s, w, _| {
        let handle = ui::hwnd(w).unwrap();
        assert_eq!(handle.0 as usize, original);
        assert!(!unsafe { IsIconic(handle).as_bool() });
        s.flush()
    })
    .unwrap();
    assert_eq!(Preferences::read().unwrap().look.dark, Some(true));
    exercise_local_client(h, cx).await;
    let page = Page::History.index();
    let reopened = cx.update(|app| open(app, false)).unwrap();
    wait(650).await;
    reopened
        .update(cx, |s, w, cx| {
            assert_eq!(s.page.index(), page);
            assert!(s.palette.dark);
            assert!(!s.prefs.stdio && !s.prefs.hud && !s.prefs.floating);
            s.close(true, w, cx)
        })
        .unwrap();
    eprintln!("persisted first-page, theme and local permission verified after reopening");
    eprintln!(
        "9 pages / 5 metrics / history click / input / pause / identity / panels / widgets / IPC / dark mode / persisted"
    );
}

use std::sync::atomic::{AtomicBool, Ordering};
static HOLD: AtomicBool = AtomicBool::new(false);
pub(super) fn gate_query() {
    let start = Instant::now();
    while HOLD.load(Ordering::Acquire) && start.elapsed() < Duration::from_secs(2) {
        std::thread::sleep(Duration::from_millis(10))
    }
}
#[::core::prelude::v1::test]
#[ignore = "private subprocess for the isolated client round-trip test"]
fn stdio_worker() {
    if std::env::var_os("DESKTOP_STDIN_WORKER").is_none() {
        return;
    }
    bridge::stdio().unwrap()
}
fn check_client() {
    use serde_json::{Value, json};
    use std::io::Write;
    use std::os::windows::process::CommandExt;
    use std::process::Stdio;
    let mut child = std::process::Command::new(std::env::current_exe().unwrap())
        .args(["--ignored", "--nocapture", "--exact", "live::stdio_worker"])
        .env("DESKTOP_STDIN_WORKER", "true")
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .unwrap();
    let mut stdin = child.stdin.take().unwrap();
    let mut send = |msg: Value| writeln!(stdin, "{msg}").unwrap();
    send(
        json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-11-25"}}),
    );
    send(json!({"jsonrpc":"2.0","method":"notifications/initialized"}));
    send(json!({"jsonrpc":"2.0","id":2,"method":"tools/list"}));
    let requests = [
        ("get_overview", json!({})),
        ("get_history_series", json!({"points":15})),
        ("get_process", json!({"pid":std::process::id()})),
        ("list_services", json!({"limit":3})),
        ("list_startup_items", json!({"limit":2})),
        ("find_history_events", json!({"metric":"cpu","limit":2})),
        ("list_processes", json!({"group":true,"limit":6})),
        ("list_history_metrics", json!({})),
        ("get_history_processes", json!({"limit":12})),
        (
            "get_history_moment",
            json!({"at":chrono::Local::now().timestamp()}),
        ),
        ("resource_summary", json!({})),
        ("busy_apps", json!({})),
    ];
    for (i, (name, arguments)) in requests.into_iter().enumerate() {
        send(
            json!({"jsonrpc":"2.0","id":i+3,"method":"tools/call","params":{"name":name,"arguments":arguments}}),
        )
    }
    drop(stdin);
    let output = child.wait_with_output().unwrap();
    let rows = String::from_utf8(output.stdout)
        .unwrap()
        .lines()
        .filter_map(|l| serde_json::from_str::<Value>(&l[l.find('{')?..]).ok())
        .collect::<Vec<_>>();
    assert!(
        output.status.success(),
        "stdio client failed with {}",
        output.status
    );
    assert_eq!(rows.len(), 14);
    assert_eq!(rows[1]["result"]["tools"].as_array().unwrap().len(), 12);
    for (i, line) in rows[2..].iter().enumerate() {
        assert!(
            line["error"].is_null() && line["result"]["isError"] != true,
            "read-only call {} failed",
            i + 1
        );
        let v: Value =
            serde_json::from_str(line["result"]["content"][0]["text"].as_str().unwrap()).unwrap();
        assert!(!v.to_string().contains(r":\\"));
        match i {
            0 => assert!(v["processes"].as_u64().unwrap() > 0),
            1 => assert!(!v["buckets"].as_array().unwrap().is_empty()),
            2 => assert_eq!(v["pid"], std::process::id()),
            3 => assert!(v["services"].as_array().unwrap().len() <= 3),
            4 => assert!(v["items"].as_array().unwrap().len() <= 2),
            5 => assert!(!v["events"].as_array().unwrap().is_empty()),
            6 => assert_eq!(v["processes"].as_array().unwrap().len(), 6),
            7 => assert!(v["samples"].as_u64().unwrap() > 0),
            8 => assert!(!v["processes"].as_array().unwrap().is_empty()),
            9 => assert!(v["time"].is_i64()),
            10 => assert!(v["running"].as_u64().unwrap() > 0),
            _ => assert_eq!(v.as_array().unwrap().len(), 8),
        }
    }
}
async fn exercise_local_client(h: Handle, cx: &mut AsyncApp) {
    let query = || {
        queries::request(queries::Query {
            tool: "busy_apps".into(),
            arguments: serde_json::json!({}),
        })
    };
    assert!(cx.background_spawn(async move { query() }).await["error"].is_string());
    h.update(cx, |s, _, cx| {
        s.prefs.stdio = true;
        s.changed(cx);
        s.flush()
    })
    .unwrap();
    cx.background_spawn(async { check_client() }).await;
    h.update(cx, |s, _, _| {
        assert!(s.page == Page::Performance);
        assert_eq!(s.access.last.as_ref().unwrap().1, "busy_apps")
    })
    .unwrap();
    HOLD.store(true, Ordering::Release);
    let pending = cx.background_spawn(async move { query() });
    for _ in 0..80 {
        if h.update(cx, |s, _, _| s.access.in_flight > 0).unwrap() {
            break;
        }
        cx.background_executor()
            .timer(Duration::from_millis(10))
            .await
    }
    h.update(cx, |s, _, cx| {
        assert_eq!(s.access.in_flight, 1);
        s.prefs.stdio = false;
        s.changed(cx);
        s.flush();
    })
    .unwrap();
    HOLD.store(false, Ordering::Release);
    assert!(pending.await["error"].is_string());
    assert!(!Preferences::read().unwrap().stdio);
    eprintln!(
        "stdio loopback passed: 12 tools listed, 12 queries verified, revoked in-flight call denied"
    )
}
