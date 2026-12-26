//! Optional name-only shortcuts for large searches. The directory tree
//! remains authoritative. A stale or corrupt index must never hide results,
//! deliver deleted files, hydrate cloud objects or follow a network link.
use super::{Hit, Item, Query, ScanControl, catalog, names};
use anyhow::{Context as _, Result, bail, ensure};
use desktop_kit::profile;
use serde::{Deserialize, Serialize};
use std::{
    collections::{BinaryHeap, HashMap, HashSet},
    fs,
    io::{BufRead, BufReader, Read, Write},
    path::{Component, Path, PathBuf},
    sync::{Arc, Mutex},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

const MAX_BYTES: usize = 40 * 1024 * 1024;
const MAX_HEADER: usize = 128 * 1024;
const MAX_FOLDERS: usize = 24;
const MAGIC: &str = "MDI-1 ";
const LIMIT: usize = 1_000_000;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Status {
    pub roots: Vec<PathBuf>,
    pub updated: u64,
    pub entries: usize,
    pub skipped: usize,
    pub limited: bool,
    pub auto: bool,
    pub revision: u64,
}
impl Status {
    fn decode(buf: &str) -> Result<Self> {
        let raw = buf.strip_prefix(MAGIC).context("无法识别名称索引")?;
        let status: Self = serde_json::from_str(raw)?;
        ensure!(
            status.entries <= LIMIT
                && status.roots.len() <= MAX_FOLDERS
                && status.roots.iter().all(|p| local(p)),
            "索引中的位置无效"
        );
        Ok(status)
    }
}
pub enum Edit {
    Include(PathBuf),
    Exclude(PathBuf),
    Rebuild,
    Automatic(bool),
    Clear,
}
#[derive(Clone)]
pub struct Library(pub(crate) PathBuf);

impl Default for Library {
    fn default() -> Self {
        Self(profile::directory().join("files-search-v1.mdi"))
    }
}

fn local(p: &Path) -> bool {
    let mut parts = p.components();
    matches!(parts.next(),Some(Component::Prefix(prefix)) if matches!(prefix.kind(),std::path::Prefix::Disk(_))) &&
    matches!(parts.next(),Some(Component::RootDir)) &&
    parts.all(|c|matches!(c,Component::Normal(n) if n.to_str().is_some_and(|s|
        !matches!(s.to_ascii_lowercase().as_str(),"$recycle.bin"|"system volume information") && names::validate(s).is_ok())))
}
fn accessible(path: &Path) -> bool {
    if !local(path) || !catalog::supported(path) {
        return false;
    }
    let mut pos = PathBuf::new();
    for part in path.components() {
        pos.push(part);
        if matches!(part, Component::Normal(_))
            && !Item::from_path(pos.clone())
                .is_ok_and(|i| i.is_folder() && !i.hidden() && !i.link() && !i.online_only())
        {
            return false;
        }
    }
    true
}
fn equal_or_under(path: &Path, parent: &Path) -> bool {
    let mut parts = path.components();
    parent.components().all(|right| {
        parts
            .next()
            .is_some_and(|left| left.as_os_str().eq_ignore_ascii_case(right.as_os_str()))
    })
}

static WRITE: Mutex<()> = Mutex::new(());
type Tag = (PathBuf, SystemTime, u64);
static LAST: Mutex<Option<(Tag, Arc<Data>)>> = Mutex::new(None);
struct Data {
    status: Status,
    lines: String,
}

impl Library {
    fn open(&self) -> Result<Option<fs::File>> {
        use std::os::windows::fs::MetadataExt;
        let meta = match fs::symlink_metadata(&self.0) {
            Ok(m) => m,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(e.into()),
        };
        ensure!(
            meta.is_file()
                && meta.file_attributes() & 0x400 == 0
                && meta.len() <= (MAX_HEADER + MAX_BYTES) as u64,
            "索引文件类型或大小异常"
        );
        Ok(Some(fs::File::open(&self.0)?))
    }
    fn header(file: &mut BufReader<fs::File>) -> Result<Status> {
        let mut text = String::new();
        Read::take(file, MAX_HEADER as u64).read_line(&mut text)?;
        ensure!(text.ends_with('\n'), "索引信息不完整");
        Status::decode(&text)
    }
    pub fn status(&self) -> Result<Status> {
        match self.open()? {
            Some(f) => Self::header(&mut BufReader::new(f)),
            None => Ok(Status::default()),
        }
    }
    fn snapshot(&self) -> Result<Option<Arc<Data>>> {
        let Some(f) = self.open()? else {
            return Ok(None);
        };
        let meta = f.metadata()?;
        let tag = (self.0.clone(), meta.modified()?, meta.len());
        if let Ok(cache) = LAST.lock()
            && let Some((key, data)) = cache.as_ref()
            && tag == *key
        {
            return Ok(Some(data.clone()));
        }
        let mut reader = BufReader::new(f);
        let status = Self::header(&mut reader)?;
        let mut lines = String::with_capacity(meta.len().min(MAX_BYTES as u64) as usize);
        reader
            .take(MAX_BYTES as u64 + 1)
            .read_to_string(&mut lines)?;
        ensure!(
            lines.len() <= MAX_BYTES && (lines.is_empty() || lines.ends_with('\n')),
            "索引正文不完整"
        );
        let data = Arc::new(Data { status, lines });
        if let Ok(mut cache) = LAST.lock() {
            *cache = Some((tag, data.clone()));
        }
        Ok(Some(data))
    }
    pub fn update(
        &self,
        revision: u64,
        edit: Edit,
        stop: &ScanControl,
        progress: impl FnMut(usize),
    ) -> Result<Status> {
        let _guard = WRITE
            .lock()
            .map_err(|_| anyhow::anyhow!("名称索引更新中断，请重新启动文件管理器"))?;
        ensure!(!stop.stopped(), "已取消，保留原有索引");
        let disabling = matches!(edit, Edit::Automatic(false));
        if matches!(edit, Edit::Clear) {
            let can_remove = self.open()?.is_some();
            if can_remove {
                fs::remove_file(&self.0)?;
            }
            if let Ok(mut cache) = LAST.lock() {
                *cache = None;
            }
            return Ok(Status::default());
        }
        let mut state = self.status()?;
        ensure!(revision == state.revision, "索引已由其他窗口更新，请刷新");
        match edit {
            Edit::Include(root) => {
                ensure!(
                    accessible(&root) && root.to_str().is_some(),
                    "请选择本地普通文件夹，跳过隐藏位置、网络共享和链接"
                );
                ensure!(
                    !state.roots.iter().any(|p| equal_or_under(&root, p)),
                    "此位置已包含在索引中"
                );
                state.roots.retain(|p| !equal_or_under(p, &root));
                ensure!(
                    state.roots.len() < MAX_FOLDERS,
                    "最多可加入 {MAX_FOLDERS} 个文件夹"
                );
                state.roots.push(root);
            }
            Edit::Exclude(root) => state.roots.retain(|p| *p != root),
            Edit::Automatic(value) => state.auto = value,
            Edit::Clear => unreachable!(),
            Edit::Rebuild => {}
        }
        if state.roots.is_empty() {
            if self.open()?.is_some() {
                fs::remove_file(&self.0)?;
            }
            if let Ok(mut cache) = LAST.lock() {
                *cache = None;
            }
            return Ok(Status::default());
        }
        let kept = if disabling { self.snapshot()? } else { None };
        let lines = if let Some(buf) = kept.as_ref() {
            std::borrow::Cow::Borrowed(&buf.lines)
        } else {
            std::borrow::Cow::Owned(build(&mut state, stop, progress, self.0.parent())?)
        };

        ensure!(!stop.stopped(), "已取消，保留原有索引");
        let now = SystemTime::now().duration_since(UNIX_EPOCH)?;
        if !disabling {
            state.updated = now.as_secs();
        }
        state.revision = (now.as_nanos() as u64).max(revision.saturating_add(1));
        let header = format!("{MAGIC}{}\n", serde_json::to_string(&state)?);
        ensure!(header.len() < MAX_HEADER, "目录路径过长");
        profile::atomic(&self.0, |f| {
            f.write_all(header.as_bytes())?;
            f.write_all(lines.as_bytes())?;
            ensure!(!stop.stopped(), "已取消，保留原有索引");
            Ok(())
        })?;
        if let Ok(mut cache) = LAST.lock() {
            *cache = None;
        }
        Ok(state)
    }
}

// A parent header + one name per line avoids storing the same long directory
// many thousands of times. Windows local names cannot contain tabs or LF.
fn build(
    state: &mut Status,
    stop: &ScanControl,
    mut tick: impl FnMut(usize),
    private: Option<&Path>,
) -> Result<String> {
    state.skipped = 0;
    state.entries = 0;
    state.limited = false;
    let mut body = String::new();
    let mut todo = Vec::new();
    for root in state.roots.iter().rev() {
        if accessible(root) && !private.is_some_and(|p| equal_or_under(root, p)) {
            todo.push(root.clone());
        } else {
            state.skipped += 1;
        }
    }
    if todo.is_empty() {
        bail!("所选文件夹不可用或属于程序配置目录");
    }
    let mut progress = Instant::now();
    'next: while let Some(dir) = todo.pop() {
        ensure!(!stop.stopped(), "已取消，保留原有索引");
        if !Item::from_path(dir.clone()).is_ok_and(|d| {
            d.is_folder()
                && !d.link()
                && !d.online_only()
                && (!d.hidden() || dir.parent().is_none())
        }) {
            state.skipped += 1;
            continue;
        }
        let Ok(list) = fs::read_dir(&dir) else {
            state.skipped += 1;
            continue;
        };
        let Some(parent) = dir.to_str() else {
            state.skipped += 1;
            continue;
        };
        let mut first = true;
        for entry in list {
            if stop.stopped() {
                bail!("已取消，保留原有索引");
            }
            let Ok(v) = entry.and_then(Item::from_entry) else {
                state.skipped += 1;
                continue;
            };
            if v.link()
                || v.online_only()
                || v.hidden()
                || matches!(
                    v.folded.as_str(),
                    "$recycle.bin" | "system volume information"
                )
                || v.name.contains(['\n', '\t', '\r'])
                || v.path.to_str().is_none()
                || private.is_some_and(|p| v.is_folder() && equal_or_under(&v.path, p))
            {
                state.skipped += 1;
                continue;
            }
            let fold = if v.folded == v.name {
                ""
            } else {
                v.folded.as_str()
            };
            let extra = if first { parent.len() + 2 } else { 0 };
            if state.entries >= LIMIT
                || body.len() + extra + v.name.len() + fold.len() + 2 > MAX_BYTES
            {
                state.limited = true;
                break 'next;
            }
            if first {
                body.push('\t');
                body.push_str(parent);
                body.push('\n');
                first = false;
            }
            body.push_str(&v.name);
            body.push('\t');
            body.push_str(fold);
            body.push('\n');
            state.entries += 1;
            if v.is_folder() {
                if todo.len() >= 32_768 {
                    state.limited = true;
                    state.skipped += 1;
                } else {
                    todo.push(v.path);
                }
            }
            if state.entries.is_multiple_of(1024) {
                if progress.elapsed() >= Duration::from_millis(120) {
                    tick(state.entries);
                    progress = Instant::now();
                }
                std::thread::yield_now();
            }
        }
    }
    Ok(body)
}

