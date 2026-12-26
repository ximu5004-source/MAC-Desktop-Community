//! On-demand name index for large local folders. Only complete enumerations
//! are published. Search candidates are always stat'ed before being returned,
//! so the index never supplies a size, timestamp, file type or user action.
use crate::{Item, Query, jobs::filesystem_id};
use std::{
    collections::HashMap,
    ffi::OsString,
    fs, io,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HANDLE, WAIT_TIMEOUT},
        Storage::FileSystem::{
            FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_REPARSE_POINT, FILE_NOTIFY_CHANGE_ATTRIBUTES,
            FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME, FindCloseChangeNotification,
            FindFirstChangeNotificationW, GetDriveTypeW,
        },
        System::Threading::WaitForSingleObject,
    },
    core::HSTRING,
};

const MIN_ITEMS: usize = 128;
const MAX_BYTES: usize = 24 * 1024 * 1024;
const MAX_PAGES: usize = 96;
const EXPIRE: Duration = Duration::from_secs(120);

/// One non-recursive notification, shared safely by simultaneous readers.
/// No event dispatch loop or driver, and never acknowledge/reset a change.
struct Watch(isize);
impl Watch {
    fn new(folder: &Path) -> Option<Self> {
        let handle = unsafe {
            FindFirstChangeNotificationW(
                &HSTRING::from(folder),
                false,
                FILE_NOTIFY_CHANGE_FILE_NAME
                    | FILE_NOTIFY_CHANGE_DIR_NAME
                    | FILE_NOTIFY_CHANGE_ATTRIBUTES,
            )
        }
        .ok()?;
        (!handle.is_invalid()).then_some(Self(handle.0 as isize))
    }
    fn unchanged(&self) -> bool {
        unsafe { WaitForSingleObject(HANDLE(self.0 as _), 0) == WAIT_TIMEOUT }
    }
}
impl Drop for Watch {
    fn drop(&mut self) {
        unsafe {
            let _ = FindCloseChangeNotification(HANDLE(self.0 as _));
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Stamp(u64, u64);
fn stamp(folder: &Path) -> Option<Stamp> {
    let md = fs::symlink_metadata(folder).ok()?;
    if !md.is_dir()
        || md.file_attributes() & (FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_OFFLINE).0 != 0
    {
        return None;
    }
    Some(Stamp(md.creation_time(), md.last_write_time()))
}
struct Name {
    name: OsString,
    folded: Box<str>,
    folder: bool,
}
struct Page {
    watched: Watch,
    identity: (u64, [u8; 16]),
    stamp: Stamp,
    bytes: usize,
    names: Vec<Name>,
}
impl Page {
    fn current(&self, folder: &Path) -> bool {
        self.watched.unchanged()
            && stamp(folder) == Some(self.stamp)
            && filesystem_id(folder) == Some(self.identity)
            && self.watched.unchanged()
    }
}

#[derive(Default)]
struct Cache {
    pages: HashMap<PathBuf, (Instant, Arc<Page>)>,
    cleanup: bool,
}
static CACHE: LazyLock<Mutex<Cache>> = LazyLock::new(Default::default);

fn take_page(dir: &Path) -> Option<Arc<Page>> {
    let page = {
        let mut cache = CACHE.lock().ok()?;
        let (seen, page) = cache.pages.get_mut(dir)?;
        if seen.elapsed() >= EXPIRE {
            cache.pages.remove(dir);
            return None;
        }
        *seen = Instant::now();
        page.clone()
    };
    // Disk I/O and waits are outside the shared lock.
    if page.current(dir) {
        Some(page)
    } else {
        let mut cache = CACHE.lock().ok()?;
        if cache
            .pages
            .get(dir)
            .is_some_and(|(_, old)| Arc::ptr_eq(old, &page))
        {
            cache.pages.remove(dir);
        }
        None
    }
}
fn trim() {
    loop {
        std::thread::sleep(Duration::from_secs(30));
        let Ok(mut cache) = CACHE.lock() else { return };
        cache.pages.retain(|_, (seen, _)| seen.elapsed() < EXPIRE);
        if cache.pages.is_empty() {
            cache.cleanup = false;
            return;
        }
    }
}
fn install(dir: &Path, page: Page) {
    if !page.current(dir) || page.bytes > MAX_BYTES {
        return;
    }
    let Ok(mut cache) = CACHE.lock() else { return };
    if !cache.cleanup {
        if std::thread::Builder::new()
            .name("file-name-expiry".into())
            .spawn(trim)
            .is_err()
        {
            return;
        }
        cache.cleanup = true;
    }
    cache.pages.remove(dir);
    let mut total = page.bytes + cache.pages.values().map(|(_, p)| p.bytes).sum::<usize>();
    while cache.pages.len() >= MAX_PAGES || total > MAX_BYTES {
        let Some(old) = cache
            .pages
            .iter()
            .min_by_key(|(_, v)| v.0)
            .map(|(k, _)| k.clone())
        else {
            break;
        };
        if let Some((_, p)) = cache.pages.remove(&old) {
            total = total.saturating_sub(p.bytes);
        }
    }
    cache
        .pages
        .insert(dir.to_owned(), (Instant::now(), Arc::new(page)));
}

struct Build {
    first: Stamp,
    names: Vec<Name>,
    folders: usize,
    strings: usize,
    token: Option<(Watch, (u64, [u8; 16]))>,
}
impl Build {
    fn start(folder: &Path) -> Option<Self> {
        Some(Self {
            first: stamp(folder)?,
            names: Vec::new(),
            folders: 0,
            strings: 0,
            token: None,
        })
    }
    fn record(&mut self, dir: &Path, item: &Item) -> bool {
        let Some(name) = item.path.file_name() else {
            return false;
        };
        self.folders += usize::from(item.is_folder());
        self.strings += name.len() + item.folded.len() + 32;
        if self.strings + self.names.capacity() * size_of::<Name>() > MAX_BYTES {
            return false;
        }
        self.names.push(Name {
            name: name.to_owned(),
            folded: item.folded.as_str().into(),
            folder: item.is_folder(),
        });
        if self.names.len() == MIN_ITEMS {
            // No persistent watch or ID request for small directories.
            let Some(w) = Watch::new(dir) else {
                return false;
            };
            let Some(id) = filesystem_id(dir) else {
                return false;
            };
            if stamp(dir) != Some(self.first) {
                return false;
            }
            self.token = Some((w, id))
        }
        true
    }
    fn finish(self, dir: &Path) {
        let Some((watched, identity)) = self.token else {
            return;
        };
        if self.folders * 8 > self.names.len() {
            return;
        }
        install(
            dir,
            Page {
                watched,
                identity,
                stamp: self.first,
                bytes: self.strings
                    + self.names.capacity() * size_of::<Name>()
                    + dir.as_os_str().len()
                    + 320,
                names: self.names,
            },
        );
    }
}

enum Source {
    New(Box<fs::ReadDir>, Option<Build>),
    Warm(Arc<Page>, usize),
}
pub(crate) struct Entries<'a> {
    source: Source,
    dir: &'a Path,
    query: &'a Query,
}
pub(crate) fn supported(root: &Path) -> bool {
    let drive = root.as_os_str().as_encoded_bytes();
    if drive.get(1) != Some(&b':') || !root.is_absolute() || super::scan::network_location(root) {
        return false;
    }
    let d = format!("{}:\\", drive[0] as char);
    matches!(unsafe { GetDriveTypeW(&HSTRING::from(d)) }, 3 | 6)
}
impl<'a> Entries<'a> {
    pub(crate) fn open(dir: &'a Path, query: &'a Query, enabled: bool) -> io::Result<Self> {
        let warmed = enabled.then(|| take_page(dir)).flatten();
        if let Some(page) = warmed.as_ref() {
            // Reopening many individual files costs more than enumerating a
            // dense match. Sample evenly and fall back in that case.
            let mut sample = page.names.iter().step_by((page.names.len() / 80).max(1));
            if sample
                .by_ref()
                .filter(|n| n.folder || query.name_hit(&n.folded).is_some())
                .take(8)
                .count()
                < 8
            {
                return Ok(Self {
                    source: Source::Warm(page.clone(), 0),
                    dir,
                    query,
                });
            }
        }
        let builder = if enabled && warmed.is_none() {
            Build::start(dir)
        } else {
            None
        };
        Ok(Self {
            dir,
            query,
            source: Source::New(Box::new(fs::read_dir(dir)?), builder),
        })
    }
    pub(crate) fn warmed(&self) -> bool {
        matches!(self.source, Source::Warm(..))
    }
}
impl Iterator for Entries<'_> {
    type Item = io::Result<Option<Item>>;
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.source {
            Source::New(iter, builder) => {
                let Some(entry) = iter.next() else {
                    if let Some(table) = builder.take() {
                        table.finish(self.dir)
                    }
                    return None;
                };
                let file = entry.and_then(Item::from_entry);
                if let Some(table) = builder
                    && !file.as_ref().is_ok_and(|f| table.record(self.dir, f))
                {
                    *builder = None;
                }
                Some(file.map(Some))
            }
            Source::Warm(page, index) => {
                let item = page.names.get(*index)?;
                *index += 1;
                if !item.folder && self.query.name_hit(&item.folded).is_none() {
                    return Some(Ok(None));
                }
                Some(Item::from_path(self.dir.join(&item.name)).map(Some))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ScanControl, Scope, Search, Summary};
    fn find(p: &Path, term: &str) -> (Vec<Item>, Summary) {
        Search::new(p, Scope::Subfolders, Query::parse(term).unwrap())
            .best(60, &ScanControl::default())
    }
    fn sample(count: usize) -> tempfile::TempDir {
        let root = tempfile::tempdir().unwrap();
        for n in 0..count {
            fs::File::create(root.path().join(format!("色样设计 № {n:05}.txt"))).unwrap();
        }
        root
    }
    #[test]
    fn rechecks_metadata_and_forgets_stale_names() {
        let tmp = sample(325);
        let p = tmp.path();
        if !supported(p) {
            return;
        }
        let name = p.join("特定文件.doc");
        let child = p.join("文稿");
        fs::create_dir(&child).unwrap();
        fs::write(&name, "before").unwrap();
        let first = find(p, "特定文件");
        assert_eq!(first.0[0].size, 6);
        let repeated = find(p, "特定文件");
        assert_eq!(repeated.1.indexed, 327);
        assert_eq!(first.0, repeated.0);
        fs::write(&name, "changed").unwrap();
        assert_eq!(find(p, "特定文件").0[0].size, 7);
        let new = p.join("新名称.txt");
        fs::rename(&name, &new).unwrap();
        assert_eq!(find(p, "新名称").0[0].path, new);
        assert!(find(p, "特定文件").0.is_empty());
        fs::remove_file(&new).unwrap();
        let nested = child.join("新名称.txt");
        fs::write(&nested, "ok").unwrap();
        let (r, _) = find(p, "新名称");
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].path, nested);
        let unsaved = p.join("临时方案.pdf");
        fs::write(&unsaved, []).unwrap();
        assert_eq!(find(p, "临时方案").0[0].path, unsaved);
        assert_eq!(find(p, "*.txt").1.found, 326);
    }
    #[test]
    fn cancelled_enumeration_is_never_reused() {
        let tmp = sample(184);
        let p = tmp.path();
        let q = Query::parse("色样").unwrap();
        let limited = Search::new(p, Scope::Subfolders, q).with_limit(152);
        assert!(limited.best(3, &ScanControl::default()).1.incomplete);
        assert!(take_page(p).is_none());
        let search = find(p, "设计");
        assert_eq!(search.1.found, 184);
        assert_eq!(search.1.indexed, 0);
        // An all-match query must use an ordinary enumeration.
        assert_eq!(find(p, "设计").1.indexed, 0);
        assert!(!supported(Path::new(r"\\server\share\folder")));
    }
    #[test]
    #[ignore = "creates 20,011 files in an isolated temporary directory"]
    fn large_local_name_search() {
        let sample = sample(20_011);
        let p = sample.path();
        assert!(supported(p));
        let term = "'15781";
        let (cold, stats) = find(p, term);
        assert_eq!(cold.len(), 1);
        let mut laps = Vec::new();
        for _ in 0..64 {
            let (hits, summary) = find(p, term);
            assert_eq!(hits, cold);
            assert_eq!(summary.indexed, 20011);
            laps.push(summary.elapsed.as_micros())
        }
        laps.sort_unstable();
        println!(
            "entries={} cold_us={} warm_p50_us={} p95_us={} index_bytes={}",
            stats.examined,
            stats.elapsed.as_micros(),
            laps[32],
            laps[60],
            take_page(p).unwrap().bytes
        );
        let replacement = p.join("重新命名 15781 元素.txt");
        fs::rename(&cold[0].path, &replacement).unwrap();
        assert_eq!(find(p, term).0[0].path, replacement);
    }
}
