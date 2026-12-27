//! A task snapshot may need COM properties and process handles. Coalesce
//! shell events off the render path and never overwrite a newer Dock click.
use super::*;
use crate::native;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
enum Scan {
    #[default]
    Idle,
    Reading,
    Reread,
    Superseded,
}

#[derive(Default)]
pub(crate) struct Inventory {
    stage: Scan,
    mode: native::changes::ModeCheck,
    scans: u32,
    longest_us: u128,
    checks: u32,
    longest_check_us: u128,
    file_windows: Vec<isize>,
    pub(crate) transfer: Option<desktop_kit::transfer::TransferState>,
}

impl Inventory {
    pub(super) fn remember_files(&mut self, tasks: &[Task]) {
        self.file_windows.clear();
        self.file_windows.extend(
            tasks
                .iter()
                .filter(|t| shell::is_manager(&t.path))
                .map(|t| t.handle),
        );
    }
    fn request(&mut self) -> bool {
        if self.stage != Scan::Idle {
            self.stage = Scan::Reread;
            return false;
        }
        self.stage = Scan::Reading;
        true
    }

    // A synchronous read in response to a click supersedes queued work.
    pub(super) fn supersede(&mut self) {
        if self.stage != Scan::Idle {
            self.stage = Scan::Superseded;
        }
    }

    fn finish(&mut self, duration: Duration) -> Scan {
        self.scans += 1;
        self.longest_us = self.longest_us.max(duration.as_micros());
        std::mem::take(&mut self.stage)
    }

    pub(crate) fn take_counts(&mut self) -> (u32, u32, u128, u128) {
        (
            std::mem::take(&mut self.scans),
            std::mem::take(&mut self.checks),
            std::mem::take(&mut self.longest_us),
            std::mem::take(&mut self.longest_check_us),
        )
    }
}

// Progress percentages, unsaved markers and document names can change several
// times per second. Only some apps use their title to classify a Dock window.
fn affects_dock(before: &[Task], next: &[Task]) -> bool {
    before.len() != next.len()
        || before.iter().zip(next).any(|(a, b)| {
            a.handle != b.handle
                || a.pid != b.pid
                || a.path != b.path
                || a.app_id != b.app_id
                || (a.title != b.title
                    && (auxiliary(a) != auxiliary(b)
                        || steam_main(a) != steam_main(b)
                        || browser_window(a) != browser_window(b)
                        || main_window(a) != main_window(b)))
        })
}

fn counters_changed(before: &[Task], next: &[Task]) -> bool {
    before.iter().zip(next).any(|(a, b)| {
        a.title != b.title
            && Messenger::from_path(&a.path)
                .is_some_and(|app| app.title_count(&a.title) != app.title_count(&b.title))
    })
}

impl Desktop {
    pub(crate) fn check_transfers(&mut self, cx: &mut Context<Self>) {
        use desktop_kit::transfer::TransferState;
        use windows::Win32::Foundation::HWND;
        if self.inventory.file_windows.is_empty() && self.inventory.transfer.is_none() {
            return;
        }
        let now = TransferState::combined(
            self.inventory
                .file_windows
                .iter()
                .filter_map(|&h| TransferState::read(HWND(h as *mut _))),
        );
        if self.inventory.transfer != now {
            self.inventory.transfer = now;
            cx.emit(crate::Redraw::Dock(None))
        }
    }
    pub(crate) fn check_modes(&mut self, immediate: bool, moved: bool, cx: &mut Context<Self>) {
        if self.preview || !self.inventory.mode.due(immediate, moved) {
            return;
        }
        self.inventory.checks += 1;
        let start = Instant::now();
        native::sync_fullscreen(self, cx);
        self.inventory.longest_check_us = self
            .inventory
            .longest_check_us
            .max(start.elapsed().as_micros());
    }

    pub(super) fn apply_inventory(&mut self, next: Vec<Task>, cx: &mut Context<Self>) {
        // A click must supersede a stale in-flight scan even on an equal read.
        self.inventory.supersede();
        if self.tasks == next {
            return;
        }
        let front_changed = self.tasks.first() != next.first();
        let dock_changed = affects_dock(&self.tasks, &next);
        let refresh_counts = !dock_changed && counters_changed(&self.tasks, &next);
        self.attention.titles(&next, &self.tasks);
        self.inventory.remember_files(&next);
        self.tasks = next;
        if front_changed {
            cx.emit(crate::Redraw::Menu);
        }
        if dock_changed {
            self.sync_dock_order();
        } else if refresh_counts {
            self.notice_counts.clients(&self.tasks, &self.attention);
        }
        if dock_changed || (refresh_counts && !self.layout.paused()) {
            cx.emit(crate::Redraw::Dock(None));
        }
        if self.visible_settings_page(cx) == Some(crate::Page::Apps) {
            cx.emit(crate::Redraw::Settings);
        }
    }