impl Library {
    /// Speculative hits are ranked separately. A live walk still runs and
    /// can discover files added since the last index generation.
    pub(crate) fn candidates(
        &self,
        q: &Query,
        roots: &[PathBuf],
        cap: usize,
        time: Duration,
        control: &ScanControl,
    ) -> Vec<(Hit, Item)> {
        if cap == 0 || time.is_zero() || q.filtered_only() || q.needs_content() || control.stopped()
        {
            return vec![];
        }
        let start = Instant::now();
        let Ok(Some(data)) = self.snapshot() else {
            return vec![];
        };
        let mut shortlist = BinaryHeap::new();
        let mut parent = "";
        let limit = cap.saturating_mul(5).clamp(48, 1024);
        for (i, line) in data.lines.split_terminator('\n').enumerate() {
            if i.is_multiple_of(512) && (control.stopped() || start.elapsed() > time.mul_f32(0.8)) {
                break;
            }
            let Some((name, key)) = line.split_once('\t') else {
                parent = "";
                continue;
            };
            if name.is_empty() {
                parent = key;
                continue;
            }
            if parent.is_empty() {
                continue;
            }
            let Some(score) = q.name_hit(if key.is_empty() { name } else { key }) else {
                continue;
            };
            if score == Hit::Similar {
                continue;
            }
            let hit = (score, name.len(), name, parent);
            if shortlist.len() < limit {
                shortlist.push(hit);
            } else if let Some(mut tail) = shortlist.peek_mut()
                && hit < *tail
            {
                *tail = hit;
            }
        }
        let mut seen = HashSet::new();
        let mut directories = HashMap::new();
        let mut results = Vec::new();
        for (_, _, name, dir) in shortlist.into_sorted_vec() {
            if control.stopped() || start.elapsed() > time {
                break;
            }
            if names::validate(name).is_err() {
                continue;
            }
            if !*directories.entry(dir).or_insert_with(|| {
                let p = Path::new(dir);
                data.status.roots.iter().any(|root| equal_or_under(p, root))
                    && roots.iter().any(|root| equal_or_under(p, root))
                    && accessible(p)
            }) {
                continue;
            }
            let path = Path::new(dir).join(name);
            if !seen.insert(path.clone()) {
                continue;
            }
            let Ok(item) = Item::from_path(path) else {
                continue;
            };
            if item.link() || item.hidden() || item.online_only() {
                continue;
            }
            if let Some(hit) = q.metadata_hit(&item) {
                results.push((hit, item));
                if results.len() == cap {
                    break;
                }
            }
        }
        results
    }
}

