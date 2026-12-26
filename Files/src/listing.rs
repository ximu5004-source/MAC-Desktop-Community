//! A load owns its worker and optional non-recursive watcher. Both are
//! detached from the view before a new request is installed on that pane.
use super::{
    Item, Kind, Query, ScanControl, Scope, Search, Summary, archives,
    jobs::Progress,
    model::{Arrangement, Entry, Place, Settings, Table, View, name},
    scan::{self, Drive},
};
use anyhow::{Context, Result, ensure};
use async_channel::Receiver;
use notify::{Event, EventKind, RecommendedWatcher, RecursiveMode, Watcher};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
    fs,
    os::windows::io::AsRawHandle,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};
use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
#[derive(Clone)]
pub struct Stop {
    scan: ScanControl,
    archive: Progress,
}
impl Drop for Worker {
    fn drop(&mut self) {
        self.cancel()
    }
}
pub struct Worker {
    stop: Stop,
    events: Receiver<Message>,
    thread: thread::JoinHandle<()>,
    network: bool,
}
impl Worker {
    pub fn cancel(&self) {
        if self.stop.scan.stopped() {
            return;
        }
        self.stop.scan.cancel();
        self.stop.archive.cancel();
        self.events.close();
        // The handle is owned by this specific read-only worker. Never
        // interrupt the shared executor or any of the file operation jobs.
        if self.network && !self.thread.is_finished() {
            use windows::Win32::{Foundation::HANDLE, System::IO::CancelSynchronousIo};
            let _ = unsafe { CancelSynchronousIo(HANDLE(self.thread.as_raw_handle())) };
        }
    }
    pub fn listen(&self) -> Receiver<Message> {
        self.events.clone()
    }
}
pub struct Request {
    pub place: Place,
    pub settings: Settings,
    pub layout: Arrangement,
    pub explicit_layout: bool,
    pub filter: String,
    pub columns: usize,
    pub collapsed: HashSet<String>,
    pub expanded: HashSet<PathBuf>,
}
pub struct Listing {
    pub table: Table,
    pub layout: Arrangement,
    pub summary: Summary,
    pub warnings: Vec<String>,
}
pub enum Message {
    Sample(Vec<Entry>, Summary),
    Progress(Summary),
    Ready(Box<Listing>),
    Error(String),
    Refresh,
}
impl Request {
    pub fn start(self) -> Result<Worker> {
        let stop = Stop {
            scan: Default::default(),
            archive: Default::default(),
        };
        let (send, events) = async_channel::bounded(4);
        let job = stop.clone();
        let network = self.place.location().is_some_and(scan::network_location);
        let thread = thread::Builder::new()
            .name("directory-read".into())
            .spawn(move || {
                let mut watcher = None;
                let (pulse, changes) = std::sync::mpsc::sync_channel::<()>(1);
                if !network && let Place::Folder(dir) = &self.place {
                    let cb = move |event: notify::Result<Event>| {
                        if event.is_ok_and(|e| !matches!(e.kind, EventKind::Access(_))) {
                            let _ = pulse.try_send(());
                        }
                    };
                    if let Ok(mut w) = RecommendedWatcher::new(cb, notify::Config::default())
                        && w.watch(dir, RecursiveMode::NonRecursive).is_ok()
                    {
                        watcher = Some(w)
                    }
                }
                let needs_watch = matches!(self.place, Place::Folder(_));
                let result = self.read(&job, |m| {
                    let _ = send.try_send(m);
                });
                if job.scan.stopped() {
                    return;
                }
                let waiting = result.is_ok() && watcher.is_some();
                let msg = match result {
                    Ok(mut listing) => {
                        if needs_watch && !waiting {
                            listing.warnings.push("自动刷新不可用，请按 F5 刷新".into())
                        }
                        Message::Ready(Box::new(listing))
                    }
                    Err(e) => Message::Error(format!("{e:#}")),
                };
                if send.send_blocking(msg).is_err() || !waiting {
                    return;
                }
                // Don't poll a window for changes. Only a directory event reaches GPUI,
                // with a short quiet interval for editors' write/rename sequences.
                while !job.scan.stopped() {
                    match changes.recv_timeout(Duration::from_millis(500)) {
                        Ok(_) => {
                            let t = Instant::now();
                            while t.elapsed() < Duration::from_millis(500)
                                && changes.recv_timeout(Duration::from_millis(140)).is_ok()
                            {
                            }
                            if !job.scan.stopped() {
                                let _ = send.try_send(Message::Refresh);
                            }
                            break;
                        }
                        Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
                        _ => (),
                    }
                }
                drop(watcher);
            })?;
        Ok(Worker {
            stop,
            events,
            thread,
            network,
        })
    }
    fn read(self, stop: &Stop, mut update: impl FnMut(Message)) -> Result<Listing> {
        let t = Instant::now();
        let mut stats = Summary::default();
        let mut warnings = Vec::new();
        let mut layout = self.layout;
        let mut table = Table {
            filter: self.filter,
            collapsed: self.collapsed,
            ..Default::default()
        };
        let prefs = &self.settings;
        let mut scan = |root: &Path, scope: Scope, q: Query| -> Summary {
            let mut first = true;
            let mut last = Instant::now();
            let search = Search::new(root, scope, q)
                .with_hidden(prefs.hidden)
                .with_limit(if scope == Scope::Here {
                    1_000_000
                } else {
                    250_000
                });
            search.stream(&stop.scan, |items, stats| {
                if stop.scan.stopped() {
                    return false;
                }
                table.entries.extend(items.into_iter().map(|(score, item)| {
                    let mut e = Entry::file(item);
                    e.score = score;
                    e
                }));
                if first
                    && !table.entries.is_empty()
                    && (stats.elapsed > Duration::from_millis(40) || scope != Scope::Here)
                {
                    let sample = table.entries.iter().take(192).cloned().collect::<Vec<_>>();
                    update(Message::Sample(sample, stats));
                    first = false;
                    last = Instant::now();
                } else if last.elapsed() > Duration::from_millis(200) {
                    update(Message::Progress(stats));
                    last = Instant::now()
                }
                true
            })
        };
        match &self.place {
            Place::Search { root, scope, query } => {
                stats = scan(root, *scope, Query::parse(query)?);
                if stats.examined == 0 && stats.unreadable > 0 {
                    std::fs::read_dir(root).context("无法读取搜索位置")?;
                }
            }
            Place::Folder(dir) => {
                stats = scan(dir, Scope::Here, Query::parse("")?);
                if stats.examined == 0 && stats.unreadable > 0 {
                    std::fs::read_dir(dir).context("无法打开此文件夹")?;
                }
                if !self.explicit_layout
                    && prefs.auto_icons
                    && table.entries.len() >= 3
                    && table
                        .entries
                        .iter()
                        .filter(|e| matches!(e.item.kind, Kind::Image | Kind::Video))
                        .count()
                        * 5
                        >= table.entries.len() * 3
                {
                    layout.view = View::Icons;
                }
                if layout.view == View::Details
                    && layout.group.is_none()
                    && !self.expanded.is_empty()
                {
                    let mut index = 0;
                    while index < table.entries.len() && !stop.scan.stopped() {
                        let item = &table.entries[index].item;
                        index += 1;
                        if item.is_folder() && !item.link() && self.expanded.contains(&item.path) {
                            let depth = table.depth.get(&item.path).copied().unwrap_or(0);
                            if depth >= 32 {
                                continue;
                            }
                            match fs::read_dir(&item.path) {
                                Ok(children) => {
                                    for c in children {
                                        if stop.scan.stopped() {
                                            break;
                                        }
                                        let Ok(child) = c.and_then(Item::from_entry) else {
                                            continue;
                                        };
                                        if !child.hidden() || prefs.hidden {
                                            table.depth.insert(child.path.clone(), depth + 1);
                                            table.entries.push(Entry::file(child))
                                        }
                                    }
                                }
                                Err(_) => warnings.push(format!("无法展开 {}", item.name)),
                            }
                        }
                    }
                }
            }
            Place::Home | Place::Computer => {
                let home = self.place == Place::Home;
                let mut seen = HashSet::new();
                let mut add = |mut item: Item, title: &str, family: u8, label: Option<&str>| {
                    if seen.insert(item.path.clone()) {
                        if let Some(text) = label {
                            item.name = text.into();
                            item.folded = text.to_lowercase()
                        }
                        let mut e = Entry::file(item);
                        e.family = Some((family, title.into()));
                        table.entries.push(e);
                    }
                };
                if home && prefs.home_bookmarks {
                    for favorite in &prefs.favorites {
                        if stop.scan.stopped() {
                            break;
                        }
                        if let Ok(item) = Item::from_path(favorite.path.clone()) {
                            add(item, "个人收藏", 0, Some(&favorite.title))
                        }
                    }
                }
                if !home || prefs.home_drives {
                    for (drive, root) in scan::drives() {
                        let mut item =
                            Entry::virtual_entry(root.clone(), name(&root), true, 0, 0).item;
                        let label = match drive {
                            Drive::Local => "本地磁盘",
                            Drive::Removable => "可移动磁盘",
                            Drive::Optical => "光驱",
                            Drive::Remote => "网络驱动器",
                            Drive::Other => "磁盘",
                        };
                        if matches!(drive, Drive::Local)
                            && let Some((total, _)) = disk_space(&root)
                        {
                            item.size = total
                        }
                        add(
                            item,
                            if drive == Drive::Remote {
                                "网络位置"
                            } else {
                                "设备和驱动器"
                            },
                            1,
                            Some(&format!(
                                "{label} ({})",
                                root.display().to_string().trim_end_matches('\\')
                            )),
                        )
                    }
                }
                if home && prefs.home_recent {
                    for p in prefs.recent.iter().take(18) {
                        if let Ok(item) = Item::from_path(p.clone()) {
                            add(item, "最近使用", 2, None)
                        }
                    }
                }
                if !home
                    && !stop.scan.stopped()
                    && let Ok(devices) = crate::remote::portable::discover()
                {
                    table.entries.extend(devices)
                }
            }
            Place::Recent | Place::Shelf | Place::Tag(_) => {
                let paths = match &self.place {
                    Place::Recent => Some(&prefs.recent),
                    Place::Tag(s) => prefs.tags.get(s),
                    _ => Some(&prefs.shelf),
                };
                for p in paths.into_iter().flatten() {
                    if stop.scan.stopped() {
                        break;
                    }
                    match Item::from_path(p.clone()) {
                        Ok(item) => table.entries.push(Entry::file(item)),
                        Err(_) => stats.unreadable += 1,
                    }
                }
            }
            Place::Recycle => {
                let items = trash::os_limited::list().context("无法访问回收站")?;
                for record in items {
                    if stop.scan.stopped() {
                        break;
                    }
                    let meta = trash::os_limited::metadata(&record).ok();
                    let size = meta.and_then(|m| m.size.size()).unwrap_or_default();
                    let dir = meta.is_some_and(|m| m.size.entries().is_some());
                    let mut entry = Entry::virtual_entry(
                        PathBuf::from(&record.id),
                        record.name.to_string_lossy().into_owned(),
                        dir,
                        size,
                        record.time_deleted,
                    );
                    entry.bin = Some(record);
                    table.entries.push(entry);
                }
            }
            Place::Remote { key, sub } => {
                table.entries = crate::remote::list(key, sub, &stop.archive)?;
            }
            Place::Archive { file, sub } => {
                let prefix = if sub.is_empty() {
                    String::new()
                } else {
                    format!("{sub}/")
                };
                let mut children = HashSet::new();
                for record in archives::inspect(file, &stop.archive)? {
                    let Some(short) = record.path.strip_prefix(&prefix) else {
                        continue;
                    };
                    let (key, folder) = match short.split_once('/') {
                        Some((first, _)) => (first, true),
                        None => (short, record.folder),
                    };
                    if key.is_empty() || !children.insert(key.to_string()) {
                        continue;
                    }
                    let member = format!("{prefix}{key}");
                    let mut entry = Entry::virtual_entry(
                        file.join(&member),
                        key.into(),
                        folder,
                        if folder { 0 } else { record.bytes },
                        0,
                    );
                    if !folder && record.packed.is_some() {
                        entry.item.details = Some(Box::new(crate::columns::Details {
                            packed: record.packed,
                            encrypted: record.encrypted,
                            ..Default::default()
                        }));
                    }
                    entry.member = Some(member);
                    table.entries.push(entry);
                }
            }
        };
        ensure!(!stop.scan.stopped(), "已取消");
        if stats.incomplete {
            warnings.push("结果已达到上限，请缩小搜索范围".into())
        }
        if layout.sorts_by_details() && !self.place.virtual_files() {
            crate::native::apartment(|| {
                for entry in &mut table.entries {
                    if stop.scan.stopped() {
                        break;
                    }
                    if layout.needs_details(&entry.item) {
                        entry.item.details =
                            Some(Box::new(crate::columns::Details::read(&entry.item)));
                    }
                }
            });
            ensure!(!stop.scan.stopped(), "已取消");
        }
        stats.found = table.entries.len();
        stats.elapsed = t.elapsed();
        table.recalc(&layout, self.columns);
        Ok(Listing {
            table,
            summary: stats,
            layout,
            warnings,
        })
    }
}
pub fn disk_space(p: &Path) -> Option<(u64, u64)> {
    let (mut available, mut total) = (0, 0);
    unsafe {
        GetDiskFreeSpaceExW(
            &desktop_kit::shell::parsing_name(p),
            Some(&mut available),
            Some(&mut total),
            None,
        )
        .ok()?
    }
    Some((total, available))
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CliQuery {
    pub v: u8,
    pub cmd: String,
    #[serde(default)]
    pub query: String,
    #[serde(default)]
    pub root: Option<PathBuf>,
    #[serde(default)]
    pub limit: Option<usize>,
}
pub fn reply(q: CliQuery) -> Result<serde_json::Value> {
    ensure!(q.v == 1 && q.cmd == "search", "未识别的请求");
    ensure!(!q.query.trim().is_empty(), "请输入搜索内容");
    let limit = q.limit.unwrap_or(50).min(1000);
    ensure!(limit > 0, "limit 应为正整数");
    let (root, scope) = if let Some(root) = q.root {
        ensure!(root.is_absolute() && root.is_dir(), "无效搜索位置");
        (root, Scope::Subfolders)
    } else {
        (scan::home(), Scope::Computer)
    };
    let (found, stats) = Search::new(&root, scope, Query::parse(&q.query)?)
        .with_deadline(Duration::from_secs(12))
        .best(limit, &ScanControl::default());
    let hits=found.iter().map(|item|serde_json::json!({"name":item.name,"path":item.path,"size":(!item.is_folder()).then_some(item.size),"folder":item.is_folder(),"is_dir":item.is_folder(),"modified":item.modified})).collect::<Vec<_>>();
    Ok(
        serde_json::json!({"v":1,"ok":true,"hits":hits,"found":stats.found,"incomplete":stats.incomplete}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request(p: &Path) -> Request {
        Request {
            place: Place::Folder(p.into()),
            settings: Settings::default(),
            layout: Default::default(),
            explicit_layout: false,
            filter: String::new(),
            columns: 1,
            collapsed: Default::default(),
            expanded: Default::default(),
        }
    }
    #[test]
    fn monitor_rename_and_shut_down() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let p = root.join("temp");
        fs::write(&p, b"draft").unwrap();
        let job = request(root).start().unwrap();
        let stream = job.listen();
        loop {
            match stream.recv_blocking().unwrap() {
                Message::Ready(r) => {
                    assert_eq!(r.table.entries.len(), 1);
                    break;
                }
                Message::Error(s) => panic!("{s}"),
                _ => (),
            }
        }
        fs::rename(p, root.join("ready")).unwrap();
        let until = Instant::now() + Duration::from_secs(3);
        while stream.is_empty() && Instant::now() < until {
            thread::sleep(Duration::from_millis(25))
        }
        assert!(matches!(stream.try_recv(), Ok(Message::Refresh)));
        drop(job);
        assert!(stream.is_closed())
    }
    #[test]
    fn cli_ranking_and_query_constraints() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        for n in ["会议", "会议资料", "会议纪要"] {
            fs::write(root.join(n), n).unwrap()
        }
        let q = CliQuery {
            v: 1,
            cmd: "search".into(),
            root: Some(root.into()),
            limit: Some(1),
            query: "会议".into(),
        };
        let reply = reply(q).unwrap();
        assert_eq!(reply["hits"][0]["name"], "会议");
        assert_eq!(reply["found"], 3);
    }
}

#[cfg(test)]
mod network_checks {
    use super::*;
    #[test]
    fn blocked_read_can_be_cancelled_without_interrupting_the_writer() {
        use std::io::{Read, Write, pipe};
        let (mut reader, mut writer) = pipe().unwrap();
        let (started, rx) = std::sync::mpsc::channel();
        let (done, io) = std::sync::mpsc::channel();
        let (_send, events) = async_channel::bounded(1);
        let worker = Worker {
            stop: Stop {
                scan: Default::default(),
                archive: Default::default(),
            },
            events,
            network: true,
            thread: thread::spawn(move || {
                started.send(()).unwrap();
                let result = reader.read(&mut [0u8; 8]);
                done.send(result).unwrap()
            }),
        };
        rx.recv().unwrap();
        thread::sleep(Duration::from_millis(100));
        let t = Instant::now();
        worker.cancel();
        assert!(worker.listen().is_closed());
        let result = io.recv_timeout(Duration::from_secs(2));
        if result.is_err() {
            let _ = writer.write(b"stop");
        }
        let why = result.expect("read remained blocked").unwrap_err();
        assert_eq!(why.raw_os_error(), Some(995));
        eprintln!("blocked read released in {:?}", t.elapsed());
    }
}
