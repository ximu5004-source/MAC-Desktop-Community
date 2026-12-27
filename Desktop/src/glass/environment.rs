//! The shell owns live backgrounds. Only the thin refracted band may borrow
//! a known, stationary wallpaper. It never reads a screen or another window.
use super::*;
use crate::display::Screen;
use std::collections::HashSet;
use windows::Win32::{Foundation::POINT, Graphics::Gdi::ClientToScreen};

thread_local! {
    static CHANGED: Cell<bool> = const { Cell::new(false) };
}

pub(crate) fn wallpaper_changed() {
    CHANGED.set(true);
}

pub(crate) fn take_wallpaper_change() -> bool {
    CHANGED.take()
}

pub(crate) fn wallpaper_player(name: &str) -> bool {
    [
        "wallpaper32.exe",
        "wallpaper64.exe",
        "wallpaper_engine.exe",
        "lively.exe",
        "lively.core.exe",
        "livelywpf.exe",
        "lively.ui.winui.exe",
        "lively.player.mpv.exe",
        "lively.player.cefsharp.exe",
    ]
    .iter()
    .any(|player| name.eq_ignore_ascii_case(player))
}

type Area = [i32; 4];

#[derive(Default)]
struct Maps {
    images: Vec<Picture>,
    monitors: HashMap<Area, usize>,
}

impl Maps {
    fn read() -> Self {
        let mut maps = Self::default();
        let mut loaded = HashMap::new();
        for (area, path) in settings_data::static_backgrounds().unwrap_or_default() {
            // Avoid network reads and bound the resident set for large
            // multi-monitor setups. Identical wallpapers share one atlas tile.
            if path.starts_with(r"\\") {
                continue;
            }
            let key = path.to_lowercase();
            let index = if let Some(&index) = loaded.get(&key) {
                index
            } else {
                if maps.images.len() >= 4 {
                    continue;
                }
                let Some(picture) = art::read_wallpaper(&path) else {
                    continue;
                };
                let Some(image) = paper::reflection(&picture) else {
                    continue;
                };
                let index = maps.images.len();
                loaded.insert(key, index);
                maps.images.push(image);
                index
            };
            maps.monitors.insert(area, index);
        }
        maps
    }

    fn for_screen(&self, screen: Screen) -> Option<&Picture> {
        let area = [screen.left, screen.top, screen.width, screen.height];
        self.images.get(*self.monitors.get(&area)?)
    }
}

#[derive(Default)]
pub(crate) struct Environment {
    maps: Maps,
    moving: Option<bool>,
    occupied: Option<HashSet<isize>>,
    loading: bool,
    dirty: bool,
}

impl Environment {
    pub(crate) fn coverage(
        &mut self,
        next: HashSet<isize>,
        custom: bool,
        overlay: Option<isize>,
        cx: &mut Context<Desktop>,
    ) {
        if !custom && (self.moving != Some(false) || self.maps.images.is_empty()) {
            self.occupied = Some(next);
            return;
        }
        if let Some(prior) = &self.occupied {
            if *prior == next {
                return;
            }
            for &handle in prior.symmetric_difference(&next) {
                cx.emit(Redraw::Dock(Some(handle)));
                if overlay == Some(handle) {
                    cx.emit(Redraw::Overlay);
                }
            }
        } else {
            cx.emit(Redraw::Dock(None));
        }
        self.occupied = Some(next);
    }

    fn source<'a>(&'a self, screen: Screen, custom: Option<&'a Picture>) -> Option<&'a Picture> {
        if self.occupied.as_ref()?.contains(&screen.handle) {
            return None;
        }
        custom.or_else(|| {
            if self.moving != Some(false) {
                return None;
            }
            self.maps.for_screen(screen)
        })
    }
}

fn monitor_bounds(screen: Screen, client: POINT, scale: f32) -> Bounds<Pixels> {
    Bounds::new(
        point(
            px((screen.left - client.x) as f32 / scale),
            px((screen.top - client.y) as f32 / scale),
        ),
        size(
            px(screen.width as f32 / scale),
            px(screen.height as f32 / scale),
        ),
    )
}

impl Desktop {
    pub(crate) fn glass_wallpaper_mode(&mut self, moving: bool, cx: &mut Context<Self>) {
        let state = &mut self.wallpaper_load.glass;
        if state.moving.replace(moving) == Some(moving) {
            return;
        }
        if !moving {
            self.reload_glass_environment(cx);
        } else if !state.maps.images.is_empty() {
            for image in std::mem::take(&mut state.maps).images {
                cx.drop_image(image, None);
            }
            if !self.wallpaper_load.custom {
                cx.emit(Redraw::Dock(None));
                if self.status_open() {
                    cx.emit(Redraw::Overlay);
                }
            }
        }
    }