    pub(crate) fn refresh_tasks(&mut self, cx: &mut Context<Self>) {
        if !self.inventory.request() {
            return;
        }
        cx.spawn(async move |weak, cx| {
            let (snapshot, duration) = cx
                .background_spawn(async {
                    let start = Instant::now();
                    let tasks = shell::tasks_in_worker();
                    (tasks, start.elapsed())
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                match d.inventory.finish(duration) {
                    Scan::Reread => d.refresh_tasks(cx),
                    Scan::Reading => {
                        d.apply_inventory(snapshot, cx);
                        // Window placement and per-display state belong to the UI thread.
                        d.check_modes(true, false, cx);
                    }
                    Scan::Superseded => d.check_modes(true, false, cx),
                    Scan::Idle => {}
                }
            });
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::{Duration, Inventory, Scan};

    #[test]
    fn progress_does_not_move_icons_but_identity_and_role_changes_do() {
        use super::{Task, affects_dock};
        let task = |path: &str, title: &str| Task {
            handle: 0,
            pid: 5,
            path: path.into(),
            title: title.into(),
            app_id: None,
        };
        let changed =
            |path: &str, a: &str, b: &str| affects_dock(&[task(path, a)], &[task(path, b)]);
        for i in 0..10000 {
            assert!(!changed("editor.exe", "file", &format!("file [{i}]")));
        }
        assert!(!changed("Weixin.exe", "微信", "微信 (3)"));
        for (path, a, b, refresh) in [
            ("Weixin.exe", "微信", "微信 (3)", true),
            ("WXWork.exe", "企业微信（3）", "(7) 企业微信", true),
            ("Weixin.exe", "微信 [3]", "微信", true),
            ("Weixin.exe", "微信 (3)", "WeChat [3]", false),
            ("Weixin.exe", "张三 (2)", "张三 (3)", false),
            ("editor.exe", "微信", "微信 (3)", false),
        ] {
            assert_eq!(
                super::counters_changed(&[task(path, a)], &[task(path, b)]),
                refresh
            );
        }
        assert!(changed("Weixin.exe", "微信", "预览"));
        assert!(changed("WXWork.exe", "企业微信", "Preview"));
        assert!(changed("chrome.exe", "Gemini - Google Chrome", "Gemini"));
        assert!(changed("steamwebhelper.exe", "Update", "Steam"));
        let first = task("a.exe", "file");
        let second = task("b.exe", "file");
        for updated in [
            Task {
                handle: 51,
                ..first.clone()
            },
            Task {
                pid: 7,
                ..first.clone()
            },
            Task {
                app_id: Some("StoreApp".into()),
                ..first.clone()
            },
            second.clone(),
        ] {
            assert!(affects_dock(std::slice::from_ref(&first), &[updated]));
        }
        assert!(affects_dock(
            &[first.clone(), second.clone()],
            &[second, first]
        ));
    }

    #[test]
    fn shell_event_bursts_require_at_most_one_followup() {
        let mut watch = Inventory::default();
        assert!(watch.request());
        for _ in 0..10_000 {
            assert!(!watch.request());
        }
        assert_eq!(watch.finish(Duration::from_millis(25)), Scan::Reread);
        assert!(watch.request());
        assert_eq!(watch.finish(Duration::from_millis(3)), Scan::Reading);
        assert_eq!(watch.take_counts(), (2, 0, 25_000, 0));
        assert_eq!(watch.take_counts(), (0, 0, 0, 0));
    }

    #[test]
    fn an_old_scan_never_replaces_the_foreground_from_a_click() {
        let mut watch = Inventory::default();
        assert!(watch.request());
        assert!(!watch.request());
        watch.supersede();
        assert_eq!(watch.finish(Duration::ZERO), Scan::Superseded);
        assert!(watch.request());
        watch.supersede();
        assert!(!watch.request());
        assert_eq!(watch.finish(Duration::ZERO), Scan::Reread);
        assert!(watch.request());
        assert_eq!(watch.finish(Duration::ZERO), Scan::Reading);
    }
}
