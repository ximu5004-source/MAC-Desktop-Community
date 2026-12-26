use std::collections::HashSet;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

struct StaApartment;

impl StaApartment {
    fn initialize() -> Self {
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
            .ok()
            .expect("initialize test thread as a COM STA");
        Self
    }
}

impl Drop for StaApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() }
    }
}

struct Candidate {
    label: String,
    path: String,
    required: bool,
}

fn add_candidate(
    candidates: &mut Vec<Candidate>,
    paths: &mut HashSet<String>,
    label: &str,
    path: &str,
    required: bool,
) -> bool {
    let path = path.trim();
    if path.is_empty() {
        return false;
    }

    let key = path.to_lowercase();
    if !paths.insert(key) {
        return false;
    }

    let display_label = crate::shell::label(path);
    let label = if label.trim().is_empty() {
        if display_label == path {
            "Unnamed item".to_owned()
        } else {
            display_label
        }
    } else {
        label.trim().to_owned()
    };
    candidates.push(Candidate {
        label,
        path: path.to_owned(),
        required,
    });
    true
}

fn assert_picture_has_visible_alpha(label: &str, picture: &crate::art::Picture) {
    let size = picture.size(0);
    let width = size.width.0 as usize;
    let height = size.height.0 as usize;
    let pixels = picture
        .as_bytes(0)
        .unwrap_or_else(|| panic!("{label} icon has no pixel buffer"));
    let pixel_count = width
        .checked_mul(height)
        .expect("icon dimensions fit in memory");

    assert!(width > 0 && height > 0, "{label} icon has empty dimensions");
    assert_eq!(
        pixels.len(),
        pixel_count * 4,
        "{label} icon pixel buffer does not match its dimensions"
    );

    let visible_pixels = pixels
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|pixel| pixel[3] != 0)
        .count();
    let minimum_visible = pixel_count.div_ceil(1_000).max(2);
    assert!(
        visible_pixels >= minimum_visible,
        "{label} icon is fully transparent or nearly blank"
    );
}

#[test]
#[ignore = "reads the current Windows app, Dock, favorites, and tray icon inventory"]
fn real_windows_icon_inventory() {
    let _sta = StaApartment::initialize();
    let original = crate::legacy::read();
    let (layout, _) = super::load_layout(&original);
    let imported_icons = &original.icons;
    let mut candidates = Vec::new();
    let mut paths = HashSet::new();

    for (label, path) in [
        ("Finder", r"shell:AppsFolder\Microsoft.Windows.Explorer"),
        (
            "Settings",
            r"shell:AppsFolder\Windows.ImmersiveControlPanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
        ),
    ] {
        add_candidate(&mut candidates, &mut paths, label, path, true);
    }

    let mut dock_pins = 0;
    for path in &layout.pinned {
        dock_pins += usize::from(add_candidate(&mut candidates, &mut paths, "", path, false));
    }

    let mut launch_favorites = 0;
    for path in &layout.favorites {
        if let Some(folder) = layout.launch_folders.get(path) {
            for child in &folder.items {
                launch_favorites +=
                    usize::from(add_candidate(&mut candidates, &mut paths, "", child, false));
            }
        } else {
            launch_favorites +=
                usize::from(add_candidate(&mut candidates, &mut paths, "", path, false));
        }
    }

    let tray_items = crate::tray::list();
    let mut tray_icons = 0;
    let mut unknown = 0;
    let mut symbols = 0;
    for item in tray_items {
        if item.path.is_empty() {
            if item.bluetooth() {
                symbols += 1;
                continue;
            }
            unknown += 1;
            continue;
        }
        tray_icons += usize::from(add_candidate(
            &mut candidates,
            &mut paths,
            &item.name,
            &format!("plain:{}", item.path),
            false,
        ));
    }

    println!("Native tray symbols: {symbols}, unresolved tray entries: {unknown}");
    let installed_apps = crate::shell::applications().entries;
    let mut installed_app_icons = 0;
    for app in installed_apps {
        installed_app_icons += usize::from(add_candidate(
            &mut candidates,
            &mut paths,
            &app.name,
            &app.path,
            false,
        ));
    }

    let mut loaded = 0;
    let mut missing = Vec::new();
    for (index, candidate) in candidates.iter().enumerate() {
        let link_path = candidate
            .path
            .strip_prefix("plain:")
            .unwrap_or(&candidate.path);
        let target = crate::art::icon_target(&candidate.path);
        match crate::art::load_icon(&candidate.path, target.as_deref(), imported_icons) {
            Some(picture) => {
                assert_picture_has_visible_alpha(&candidate.label, &picture);
                loaded += 1;
            }
            None if candidate.required => {
                panic!("bundled {} icon could not be loaded", candidate.label);
            }
            None if std::path::Path::new(link_path).exists()
                || crate::shell::special_name(link_path).is_some() =>
            {
                panic!("No icon for available app {}", candidate.label)
            }
            None => {
                let source = if index < 2 + dock_pins {
                    "pin"
                } else if index < 2 + dock_pins + launch_favorites {
                    "favorite"
                } else if index < 2 + dock_pins + launch_favorites + tray_icons {
                    "tray"
                } else {
                    "catalog"
                };
                let kind = if link_path.starts_with("shell:AppsFolder") {
                    "packaged"
                } else if link_path.to_ascii_lowercase().ends_with(".lnk") {
                    "shortcut"
                } else if link_path.to_ascii_lowercase().ends_with(".exe") {
                    "executable"
                } else {
                    "other"
                };
                let names = candidates
                    .iter()
                    .filter(|other| {
                        other.path != candidate.path
                            && other.label.eq_ignore_ascii_case(&candidate.label)
                    })
                    .count();
                println!(
                    "unavailable_icon source={source} type={kind} same_name_alternates={names}"
                );
                missing.push(candidate.label.as_str());
            }
        }
    }

    println!(
        "Windows icon inventory: checked={}, pictures={}, missing={}, Dock pins={}, launch favorites={}, tray icons={}, installed apps={}",
        candidates.len(),
        loaded,
        missing.len(),
        dock_pins,
        launch_favorites,
        tray_icons,
        installed_app_icons
    );
}

