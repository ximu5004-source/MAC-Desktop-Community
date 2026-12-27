use super::{Entry, Layout};

#[test]
fn similar_titles_keep_their_short_edition_marker() {
    use super::edition_label;
    assert_eq!(
        edition_label("Application Verifier (WOW)"),
        Some(("Application Verifier", "(WOW)"))
    );
    assert_eq!(
        edition_label("Application Verifier (X64)"),
        Some(("Application Verifier", "(X64)"))
    );
    assert_eq!(
        edition_label("画板（专业版）"),
        Some(("画板", "（专业版）"))
    );
    assert_eq!(edition_label("Studio [Beta]"), Some(("Studio", "[Beta]")));
    for name in [
        "(no title)",
        "模拟器 (Long descriptive text)",
        "Apple",
        "终端 (X64]",
    ] {
        assert_eq!(edition_label(name), None);
    }
}

fn app(name: &str, path: &str) -> Entry {
    Entry {
        name: name.to_owned(),
        path: path.to_owned(),
    }
}

fn folder(name: &str, items: &[&str]) -> crate::favorites::Folder {
    crate::favorites::Folder {
        name: name.to_owned(),
        items: items.iter().map(|item| (*item).to_owned()).collect(),
    }
}

#[test]
fn personal_and_all_apps_views_are_independent() {
    let personal_app = r"C:\Apps\Personal.lnk";
    let all_app = r"C:\Apps\All.lnk";
    let personal_folder = "folder:local-0";
    let all_folder = "folder:local-1";
    let apps = [app("Personal", personal_app), app("All", all_app)];

    let mut layout = Layout {
        favorites: vec![personal_folder.to_owned()],
        ..Layout::default()
    };
    layout.launch_order = vec![all_folder.to_owned()];
    layout.launch_folders.insert(
        personal_folder.to_owned(),
        folder("Personal group", &[personal_app]),
    );
    layout
        .launch_folders
        .insert(all_folder.to_owned(), folder("All apps group", &[all_app]));

    assert_eq!(
        layout.visible_order(&apps, false),
        vec![all_folder.to_owned(), personal_app.to_owned()]
    );
    assert_eq!(
        layout.visible_order(&apps, true),
        vec![personal_folder.to_owned()]
    );
}

#[test]
fn legacy_start_folder_is_ignored_and_its_installed_apps_stay_at_root() {
    let installed_app = r"C:\Apps\Installed.lnk";
    let legacy_folder = "folder:start-folder:sh";
    let apps = [app("Installed", installed_app)];

    let mut layout = Layout {
        launch_order: vec![legacy_folder.to_owned()],
        ..Layout::default()
    };
    layout.launch_folders.insert(
        legacy_folder.to_owned(),
        folder("旧开始菜单文件夹", &[installed_app]),
    );

    assert_eq!(
        layout.visible_order(&apps, false),
        vec![installed_app.to_owned()]
    );
}

#[test]
fn all_apps_order_is_case_insensitive_and_deduplicated() {
    let alpha = r"C:\Apps\Alpha.lnk";
    let beta = r"C:\Apps\Beta.lnk";
    let apps = [app("Alpha", alpha), app("Beta", beta)];

    let canonical = Layout {
        launch_order: vec![beta.to_owned(), alpha.to_owned()],
        ..Layout::default()
    };

    let varied_case = Layout {
        launch_order: vec![
            beta.to_ascii_uppercase(),
            beta.to_owned(),
            alpha.to_ascii_uppercase(),
            alpha.to_owned(),
        ],
        ..Layout::default()
    };

    let expected = vec![beta.to_owned(), alpha.to_owned()];
    assert_eq!(canonical.visible_order(&apps, false), expected);
    assert_eq!(varied_case.visible_order(&apps, false), expected);
}

#[test]
fn local_group_keeps_its_position_when_a_later_scan_finds_an_app() {
    let first = r"C:\Apps\First.lnk";
    let grouped = r"C:\Apps\Grouped.lnk";
    let last = r"C:\Apps\Last.lnk";
    let discovered_later = r"C:\Apps\Later.lnk";
    let group_key = "folder:local-0";
    let mut layout = Layout {
        launch_order: vec![first.to_owned(), group_key.to_owned(), last.to_owned()],
        ..Layout::default()
    };
    layout
        .launch_folders
        .insert(group_key.to_owned(), folder("My group", &[grouped]));

    let first_scan = [
        app("First", first),
        app("Grouped", grouped),
        app("Last", last),
    ];
    assert_eq!(
        layout.visible_order(&first_scan, false),
        vec![first.to_owned(), group_key.to_owned(), last.to_owned()]
    );

    let second_scan = [
        app("First", first),
        app("Grouped", grouped),
        app("Last", last),
        app("Later", discovered_later),
    ];
    assert_eq!(
        layout.visible_order(&second_scan, false),
        vec![
            first.to_owned(),
            group_key.to_owned(),
            last.to_owned(),
            discovered_later.to_owned(),
        ]
    );
    assert_eq!(layout.launch_order[1], group_key);
}

#[test]
fn launch_personal_is_serialized_and_legacy_config_defaults_to_false() {
    let legacy: Layout = serde_json::from_str(r#"{"favorites":[]}"#).unwrap();
    assert!(!legacy.launch_personal);

    let layout = Layout {
        launch_personal: true,
        ..Layout::default()
    };
    let serialized = serde_json::to_string(&layout).unwrap();
    let restored: Layout = serde_json::from_str(&serialized).unwrap();

    assert!(restored.launch_personal);
}