// File manager only. There is no resident service. A notification wakes a
// single worker, never the renderer. A full channel already means "dirty".
use std::sync::{
    atomic::{AtomicBool, Ordering},
    mpsc,
};
pub struct Monitor {
    signal: mpsc::SyncSender<()>,
    changed: Arc<AtomicBool>,
    done: ScanControl,
}
impl Drop for Monitor {
    fn drop(&mut self) {
        self.done.cancel();
        let _ = self.signal.try_send(());
    }
}
impl Monitor {
    pub fn refresh(&self) {
        self.changed.store(true, Ordering::Release);
        let _ = self.signal.try_send(());
    }
}
static NOT_WATCHING: AtomicBool = AtomicBool::new(false);
pub fn unavailable() -> bool {
    NOT_WATCHING.load(Ordering::Relaxed)
}

impl Library {
    pub fn monitor(&self) -> std::io::Result<Monitor> {
        self.monitor_at(Duration::from_secs(30), true)
    }
    fn monitor_at(&self, period: Duration, rescan: bool) -> std::io::Result<Monitor> {
        let (signal, rx) = mpsc::sync_channel(1);
        let changed = Arc::new(AtomicBool::new(true));
        let done = ScanControl::default();
        let handle = Monitor {
            signal: signal.clone(),
            changed: changed.clone(),
            done: done.clone(),
        };
        let lib = self.clone();
        std::thread::Builder::new()
            .name("folder-updates".into())
            .spawn(move || {
                let mut listener = None;
                let mut next = None;
                let mut allow = Instant::now();
                let mut first = true;
                while !done.stopped() {
                    if changed.swap(false, Ordering::AcqRel) {
                        drop(listener.take());
                        NOT_WATCHING.store(false, Ordering::Relaxed);
                        next = None;
                        if let Ok(current) = lib.status()
                            && current.auto
                            && !current.roots.is_empty()
                        {
                            listener = lib.subscribe(&current, signal.clone()).ok();
                            if listener.is_none() {
                                NOT_WATCHING.store(true, Ordering::Relaxed);
                            }
                            // Catch changes made while Files wasn't running.
                            if rescan && first {
                                next = Some(Instant::now() + Duration::from_secs(4));
                            }
                        }
                        first = false;
                    }
                    let wait = next.map_or(Duration::from_secs(86400), |v: Instant| {
                        v.saturating_duration_since(Instant::now())
                    });
                    if wait.is_zero() {
                        next = None;
                        if let Ok(state) = lib.status()
                            && state.auto
                            && !state.roots.is_empty()
                            && !done.stopped()
                        {
                            match lib.update(state.revision, Edit::Rebuild, &done, |_| {}) {
                                Ok(_) => {}
                                Err(_) => {
                                    NOT_WATCHING.store(true, Ordering::Relaxed);
                                }
                            }
                            allow = Instant::now() + period;
                        }
                    } else if rx.recv_timeout(wait).is_ok() && listener.is_some() && next.is_none()
                    {
                        next = Some(allow.max(Instant::now() + Duration::from_millis(1200)));
                    }
                }
            })?;
        Ok(handle)
    }

