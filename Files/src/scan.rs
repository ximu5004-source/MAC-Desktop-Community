//! Directory enumeration and cancellable, streaming search. Expensive calls
//! stay off the window thread. Directory junctions are listed but not followed.
use super::{Hit, Item, Query};
use serde::{Deserialize, Serialize};
use std::os::windows::ffi::OsStringExt;
use std::{
    collections::{BinaryHeap, HashSet, VecDeque},
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives, QueryDosDeviceW},
        System::Com::CoTaskMemFree,
        UI::Shell::{
            FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads, FOLDERID_Music,
            FOLDERID_Pictures, FOLDERID_Profile, FOLDERID_Videos, KF_FLAG_DONT_VERIFY,
            SHGetKnownFolderPath,
        },
    },
    core::{GUID, HSTRING},
};
pub fn known(id: &GUID) -> Option<PathBuf> {
    unsafe {
        let raw = SHGetKnownFolderPath(id, KF_FLAG_DONT_VERIFY, None).ok()?;
        let path = std::ffi::OsString::from_wide(raw.as_wide());
        CoTaskMemFree(Some(raw.0.cast()));
        Some(path.into())
    }
}
pub fn home() -> PathBuf {
    known(&FOLDERID_Profile)
        .or_else(|| std::env::var_os("USERPROFILE").map(PathBuf::from))
        .unwrap_or_else(|| PathBuf::from(r"C:\"))
}
pub fn locations() -> Vec<(&'static str, PathBuf)> {
    [
        ("桌面", FOLDERID_Desktop),
        ("下载", FOLDERID_Downloads),
        ("文稿", FOLDERID_Documents),
        ("图片", FOLDERID_Pictures),
        ("音乐", FOLDERID_Music),
        ("影片", FOLDERID_Videos),
        ("个人文件夹", FOLDERID_Profile),
    ]
    .into_iter()
    .filter_map(|(name, id)| known(&id).map(|p| (name, p)))
    .collect()
}
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Drive {
    Local,
    Removable,
    Remote,
    Optical,
    Other,
}
fn network_target(name: &str) -> bool {
    let n = name.to_ascii_lowercase();
    [
        r"\device\mup",
        r"\device\lanmanredirector",
        r"\device\webdavredirector",
        r"\device\rdr",
        r"\device\hgfs",
        r"\device\vboxminirdr",
        r"\??\unc\",
    ]
    .iter()
    .any(|s| n.starts_with(s))
}
/// Resolve a drive's DOS symbolic link without first touching an offline share.
pub fn network_location(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(prefix)) = path.components().next() else {
        return false;
    };
    let disk = match prefix.kind() {
        Prefix::UNC(_, _) | Prefix::VerbatimUNC(_, _) => return true,
        Prefix::Disk(v) | Prefix::VerbatimDisk(v) => v,
        _ => return false,
    };
    let mut buf = [0u16; 4096];
    let n = unsafe { QueryDosDeviceW(&HSTRING::from(format!("{}:", disk as char)), Some(&mut buf)) }
        as usize;
    if n == 0 {
        return false;
    }
    let s = &buf[..n.min(buf.len())];
    network_target(&String::from_utf16_lossy(
        &s[..s.iter().position(|c| *c == 0).unwrap_or(s.len())],
    ))
}
pub fn drives() -> Vec<(Drive, PathBuf)> {
    let bits = unsafe { GetLogicalDrives() };
    (0..26)
        .filter(|i| bits & (1 << i) != 0)
        .map(|i| {
            let root = format!("{}:\\", (b'A' + i as u8) as char);
            if network_location(Path::new(&root)) {
                return (Drive::Remote, PathBuf::from(root));
            }
            let kind = match unsafe { GetDriveTypeW(&HSTRING::from(&root)) } {
                3 | 6 => Drive::Local,
                2 => Drive::Removable,
                4 => Drive::Remote,
                5 => Drive::Optical,
                _ => Drive::Other,
            };
            (kind, PathBuf::from(root))
        })
        .collect()
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default, Serialize, Deserialize)]
pub enum Scope {
    Here,
    #[default]
    Subfolders,
    Computer,
}
impl Scope {
    pub fn title(self) -> &'static str {
        match self {
            Self::Here => "当前文件夹",
            Self::Subfolders => "包含子文件夹",
            Self::Computer => "这台电脑",
        }
    }
}