    pub(crate) fn reload_glass_environment(&mut self, cx: &mut Context<Self>) {
        let state = &mut self.wallpaper_load.glass;
        if state.moving != Some(false) {
            return;
        }
        if state.loading {
            state.dirty = true;
            return;
        }
        state.loading = true;
        let read = cx.background_spawn(async { Maps::read() });
        cx.spawn(async move |weak, cx| {
            let maps = read.await;
            let _ = weak.update(cx, |d, cx| {
                let state = &mut d.wallpaper_load.glass;
                state.loading = false;
                if std::mem::take(&mut state.dirty) || state.moving != Some(false) {
                    d.reload_glass_environment(cx);
                    return;
                }
                let old = std::mem::replace(&mut state.maps, maps);
                for image in old.images {
                    cx.drop_image(image, None);
                }
                if !d.wallpaper_load.custom {
                    cx.emit(Redraw::Dock(None));
                    if d.status_open() {
                        cx.emit(Redraw::Overlay);
                    }
                }
            });
        })
        .detach();
    }

    pub(crate) fn project_glass(&self, w: &Window, screen: Screen) {
        if forced_solid() || native::board_covered(screen.handle) {
            return;
        }
        let custom = self.wallpaper_load.custom.then_some(&self.wallpaper);
        let Some(image) = self.wallpaper_load.glass.source(screen, custom) else {
            return;
        };
        if image.size(0).width.0 < 32 || image.size(0).height.0 < 32 {
            return;
        }
        // The Dock is bottom-aligned and popovers may have a compact client
        // area. Neither is at (0, 0) in monitor coordinates, even on primary.
        let Some(hwnd) = shell::hwnd(w) else { return };
        let mut origin = POINT::default();
        if !unsafe { ClientToScreen(hwnd, &mut origin) }.as_bool() {
            return;
        }
        let area = monitor_bounds(screen, origin, w.scale_factor());
        let (_, crop) = cover_rect(area, image);
        SURFACES.with_borrow_mut(|map| {
            if let Some(s) = map.get_mut(&(hwnd.0 as isize)) {
                s.projected = Some((image.clone(), crop));
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::{Environment, POINT, Screen, monitor_bounds, wallpaper_player};
    use crate::art;
    use gpui::{point, px, size};

    fn secondary() -> Screen {
        Screen {
            handle: 7,
            device: [0; 32],
            primary: false,
            dpi: 144,
            left: -3840,
            top: -180,
            width: 3840,
            height: 2160,
        }
    }

    #[test]
    #[ignore = "read-only check on a PC with local static Fill wallpapers"]
    fn live_static_monitor_mapping() {
        let screens = crate::display::screens();
        assert!(!screens.is_empty());
        let maps = super::Maps::read();
        let matched = screens
            .iter()
            .filter(|&&s| maps.for_screen(s).is_some())
            .count();
        println!(
            "monitors={} matches={matched} shared_images={}",
            screens.len(),
            maps.images.len()
        );
        assert_eq!(screens.len(), matched);
        for screen in screens {
            let extent = maps.for_screen(screen).unwrap().size(0);
            assert!(extent.width.0.max(extent.height.0) <= 1440);
        }
    }

    #[test]
    fn secondary_crop_is_relative_to_the_window_and_uses_its_dpi() {
        let s = secondary();
        let overlay = monitor_bounds(s, POINT { x: -660, y: -132 }, s.scale());
        assert_eq!(overlay.origin, point(px(-2120.), px(-32.)));
        assert_eq!(overlay.size, size(px(2560.), px(1440.)));
        let dock = monitor_bounds(s, POINT { x: -3840, y: 1650 }, s.scale());
        assert_eq!(dock.origin, point(px(0.), px(-1220.)));
        assert_eq!(dock.size, overlay.size);
    }

    #[test]
    fn unknown_covered_and_moving_backgrounds_cannot_leak_static_pixels() {
        let mut state = Environment::default();
        let image = || art::from_rgba(image::RgbaImage::new(36, 36));
        let custom = image();
        let s = secondary();
        state.maps.images.push(image());
        state
            .maps
            .monitors
            .insert([s.left, s.top, s.width, s.height], 0);
        assert!(state.source(s, Some(&custom)).is_none());
        state.occupied = Some([11].into());
        assert!(state.source(s, None).is_none());
        state.moving = Some(false);
        assert_eq!(state.source(s, None), state.maps.images.first());
        let other = Screen { left: 0, ..s };
        assert!(state.source(other, None).is_none());
        state.moving = Some(true);
        assert!(state.source(s, None).is_none());
        // A wallpaper painted by this app is above any system wallpaper.
        assert_eq!(state.source(s, Some(&custom)), Some(&custom));
        state.occupied = Some([s.handle].into());
        assert!(state.source(s, Some(&custom)).is_none());
        state.moving = Some(false);
        assert!(state.source(s, None).is_none());
    }

    #[test]
    fn recognizes_live_wallpaper_hosts_without_matching_editors() {
        for name in [
            "WallPaper32.EXE",
            "wallpaper64.exe",
            "Lively.Core.exe",
            "Lively.exe",
        ] {
            assert!(wallpaper_player(name));
        }
        for name in [
            "wallpaper.jpg",
            "wallpaper-editor.exe",
            "LivelyNotes.exe",
            "explorer.exe",
        ] {
            assert!(!wallpaper_player(name));
        }
    }
}
