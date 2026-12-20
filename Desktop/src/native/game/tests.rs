use super::{covers_display, identified};
use windows::Win32::Foundation::RECT;

fn rect(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

#[test]
fn covers_display_observes_scaled_edge_limits_on_negative_coordinates() {
    let screen = rect(-1920, -200, 0, 880);
    assert!(covers_display(rect(-1911, -198, -9, 871), screen, 1.1));
    assert!(!covers_display(rect(-1910, -198, -9, 871), screen, 1.1));
    assert!(!covers_display(rect(-1911, -197, -9, 871), screen, 1.1));
    assert!(!covers_display(rect(-1911, -198, -10, 871), screen, 1.1));
    assert!(!covers_display(rect(-1911, -198, -9, 870), screen, 1.1));
}

#[test]
fn identified_matches_game_window_classes_case_insensitively() {
    for class in ["uNiTyWndClass", "uNrEaLWindow", "gOdOt", "vAlVe001"] {
        assert!(identified(class, "C:/Apps/example.exe", false, false));
    }
}

#[test]
fn identified_matches_game_directories_with_either_slash_style() {
    for path in [
        r"C:\Steam\steamapps\common\Example\game.exe",
        "c:/library/ePiC GaMeS/Example/game.exe",
        r"D:\XboxGames\Example\game.exe",
    ] {
        assert!(identified("OtherWindow", path, false, false));
    }
}

#[test]
fn game_mode_and_manual_mark_force_identification() {
    assert!(identified("Browser", "C:/Apps/browser.exe", true, false));
    assert!(identified("Browser", "C:/Apps/browser.exe", false, true));
}

#[test]
fn unidentified_apps_and_similar_directory_names_do_not_match() {
    assert!(!identified(
        "Chrome_WidgetWin_1",
        "C:/Program Files/Browser/browser.exe",
        false,
        false
    ));
    for path in [
        r"C:\Games\Steamworks\game.exe",
        r"C:\Games\Epic Games Backup\game.exe",
        r"C:\Games\XboxGames-old\game.exe",
    ] {
        assert!(!identified("OtherWindow", path, false, false));
    }
}
