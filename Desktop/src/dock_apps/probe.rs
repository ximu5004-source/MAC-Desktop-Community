//! Resolve shortcuts and read a fresh snapshot for a single Dock press. File
//! servers, shell extensions and cross-process queries stay off the UI thread.
use super::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

pub(super) struct Press {
    pub index: usize,
    pub path: String,
    pub click: AppClick,
    pub is_files: bool,
}

pub(super) struct Snapshot {
    pub press: Press,
    pub link: Option<String>,
    pub tasks: Option<Vec<Task>>,
    pub running: bool,
    pub fresh_tray: Option<Vec<crate::tray::Item>>,
}

impl Press {
    pub fn read(self, cached: &str, previous: &[crate::tray::Item]) -> Snapshot {
        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
        let link = shell::link_details(&self.path);
        let target = link.as_ref().map_or(cached, |(path, _)| path.as_str());
        let direct = (self.click == AppClick::Launchpad && Messenger::from_path(target).is_none())
            || (crate::tray::steam_exe(target)
                && self.path.to_ascii_lowercase().ends_with(".lnk")
                && link.as_ref().is_none_or(|(_, args)| *args));
        let tasks = (!direct).then(shell::tasks);
        let running = tasks.as_ref().is_some_and(|tasks| {
            is_app(target)
                && !tasks.iter().any(|t| t.matches(target))
                && crate::inventory::running(target)
        });
        if com {
            unsafe { CoUninitialize() };
        }
        // Explorer can register an icon long before our next periodic scan.
        // Re-read only for a running, hidden app with no cached button.
        let fresh_tray = (running
            && self.click != AppClick::Middle
            && !self.is_files
            && !chrome(target)
            && !steam(target)
            && !shell::is_manager(target)
            && !previous.iter().any(|icon| {
                !icon.ambiguous_for(target) && tray_matches(target, &icon.path, &icon.name)
            }))
        .then(|| crate::tray::for_restore(previous))
        .filter(|icons| {
            icons.iter().any(|item| {
                tray_matches(target, &item.path, &item.name) || item.ambiguous_for(target)
            })
        });
        Snapshot {
            press: self,
            link: link.map(|(target, _)| target),
            tasks,
            running,
            fresh_tray,
        }
    }
}

impl Desktop {
    pub(super) fn probe_app(&mut self, press: Press, w: &mut Window, cx: &mut Context<Self>) {
        // A secondary Dock is hosted by a different window. Complete commands
        // on the desktop, just like forwarded menu actions.
        let Some(handle) = w
            .window_handle()
            .downcast::<Self>()
            .or_else(|| cx.windows().into_iter().find_map(|w| w.downcast::<Self>()))
        else {
            return;
        };
        let start = Instant::now();
        let cached = self.background_for(&press.path).map_or_else(
            || self.dock_target(&press.path).to_owned(),
            |app| app.path.clone(),
        );
        let request = self.window_requests.probe(&cached, start);
        let previous = shell::foreground_handle();
        let tray = self.tray.clone();
        let pending = cx.background_spawn(async move { press.read(&cached, &tray) });
        cx.spawn(async move |_, cx| {
            let snapshot = pending.await;
            let _ = handle.update(cx, |d, w, cx| {
                if !d.window_requests.current(request) {
                    return;
                }
                let elapsed = start.elapsed();
                if crate::diagnostics::Timing::enabled() || elapsed >= Duration::from_millis(80) {
                    crate::diagnostics::info("dock.probe", format_args!(
                        "elapsed_us={} link={} tasks={} fresh_tray={}", elapsed.as_micros(),
                        snapshot.link.is_some(), snapshot.tasks.as_ref().map_or(0, Vec::len),
                        snapshot.fresh_tray.is_some()
                    ));
                }
                // Do not steal focus after a slow file server or a busy client
                // returned while the user was already working in another app.
                let foreground = shell::foreground_handle();
                if elapsed >= Duration::from_millis(80)
                    && foreground != 0 && foreground != previous && foreground != d.main_handle
                    && !matches!(snapshot.press.click, AppClick::Primary(active) if active == foreground)
                {
                    crate::diagnostics::info("dock.probe", "focus_moved");
                    return;
                }
                d.finish_click(snapshot, w, cx);
            });
        }).detach();
    }
}
