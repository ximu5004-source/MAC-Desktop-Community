use super::{LOST, Ordering, VERSION, config, flush, info, io_failure, json_failure, storage};
use crate::{display, layout::Layout, native, preferences, shell, tray};
use chrono::Local;
use std::{
    fs::{self, OpenOptions},
    io::{self, Write},
    process::Command,
    sync::{atomic::AtomicBool, mpsc},
    time::Duration,
};
use windows::Win32::Graphics::Gdi::{GetMonitorInfoW, HMONITOR, MONITORINFO};

fn configuration() -> String {
    let bytes = match fs::read(config()) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return "missing (defaults)".into(),
        Err(e) => return io_failure(&e),
    };
    match serde_json::from_slice::<Layout>(&bytes) {
        Ok(l) => format!(
            "valid dock_size={} auto_hide={} hide_maximized={} hide_menu_maximized={} hide_fullscreen={} keep_island_visible={} keep_taskbar={}",
            l.dock_size,
            l.auto_hide,
            l.hide_dock_on_maximize(),
            !l.keep_menu_when_maximized,
            !l.keep_bars_in_fullscreen,
            !l.hide_island_with_menu,
            l.keep_taskbar
        ),
        Err(e) => json_failure(&e),
    }
}

// UI Automation can stall when Explorer is restarting. Reports must remain
// available in this case, and repeated export clicks cannot leak more threads.
fn tray_probe() -> String {
    static BUSY: AtomicBool = AtomicBool::new(false);
    if BUSY.swap(true, Ordering::AcqRel) {
        return "previous_probe_still_busy".into();
    }
    let (tx, rx) = mpsc::channel();
    if std::thread::Builder::new()
        .name("tray-probe".into())
        .spawn(move || {
            let status = tray::live_status();
            BUSY.store(false, Ordering::Release);
            let _ = tx.send(status);
        })
        .is_err()
    {
        BUSY.store(false, Ordering::Release);
        return "worker_failed".into();
    }
    rx.recv_timeout(Duration::from_secs(3))
        .unwrap_or_else(|_| "timeout_or_unavailable".into())
}

fn snapshot(runtime: Option<&str>) -> Vec<String> {
    let screens = display::screens();
    let mut rows = vec![
        format!(
            "MAC Desktop 诊断日志 · {VERSION} · {}",
            Local::now().format("%Y-%m-%d %H:%M:%S %:z")
        ),
        "反馈时请附上故障时间、所在屏幕和复现步骤。此文件由用户手动导出。".into(),
        String::new(),
        "[当前状态]".into(),
        format!(
            "os={} arch={} files_present={}",
            preferences::version(),
            std::env::consts::ARCH,
            shell::manager_exe().is_some()
        ),
        format!("runtime={}", runtime.unwrap_or("standalone_export")),
        format!("config={}", configuration()),
        format!("screens={}", screens.len()),
    ];
    for (i, s) in screens.iter().enumerate() {
        let mut mon = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let work = if unsafe { GetMonitorInfoW(HMONITOR(s.handle as _), &mut mon) }.as_bool() {
            let r = mon.rcWork;
            format!("{},{},{},{}", r.left, r.top, r.right, r.bottom)
        } else {
            "unavailable".into()
        };
        rows.push(format!(
            "screen={} primary={} dpi={} origin={},{} size={}x{} work_ltrb={work}",
            i + 1,
            s.primary,
            s.dpi,
            s.left,
            s.top,
            s.width,
            s.height
        ));
    }
    rows.extend(native::diagnostic_windows());
    rows.push(format!("tray.live {}", tray_probe()));
    rows
}

fn timeline(rows: &mut Vec<String>, lines: Vec<String>, skipped: usize, synced: bool) {
    let issues: Vec<_> = lines
        .iter()
        .filter(|line| {
            matches!(
                line.split_ascii_whitespace().nth(1),
                Some("WARN" | "ERROR" | "PANIC")
            )
        })
        .collect();
    rows.push(format!("history_events={} issues={} skipped_files={skipped} writer_synced={synced} dropped_in_process={}",
        lines.len(), issues.len(), LOST.load(Ordering::Relaxed)));
    if !issues.is_empty() {
        rows.push("\n[最近警告与错误 · 最多 20 条，最新在前]".into());
        rows.extend(issues.iter().rev().take(20).map(|s| (*s).clone()));
    }
    rows.push("\n[运行记录 · 按本地时间排序，desktop 为主程序，guard 为守护进程]".into());
    if lines.is_empty() {
        rows.push("没有可用的历史记录。请确认已运行带诊断功能的版本。".into());
    } else {
        rows.extend(lines);
    }
}

pub(super) fn run(runtime: Option<&str>, reveal: bool) -> io::Result<()> {
    info("export", "requested");
    let mut rows = snapshot(runtime);
    let synced = flush();
    match storage::history(&config().with_file_name("logs")) {
        Ok((lines, skipped)) => timeline(&mut rows, lines, skipped, synced),
        Err(e) => rows.push(format!("history_unavailable {}", io_failure(&e))),
    }
    let dir = config().with_file_name("feedback");
    fs::create_dir_all(&dir)?;
    let path = dir.join(format!(
        "MAC-Desktop-{}-{}.log",
        Local::now().format("%Y%m%d-%H%M%S-%3f"),
        std::process::id()
    ));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(&path)?;
    let result = file
        .write_all(rows.join("\n").as_bytes())
        .and_then(|_| file.flush());
    drop(file);
    if let Err(e) = result {
        let _ = fs::remove_file(&path);
        return Err(e);
    }
    if reveal {
        // Use Windows Explorer directly, even when the bundled file manager failed.
        if let Err(e) = Command::new("explorer.exe")
            .arg("/select,")
            .arg(&path)
            .spawn()
        {
            super::io_error("export.reveal", &e);
            if shell::reveal(&path.to_string_lossy()).is_err() {
                native::error(&format!("诊断日志已保存，请手动打开\n{}", path.display()));
            }
        }
    }
    Ok(())
}

pub(crate) fn export_cli(quiet: bool) {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    unsafe {
        let _ = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    if let Err(e) = run(None, !quiet) {
        if !quiet {
            native::error(&format!("导出诊断日志失败\n{e}"));
        }
        std::process::exit(1);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn puts_latest_errors_before_history_without_dropping_the_rest() {
        let mut rows = vec![];
        let mut events: Vec<_> = (0..22).map(|i| format!("time WARN guard#{i}")).collect();
        events.push("time PANIC rust".into());
        events.push("time INFO session".into());
        timeline(&mut rows, events, 1, true);
        assert!(rows[0].contains("issues=23 skipped_files=1"));
        assert_eq!(rows[2], "time PANIC rust");
        assert!(rows[22].contains("运行记录"));
        assert_eq!(rows[23], "time WARN guard#0");
        assert_eq!(rows.last().unwrap(), "time INFO session");
    }
}
