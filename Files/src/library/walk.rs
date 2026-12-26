//! One compact parent header per directory. An optional file ID is meaningful
//! only on the volume whose journal cursor appears in the same snapshot.
use super::*;
use std::fmt::Write as _;

const CHANGE_LIMIT: usize = 8192;
const PENDING_LIMIT: usize = 65_536;

struct Writer<'a, F> {
    state: &'a mut Status,
    stop: &'a ScanControl,
    private: Option<&'a Path>,
    tick: F,
    progress: Instant,
    body: String,
}

fn allowed(state: &Status, dir: &Path, private: Option<&Path>) -> bool {
    !private.is_some_and(|p| equal_or_under(dir, p)) && !state.omits(dir)
}

fn location(line: &str) -> Option<(&str, Option<u64>)> {
    let value = line.strip_prefix('\t')?;
    Some(match value.split_once('\t') {
        Some((p, id)) => (p, Some(id.parse().ok()?)),
        None => (value, None),
    })
}
fn key(path: &Path) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.make_ascii_lowercase();
    name.into()
}
#[derive(Default)]
struct Changes(HashMap<PathBuf, (PathBuf, bool)>);
impl Changes {
    fn insert(&mut self, dir: PathBuf, recursive: bool) -> Result<()> {
        self.0.entry(key(&dir)).or_insert((dir, false)).1 |= recursive;
        ensure!(self.0.len() <= CHANGE_LIMIT, "变动较多，需要完整更新");
        Ok(())
    }
    fn covers(&self, dir: &Path) -> bool {
        let path = key(dir);
        self.0.contains_key(&path)
            || path
                .ancestors()
                .skip(1)
                .any(|p| self.0.get(p).is_some_and(|item| item.1))
    }
    fn minimal(self) -> Vec<(PathBuf, bool)> {
        let mut result = Vec::new();
        for (k, change) in &self.0 {
            if !k
                .ancestors()
                .skip(1)
                .any(|p| self.0.get(p).is_some_and(|parent| parent.1))
            {
                result.push(change.clone());
            }
        }
        result.sort_unstable();
        result
    }
}

