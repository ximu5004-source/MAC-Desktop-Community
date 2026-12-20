//! One writer per process. No shared file locks between the overlay and its guard.
use std::{
    fs::{self, File, OpenOptions},
    io::{self, Read, Write},
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

const LIMIT: usize = 256 * 1024;
const COUNT: usize = 12;
const MAX_AGE: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAGIC: &str = "MAC Desktop events v1\n";

fn ours(path: &Path) -> bool {
    let Some(stem) = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_suffix(".log"))
    else {
        return false;
    };
    let mut parts = stem.split('-');
    matches!(parts.next(), Some("desktop" | "guard" | "preview"))
        && parts.next().is_some_and(|s| s.parse::<u32>().is_ok())
        && parts
            .next()
            .is_some_and(|s| s.len() == 19 && s.bytes().all(|b| b.is_ascii_digit()))
        && parts.next().is_none()
}

fn recent(dir: &Path, prune: bool) -> io::Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return Ok(vec![]),
        Err(e) => return Err(e),
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if !ours(&path) || !entry.file_type().is_ok_and(|t| t.is_file()) {
            continue;
        }
        if let Ok(time) = entry.metadata().and_then(|m| m.modified()) {
            files.push((time, path));
        }
    }
    files.sort_unstable_by(|a, b| b.cmp(a));
    let now = SystemTime::now();
    let mut kept = Vec::new();
    for (time, path) in files {
        if kept.len() < COUNT && now.duration_since(time).unwrap_or_default() <= MAX_AGE {
            kept.push(path);
        } else if prune {
            let _ = fs::remove_file(path);
        }
    }
    kept.reverse();
    Ok(kept)
}

pub(super) struct Writer {
    dir: PathBuf,
    role: &'static str,
    current: Option<(File, PathBuf, usize)>,
}
impl Writer {
    pub(super) fn new(dir: PathBuf, role: &'static str) -> Self {
        Self {
            dir,
            role,
            current: None,
        }
    }

    pub(super) fn append(&mut self, line: &str) -> io::Result<()> {
        if self
            .current
            .as_ref()
            .is_none_or(|(_, path, len)| *len + line.len() > LIMIT || !path.is_file())
        {
            self.current = None;
            fs::create_dir_all(&self.dir)?;
            let stamp = SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let path = self.dir.join(format!(
                "{}-{}-{stamp:019}.log",
                self.role,
                std::process::id()
            ));
            let mut file = OpenOptions::new()
                .create_new(true)
                .write(true)
                .open(&path)?;
            file.write_all(MAGIC.as_bytes())?;
            self.current = Some((file, path, MAGIC.len()));
            let _ = recent(&self.dir, true);
        }
        if let Some((file, _, len)) = &mut self.current {
            file.write_all(line.as_bytes())?;
            *len += line.len();
        }
        Ok(())
    }
}

