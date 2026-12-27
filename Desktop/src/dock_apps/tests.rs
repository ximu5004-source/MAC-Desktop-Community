use super::{Route, auxiliary, route, windows as app_windows};
use crate::{inventory, shell::Task};

fn task(title: &str, path: &str) -> Task {
    Task {
        handle: 0,
        pid: 42,
        title: title.into(),
        path: path.into(),
        app_id: None,
    }
}

#[test]
fn filters_four_wecom_preview_windows_and_keeps_real_windows_in_order() {
    let target = r"C:\Apps\WXWork.exe";
    let tasks = [
        task("预览", target),
        task("预览", target),
        task("预览", target),
        task("预览", target),
        task("聊天", target),
        task(" 企业微信 ", target),
        task("通讯录", target),
    ];

    let group = app_windows(&tasks, target);

    assert_eq!(group.len(), 3);
    assert_eq!(group[0].title, " 企业微信 ");
    assert_eq!(group[1].title, "聊天");
    assert_eq!(group[2].title, "通讯录");
}

#[test]
fn browser_prefers_a_real_window_over_the_gemini_companion() {
    let path = r"C:\Apps\Chrome\chrome.exe";
    let companion = task("从 Chrome 打开 Gemini", path);
    let browser = task("Gemini - Google Chrome", path);
    let mut webapp = task("App", path);
    webapp.app_id = Some("Chrome._crx_abc".into());
    assert!(app_windows(&[companion.clone(), webapp], path).is_empty());
    assert_eq!(
        app_windows(&[companion, browser.clone()], path),
        vec![browser]
    );
    assert!(super::chrome(path));
    assert!(!super::chrome("chrome_proxy.exe"));
}

#[test]
fn steam_dock_identifies_helper_main_and_does_not_launch_the_helper() {
    let helper = r"C:\Steam\bin\cef\cef.win64\steamwebhelper.exe";
    let exe = r"C:\Steam\steam.exe";
    let main = task("Steam", helper);
    let friends = task("Friends", helper);
    assert!(super::steam(helper) && super::steam(exe));
    assert_eq!(
        app_windows(&[friends.clone(), main.clone()], exe),
        vec![main.clone()]
    );
    assert_eq!(app_windows(&[friends, main.clone()], helper)[0], main);
    assert_eq!(crate::shell::label(helper), "Steam");
    assert!(!super::steam(r"C:\Steam\steamapps\common\Game\Game.exe"));
}

#[test]
fn ordinary_preview_window_is_not_filtered() {
    let target = r"C:\Apps\Viewer.exe";
    let preview = task("Preview", target);

    assert!(!auxiliary(&preview));
    assert_eq!(
        app_windows(std::slice::from_ref(&preview), target),
        vec![preview]
    );
}

#[test]
fn routes_cold_warm_tray_folder_and_existing_window_cases() {
    let app = r"C:\Apps\Editor.exe";
    assert_eq!(route(&[], app, 0, || false), Route::Launch);
    assert_eq!(route(&[], app, 0, || true), Route::Open);

    let wecom = r"C:\Apps\WeCom.exe";
    assert_eq!(
        route(&[], wecom, 1, || panic!(
            "tray route must not query processes"
        )),
        Route::Tray
    );

    let folder = r"C:\Users\Public\Documents";
    assert_eq!(
        route(&[], folder, 0, || panic!(
            "folder route must not query processes"
        )),
        Route::Open
    );

    let window = task("Editor", app);
    assert_eq!(
        route(std::slice::from_ref(&window), app, 0, || panic!(
            "window route must not query processes"
        )),
        Route::Activate(window)
    );
}

#[test]
fn current_executable_is_reported_as_running() {
    let current_executable = std::env::current_exe().expect("current test executable path");
    assert!(inventory::running(&current_executable.to_string_lossy()));
}