#[derive(Clone, Default)]
pub struct ScanControl(Arc<AtomicBool>);
impl ScanControl {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}
#[derive(Clone, Copy, Debug, Default)]
pub struct Summary {
    pub examined: u64,
    /// Entries checked via a live directory name index.
    pub indexed: u64,
    pub found: usize,
    pub similar: usize,
    pub unreadable: u32,
    pub skipped: u32,
    pub incomplete: bool,
    pub cancelled: bool,
    pub elapsed: Duration,
}
pub struct Search {
    roots: Vec<PathBuf>,
    scope: Scope,
    query: Query,
    hidden: bool,
    deadline: Option<Duration>,
    max_matches: usize,
    library: Option<crate::library::Library>,
    tried_index: bool,
}
fn identity(p: &Path) -> String {
    p.to_string_lossy()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_lowercase()
}
fn local(p: &Path) -> bool {
    let s = p.as_os_str().as_encoded_bytes();
    s.get(1) == Some(&b':')
}
impl Search {
    pub fn new(root: &Path, scope: Scope, query: Query) -> Self {
        let mut roots = vec![root.to_path_buf()];
        if scope == Scope::Computer {
            let disks = drives()
                .into_iter()
                .filter(|(d, _)| *d == Drive::Local)
                .map(|(_, p)| p)
                .collect::<Vec<_>>();
            let fixed = |p: &Path| local(p) && disks.iter().any(|d| p.starts_with(d));
            roots.retain(|p| fixed(p));
            roots.extend(locations().into_iter().map(|(_, p)| p).filter(|p| fixed(p)));
            roots.extend(disks);
        }
        let mut search = Self::roots(roots, scope, query);
        if scope == Scope::Computer {
            search.library = Some(Default::default());
        }
        search
    }
    pub fn roots(roots: Vec<PathBuf>, scope: Scope, query: Query) -> Self {
        Self {
            roots,
            scope,
            query,
            hidden: false,
            deadline: None,
            max_matches: 100_000,
            library: None,
            tried_index: false,
        }
    }
    pub fn with_hidden(mut self, t: bool) -> Self {
        self.hidden = t;
        self
    }
    pub fn with_deadline(mut self, t: Duration) -> Self {
        self.deadline = Some(t);
        self
    }
    pub fn with_limit(mut self, n: usize) -> Self {
        self.max_matches = n.max(1);
        self
    }
    fn priority_hits(&self, limit: usize, control: &ScanControl) -> Vec<(Hit, Item)> {
        if self.tried_index {
            return Vec::new();
        }
        let Some(lib) = &self.library else {
            return Vec::new();
        };
        let budget = Duration::from_millis(180);
        lib.candidates(
            &self.query,
            &self.roots,
            limit,
            self.deadline.unwrap_or(budget).min(budget),
            control,
        )
    }

    /// The desktop popover can answer immediately from the selected folders.
    /// Opening the file manager continues the full search.
    pub fn preview(mut self, limit: usize, control: &ScanControl) -> (Vec<Item>, Summary) {
        let start = Instant::now();
        let quick = self.priority_hits(limit, control);
        if !quick.is_empty() && !control.stopped() {
            let found = quick.len();
            return (
                quick.into_iter().map(|(_, item)| item).collect(),
                Summary {
                    indexed: found as u64,
                    examined: found as u64,
                    found,
                    incomplete: true,
                    elapsed: start.elapsed(),
                    ..Summary::default()
                },
            );
        }
        self.tried_index = true;
        self.deadline = self.deadline.map(|d| d.saturating_sub(start.elapsed()));
        let (items, mut stats) = self.best(limit, control);
        stats.elapsed = start.elapsed();
        (items, stats)
    }

