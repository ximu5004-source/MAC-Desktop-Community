use super::DockRow;
use super::{A, DockItem, Icon, Panel, dock_capacity, fit_items, shell};
use std::time::{Duration, Instant};

fn dock_items(apps: &[&str]) -> Vec<DockItem> {
    let mut items = vec![
        DockItem::new("Finder", A::FileManager, Icon::Folder, false),
        DockItem::new("Launchpad", A::Panel(Panel::Launch), Icon::ViewGrid, false),
    ];
    for &app in apps {
        items.push(app_item(app, app, A::Open(app.into())));
    }
    items.push(DockItem::new(
        "Trash",
        A::Open(shell::RECYCLE_BIN.into()),
        Icon::Trash,
        false,
    ));
    items
}

#[test]
fn dock_app_expands_and_closes_from_its_center_over_200_ms() {
    let mut row = DockRow::default();
    let start = Instant::now();
    row.update(dock_items(&[]), 2, start, |_| true);
    let (base, narrow) = row.cells(45., 8.);
    assert!(!row.moving());
    let trash_id = row.slots[2].id;
    let mut widths = Vec::new();
    for ms in (0..=400).step_by(8) {
        let entering = ms < 200;
        let items = if entering {
            dock_items(&["Music.exe"])
        } else {
            dock_items(&[])
        };
        let map = row.update(items, 2, start + Duration::from_millis(ms), |_| true);
        if ms == 0 {
            let map = map.unwrap();
            assert_eq!(map.items, [Some(0), Some(1), Some(3)]);
            assert_eq!(map.cells, [Some(0), Some(1), Some(2), None, Some(3)]);
        }
        let (cells, width) = row.cells(45., 8.);
        assert_eq!(row.slots.last().unwrap().id, trash_id);
        assert!((cells[0].center - base[0].center).abs() < 0.001);
        assert!((width - cells.last().unwrap().center - (narrow - base[3].center)).abs() < 0.001);
        if ms < 400 {
            let center = cells[3].center - width * 0.5;
            let target = base[3].center - narrow * 0.5 - 26.5;
            assert!((center - target).abs() < 0.001);
            assert_eq!(row.slots[2].index.is_some(), entering);
            assert!(row.moving());
        }
        widths.push(width);
    }
    assert_eq!(widths[0], narrow);
    assert!((widths[25] - narrow - 53.).abs() < 0.001);
    assert!(widths[..=25].windows(2).all(|p| p[1] > p[0]));
    assert!(widths[25..].windows(2).all(|p| p[1] < p[0]));
    assert_eq!(widths[50], narrow);
    assert_eq!(row.slots.len(), 3);
    assert!(!row.moving());
}

#[test]
fn dock_reverses_removal_and_freezes_while_context_menu_is_open() {
    let mut row = DockRow::default();
    let now = Instant::now();
    let t = |ms| now + Duration::from_millis(ms);
    row.update(dock_items(&["A.exe", "B.exe"]), 2, now, |_| true);
    let id = row.slots[2].id;
    let map = row
        .update(dock_items(&["B.exe"]), 2, now, |_| true)
        .unwrap();
    assert_eq!(map.items[2], None);
    assert_eq!(map.items[3], Some(2));
    row.update(dock_items(&["B.exe"]), 2, t(64), |_| true);
    let mid = row.slots[2].fraction;
    assert!(mid > 0. && mid < 1.);
    row.hold(t(64));
    assert!(!row.moving());
    row.update(dock_items(&["a.EXE", "B.exe"]), 2, t(1264), |_| true);
    assert_eq!(row.slots[2].fraction, mid);
    assert_eq!(row.slots[2].id, id);
    row.update(dock_items(&["A.exe", "B.exe"]), 2, t(1280), |_| true);
    assert!(row.slots[2].fraction > mid);
    row.update(dock_items(&["A.exe", "B.exe"]), 2, t(1500), |_| true);
    assert_eq!(row.slots.len(), 5);
    assert_eq!(row.slots[2].fraction, 1.);
    assert!(!row.moving());
}

#[test]
fn dock_waits_briefly_for_real_art_and_never_loses_a_slow_icon() {
    let mut row = DockRow::default();
    let now = Instant::now();
    let t = |ms| now + Duration::from_millis(ms);
    row.update(dock_items(&[]), 2, now, |_| true);
    let apps = || dock_items(&["cached.exe", "slow.exe"]);
    row.update(apps(), 2, now, |_| false);
    row.update(apps(), 2, t(32), |p| p == "cached.exe");
    row.update(apps(), 2, t(64), |_| false);
    assert!(row.slots[2].fraction > 0.);
    assert_eq!(row.slots[3].fraction, 0.);
    row.update(apps(), 2, t(80), |_| false);
    row.update(apps(), 2, t(144), |_| false);
    assert!(row.slots[3].fraction > 0.);
    row.update(apps(), 2, t(280), |_| false);
    assert!(row.slots.iter().all(|s| s.fraction == 1.));
}