#[test]
fn sync_order_keeps_existing_apps_and_appends_reopened_or_new_apps() {
    let to_desk = r"C:\Apps\ToDesk.exe";
    let magic_hut = r"C:\Apps\MagicHut.exe";
    let wps = r"C:\Apps\WPS.exe";
    let paint = r"C:\Apps\Paint.exe";
    let to_desk_lower = to_desk.to_ascii_lowercase();
    let magic_hut_lower = magic_hut.to_ascii_lowercase();
    let wps_lower = wps.to_ascii_lowercase();
    let mut order = Vec::new();

    let tasks = [
        task("ToDesk", to_desk),
        task("MagicHut", magic_hut),
        task("WPS 文档一", wps),
        task("WPS 文档二", &wps_lower),
        task("WPS 文档三", wps),
        task("MagicHut 另一个窗口", &magic_hut_lower),
        task("ToDesk 另一个窗口", &to_desk_lower),
    ];
    super::sync_order(&mut order, &tasks);
    assert_eq!(
        order,
        vec![to_desk.to_owned(), magic_hut.to_owned(), wps.to_owned()]
    );

    let tasks = [
        task("WPS", &wps_lower),
        task("ToDesk", &to_desk_lower),
        task("MagicHut", &magic_hut_lower),
    ];
    super::sync_order(&mut order, &tasks);
    assert_eq!(
        order,
        vec![to_desk.to_owned(), magic_hut.to_owned(), wps.to_owned()]
    );

    let tasks = [task("WPS", wps), task("ToDesk", to_desk)];
    super::sync_order(&mut order, &tasks);
    assert_eq!(order, vec![to_desk.to_owned(), wps.to_owned()]);

    let tasks = [
        task("Paint", paint),
        task("ToDesk", to_desk),
        task("WPS", wps),
    ];
    super::sync_order(&mut order, &tasks);
    assert_eq!(
        order,
        vec![to_desk.to_owned(), wps.to_owned(), paint.to_owned()]
    );

    let tasks = [
        task("MagicHut", magic_hut),
        task("Paint", paint),
        task("WPS", wps),
        task("ToDesk", to_desk),
    ];
    super::sync_order(&mut order, &tasks);
    assert_eq!(
        order,
        vec![
            to_desk.to_owned(),
            wps.to_owned(),
            paint.to_owned(),
            magic_hut.to_owned()
        ]
    );
}

#[test]
fn sync_order_filters_only_enterprise_wechat_preview_windows() {
    let wecom = r"C:\Apps\WXWork.exe";
    let viewer = r"C:\Apps\Viewer.exe";
    let mut order = Vec::new();
    let tasks = [
        task("预览", wecom),
        task("企业微信", wecom),
        task("Preview", viewer),
        task("Preview", wecom),
    ];

    super::sync_order(&mut order, &tasks);

    assert_eq!(order, vec![wecom.to_owned(), viewer.to_owned()]);
}

#[test]
fn magic_hut_routes_to_its_only_tray_icon_without_a_window() {
    let magic_hut = r"C:\Apps\MagicHut.exe";

    assert_eq!(
        route(&[], magic_hut, 1, || panic!(
            "tray route must not query processes"
        )),
        Route::Tray
    );
}

#[test]
fn magic_hut_opens_for_multiple_tray_icons_and_activates_a_window_first() {
    let magic_hut = r"C:\Apps\MagicHut.exe";

    assert_eq!(route(&[], magic_hut, 2, || false), Route::Open);

    let window = task("MagicHut", magic_hut);
    assert_eq!(
        route(std::slice::from_ref(&window), magic_hut, 2, || panic!(
            "window route must not query processes"
        )),
        Route::Activate(window)
    );
}

#[test]
fn a_single_hidden_app_prefers_its_tray_action_except_for_specific_clients() {
    let app = r"C:\Fixture\notes.exe";
    assert_eq!(route(&[], app, 1, || panic!()), Route::Tray);
    assert_eq!(route(&[], app, 2, || panic!()), Route::Open);
    for exe in ["chrome.exe", "arke.exe"] {
        assert_eq!(route(&[], exe, 1, || panic!()), Route::Open);
    }
}

#[test]
fn magic_hut_route_keeps_document_paths_open() {
    let document = r"C:\Users\Public\Documents\notes.docx";

    assert_eq!(
        route(&[], document, 1, || panic!(
            "document route must not query processes"
        )),
        Route::Open
    );
}

#[test]
fn magic_hut_accepts_an_unnamed_path_but_does_not_open_unrelated_tray_buttons() {
    let target = r"C:\Apps\MagicHut.exe";
    assert!(super::tray_matches(target, "", "MagicHut"));
    assert!(super::tray_matches(target, target, "MagicHut"));
    assert!(!super::tray_matches(target, "", "MagicHut Helper"));
    assert!(!super::tray_matches(
        target,
        r"C:\Apps\Another.exe",
        "MagicHut"
    ));
}

