//! Local diagnostics. Only pass fixed event names and explicitly selected metrics.
//! Never log user-facing messages, arguments, window titles, paths or Debug dumps.
mod export;
mod storage;
mod timing;
pub(crate) use timing::{Timing, View, trace_scene};

use crate::{Context, Desktop, config};
use chrono::Local;
use gpui::AppContext;
use std::{
    collections::HashMap,
    fmt::Display,
    io,
    panic::{self, Location},
    path::Path,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
        mpsc,
    },
    time::{Duration, Instant},
};

pub(crate) use export::export_cli;

static LOGGER: OnceLock<Logger> = OnceLock::new();
static LOST: AtomicUsize = AtomicUsize::new(0);
const VERSION: &str = env!("CARGO_PKG_VERSION");

struct Logger {
    started: Instant,
    role: &'static str,
    tx: mpsc::SyncSender<Event>,
}
enum Event {
    Line {
        key: &'static str,
        detail: String,
        line: String,
        dedup: bool,
    },
    Flush(mpsc::Sender<()>),
}

fn writer(rx: mpsc::Receiver<Event>, role: &'static str) {
    let mut file = storage::Writer::new(config().with_file_name("logs"), role);
    let mut last: HashMap<&'static str, (String, Instant)> = HashMap::new();
    for event in rx {
        match event {
            Event::Line {
                key,
                detail,
                line,
                dedup,
            } => {
                if dedup
                    && let Some((previous, time)) = last.get(key)
                    && previous == &detail
                    && time.elapsed() < Duration::from_secs(60)
                {
                    continue;
                }
                // File writes are unbuffered. Flush messages are barriers for export/exit.
                if file.append(&line).is_err() {
                    LOST.fetch_add(1, Ordering::Relaxed);
                } else if dedup {
                    last.insert(key, (detail, Instant::now()));
                }
            }
            Event::Flush(done) => {
                let _ = done.send(());
            }
        }
    }
}

fn flush() -> bool {
    let Some(log) = LOGGER.get() else { return true };
    let (tx, rx) = mpsc::channel();
    log.tx.try_send(Event::Flush(tx)).is_ok() && rx.recv_timeout(Duration::from_millis(800)).is_ok()
}

pub(crate) struct Session;
impl Drop for Session {
    fn drop(&mut self) {
        View::report();
        info(
            "session",
            format_args!("end lost={}", LOST.load(Ordering::Relaxed)),
        );
        flush();
    }
}

pub(crate) fn start(role: &'static str) -> Session {
    let (tx, rx) = mpsc::sync_channel(512);
    if std::thread::Builder::new()
        .name("diagnostics".into())
        .spawn(move || writer(rx, role))
        .is_ok()
    {
        let _ = LOGGER.set(Logger {
            role,
            tx,
            started: Instant::now(),
        });
        let original = panic::take_hook();
        panic::set_hook(Box::new(move |p| {
            let kind = match p.payload_as_str().unwrap_or_default() {
                s if s.starts_with("called ") && s.contains("unwrap()") => "unwrap",
                s if s.starts_with("index out of bounds") => "bounds",
                s if s.starts_with("assertion ") => "assertion",
                s if s.starts_with("already borrowed") => "borrow",
                _ => "other",
            };
            let at = p.location().map(source).unwrap_or_default();
            emit("PANIC", "rust", format_args!("kind={kind} at={at}"), false);
            flush();
            original(p);
        }));
    }
    info(
        "session",
        format_args!("start version={VERSION} arch={}", std::env::consts::ARCH),
    );
    Session
}

fn emit(level: &str, key: &'static str, detail: impl Display, dedup: bool) {
    let Some(log) = LOGGER.get() else { return };
    let detail = detail.to_string();
    let line = format!(
        "{} {level} {}#{} +{}ms {key} {detail}\n",
        Local::now().format("%Y-%m-%dT%H:%M:%S%.3f%:z"),
        log.role,
        std::process::id(),
        log.started.elapsed().as_millis()
    );
    if log
        .tx
        .try_send(Event::Line {
            key,
            detail,
            line,
            dedup,
        })
        .is_err()
    {
        LOST.fetch_add(1, Ordering::Relaxed);
    }
}