fn plan(
    state: &mut Status,
    old: &Data,
    events: Vec<(PathBuf, bool)>,
    stop: &ScanControl,
) -> Result<Changes> {
    ensure!(
        !state.limited && state.revision == old.status.revision,
        "需要完整更新"
    );
    let mut dirty = Changes::default();
    // Without a live watcher, every root must have a continuous journal.
    if events.is_empty() {
        ensure!(
            state
                .roots
                .iter()
                .all(|r| state.cursors.iter().any(|c| &c.root == r)),
            "已离线"
        );
    }
    for (dir, all) in events {
        ensure!(local(&dir), "范围变动");
        if state.includes(&dir) {
            dirty.insert(dir, all)?;
        }
    }
    let mut sources = Vec::new();
    for cursor in &state.cursors {
        sources.push(journal::Volume::open(&cursor.root)?.changes(cursor, stop)?);
    }
    if !sources.is_empty() {
        for (i, line) in old.lines.lines().enumerate() {
            if i.is_multiple_of(2048) {
                ensure!(!stop.stopped(), "已取消");
            }
            if let Some((dir, Some(id))) = location(line) {
                let dir = Path::new(dir);
                if let Some(recursive) = sources.iter().find_map(|(cursor, set)| {
                    set.get(&id).filter(|_| equal_or_under(dir, &cursor.root))
                }) {
                    ensure!(local(dir) && state.includes(dir), "索引目录无效");
                    dirty.insert(dir.into(), *recursive)?;
                }
            }
        }
    }
    state.cursors = sources.into_iter().map(|(cursor, _)| cursor).collect();
    Ok(dirty)
}
impl<F: FnMut(usize)> Writer<'_, F> {
    fn pause(&mut self) -> Result<()> {
        ensure!(!self.stop.stopped(), "已取消，保留原有索引");
        if self.progress.elapsed() >= Duration::from_millis(120) {
            (self.tick)(self.state.entries);
            self.progress = Instant::now();
        }
        std::thread::yield_now();
        Ok(())
    }
    fn copy_unchanged(&mut self, old: &Data, changes: &Changes) -> Result<()> {
        let mut keep = false;
        let mut total = 0;
        self.body.reserve(old.lines.len());
        for (i, line) in old.lines.lines().enumerate() {
            if i.is_multiple_of(4096) {
                self.pause()?;
            }
            if line.starts_with('\t') {
                let (dir, _) = location(line).context("目录记录无效")?;
                keep = !changes.covers(Path::new(dir));
            } else {
                total += 1;
            }
            if keep {
                self.body.push_str(line);
                self.body.push('\n');
                if !line.starts_with('\t') {
                    self.state.entries += 1;
                }
            }
        }
        ensure!(total == old.status.entries, "记录数已变动");
        Ok(())
    }

    fn add(&mut self, name: &str, folded: &str) -> bool {
        let fold = if folded == name { "" } else { folded };
        if self.state.entries >= LIMIT || self.body.len() + name.len() + fold.len() + 2 > MAX_BYTES
        {
            self.state.limited = true;
            return false;
        }
        self.body.push_str(name);
        self.body.push('\t');
        self.body.push_str(fold);
        self.body.push('\n');
        self.state.entries += 1;
        true
    }

    // A directory re-open is required even if we have its names in memory.
    // This keeps enumeration within the user's current access permissions.
    fn walk(
        &mut self,
        root: PathBuf,
        recursive: bool,
        mut tree: Option<journal::Tree>,
    ) -> Result<()> {
        let serial = tree.as_ref().map(|t| t.cursor.serial).or_else(|| {
            self.state
                .cursors
                .iter()
                .find(|c| equal_or_under(&root, &c.root))
                .map(|c| c.serial)
        });
        let mut todo = vec![(root, None)];
        while let Some((dir, expected)) = todo.pop() {
            ensure!(!self.stop.stopped(), "已取消，保留原有索引");
            let Some(parent) = dir.to_str() else {
                self.state.skipped += 1;
                continue;
            };
            if !Item::from_path(dir.clone()).is_ok_and(|d| {
                d.is_folder()
                    && !d.link()
                    && !d.online_only()
                    && (!d.hidden() || dir.parent().is_none())
            }) {
                self.state.skipped += 1;
                continue;
            }
            let id = if let Some(serial) = serial {
                let Some((volume, id)) = journal::directory_id(&dir) else {
                    self.state.skipped += 1;
                    continue;
                };
                if volume != serial || expected.is_some_and(|old| old != id) {
                    self.state.skipped += 1;
                    continue;
                }
                Some(id)
            } else {
                None
            };
            if self.body.len() + parent.len() + 23 > MAX_BYTES {
                self.state.limited = true;
                return Ok(());
            }
            if let Some(id) = id {
                writeln!(self.body, "\t{parent}\t{id}")?;
            } else {
                writeln!(self.body, "\t{parent}")?;
            }
            if let (Some(t), Some(id)) = (tree.as_mut(), id) {
                for entry in t.children.remove(&id).unwrap_or_default() {
                    let folded = entry.name.to_lowercase();
                    if matches!(
                        folded.as_str(),
                        "$recycle.bin" | "system volume information"
                    ) || names::validate(&entry.name).is_err()
                    {
                        self.state.skipped += 1;
                        continue;
                    }
                    let child = entry.directory.map(|_| dir.join(&entry.name));
                    if child
                        .as_ref()
                        .is_some_and(|p| !allowed(self.state, p, self.private))
                    {
                        self.state.skipped += 1;
                        continue;
                    }
                    if !self.add(&entry.name, &folded) {
                        return Ok(());
                    }
                    if let Some(child) = child
                        && recursive
                    {
                        if todo.len() >= PENDING_LIMIT {
                            self.state.limited = true;
                            return Ok(());
                        }
                        todo.push((child, entry.directory));
                    }
                    if self.state.entries.is_multiple_of(1024) {
                        self.pause()?;
                    }
                }
                continue;
            }
            let Ok(list) = fs::read_dir(&dir) else {
                self.state.skipped += 1;
                continue;
            };
            for entry in list {
                ensure!(!self.stop.stopped(), "已取消，保留原有索引");
                let Ok(item) = entry.and_then(Item::from_entry) else {
                    self.state.skipped += 1;
                    continue;
                };
                if item.hidden()
                    || item.link()
                    || item.online_only()
                    || matches!(
                        item.folded.as_str(),
                        "$recycle.bin" | "system volume information"
                    )
                    || item.name.contains(['\n', '\t', '\r'])
                    || item.path.to_str().is_none()
                    || (item.is_folder() && !allowed(self.state, &item.path, self.private))
                {
                    self.state.skipped += 1;
                    continue;
                }
                if !self.add(&item.name, &item.folded) {
                    return Ok(());
                }
                if recursive && item.is_folder() {
                    if todo.len() >= PENDING_LIMIT {
                        self.state.limited = true;
                        return Ok(());
                    }
                    todo.push((item.path, None));
                }
                if self.state.entries.is_multiple_of(1024) {
                    self.pause()?;
                }
            }
        }
        Ok(())
    }
}

pub(super) fn build(
    state: &mut Status,
    stop: &ScanControl,
    tick: impl FnMut(usize),
    private: Option<&Path>,
    old: Option<&Data>,
    events: Vec<(PathBuf, bool)>,
) -> Result<String> {
    let mut w = Writer {
        state,
        stop,
        tick,
        private,
        body: String::new(),
        progress: Instant::now(),
    };
    w.state.incremental = false;
    w.state.skipped = 0;
    w.state.entries = 0;
    if let Some(old) = old
        && let Ok(changes) = plan(w.state, old, events, stop)
        && w.copy_unchanged(old, &changes).is_ok()
    {
        for (dir, recursive) in changes.minimal() {
            if allowed(w.state, &dir, private) && accessible(&dir) {
                w.walk(dir, recursive, None)?;
                if w.state.limited {
                    break;
                }
            }
        }
        w.state.incremental = true;
        return Ok(w.body);
    }
    w.state.limited = false;
    w.state.entries = 0;
    w.body.clear();
    w.state.cursors.clear();
    let mut available = false;
    for root in w.state.roots.clone() {
        ensure!(!stop.stopped(), "已取消，保留原有索引");
        if !accessible(&root) || !allowed(w.state, &root, private) {
            w.state.skipped += 1;
            continue;
        }
        available = true;
        let mut tree = None;
        if w.state.fast
            && root.parent().is_none()
            && let Ok(data) =
                journal::Volume::open(&root).and_then(|v| v.enumerate(stop, &mut w.tick))
        {
            w.state.cursors.push(data.cursor.clone());
            tree = Some(data);
        }
        w.walk(root, true, tree)?;
        if w.state.limited {
            break;
        }
    }
    ensure!(available, "所选文件夹不可用或属于程序配置目录");
    Ok(w.body)
}