#[test]
fn chatgpt_old_pin_matches_the_updated_package_version_for_a_window() {
    let pinned = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let current = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let window = task("ChatGPT", current);

    let matched = app_windows(std::slice::from_ref(&window), pinned);

    assert_eq!(matched, vec![window]);
}

#[test]
fn chatgpt_old_pin_matches_the_updated_tray_path_and_routes_to_tray_without_a_window() {
    let pinned = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let current = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";

    assert!(super::tray_matches(pinned, current, "ChatGPT"));
    assert_eq!(
        route(&[], pinned, 1, || panic!(
            "tray route must not query processes"
        )),
        Route::Tray
    );
}

#[test]
fn chatgpt_matching_window_is_activated_before_its_tray_icon() {
    let pinned = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let current = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let window = task("ChatGPT", current);
    let windows = app_windows(std::slice::from_ref(&window), pinned);

    assert_eq!(
        route(&windows, pinned, 1, || panic!(
            "window route must not query processes"
        )),
        Route::Activate(window)
    );
}

#[test]
fn chatgpt_old_pin_does_not_match_same_name_apps_from_other_locations_or_packages() {
    let pinned = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let other_paths = [
        r"C:\Program Files\OpenAI\ChatGPT.exe",
        r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__8wekyb3d8bbwe\app\ChatGPT.exe",
        r"C:\Program Files\WindowsApps\OpenAI.ChatGPT_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe",
    ];

    for path in other_paths {
        let window = task("ChatGPT", path);
        assert!(app_windows(&[window], pinned).is_empty(), "{path}");
        assert!(!super::tray_matches(pinned, path, "ChatGPT"), "{path}");
    }
}

#[test]
fn chatgpt_old_pin_does_not_match_another_executable_in_the_same_package() {
    let pinned = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let other_executable = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.Helper.exe";
    let window = task("ChatGPT", other_executable);

    assert!(app_windows(&[window], pinned).is_empty());
    assert!(!super::tray_matches(pinned, other_executable, "ChatGPT"));
}

#[test]
#[ignore = "read-only check of running applications in MAC_DESKTOP_TEST_CLIENTS"]
fn live_background_pin_resolution() {
    let input = std::env::var_os("MAC_DESKTOP_TEST_CLIENTS").expect("set executable paths");
    let pins: Vec<_> = std::env::split_paths(&input)
        .map(|p| p.to_string_lossy().into_owned())
        .collect();
    assert!(!pins.is_empty());
    let tray = crate::tray::list();
    let tasks = crate::shell::tasks_in_worker();
    let (background, _) = super::background_apps(&pins);
    let mut order = vec![];
    super::sync_visible(&mut order, &tasks, &background);
    for (i, path) in pins.iter().enumerate() {
        let group = app_windows(&tasks, path);
        let icons = tray
            .iter()
            .filter(|t| super::tray_matches(path, &t.path, &t.name))
            .count();
        let process = background.iter().any(|a| a.matches(path));
        let visible = order
            .iter()
            .any(|x| crate::shell::packaged::same_executable(path, x));
        let decision = route(&group, path, icons, || process || inventory::running(path));
        let label = match decision {
            Route::Activate(_) => "activate",
            Route::Open => "open",
            Route::Tray => "tray",
            Route::Launch => "launch",
        };
        println!(
            "pin={i} background={process} windows={} icons={icons} dynamic_dock={visible} action={label}",
            group.len()
        );
        assert!(
            !matches!(decision, Route::Launch),
            "pin {i} incorrectly seen as a cold start"
        );
        if let Some(main) = group.iter().find(|t| super::main_window(t)) {
            assert!(matches!(decision, Route::Activate(t) if t.handle == main.handle));
        } else if group.is_empty() && icons == 1 && super::tray_app(path) {
            assert_eq!(decision, Route::Tray);
        }
        if group.is_empty() && process {
            assert_eq!(visible, super::Messenger::from_path(path).is_some());
        }
    }
}