// Never walk the profile recursively or include settings, adjacent logs or symlinks.
pub(super) fn history(dir: &Path) -> io::Result<(Vec<String>, usize)> {
    let mut lines = vec![];
    let mut skipped = 0;
    for path in recent(dir, false)? {
        let mut text = String::new();
        let read = File::open(&path)
            .and_then(|file| file.take(LIMIT as u64 + 1).read_to_string(&mut text));
        if read.is_err() || text.len() > LIMIT || !text.starts_with(MAGIC) {
            skipped += 1;
            continue;
        }
        // A concurrent writer may still be finishing the final line.
        for line in text.split_inclusive('\n').skip(1) {
            if let Some(event) = line.strip_suffix('\n') {
                lines.push(event.to_owned());
            }
        }
    }
    lines.sort_by(|a, b| a.get(..29).cmp(&b.get(..29)));
    Ok((lines, skipped))
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Temp(PathBuf);
    impl Temp {
        fn new() -> Self {
            let path = std::env::temp_dir().join(format!(
                "macd-tests-{}-{}",
                std::process::id(),
                windows::core::GUID::new().unwrap().to_u128()
            ));
            fs::create_dir(&path).unwrap();
            Self(path)
        }
    }
    impl Drop for Temp {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    #[test]
    fn expires_old_logs() {
        let temp = Temp::new();
        let path = temp.0.join("desktop-42-1234567890123456789.log");
        let mut f = File::create(&path).unwrap();
        f.write_all(MAGIC.as_bytes()).unwrap();
        f.set_modified(SystemTime::now() - MAX_AGE - Duration::from_secs(10))
            .unwrap();
        drop(f);
        assert!(recent(&temp.0, false).unwrap().is_empty());
        assert!(path.exists());
        recent(&temp.0, true).unwrap();
        assert!(!path.exists());
    }
    #[test]
    fn records_panic_and_flushes_without_private_text() {
        // Use a child so the hook and profile never affect other tests.
        const CHILD: &str = "MAC_DESKTOP_LOGGER_TEST_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let _session = crate::diagnostics::start("preview");
            for _ in 0..4 {
                crate::diagnostics::state("test.probe", "stalled", true);
            }
            crate::diagnostics::state("test.probe", "recovered", false);
            let _ = std::panic::catch_unwind(|| panic!(r"C:\Users\PrivateToken\secret.txt"));
            return;
        }
        let temp = Temp::new();
        let output = std::process::Command::new(std::env::current_exe().unwrap())
            .env(CHILD, "1")
            .env("MAC_DESKTOP_PROFILE", &temp.0)
            .args([
                "--exact",
                "diagnostics::storage::tests::records_panic_and_flushes_without_private_text",
            ])
            .output()
            .unwrap();
        assert!(output.status.success());
        let (lines, _) = history(&temp.0.join("logs")).unwrap();
        let log = lines.join("\n");
        assert!(log.contains("session start version="));
        assert_eq!(log.matches("test.probe stalled").count(), 1);
        assert!(log.contains("test.probe recovered"));
        assert!(log.contains(" PANIC preview#") && log.contains("at=storage.rs:"));
        assert!(log.contains("session end lost=0"));
        assert!(!log.contains("PrivateToken") && !log.contains("secret.txt"));
    }
    #[test]
    fn bounds_retention_and_ignores_other_files() {
        let temp = Temp::new();
        let dir = &temp.0;
        fs::write(dir.join("desktop.json"), "secret").unwrap();
        fs::write(dir.join("other.log"), "private").unwrap();
        for i in 0..COUNT + 3 {
            fs::write(dir.join(format!("guard-1-{i:019}.log")), MAGIC).unwrap();
        }
        recent(dir, true).unwrap();
        assert_eq!(fs::read_dir(dir).unwrap().count(), COUNT + 2);
        assert!(dir.join("other.log").exists());
        assert!(dir.join("desktop.json").exists());
        assert!(history(dir).unwrap().0.is_empty());
    }
    #[test]
    fn rotates_and_keeps_live_writes_readable() {
        let temp = Temp::new();
        let mut writer = Writer::new(temp.0.clone(), "desktop");
        writer
            .append(&format!("{}\n", "x".repeat(LIMIT - MAGIC.len() - 1)))
            .unwrap();
        writer.append("first\nunfinished").unwrap();
        assert_eq!(recent(&temp.0, false).unwrap().len(), 2);
        let (lines, skipped) = history(&temp.0).unwrap();
        assert_eq!(skipped, 0);
        assert_eq!(lines.len(), 2);
        assert!(lines.iter().any(|s| s == "first"));
    }
    #[test]
    fn merges_roles_and_skips_unrecognised_contents() {
        let temp = Temp::new();
        fs::write(temp.0.join("preview-2-1234567890123456789.log"), "secret").unwrap();
        Writer::new(temp.0.clone(), "guard")
            .append("2026-05-03T12:45:22.223+08:00 b\n")
            .unwrap();
        Writer::new(temp.0.clone(), "desktop")
            .append("2026-05-03T12:45:22.222+08:00 a\n")
            .unwrap();
        let (lines, skipped) = history(&temp.0).unwrap();
        assert_eq!(skipped, 1);
        assert_eq!(lines.len(), 2);
        assert!(lines[0].ends_with(" a"));
    }
}