    pub fn stream(
        &self,
        control: &ScanControl,
        mut progress: impl FnMut(Vec<(Hit, Item)>, Summary) -> bool,
    ) -> Summary {
        let start = Instant::now();
        let omitted = self
            .library
            .as_ref()
            .and_then(|lib| lib.status().ok())
            .filter(|s| !s.omitted.is_empty());
        let mut result = Summary::default();
        let mut queue = VecDeque::new();
        let mut visited = HashSet::new();
        for root in &self.roots {
            if !omitted.as_ref().is_some_and(|s| s.omits(root)) && visited.insert(identity(root)) {
                queue.push_back(root.clone())
            }
        }
        let mut seeded = HashSet::new();
        let sample = self.priority_hits(self.max_matches.min(128), control);
        if !sample.is_empty() && !control.stopped() {
            seeded.extend(sample.iter().map(|(_, item)| item.path.clone()));
            result.found = sample.len();
            result.indexed = sample.len() as u64;
            result.examined = result.indexed;
            result.elapsed = start.elapsed();
            result.incomplete = result.found >= self.max_matches;
            if !progress(sample, result) {
                result.cancelled = true;
            }
            if result.cancelled || result.incomplete {
                return result;
            }
        }
        let index_names = self.scope != Scope::Here
            && !self.query.filtered_only()
            && self.roots.iter().all(|p| crate::catalog::supported(p));
        let mut items = Vec::new();
        let mut next = start + Duration::from_millis(40);
        let mut every = 0;
        'walk: while let Some(dir) = queue.pop_front() {
            if control.stopped() {
                result.cancelled = true;
                break;
            }
            if self.deadline.is_some_and(|n| start.elapsed() >= n) {
                result.incomplete = true;
                break;
            }
            let listing = match crate::catalog::Entries::open(&dir, &self.query, index_names) {
                Ok(list) => list,
                Err(_) => {
                    result.unreadable += 1;
                    continue;
                }
            };
            let warmed = listing.warmed();
            for child in listing {
                if control.stopped() {
                    result.cancelled = true;
                    break 'walk;
                }
                if self.deadline.is_some_and(|n| start.elapsed() >= n) {
                    result.incomplete = true;
                    break 'walk;
                }
                result.examined += 1;
                if warmed {
                    result.indexed += 1
                }
                let entry = match child {
                    Ok(Some(v)) => v,
                    Ok(None) => continue,
                    Err(_) => {
                        result.unreadable += 1;
                        continue;
                    }
                };
                if (!self.hidden && entry.hidden())
                    || (entry.is_folder() && omitted.as_ref().is_some_and(|s| s.omits(&entry.path)))
                {
                    result.skipped += 1;
                    continue;
                }
                if entry.is_folder() && self.scope != Scope::Here {
                    let excluded = entry.link()
                        || entry.online_only()
                        || matches!(
                            entry.folded.as_str(),
                            "$recycle.bin" | "system volume information"
                        );
                    if excluded {
                        result.skipped += 1
                    } else if visited.insert(identity(&entry.path)) {
                        queue.push_back(entry.path.clone());
                    }
                }
                if !seeded.is_empty() && seeded.remove(&entry.path) {
                    result.examined -= 1;
                    result.indexed -= u64::from(warmed);
                    continue;
                }
                if let Some(hit) = self.query.hit(&entry) {
                    result.found += 1;
                    result.similar += usize::from(hit == Hit::Similar);
                    items.push((hit, entry));
                    if result.found >= self.max_matches {
                        result.incomplete = true;
                        break 'walk;
                    }
                }
                if items.len() >= 512 || Instant::now() >= next {
                    result.elapsed = start.elapsed();
                    if !progress(std::mem::take(&mut items), result) {
                        result.cancelled = true;
                        break 'walk;
                    }
                    next = Instant::now() + Duration::from_millis(110);
                }
                every += 1;
                if every == 2048 {
                    every = 0;
                    std::thread::yield_now();
                }
            }
        }
        result.elapsed = start.elapsed();
        if !result.cancelled && !progress(items, result) {
            result.cancelled = true;
        }
        result
    }

    /// Keep only the best k results. The desktop should not sort or retain
    /// hundreds of thousands of names for a six-item popup.
    pub fn best(&self, k: usize, control: &ScanControl) -> (Vec<Item>, Summary) {
        let mut best = BinaryHeap::new();
        if k == 0 {
            return (Vec::new(), Summary::default());
        }
        let dated = self.query.filtered_only();
        let info = self.stream(control, |batch, _| {
            for (score, item) in batch {
                let rank = Ranked { score, dated, item };
                if best.len() < k {
                    best.push(rank)
                } else if best.peek().is_some_and(|v| rank < *v) {
                    best.pop();
                    best.push(rank);
                }
            }
            true
        });
        (
            best.into_sorted_vec().into_iter().map(|v| v.item).collect(),
            info,
        )
    }
}
struct Ranked {
    score: Hit,
    dated: bool,
    item: Item,
}
impl PartialEq for Ranked {
    fn eq(&self, other: &Self) -> bool {
        self.cmp(other).is_eq()
    }
}
impl Eq for Ranked {}
impl PartialOrd for Ranked {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}
impl Ord for Ranked {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.score
            .cmp(&other.score)
            .then_with(|| self.dated.cmp(&other.dated))
            .then_with(|| {
                if self.dated {
                    other.item.modified.cmp(&self.item.modified)
                } else {
                    self.item.folded.len().cmp(&other.item.folded.len())
                }
            })
            .then_with(|| super::item::Order::Name.cmp(&self.item, &other.item))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn streaming_order_limits_and_cancel() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let sub = root.join("作品");
        fs::create_dir(&sub).unwrap();
        for name in ["README", "报告.txt", "报告.md", "报表评估报告.pdf"] {
            fs::write(sub.join(name), "金华 预览").unwrap();
        }
        fs::write(root.join("报告"), "文本").unwrap();
        let cancel = ScanControl::default();
        let find = |q: &str| {
            Search::roots(
                vec![sub.clone(), root.to_owned()],
                Scope::Subfolders,
                Query::parse(q).unwrap(),
            )
        };
        let (best, stats) = find("报告").best(2, &cancel);
        assert_eq!(best[0].name, "报告");
        assert_eq!(best.len(), 2);
        assert_eq!(stats.found, 4);
        assert_eq!(find(r#"content:"金华 预览""#).best(10, &cancel).0.len(), 3);
        assert_eq!(
            Search::new(root, Scope::Here, Query::parse("报告").unwrap())
                .best(5, &cancel)
                .0
                .len(),
            1
        );
        assert!(
            find("*")
                .with_deadline(Duration::ZERO)
                .best(1, &cancel)
                .1
                .incomplete
        );
        cancel.cancel();
        assert!(find("报告").best(6, &cancel).1.cancelled);
    }
    #[test]
    fn stops_enumeration_when_receiver_is_gone() {
        let dir = tempfile::tempdir().unwrap();
        for i in 0..640 {
            std::fs::File::create(dir.path().join(format!("报告{i}"))).unwrap();
        }
        let search = Search::new(dir.path(), Scope::Here, Query::parse("*").unwrap());
        let result = search.stream(&ScanControl::default(), |_, _| false);
        assert!(result.cancelled && result.examined <= 512);
    }
}

#[cfg(test)]
mod shares {
    use super::*;
    #[test]
    fn classify_without_connecting() {
        for name in [r"\\server\docs", r"\\?\UNC\unknown\share\items"] {
            assert!(network_location(Path::new(name)))
        }
        assert!(network_target(
            r"\Device\Mup\;LanmanRedirector\;X:0000171\server\docs"
        ));
        assert!(network_target(r"\device\WebDavRedirector\foo"));
        assert!(!network_target(r"\Device\HarddiskVolume3"));
    }
}

#[cfg(test)]
mod priorities {
    use super::*;
    #[test]
    fn desktop_prefers_index_and_walks_additions_without_duplicate_hits() {
        let d = tempfile::tempdir_in(env!("CARGO_MANIFEST_DIR")).unwrap();
        let root = d.path().join("fixture");
        std::fs::create_dir_all(root.join("deep")).unwrap();
        std::fs::write(root.join("deep").join("sketch v1.svg"), "one").unwrap();
        let c = ScanControl::default();
        let lib = crate::library::Library(d.path().join("store").join("index.mdi"));
        lib.update(0, crate::library::Edit::Include(root.clone()), &c, |_| {})
            .unwrap();
        std::fs::write(root.join("sketch v2.svg"), "two").unwrap();
        let q = || {
            let mut s = Search::roots(
                vec![root.clone()],
                Scope::Computer,
                Query::parse("sketch").unwrap(),
            );
            s.library = Some(lib.clone());
            s
        };
        let (short, stats) = q().preview(6, &c);
        assert!(stats.incomplete && stats.indexed == 1 && short[0].name == "sketch v1.svg");
        let (all, stats) = q().best(6, &c);
        assert_eq!(all.len(), 2);
        assert_eq!(stats.found, 2);
        assert_eq!(stats.examined, 3);
        assert_eq!(all.iter().filter(|v| v.name == "sketch v1.svg").count(), 1);
        let done = q().stream(&c, |_, _| false);
        assert!(done.cancelled);
        let h = lib.status().unwrap();
        lib.update(
            h.revision,
            crate::library::Edit::Omit(root.join("deep")),
            &c,
            |_| {},
        )
        .unwrap();
        for items in [q().best(6, &c).0, q().preview(6, &c).0] {
            assert_eq!(items.len(), 1);
            assert_eq!(items[0].name, "sketch v2.svg");
        }
        lib.update(0, crate::library::Edit::Clear, &c, |_| {})
            .unwrap();
        assert_eq!(q().preview(6, &c).0.len(), 2);
    }
}
