//! Desktop Quick Look. The board gets keyboard focus only after selecting a
//! file. Space is handled on this view and its preview, never by a global hook.
use super::*;
use data::{Content, Preview};
use windows::Win32::UI::{
    Input::KeyboardAndMouse::{GetFocus, SetFocus},
    WindowsAndMessaging::{GetForegroundWindow, SetForegroundWindow},
};
mod data;
mod lens;
mod sheet;

fn plain_space(e: &KeyDownEvent) -> bool {
    !e.is_held
        && e.keystroke.modifiers == Modifiers::default()
        && matches!(e.keystroke.key.as_str(), "space" | " ")
}

fn candidates(list: &[Entry], selected: &HashSet<String>, first: Option<&str>) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut seen = HashSet::new();
    let mut add = |item: &str| {
        if !shell::is_recycle_bin(item)
            && Path::new(item).is_absolute()
            && seen.insert(item.to_owned())
        {
            files.push(PathBuf::from(item));
        }
    };
    if let Some(path) = first {
        add(path);
    }
    if first.is_none_or(|p| selected.contains(p)) {
        for item in list {
            if selected.contains(&item.path) {
                add(&item.path);
            }
        }
        let mut rest: Vec<_> = selected.iter().collect();
        rest.sort();
        for path in rest {
            add(path);
        }
    }
    files
}

impl Desktop {
    pub(crate) fn focus_selected_files(&self, w: &mut Window, cx: &mut Context<Self>) {
        if self.selection.selected.is_empty()
            || self.preview
            || self.panel != Panel::Home
            || self.menu.is_some()
            || cx.has_active_drag()
        {
            return;
        }
        if let Some(h) = shell::hwnd(w)
            && native::is_board(h)
        {
            // WM_WINDOWPOSCHANGING keeps this surface below ordinary windows.
            // Unlike a background click, a deliberate file selection needs keys.
            unsafe {
                if GetForegroundWindow() != h {
                    let _ = SetForegroundWindow(h);
                }
                if GetFocus() != h {
                    let _ = SetFocus(Some(h));
                }
            }
            w.focus(&self.file_keys, cx);
        }
    }

    pub(crate) fn file_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        if self.panel != Panel::Home
            || self.menu.is_some()
            || self.status_open()
            || self.dragging.is_some()
            || cx.has_active_drag()
            || self.layout.experience.hide_desktop_items
            || self.selection.selected.is_empty()
            || !self.file_keys.is_focused(w)
            || self.preview
            || shell::hwnd(w).is_none_or(|h| !native::is_board(h) || unsafe { GetFocus() } != h)
        {
            return;
        }
        if plain_space(e) {
            self.quick_look(self.selection.last_selected(), cx);
            cx.stop_propagation();
        } else if e.keystroke.key == "escape" && e.keystroke.modifiers == Modifiers::default() {
            self.selection.selected.clear();
            self.refresh_board(cx);
            cx.stop_propagation();
        }
    }

    pub(crate) fn quick_look(&self, first: Option<&str>, cx: &mut Context<Self>) {
        let files = candidates(&self.files.items, &self.selection.selected, first);
        if files.is_empty() {
            return;
        }
        let owner = cx.weak_entity();
        let target = native::cursor_screen(&self.monitors).map(|s| s.id());
        cx.defer(move |cx| {
            if let Some(handle) = viewer(cx) {
                let _ = handle.update(cx, |this, w, cx| {
                    this.dismiss_sheet(cx);
                    this.files = files;
                    this.owner = owner;
                    this.index = 0;
                    this.page = 0;
                    this.pages = 1;
                    this.load(cx);
                    w.activate_window();
                });
                return;
            }
            let visible = cx
                .displays()
                .into_iter()
                .find(|d| Some(d.id()) == target)
                .or_else(|| cx.primary_display())
                .map(|d| d.visible_bounds().size)
                .unwrap_or(size(px(1200.), px(800.)));
            let bounds = Bounds::centered(
                target,
                size(
                    (visible.width - px(56.)).clamp(px(420.), px(780.)),
                    (visible.height - px(90.)).clamp(px(300.), px(580.)),
                ),
                cx,
            );
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                display_id: target,
                window_background: WindowBackgroundAppearance::Transparent,
                window_decorations: Some(frame::DECORATIONS),
                titlebar: Some(TitlebarOptions {
                    title: Some("快速查看".into()),
                    appears_transparent: true,
                    ..Default::default()
                }),
                window_min_size: Some(size(px(420.), px(300.))),
                is_resizable: true,
                is_movable: true,
                is_minimizable: true,
                focus: true,
                ..Default::default()
            };
            let result = cx.open_window(options, move |w, cx| {
                w.set_window_title("快速查看");
                let raw = shell::hwnd(w).map_or(0, |h| h.0 as isize);
                cx.new(|cx| {
                    let focus = cx.focus_handle();
                    w.focus(&focus, cx);
                    let mut this = Viewer {
                        files,
                        owner,
                        index: 0,
                        page: 0,
                        epoch: 0,
                        focus,
                        busy: false,
                        lens: lens::Lens::default(),
                        sheet: None,
                        sheet_epoch: 0,
                        pages: 1,
                        preview: None,
                        corners: Default::default(),
                    };
                    cx.on_release(move |v: &mut Viewer, cx| {
                        v.dismiss_sheet(cx);
                        v.discard(cx);
                        glass::clear(raw);
                    })
                    .detach();
                    this.load(cx);
                    this
                })
            });
            match result {
                Ok(h) => {
                    let _ = h.update(cx, |_, w, _| w.activate_window());
                }
                Err(error) => {
                    diagnostics::error("window.quick_look", "open_failed");
                    native::error(&format!("无法打开快速查看\n{error}"));
                }
            }
        });
    }
}