#[test]
fn installed_dock_pin_resolves_to_the_registered_app_and_its_window() {
    let Ok(pin) = std::env::var("MAC_DESKTOP_TEST_PIN") else {
        return;
    };
    let resolved = crate::shell::packaged::installed(&pin).expect("registered application");
    let entry = resolved.entry.expect("unique registered launch entry");
    assert_eq!(entry, std::env::var("MAC_DESKTOP_TEST_ENTRY").unwrap());
    assert!(inventory::running(&pin));
    let group = app_windows(&crate::shell::tasks(), &pin);
    assert!(!group.is_empty());
    assert!(
        group
            .iter()
            .all(|t| t.path.eq_ignore_ascii_case(&resolved.file))
    );
    assert!(matches!(
        route(&group, &pin, 1, || false),
        Route::Activate(_)
    ));
    println!(
        "Registered entry {entry} matched {} running windows",
        group.len()
    );
}

#[test]
fn background_matches_updated_package_paths_and_apps_folder_ids() {
    let current = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1212.2500.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let old_pin = r"C:\Program Files\WindowsApps\OpenAI.Codex_26.1209.5187.0_x64__2p2nqsd0c76g0\app\ChatGPT.exe";
    let app_id = r"shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!ChatGPT";
    let background = super::Background {
        path: current.to_owned(),
        app_id: Some(app_id.to_owned()),
    };

    assert!(background.matches(old_pin));
    assert!(background.matches(r"shell:appsfolder\openai.codex_2p2nqsd0c76g0!chatgpt"));
    assert!(!background.matches(r"shell:AppsFolder\OpenAI.Codex_2p2nqsd0c76g0!Helper"));
}

#[test]
fn sync_visible_keeps_dock_order_when_an_app_minimizes_to_the_tray() {
    let first = r"C:\Apps\First.exe";
    let second = r"C:\Apps\WXWork.exe";
    let third = r"C:\Apps\Third.exe";
    let mut order = vec![first.to_owned(), second.to_owned(), third.to_owned()];
    let background = [super::Background {
        path: second.to_owned(),
        app_id: None,
    }];
    let visible = [task("First", first), task("Third", third)];

    super::sync_visible(&mut order, &visible, &background);

    assert_eq!(
        order,
        vec![first.to_owned(), second.to_owned(), third.to_owned()]
    );
}

#[test]
fn sync_visible_does_not_duplicate_an_app_when_it_reopens_from_the_tray() {
    let first = r"C:\Apps\First.exe";
    let second = r"C:\Apps\WXWork.exe";
    let mut order = vec![first.to_owned(), second.to_owned()];
    let background = [super::Background {
        path: second.to_owned(),
        app_id: None,
    }];

    super::sync_visible(&mut order, &[task("First", first)], &background);
    assert_eq!(order, vec![first.to_owned(), second.to_owned()]);

    super::sync_visible(
        &mut order,
        &[task("First", first), task("Second", second)],
        &[],
    );

    assert_eq!(order, vec![first.to_owned(), second.to_owned()]);
}

#[test]
fn sync_visible_removes_a_background_app_after_its_process_exits() {
    let first = r"C:\Apps\First.exe";
    let second = r"C:\Apps\WXWork.exe";
    let mut order = vec![first.to_owned(), second.to_owned()];
    let background = [super::Background {
        path: second.to_owned(),
        app_id: None,
    }];

    super::sync_visible(&mut order, &[task("First", first)], &background);
    super::sync_visible(&mut order, &[task("First", first)], &[]);

    assert_eq!(order, vec![first.to_owned()]);
}

#[test]
fn sync_visible_preserves_two_background_apps_in_apps_folder_order() {
    let first_path =
        r"C:\Program Files\WindowsApps\Vendor.One_1.0.0.0_x64__2p2nqsd0c76g0\app\Lark.exe";
    let second_path =
        r"C:\Program Files\WindowsApps\Vendor.Two_1.0.0.0_x64__2p2nqsd0c76g0\app\DingTalk.exe";
    let first_id = r"shell:AppsFolder\Vendor.One_2p2nqsd0c76g0!Main";
    let second_id = r"shell:AppsFolder\Vendor.Two_2p2nqsd0c76g0!Main";
    let background = [
        super::Background {
            path: first_path.to_owned(),
            app_id: Some(first_id.to_owned()),
        },
        super::Background {
            path: second_path.to_owned(),
            app_id: Some(second_id.to_owned()),
        },
    ];
    let mut order = vec![first_id.to_owned(), second_id.to_owned()];

    super::sync_visible(&mut order, &[], &background);

    assert_eq!(order, vec![first_id.to_owned(), second_id.to_owned()]);
}

