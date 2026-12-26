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
fn capture(h: Handle, path: &Path, name: &str, cx: &mut AsyncApp) {
    h.update(cx, |s, w, _| {
        let pic = w.render_to_image().expect("GPU readback");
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
    h.update(cx, |s, _, cx| {
        s.pane_mut().table.pick(4, false, false);
        cx.notify()
    })
    .unwrap();
    action(h, Act::Preview, cx);
    delay(450).await;
    capture(h, &profile, "quick", cx);
    h.update(cx, |s, _, _| {
        assert!(s.inspector.quick);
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
    key(h, "escape", cx);
    ready(h, 164, cx).await;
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
    delay(350).await;
    h.update(cx, |s, _, _| {
        assert!(
            s.inspector.preview.text.contains("设计工作室"),
            "{:?}",
            s.inspector.preview.note
        )
    })
    .unwrap();
    key(h, "escape", cx);
    action(h, Act::ArchiveUnlock, cx);
    delay(180).await;
    input(h, "DemoKey.142", cx);
    delay(140).await;
    capture(h, &profile, "zip-pass", cx);
    key(h, "escape", cx);
    h.update(cx, |s, _, cx| {
        assert!(s.text.read(cx).committed_text().is_empty());
        s.submit(
            Job::AddToZip {
                file: bundle.clone(),
                sub: String::new(),
                paths: vec![root.join("项目日志 002.md")],
            },
            cx,
        )
    })
    .unwrap();
    ready(h, 2, cx).await;
    delay(260).await;
    capture(h, &profile, "zip", cx);
    key(h, "ctrl-z", cx);
    ready(h, 1, cx).await;
    key(h, "ctrl-y", cx);
    ready(h, 2, cx).await;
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
    eprintln!(
        "RPC resumed minimized window, opened tab, selected 2, refused invalid command/path, opened detached window"
    );
}
