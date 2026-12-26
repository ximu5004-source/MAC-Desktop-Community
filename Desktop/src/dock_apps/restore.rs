//! A successful tray Invoke only acknowledges a click. The app can still be
//! starting its main window, restoring it behind us, or showing an auxiliary UI.
use super::*;
use crate::{diagnostics, tray};

#[derive(Default)]
pub(crate) struct Requests {
    serial: u64,
    pending: Option<(String, Instant)>,
}

impl Requests {
    pub(crate) fn cancel(&mut self) -> u64 {
        self.pending = None;
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
    fn waiting(&self, path: &str, now: Instant) -> bool {
        self.pending.as_ref().is_some_and(|(pending, then)| {
            shell::packaged::same_executable(path, pending)
                && now.saturating_duration_since(*then) < Duration::from_secs(2)
        })
    }
    // Preserve an existing tray invocation when a second click is resolving
    // the very same app. A different target immediately invalidates retries.
    pub(super) fn probe(&mut self, path: &str, now: Instant) -> u64 {
        if self.waiting(path, now) {
            self.serial
        } else {
            self.cancel()
        }
    }
    fn begin(&mut self, path: &str, now: Instant) -> Option<u64> {
        if self.waiting(path, now) {
            return None;
        }
        let id = self.cancel();
        self.pending = Some((path.to_owned(), now));
        Some(id)
    }
    pub(super) fn current(&self, id: u64) -> bool {
        self.serial == id
    }
    fn finish(&mut self, id: u64) -> bool {
        if !self.current(id) {
            return false;
        }
        self.pending = None;
        true
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Outcome {
    Ready,
    Focus,
    MovedOn,
    Wait,
    Reopen,
    NoWindow,
}

// A tray click can briefly foreground a messenger's preview. Keep waiting
// for the main window of that process. Other chats, calls, and accounts are
// genuine focus changes and must not be displaced by a delayed response.
fn restored_window(tasks: &[Task], target: &str, active: isize) -> (Option<Task>, bool) {
    let messenger = Messenger::from_path(target).is_some();
    let preview = tasks.iter().find(|t| {
        active != 0
            && t.handle == active
            && t.pid != 0
            && messenger
            && t.matches(target)
            && auxiliary(t)
    });
    let main = windows(tasks, target)
        .into_iter()
        .find(|t| (!messenger || main_window(t)) && preview.is_none_or(|p| p.pid == t.pid));
    (main, preview.is_some())
}

fn outcome(
    foreground: isize,
    previous: isize,
    already_front: bool,
    window_found: bool,
    last: bool,
    fallback: bool,
) -> Outcome {
    if already_front {
        Outcome::Ready
    } else if foreground != 0 && foreground != previous {
        Outcome::MovedOn
    } else if window_found {
        Outcome::Focus
    } else if !last {
        Outcome::Wait
    } else if fallback {
        Outcome::Reopen
    } else {
        Outcome::NoWindow
    }
}

impl Desktop {
    pub(crate) fn minimize_window(
        &mut self,
        task: Task,
        cx: &mut Context<Self>,
    ) -> Result<(), String> {
        let request = self.window_requests.cancel();
        let previous = shell::foreground_handle();
        shell::activate(&task, true)?;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(380))
                .await;
            let _ = weak.update(cx, |d, cx| {
                if !d.window_requests.current(request) {
                    return;
                }
                if !shell::can_minimize(&task) {
                    diagnostics::info("dock.minimize", "window_hidden_or_minimized");
                } else if shell::foreground_changed(previous, &task) {
                    diagnostics::info("dock.minimize", "focus_moved");
                } else {
                    diagnostics::error("dock.minimize", "still_visible");
                    d.report("应用未响应最小化请求");
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }

    pub(crate) fn native_restore(
        &mut self,
        icon: tray::Item,
        target: String,
        launch: String,
        cx: &mut Context<Self>,
    ) {
        let started = Instant::now();
        let Some(request) = self.window_requests.begin(&target, started) else {
            diagnostics::info("dock.restore", "already_pending");
            return;
        };
        let previous = shell::foreground_handle();
        cx.spawn(async move |weak, cx| {
            if !weak
                .update(cx, |d, _| d.window_requests.current(request))
                .unwrap_or(false)
            {
                return;
            }
            let accepted = cx
                .background_spawn(async move { tray::restore(icon).is_ok() })
                .await;
            let known_client = tray_app(&target);
            let waits: &[u64] = if accepted { &[110, 260, 600] } else { &[0] };
            for (step, &delay) in waits.iter().enumerate() {
                if delay > 0 {
                    cx.background_executor()
                        .timer(Duration::from_millis(delay))
                        .await;
                }
                if !weak
                    .update(cx, |d, _| d.window_requests.current(request))
                    .unwrap_or(false)
                {
                    return;
                }
                let tasks = cx
                    .background_spawn(async { shell::tasks_in_worker() })
                    .await;
                let foreground = shell::foreground_handle();
                let (main, preview) = restored_window(&tasks, &target, foreground);
                let transient = preview
                    && tasks
                        .iter()
                        .any(|t| t.handle == foreground && shell::in_front(t));
                let last = step + 1 == waits.len();
                let result = outcome(
                    if transient { previous } else { foreground },
                    previous,
                    !transient && main.as_ref().is_some_and(shell::in_front),
                    main.is_some(),
                    last,
                    !transient && (!accepted || known_client),
                );
                if result == Outcome::Wait {
                    continue;
                }
                let _ = weak.update(cx, |d, cx| {
                    if !d.window_requests.finish(request) {
                        return;
                    }
                    let active = shell::foreground_handle();
                    if active != 0
                        && active != foreground
                        && matches!(result, Outcome::Focus | Outcome::Reopen)
                    {
                        diagnostics::info("dock.restore", "focus_changed");
                        return;
                    }
                    diagnostics::info(
                        "dock.restore",
                        format_args!(
                            "accepted={accepted} result={result:?} elapsed_ms={}",
                            started.elapsed().as_millis()
                        ),
                    );
                    match result {
                        Outcome::Focus => {
                            if let Some(main) = main {
                                d.focus_window(main, false, cx);
                            }
                        }
                        Outcome::Reopen => {
                            if !accepted {
                                d.update_tray(cx);
                            }
                            // Keep the original shortcut and its arguments. A package's
                            // installation path may no longer be its public entry point.
                            Desktop::open_path(launch, cx);
                        }
                        Outcome::NoWindow => {
                            d.report("托盘已响应，但没有可切换的主窗口");
                            cx.notify();
                        }
                        _ => (),
                    }
                });
                return;
            }
        })
        .detach();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn rapid_clicks_only_allow_the_latest_app_to_act() {
        let mut queue = Requests::default();
        let now = Instant::now();
        for index in 0..10_000 {
            let start = now + Duration::from_secs(index * 3);
            let first = queue.begin(r"C:\Apps\Weixin.exe", start).unwrap();
            assert_eq!(
                queue.begin(r"c:\apps\WEIXIN.exe", start + Duration::from_millis(170)),
                None
            );
            let next = queue.begin(r"C:\Apps\ChatGPT.exe", start).unwrap();
            assert!(!queue.finish(first));
            assert!(queue.current(next));
            queue.cancel();
            assert!(!queue.finish(next));
        }
    }

    #[test]
    fn hung_invoke_can_be_retried_and_a_late_reply_is_inert() {
        let mut queue = Requests::default();
        let now = Instant::now();
        let first = queue.begin("a.exe", now).unwrap();
        let next = queue.begin("a.exe", now + Duration::from_secs(3)).unwrap();
        assert!(!queue.finish(first));
        assert!(queue.finish(next));
        assert!(queue.begin("a.exe", now + Duration::from_secs(3)).is_some());
    }

    #[test]
    fn pending_click_queries_cannot_overtake_a_newer_target_or_repeat_a_tray_invoke() {
        let mut q = Requests::default();
        let now = Instant::now();
        let old = q.probe("first.lnk", now);
        let new = q.probe("second.lnk", now);
        assert!(!q.current(old));
        assert!(q.current(new));
        let restore = q.begin("second.exe", now).unwrap();
        assert!(!q.current(new));
        assert_eq!(q.probe("Second.EXE", now), restore);
        assert!(q.begin("second.exe", now).is_none());
        let last = q.probe("third.exe", now);
        assert!(!q.finish(restore));
        assert!(q.current(last));
        q.cancel();
        assert!(!q.current(last));
    }

    #[test]
    #[ignore = "requires the dist dock_presence_check example and Windows Explorer"]
    fn live_tray_restore_roundtrips() {
        use std::{
            os::windows::process::CommandExt,
            process::{Command, Stdio},
            thread::sleep,
        };
        let bin = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join(r"target\dist\examples\dock_presence_check.exe");
        let path = bin.to_str().unwrap();
        let label = |i: &tray::Item| i.name == "dock_presence_check";
        assert!(
            !tray::list().iter().any(label),
            "another fixture is running"
        );
        let mut child = Command::new(&bin)
            .arg("--probe")
            .creation_flags(windows::Win32::System::Threading::CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let find = || tray::list().into_iter().find(label);
        let start = Instant::now();
        let icon = loop {
            if let Some(item) = find() {
                break item;
            }
            assert!(
                start.elapsed() < Duration::from_secs(8),
                "test tray icon not enumerated"
            );
            sleep(Duration::from_millis(100));
        };
        assert!(
            super::super::tray_matches(path, &icon.path, &icon.name),
            "fixture tooltip did not resolve to its executable"
        );
        let pid = child.id();
        let window = || {
            windows(&shell::tasks_in_worker(), path)
                .into_iter()
                .find(|t| t.pid == pid)
        };
        let mut times = Vec::new();
        let rounds = std::env::var("MAC_DESKTOP_TRAY_ROUNDS")
            .ok()
            .and_then(|v| v.parse::<usize>().ok())
            .unwrap_or(24)
            .clamp(1, 128);
        let mut rescans = Vec::new();
        for round in 0..rounds {
            let start = Instant::now();
            while window().is_some() {
                assert!(
                    start.elapsed() < Duration::from_secs(2),
                    "fixture should return to tray"
                );
                sleep(Duration::from_millis(10));
            }
            let begin = Instant::now();
            let button = if round % 4 == 0 {
                // Empty cache models a user clicking a pin before the first
                // background tray scan has published the new button.
                let snapshot = super::super::probe::Press {
                    index: 1,
                    path: path.to_owned(),
                    click: AppClick::Primary(0),
                    is_files: false,
                }
                .read(path, &[]);
                assert!(snapshot.running);
                let buttons = snapshot.fresh_tray.expect("new icon missing");
                let found: Vec<_> = buttons
                    .into_iter()
                    .filter(|item| super::super::tray_matches(path, &item.path, &item.name))
                    .collect();
                assert_eq!(found.len(), 1);
                rescans.push(begin.elapsed().as_micros());
                found.into_iter().next().unwrap()
            } else {
                icon.clone()
            };
            assert_eq!(route(&[], path, 1, || panic!()), Route::Tray);
            tray::restore(button).expect("invoke the fixture tray button");
            let target = loop {
                if let Some(task) = window() {
                    break task;
                }
                assert!(
                    begin.elapsed() < Duration::from_secs(2),
                    "accepted tray click did not show the fixture"
                );
                sleep(Duration::from_millis(8));
            };
            times.push(begin.elapsed().as_micros());
            let visible = std::slice::from_ref(&target);
            assert_eq!(
                route(visible, path, 1, || panic!()),
                Route::Activate(target.clone())
            );
            assert!(
                !shell::in_front(&target),
                "background fixture took foreground"
            );
        }
        crate::native::stress::stats("tray_refresh_on_press", rescans);
        crate::native::stress::stats("real_tray_to_visible", times);
        drop(child.stdin.take());
        let out = child.wait_with_output().unwrap();
        assert!(out.status.success());
        let log = String::from_utf8(out.stdout).unwrap();
        assert_eq!(
            log.lines()
                .filter(|s| *s == "restored visible=true front=false")
                .count(),
            rounds
        );
    }

    #[test]
    fn tray_preview_selects_its_own_account_and_never_a_chat_or_call() {
        let path = r"C:\App\WXWork.exe";
        let window = |pid, handle, title: &str| Task {
            pid,
            handle,
            title: title.to_owned(),
            path: path.into(),
            app_id: None,
        };
        let primary = window(1, 11, "企业微信");
        let secondary = window(2, 21, "企业微信 (3)");
        let mut tasks = vec![
            primary.clone(),
            window(2, 22, "预览"),
            window(2, 23, "会议"),
            window(2, 24, "聊天"),
        ];
        assert_eq!(restored_window(&tasks, path, 22), (None, true));
        tasks.push(secondary.clone());
        assert_eq!(restored_window(&tasks, path, 22), (Some(secondary), true));
        for foreground in [0, 11, 23, 24, 99] {
            assert_eq!(
                restored_window(&tasks, path, foreground),
                (Some(primary.clone()), false)
            );
        }
        assert_eq!(restored_window(&tasks, "Weixin.exe", 22), (None, false));
    }
    #[test]
    fn active_client_is_never_reopened_and_other_foregrounds_win() {
        use Outcome::*;
        for last in [false, true] {
            for fallback in [false, true] {
                assert_eq!(outcome(2, 1, true, true, last, fallback), Ready);
                assert_eq!(outcome(1, 1, false, true, last, fallback), Focus);
                assert_eq!(outcome(3, 1, false, true, last, fallback), MovedOn);
                assert_eq!(outcome(3, 1, false, false, last, fallback), MovedOn);
            }
        }
        assert_eq!(outcome(1, 1, false, false, false, true), Wait);
        assert_eq!(outcome(1, 1, false, false, true, true), Reopen);
        assert_eq!(outcome(1, 1, false, false, true, false), NoWindow);
    }
}