pub(crate) fn info(key: &'static str, detail: impl Display) {
    emit("INFO", key, detail, false)
}
pub(crate) fn state(key: &'static str, detail: impl Display, degraded: bool) {
    emit(if degraded { "WARN" } else { "INFO" }, key, detail, true)
}
pub(crate) fn error(key: &'static str, detail: impl Display) {
    emit("ERROR", key, detail, true)
}
pub(crate) fn win_error(key: &'static str, e: &windows::core::Error) {
    error(key, format_args!("hresult=0x{:08X}", e.code().0))
}
pub(crate) fn io_error(key: &'static str, e: &io::Error) {
    error(key, io_failure(e))
}
fn io_failure(e: &io::Error) -> String {
    format!("kind={:?} os_code={:?}", e.kind(), e.raw_os_error())
}
pub(crate) fn json_failure(e: &serde_json::Error) -> String {
    format!(
        "invalid_json category={:?} line={} column={}",
        e.classify(),
        e.line(),
        e.column()
    )
}
fn source(at: &Location<'_>) -> String {
    let file = Path::new(at.file())
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("unknown");
    format!("{file}:{}:{}", at.line(), at.column())
}

// UI notifications can contain file names, identifiers and OS error text.
// Classify only known failures. Successful notifications are not errors.
fn category(s: &str) -> Option<&'static str> {
    [
        ("拒绝访问", "access_denied"),
        ("权限", "permission"),
        ("不存在", "missing"),
        ("未找到", "missing"),
        ("找不到", "missing"),
        ("已断开", "disconnected"),
        ("超时", "timeout"),
        ("暂不可用", "unavailable"),
        ("未应用", "not_applied"),
        ("失败", "failed"),
        ("错误", "error"),
        ("无法", "unavailable"),
    ]
    .into_iter()
    .find(|(word, _)| s.contains(word))
    .map(|(_, category)| category)
}
pub(crate) fn reported(message: &str, at: &Location<'_>) {
    if let Some(kind) = category(message) {
        state(
            "ui.notice",
            format_args!("kind={kind} at={}", source(at)),
            true,
        );
    }
}

impl Desktop {
    fn runtime_status(&self) -> String {
        use windows::Win32::System::Threading::{
            GR_GDIOBJECTS, GR_USEROBJECTS, GetCurrentProcess, GetGuiResources,
            GetProcessHandleCount,
        };
        let mut handles = 0;
        let (gdi, user) = unsafe {
            let process = GetCurrentProcess();
            let _ = GetProcessHandleCount(process, &mut handles);
            (
                GetGuiResources(process, GR_GDIOBJECTS),
                GetGuiResources(process, GR_USEROBJECTS),
            )
        };
        let (bindings, keyboard_hook) = crate::native::shortcut_state();
        format!(
            "panel={:?} screens={} tasks={} tray={} tray_pending={} tray_scanning={} {} dock_size={} dock_auto_hide={} hide_maximized={} hide_menu_maximized={} hide_fullscreen={} keep_island_visible={} keep_taskbar={} files_tool={} handles={handles} gdi={gdi} user_objects={user} hotkeys={bindings} keyboard_hook={keyboard_hook}",
            self.panel,
            self.monitors.len(),
            self.tasks.len(),
            self.tray.len(),
            self.tray_missing.len(),
            self.loading_tray,
            self.tray_summary(),
            self.layout.dock_size,
            self.layout.auto_hide,
            self.layout.hide_dock_on_maximize(),
            !self.layout.keep_menu_when_maximized,
            !self.layout.keep_bars_in_fullscreen,
            !self.layout.hide_island_with_menu,
            self.layout.keep_taskbar,
            self.bundled_manager.is_some()
        )
    }

    pub(crate) fn log_state(&self) {
        info("heartbeat", self.runtime_status());
    }

    pub(crate) fn export_logs(&mut self, cx: &mut Context<Self>) {
        if self.exporting_logs {
            return;
        }
        self.exporting_logs = true;
        self.log_status = Some("正在收集运行状态…");
        let status = self.runtime_status();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { export::run(Some(&status), true) })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.exporting_logs = false;
                let message = match result {
                    Ok(()) => "已导出诊断日志，请将选中的 .log 文件发给开发者",
                    Err(e) => {
                        io_error("export", &e);
                        crate::native::error(&format!("导出诊断日志失败\n{e}"));
                        "导出失败，请检查文件夹权限和磁盘空间"
                    }
                };
                d.log_status = Some(message);
                d.report(message);
                cx.notify();
            });
        })
        .detach()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sensitive_errors_are_classified_without_text() {
        let private = r"C:\Users\private\document.txt";
        let err = io::Error::other(private);
        assert!(!io_failure(&err).contains("private"));
        let json = serde_json::from_str::<u32>(r#""private""#).unwrap_err();
        assert!(!json_failure(&json).contains("private"));
        assert_eq!(category("无法打开 private"), Some("unavailable"));
        assert_eq!(category("窗口已关闭"), None);
        assert_eq!(category("已复制路径"), None);
    }
}