pub(crate) fn viewer(cx: &App) -> Option<WindowHandle<Viewer>> {
    cx.windows()
        .into_iter()
        .find_map(|w| w.downcast::<Viewer>())
}

pub(crate) struct Viewer {
    files: Vec<PathBuf>,
    owner: WeakEntity<Desktop>,
    index: usize,
    page: u32,
    epoch: u64,
    focus: FocusHandle,
    busy: bool,
    lens: lens::Lens,
    sheet: Option<sheet::Sheet>,
    sheet_epoch: u64,
    pages: u32,
    preview: Option<Preview>,
    corners: frame::WindowCorners,
}

impl Viewer {
    fn discard(&mut self, cx: &mut App) {
        if let Some(Preview {
            content: Content::Image(image),
            ..
        }) = self.preview.take()
        {
            cx.drop_image(image, None);
        }
    }

    fn load(&mut self, cx: &mut Context<Self>) {
        self.lens = lens::Lens::default();
        self.epoch = self.epoch.wrapping_add(1);
        self.discard(cx);
        cx.notify();
        if self.busy {
            return;
        }
        self.start_read(cx);
    }

    // At most one decode per window. When arrows are held, skip every stale
    // request and read only the current item when the running decode finishes.
    fn start_read(&mut self, cx: &mut Context<Self>) {
        self.busy = true;
        let epoch = self.epoch;
        let path = self.files[self.index].clone();
        let page = self.page;
        let read = cx.background_spawn(async move { data::load(&path, page) });
        cx.spawn(async move |weak, cx| {
            let loaded = read.await;
            let _ = weak.update(cx, |v, cx| {
                v.busy = false;
                if v.epoch != epoch {
                    v.start_read(cx);
                    return;
                }
                v.pages = loaded.pages;
                v.preview = Some(loaded);
                cx.notify();
            });
        })
        .detach();
    }

    fn next(&mut self, forward: bool, cx: &mut Context<Self>) {
        let count = self.files.len();
        if count < 2 {
            return;
        }
        self.index = (self.index + if forward { 1 } else { count - 1 }) % count;
        self.page = 0;
        self.pages = 1;
        self.load(cx);
    }
    fn turn(&mut self, forward: bool, cx: &mut Context<Self>) {
        let page = if forward {
            self.page.saturating_add(1)
        } else {
            self.page.saturating_sub(1)
        };
        if page < self.pages && page != self.page {
            self.page = page;
            self.load(cx);
        }
    }
    fn open(&self, w: &mut Window, cx: &mut Context<Self>) {
        let path = self.files[self.index].to_string_lossy().into_owned();
        let _ = self.owner.update(cx, |_, cx| Desktop::open_path(path, cx));
        w.remove_window();
    }
    fn key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        let key = e.keystroke.key.as_str();
        let mods = e.keystroke.modifiers;
        if mods.control && !mods.alt && !mods.platform && !mods.function {
            match key {
                "enter" if !e.is_held && self.files.len() > 1 => self.toggle_sheet(cx),
                _ if self.sheet.is_some() || self.image().is_none() => return,
                "+" | "=" | "add" => self.zoom(1.25, None, w, cx),
                "-" | "subtract" => self.zoom(0.8, None, w, cx),
                "0" => self.zoom(0., None, w, cx),
                "r" if !e.is_held => self.rotate(!mods.shift, cx),
                _ => return,
            }
            cx.stop_propagation();
            return;
        }
        if self.sheet.is_some() && mods == Modifiers::default() && self.sheet_key(key, w, cx) {
            cx.stop_propagation();
            return;
        }
        if mods != Modifiers::default() {
            return;
        }
        match e.keystroke.key.as_str() {
            "escape" => w.remove_window(),
            "space" | " " if !e.is_held => w.remove_window(),
            "left" | "right" if self.files.len() > 1 => self.next(e.keystroke.key == "right", cx),
            "pageup" | "left" if self.pages > 1 => self.turn(false, cx),
            "pagedown" | "right" if self.pages > 1 => self.turn(true, cx),
            "enter" if !e.is_held => self.open(w, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

#[cfg(test)]
pub(crate) mod tests;
mod view;
#[cfg(test)]
impl Viewer {
    pub(crate) fn transform(&self) -> Option<(f32, [f32; 2], i32, i32)> {
        if self.busy {
            return None;
        }
        let dims = self.image()?.size(0);
        Some((self.lens.scale, self.lens.pan, dims.width.0, dims.height.0))
    }
    pub(crate) fn state(&self) -> (&'static str, usize, u32, u32) {
        if let Some(sheet) = &self.sheet {
            return ("sheet", sheet.picked, 0, 1);
        }
        (
            match self.preview.as_ref().map(|p| &p.content) {
                Some(Content::Text(_)) => "text",
                Some(Content::Image(_)) => "image",
                Some(Content::Folder(_)) => "folder",
                Some(Content::Info(_)) => "info",
                None => "reading",
            },
            self.index,
            self.page,
            self.pages,
        )
    }
}