    fn subscribe(
        &self,
        state: &Status,
        pulse: mpsc::SyncSender<()>,
    ) -> Result<notify::RecommendedWatcher> {
        use notify::{EventKind, Watcher, event::ModifyKind};
        let own = self.0.parent().map(Path::to_path_buf);
        let mut watcher =
            notify::recommended_watcher(move |change: notify::Result<notify::Event>| {
                if let Ok(change) = change {
                    if !matches!(
                        change.kind,
                        EventKind::Create(_)
                            | EventKind::Remove(_)
                            | EventKind::Modify(ModifyKind::Name(_))
                            | EventKind::Any
                            | EventKind::Other
                    ) && !change.need_rescan()
                    {
                        return;
                    }
                    if !change.paths.is_empty()
                        && own
                            .as_ref()
                            .is_some_and(|dir| change.paths.iter().all(|p| equal_or_under(p, dir)))
                    {
                        return;
                    }
                }
                let _ = pulse.try_send(());
            })?;
        for path in &state.roots {
            if !accessible(path)
                || watcher
                    .watch(path, notify::RecursiveMode::Recursive)
                    .is_err()
            {
                NOT_WATCHING.store(true, Ordering::Relaxed);
            }
        }
        Ok(watcher)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> (tempfile::TempDir, Library, PathBuf) {
        // The default Windows temporary path sits inside a hidden AppData.
        let d = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let lib = Library(d.path().join("profile").join("files.mdi"));
        let root = d.path().join("搜索 演示");
        fs::create_dir(&root).unwrap();
        (d, lib, root)
    }
    #[test]
    #[ignore = "uses a real local Windows filesystem watcher in an isolated folder"]
    fn live_index_refresh_and_disable() {
        let (_dir, lib, root) = sample();
        let control = ScanControl::default();
        let h = lib
            .update(0, Edit::Include(root.clone()), &control, |_| {})
            .unwrap();
        let h = lib
            .update(h.revision, Edit::Automatic(true), &control, |_| {})
            .unwrap();
        let watch = lib.monitor_at(Duration::from_millis(60), false).unwrap();
        let wait_next = |rev: u64| {
            let start = Instant::now();
            let mut h;
            loop {
                std::thread::sleep(Duration::from_millis(50));
                h = lib.status().unwrap();
                if h.revision != rev {
                    break;
                }
                assert!(
                    start.elapsed() < Duration::from_secs(9),
                    "no filesystem notification"
                );
            }
            eprintln!(
                "name refresh in {:?}, {} entries",
                start.elapsed(),
                h.entries
            );
            h
        };
        std::thread::sleep(Duration::from_millis(420));
        let one = root.join("one.txt");
        let two = root.join("two.txt");
        fs::write(&one, "a").unwrap();
        let h = wait_next(h.revision);
        assert_eq!(h.entries, 1);
        fs::rename(&one, &two).unwrap();
        let h = wait_next(h.revision);
        assert!(lib.snapshot().unwrap().unwrap().lines.contains("two.txt"));
        fs::remove_file(&two).unwrap();
        let h = wait_next(h.revision);
        assert_eq!(h.entries, 0);
        let off = lib
            .update(h.revision, Edit::Automatic(false), &control, |_| {})
            .unwrap();
        watch.refresh();
        fs::write(&two, "b").unwrap();
        std::thread::sleep(Duration::from_millis(1800));
        assert_eq!(off.revision, lib.status().unwrap().revision);
        assert!(two.is_file());
        drop(watch);
    }
    #[test]
    #[ignore = "synthetic 100k index with a real local target at the end"]
    fn hundred_thousand_priority_search() {
        use std::fmt::Write as _;
        let (_dir, lib, root) = sample();
        fs::create_dir_all(lib.0.parent().unwrap()).unwrap();
        let status = Status {
            revision: 1,
            roots: vec![root.clone()],
            updated: 1,
            entries: 100_000,
            ..Default::default()
        };
        let mut body = format!(
            "{MAGIC}{}\n\t{}\n",
            serde_json::to_string(&status).unwrap(),
            root.display()
        );
        for i in 0..99_999 {
            writeln!(body, "产品设计-{i:05}.pdf\t").unwrap();
        }
        let name = "最终版 方案.pdf";
        body.push_str(&format!("{name}\t\n"));
        fs::write(&lib.0, &body).unwrap();
        fs::write(root.join(name), "sample").unwrap();
        let control = ScanControl::default();
        let query = Query::parse("最终版 ext:pdf").unwrap();
        let mut times = Vec::new();
        for _ in 0..32 {
            let t = Instant::now();
            let found = lib.candidates(&query, &status.roots, 6, Duration::from_secs(3), &control);
            times.push(t.elapsed());
            assert_eq!(found.len(), 1);
            assert_eq!(found[0].1.name, name);
        }
        let cold = times.remove(0);
        times.sort_unstable();
        eprintln!(
            "100k priority list: cold {cold:?} p50 {:?} p95 {:?}",
            times[15], times[29]
        );
        let cancelled = ScanControl::default();
        cancelled.cancel();
        assert!(
            lib.candidates(&query, &status.roots, 6, Duration::from_secs(3), &cancelled)
                .is_empty()
        );
        assert!(
            lib.candidates(&query, &status.roots, 6, Duration::ZERO, &control)
                .is_empty()
        );
    }
    #[test]
    fn stale_index_does_not_leak_deleted_moved_or_hidden_items() {
        let (_d, lib, root) = sample();
        let folder = root.join("子目录");
        fs::create_dir(&folder).unwrap();
        let a = folder.join("产品方案 2.TXT");
        let b = folder.join("产品方案 3.TXT");
        let c = folder.join("old.TXT");
        for p in [&a, &b, &c] {
            fs::write(p, "this must never be stored").unwrap();
        }
        let control = ScanControl::default();
        let result = lib
            .update(0, Edit::Include(root.clone()), &control, |_| {})
            .unwrap();
        let rev = result.revision;
        assert_eq!(result.entries, 4);
        assert!(lib.update(0, Edit::Rebuild, &control, |_| {}).is_err());
        assert!(
            lib.update(rev, Edit::Include(folder.clone()), &control, |_| {})
                .is_err()
        );
        assert!(!fs::read_to_string(&lib.0).unwrap().contains("this must"));
        let query = |text: &str| {
            lib.candidates(
                &Query::parse(text).unwrap(),
                std::slice::from_ref(&root),
                16,
                Duration::from_secs(5),
                &control,
            )
        };
        assert_eq!(query("方案 ext:txt").len(), 2);
        assert_eq!(query("old").len(), 1);
        fs::remove_file(&c).unwrap();
        fs::write(&b, "two").unwrap();
        assert_eq!(query("产品方案 3")[0].1.size, 3);
        assert!(query("old").is_empty());
        assert!(query("方案 content:this").is_empty());
        let stopped = ScanControl::default();
        stopped.cancel();
        assert!(lib.update(rev, Edit::Rebuild, &stopped, |_| {}).is_err());
        assert_eq!(lib.status().unwrap().revision, rev);
        let renamed = root.join("改名");
        fs::rename(&folder, &renamed).unwrap();
        assert!(query("方案").is_empty());
        let rev = lib
            .update(rev, Edit::Automatic(true), &control, |_| {})
            .unwrap()
            .revision;
        assert_eq!(query("方案").len(), 2);
        // A malformed parent and name must never be trusted.
        let mut raw = fs::read_to_string(&lib.0).unwrap();
        raw.push_str(&format!(
            "\t{}\n..\\bogus\t\n\t\\\\test\\remote\nbogus.txt\t\n",
            root.display()
        ));
        fs::write(&lib.0, raw).unwrap();
        assert!(query("bogus").is_empty());
        assert!(lib.status().unwrap().auto);
        lib.update(rev, Edit::Exclude(root), &control, |_| {})
            .unwrap();
        assert!(!lib.0.exists());
    }
}