#[test]
#[ignore = "times live Windows icon queues and validates all installed app pictures"]
fn real_launchpad_workers() {
    use std::time::{Duration, Instant};
    let _sta = StaApartment::initialize();
    let source = crate::legacy::read();
    let (layout, _) = super::load_layout(&source);
    let ids = crate::launch::favorite_ids(&layout);
    let scan = Instant::now();
    let sources = crate::shell::applications();
    let enumerated = scan.elapsed();
    let (apps, links) = crate::launch::installed(sources.entries);
    let filtered = scan.elapsed();
    let games = crate::launch::store_games(&apps);
    let organized = scan.elapsed();
    let mut lookups = 0;
    let names = crate::launch::app_names(&apps, sources.aliases, &ids, |p| {
        lookups += 1;
        crate::shell::special_name(p)
    });
    let finished = scan.elapsed();
    eprintln!(
        "launchpad catalog apps={} games={} favorites={} lookups={lookups} discover={enumerated:?} filter={:?} store_games={:?} names={:?} total={finished:?}",
        apps.len(),
        games.len(),
        ids.len(),
        filtered - enumerated,
        organized - filtered,
        finished - organized
    );
    for p in &ids {
        if let Some(expected) = crate::shell::special_name(p) {
            assert!(
                names.get(&p.to_lowercase()) == Some(&expected),
                "favorite display name changed"
            );
        }
    }
    assert!(!apps.is_empty());
    for app in &apps {
        if app.path.to_ascii_lowercase().ends_with(".lnk") {
            assert!(links.contains_key(&app.path), "missing shortcut target");
        }
    }
    let (queue, output) = crate::art::Queue::start(source.icons);
    let start = Instant::now();
    let n = apps.len().min(40);
    let mut first = apps
        .iter()
        .take(n)
        .map(|e| e.path.clone())
        .collect::<HashSet<_>>();
    let mut seen = HashSet::new();
    let mut ready = None;
    let mut narrow = Vec::new();
    for entry in &apps {
        queue.send(entry.path.clone()).unwrap();
    }
    drop(queue);
    for _ in 0..apps.len() {
        let (path, image, target) = output
            .recv_timeout(Duration::from_secs(12))
            .expect("image queue stalled");
        let image = image.expect("missing icon");
        assert_picture_has_visible_alpha("Launchpad worker", &image);
        let width = image.size(0).width.0 as usize;
        let height = image.size(0).height.0 as usize;
        let mut bounds = [width, height, 0, 0];
        for (p, pixel) in image
            .as_bytes(0)
            .unwrap()
            .as_chunks::<4>()
            .0
            .iter()
            .enumerate()
        {
            if pixel[3] >= 128 {
                let (x, y) = (p % width, p / width);
                bounds[0] = bounds[0].min(x);
                bounds[1] = bounds[1].min(y);
                bounds[2] = bounds[2].max(x + 1);
                bounds[3] = bounds[3].max(y + 1);
            }
        }
        let [l, t, r, b] = bounds;
        let coverage = r.saturating_sub(l).min(b.saturating_sub(t)) * 100 / width.max(height);
        if coverage < 90 {
            narrow.push((
                width,
                height,
                coverage,
                desktop_kit::application::is_app(&path),
                target.as_ref().map(|t| desktop_kit::application::is_app(t)),
            ));
        }
        if first.remove(&path) && first.is_empty() {
            ready = Some(start.elapsed());
        }
        assert!(seen.insert(path));
    }
    println!(
        "App workers images={} first_{n}_ms={} total_ms={}",
        seen.len(),
        ready.unwrap().as_millis(),
        start.elapsed().as_millis()
    );
    assert!(apps.iter().all(|app| seen.contains(&app.path)));
    assert!(
        narrow.is_empty(),
        "nonuniform application frames: {narrow:?}"
    );
}

#[test]
#[ignore = "reads the current Windows installed applications and their icon artwork"]
fn real_installed_launchpad_artwork() {
    let _sta = StaApartment::initialize();
    let source = crate::legacy::read();
    let (apps, _) = crate::launch::installed(crate::shell::applications().entries);
    let mut missing = 0;
    let mut ids = HashSet::new();
    assert!(!apps.is_empty());
    let start = std::time::Instant::now();
    for app in &apps {
        assert!(
            ids.insert(app.path.to_lowercase()),
            "duplicate Launchpad path"
        );
        let target = crate::art::icon_target(&app.path);
        if let Some(art) = crate::art::load_icon(&app.path, target.as_deref(), &source.icons) {
            assert_picture_has_visible_alpha("Launchpad", &art);
        } else {
            missing += 1;
        }
    }
    println!(
        "Launchpad installed={} available={} missing={} elapsed_ms={}",
        apps.len(),
        apps.len() - missing,
        missing,
        start.elapsed().as_millis()
    );
    assert_eq!(missing, 0);
}
