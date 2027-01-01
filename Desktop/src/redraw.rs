//! Frequent signals affect just a few native windows. A model-level notify
//! would invalidate every window displaying any part of Desktop, including
//! each full-resolution board. Structural changes still use that path.
use super::{Context, Desktop, EventEmitter, Panel, Window};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Redraw {
    Board(isize),
    Menu,
    Island,
    IslandVisibility,
    Chrome(isize),
    Strip(isize),
    Dock(Option<isize>),
    Overlay,
    Settings,
}

impl EventEmitter<Redraw> for Desktop {}

impl Desktop {
    pub(crate) fn observe_redraw(window: &mut Window, cx: &mut Context<Self>) {
        // Bind to this HWND even when a different surface rendered Desktop last.
        window
            .subscribe(&cx.entity(), cx, |d, change: &Redraw, w, cx| {
                if d.read(cx).draws_here(*change) {
                    w.refresh();
                }
            })
            .detach();
    }

    fn draws_here(&self, change: Redraw) -> bool {
        match change {
            Redraw::Settings => false,
            Redraw::Overlay => {
                self.preview
                    || self.panel != Panel::Home
                    || self.menu.is_some()
                    || self.status.is_some()
            }
            Redraw::Board(_)
            | Redraw::Menu
            | Redraw::Island
            | Redraw::IslandVisibility
            | Redraw::Chrome(_)
            | Redraw::Strip(_) => self.preview_wallpaper && !self.launch_covers_desktop(),
            Redraw::Dock(_) => self.preview_wallpaper,
        }
    }

    pub(crate) fn refresh_board(&self, cx: &mut Context<Self>) {
        let host =
            crate::display::desktop_monitor(&self.monitors, self.layout.desktop_display.as_deref());
        cx.emit(Redraw::Board(host.map_or(0, |screen| screen.handle)));
    }

    pub(crate) fn refresh_feedback(&self, cx: &mut Context<Self>) {
        cx.emit(Redraw::Overlay);
        cx.emit(Redraw::Settings);
    }

    pub(crate) fn refresh_media(&self, cx: &mut Context<Self>) {
        cx.emit(Redraw::Island);
        if matches!(self.panel, Panel::Island | Panel::Quick) {
            cx.emit(Redraw::Overlay);
        }
    }

    pub(crate) fn refresh_device_views(&self, cx: &mut Context<Self>) {
        cx.emit(Redraw::Settings);
        if matches!(
            self.panel,
            Panel::Quick | Panel::Audio | Panel::Bluetooth | Panel::Network
        ) {
            cx.emit(Redraw::Overlay);
        }
    }
}