#[test]
fn chat_apps_prioritize_the_brand_main_window_over_an_earlier_chat_window() {
    let apps = [
        (r"C:\Apps\Weixin.exe", "微信"),
        (r"C:\Apps\WeChat.exe", "微信"),
        (r"C:\Apps\WXWork.exe", "企业微信"),
        (r"C:\Apps\Feishu.exe", "飞书"),
        (r"C:\Apps\Lark.exe", "Lark"),
        (r"C:\Apps\DingTalk.exe", "钉钉"),
    ];

    for (path, title) in apps {
        let chat = task("聊天", path);
        let main = task(title, path);
        let group = app_windows(&[chat, main.clone()], path);

        assert_eq!(group.first(), Some(&main), "{path}");
        assert_eq!(
            route(&group, path, 1, || panic!(
                "window route must not query processes"
            )),
            Route::Activate(main),
            "{path}"
        );
    }
}

#[test]
fn chat_apps_prefer_a_single_tray_icon_when_only_a_chat_window_exists() {
    let apps = [
        r"C:\Apps\Weixin.exe",
        r"C:\Apps\WeChat.exe",
        r"C:\Apps\WXWork.exe",
        r"C:\Apps\Feishu.exe",
        r"C:\Apps\Lark.exe",
        r"C:\Apps\DingTalk.exe",
    ];

    for path in apps {
        let chat = task("聊天", path);
        let group = app_windows(std::slice::from_ref(&chat), path);

        assert_eq!(group, vec![chat], "{path}");
        assert_eq!(
            route(&group, path, 1, || panic!(
                "tray route must not query processes"
            )),
            Route::Tray,
            "{path}"
        );
        assert_eq!(route(&group, path, 0, || true), Route::Open, "{path}");
    }
}

#[test]
fn non_chat_app_with_a_wechat_title_keeps_its_window_behavior() {
    let viewer = r"C:\Apps\Viewer.exe";
    let window = task("微信", viewer);
    let group = app_windows(std::slice::from_ref(&window), viewer);

    assert_eq!(group, vec![window.clone()]);
    assert_eq!(
        route(&group, viewer, 1, || panic!(
            "window route must not query processes"
        )),
        Route::Activate(window)
    );
}

#[test]
fn chat_apps_keep_their_dock_order_while_present_in_the_background() {
    let apps = [
        r"C:\Apps\Weixin.exe",
        r"C:\Apps\WeChat.exe",
        r"C:\Apps\WXWork.exe",
        r"C:\Apps\Feishu.exe",
        r"C:\Apps\Lark.exe",
        r"C:\Apps\DingTalk.exe",
    ];
    let mut order = apps
        .iter()
        .map(|path| (*path).to_owned())
        .collect::<Vec<_>>();
    let background = apps
        .iter()
        .map(|path| super::Background {
            path: (*path).to_owned(),
            app_id: None,
        })
        .collect::<Vec<_>>();

    super::sync_visible(&mut order, &[], &background);

    assert_eq!(order, apps.map(str::to_owned));
}

#[test]
fn ordinary_background_apps_leave_the_running_section_after_their_last_window_closes() {
    let path = r"C:\Apps\CrossPet.exe";
    let app = super::Background {
        path: path.into(),
        app_id: None,
    };
    let mut order = vec![path.to_owned()];
    super::sync_visible(&mut order, &[], std::slice::from_ref(&app));
    assert!(order.is_empty());
    super::sync_visible(&mut order, &[task("CrossPet", path)], &[app]);
    assert_eq!(order, [path]);
}
#[test]
fn live_wechat_has_one_dock_entry_without_pins_or_tray_data() {
    if std::env::var_os("MAC_DESKTOP_REQUIRE_WECHAT").is_none() {
        return;
    }
    let (background, _) = super::background_apps(&[]);
    let mut order = Vec::new();
    super::sync_visible(&mut order, &crate::shell::tasks(), &background);
    assert_eq!(
        order
            .iter()
            .filter(|p| super::Messenger::from_path(p) == Some(super::Messenger::WeChat))
            .count(),
        1
    );
    assert!(
        background
            .iter()
            .all(|a| super::Messenger::from_path(&a.path).is_some())
    );
}