#[test]
#[ignore = "build the dock_presence_check example with --profile dist to run this desktop test"]
fn live_dock_presence_tracks_tray_window() {
    use std::os::windows::process::CommandExt;
    let sample = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join(r"target\dist\examples\dock_presence_check.exe");
    let mut row = DockRow::default();
    let start = Instant::now();
    row.update(dock_items(&[]), 2, start, |_| true);
    let mut width = row.cells(45., 8.).1;
    let base = width;
    let mut window = std::process::Command::new(sample)
        .arg("--background-cycle")
        .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
        .spawn()
        .unwrap();
    let mut path = None;
    let mut last_check = None;
    let mut changes = Vec::new();
    loop {
        let done = window.try_wait().unwrap();
        let now = Instant::now();
        assert!(now.duration_since(start) < Duration::from_secs(18));
        if done.is_some()
            || last_check.is_none_or(|at| now.duration_since(at) >= Duration::from_millis(125))
        {
            let current = shell::tasks()
                .into_iter()
                .find(|task| task.pid == window.id())
                .map(|task| task.path);
            if path.is_some() != current.is_some() {
                changes.push((current.is_some(), 0));
            }
            path = current;
            last_check = Some(now);
        }
        let items = match path.as_deref() {
            Some(p) => dock_items(&[p]),
            None => dock_items(&[]),
        };
        row.update(items, 2, now, |_| true);
        let next = row.cells(45., 8.).1;
        assert!(row.slots.len() <= 4);
        if let Some((entering, samples)) = changes.last_mut() {
            assert!(if *entering {
                next >= width
            } else {
                next <= width
            });
            if next > base && next < base + 53. {
                *samples += 1;
            }
        }
        width = next;
        if let Some(status) = done
            && !row.moving()
        {
            assert!(status.success());
            break;
        }
        std::thread::sleep(Duration::from_millis(12));
    }
    println!("Window visibility and intermediate width samples: {changes:?}");
    assert_eq!(
        changes.iter().map(|c| c.0).collect::<Vec<_>>(),
        [true, false, true, false]
    );
    assert!(changes.iter().all(|c| c.1 > 1));
    assert_eq!(width, base);
    assert_eq!(row.slots.len(), 3);
}

fn app_item(title: &str, path: &str, action: A) -> DockItem {
    DockItem {
        title: title.into(),
        action,
        icon: Icon::FtApp,
        path: Some(path.into()),
        status: Default::default(),
    }
}

#[test]
fn dock_capacity_tracks_screen_width_without_shrinking_presets_on_wide_screens() {
    let (narrow_size, narrow_capacity) = dock_capacity(300.0, 64, 8.0);
    let (_, wide_capacity) = dock_capacity(1280.0, 64, 8.0);

    assert_eq!(narrow_size, 51.0);
    assert_eq!(narrow_capacity, 4);
    assert_eq!(wide_capacity, 16);

    for requested in [36, 45, 56, 64] {
        let (size, _) = dock_capacity(1280.0, requested, 8.0);
        assert_eq!(size, requested as f32);
    }
}

#[test]
fn crowded_dock_more_preserves_hidden_order_and_keeps_every_action_reachable() {
    let pinned_path = r"C:\Pinned\hidden.exe";
    let running_path = r"C:\Apps\running.exe";
    let folder_path = r"C:\Folders\older stack";
    let last_folder_path = r"C:\Folders\last stack";
    let running = shell::Task {
        handle: 42,
        pid: 7,
        title: "Running app".into(),
        path: running_path.into(),
        app_id: None,
    };
    let mut items = vec![
        DockItem::new("文件管理器", A::FileManager, Icon::Folder, false),
        DockItem::new("启动台", A::Panel(Panel::Launch), Icon::ViewGrid, false),
        app_item(
            "固定应用（保留）",
            r"C:\Pinned\visible.exe",
            A::Open(r"C:\Pinned\visible.exe".into()),
        ),
        app_item("固定应用", pinned_path, A::Open(pinned_path.into())),
        app_item("运行应用", running_path, A::Task(running, false)),
        DockItem::new("系统设置", A::Panel(Panel::Settings), Icon::Settings, true),
        DockItem {
            title: "较早的文件夹".into(),
            action: A::Folder(folder_path.into()),
            icon: Icon::Folder,
            path: Some(folder_path.into()),
            status: Default::default(),
        },
        DockItem {
            title: "最后的文件夹".into(),
            action: A::Folder(last_folder_path.into()),
            icon: Icon::Folder,
            path: Some(last_folder_path.into()),
            status: Default::default(),
        },
        DockItem::new(
            "回收站",
            A::Open(shell::RECYCLE_BIN.into()),
            Icon::Trash,
            false,
        ),
    ];

    let divider = fit_items(&mut items, 3, 6);

    assert_eq!(divider, 3);
    assert_eq!(items.len(), 6);
    assert!(matches!(&items[0].action, A::FileManager));
    assert!(matches!(&items[1].action, A::Panel(Panel::Launch)));
    assert!(matches!(
        &items[2].action,
        A::Open(path) if path.as_str() == r"C:\Pinned\visible.exe"
    ));
    assert!(matches!(
        &items[4].action,
        A::Folder(path) if path.as_str() == last_folder_path
    ));
    assert!(matches!(
        &items[5].action,
        A::Open(path) if path.as_str() == shell::RECYCLE_BIN
    ));

    let A::DockMore(hidden) = &items[3].action else {
        panic!("expected the overflow item at the divider");
    };
    assert_eq!(
        hidden
            .iter()
            .map(|(title, _)| title.as_str())
            .collect::<Vec<_>>(),
        vec!["固定应用", "运行应用", "系统设置", "较早的文件夹"]
    );
    assert!(matches!(
        &hidden[0].1,
        A::DockApp(index, path) if *index == 3 && path.as_str() == pinned_path
    ));
    assert!(matches!(
        &hidden[1].1,
        A::DockApp(index, path) if *index == 3 && path.as_str() == running_path
    ));
    assert!(matches!(&hidden[2].1, A::Panel(Panel::Settings)));
    assert!(matches!(
        &hidden[3].1,
        A::Folder(path) if path.as_str() == folder_path
    ));
}
