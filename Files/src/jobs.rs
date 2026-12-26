//! File jobs own all blocking work. No writes run on GPUI's event thread.
//! Never pass REPLACE_EXISTING. The target name is reserved by the filesystem
//! even when a second window starts the very same operation in the meantime.
use super::{Item, names};
use anyhow::{Context, Result, bail, ensure};
use desktop_kit::shell::parsing_name;
use std::{
    collections::{BTreeMap, HashSet},
    ffi::c_void,
    fs::{self, File},
    path::{Path, PathBuf},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
    time::SystemTime,
};
use windows::Win32::{Foundation::HANDLE, Storage::FileSystem::*};

#[derive(Default)]
struct Counters {
    pause: Mutex<bool>,
    resume: Condvar,
    stop: AtomicBool,
    bytes: AtomicU64,
    total: AtomicU64,
    file: Mutex<String>,
    count: AtomicU64,
    finished: AtomicU64,
}
#[derive(Clone, Default)]
pub struct Progress(Arc<Counters>);
#[derive(Clone, Default, Debug)]
pub struct State {
    pub paused: bool,
    pub cancelled: bool,
    pub done: u64,
    pub total: u64,
    pub file: String,
    pub completed: u64,
    pub count: u64,
}
impl Progress {
    pub fn snapshot(&self) -> State {
        State {
            paused: *self.0.pause.lock().unwrap_or_else(|e| e.into_inner()),
            cancelled: self.0.stop.load(Ordering::Acquire),
            done: self.0.bytes.load(Ordering::Relaxed),
            total: self.0.total.load(Ordering::Relaxed),
            completed: self.0.finished.load(Ordering::Relaxed),
            count: self.0.count.load(Ordering::Relaxed),
            file: self
                .0
                .file
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .clone(),
        }
    }
    pub fn pause(&self, on: bool) {
        *self.0.pause.lock().unwrap_or_else(|e| e.into_inner()) = on;
        if !on {
            self.0.resume.notify_all()
        }
    }
    pub fn cancel(&self) {
        self.0.stop.store(true, Ordering::Release);
        self.pause(false)
    }
    pub fn check(&self) -> Result<()> {
        let guard = self.0.pause.lock().unwrap_or_else(|e| e.into_inner());
        drop(
            self.0
                .resume
                .wait_while(guard, |p| *p && !self.0.stop.load(Ordering::Acquire))
                .unwrap_or_else(|e| e.into_inner()),
        );
        ensure!(!self.0.stop.load(Ordering::Acquire), "已取消");
        Ok(())
    }
    pub(crate) fn plan(&self, count: u64, bytes: u64) {
        self.0.count.fetch_add(count, Ordering::Relaxed);
        self.0.total.fetch_add(bytes, Ordering::Relaxed);
    }
    pub(crate) fn current(&self, p: &Path) {
        *self.0.file.lock().unwrap_or_else(|e| e.into_inner()) = p
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
    }
    pub(crate) fn finish_one(&self) {
        self.0.finished.fetch_add(1, Ordering::Relaxed);
    }
    pub(crate) fn advance(&self, n: u64) {
        self.0.bytes.fetch_add(n, Ordering::Relaxed);
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transfer {
    Copy,
    Move,
}
#[derive(Debug, Clone)]
pub enum Job {
    Create(PathBuf, bool),
    Send(Vec<PathBuf>, PathBuf, Transfer),
    Rename(Vec<(PathBuf, PathBuf)>),
    Trash(Vec<PathBuf>),
    Restore(Vec<trash::TrashItem>),
    Archive(Vec<PathBuf>, PathBuf),
    AddToZip {
        file: PathBuf,
        sub: String,
        paths: Vec<PathBuf>,
    },
    Expand(PathBuf, PathBuf, Option<Vec<String>>),
    Remote(crate::remote::Transfer),
    Reverse(Undo),
}
impl Job {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Create(_, true) => "新建文件夹",
            Self::Create(_, false) => "新建文件",
            Self::Send(_, _, Transfer::Copy) => "复制",
            Self::Send(_, _, Transfer::Move) => "移动",
            Self::Rename(_) => "重命名",
            Self::Trash(_) => "移到回收站",
            Self::Restore(_) => "还原",
            Self::Archive(..) => "压缩",
            Self::AddToZip { .. } => "添加到 ZIP 包",
            Self::Expand(..) => "解压缩",
            Self::Remote(crate::remote::Transfer::Download { .. }) => "下载",
            Self::Remote(crate::remote::Transfer::Upload { .. }) => "上传",
            Self::Remote(crate::remote::Transfer::NewFolder { .. }) => "新建远端文件夹",
            Self::Reverse(_) => "恢复文件操作",
        }
    }
    pub fn run(self, control: &Progress) -> Report {
        let mut report = Report::default();
        if let Err(e) = self.perform(control, &mut report) {
            report.error = Some(if control.snapshot().cancelled {
                "已取消".into()
            } else {
                format!("{e:#}")
            })
        }
        report
    }
    fn perform(self, control: &Progress, r: &mut Report) -> Result<()> {
        control.check()?;
        match self {
            Self::Remote(transfer) => transfer.run(control, |p| r.created(p))?,
            Self::Create(path, folder) => {
                names::validate(
                    path.file_name()
                        .and_then(|s| s.to_str())
                        .context("请输入名称")?,
                )?;
                control.current(&path);
                control.plan(1, 0);
                if folder {
                    fs::create_dir(&path)?
                } else {
                    File::create_new(&path)?;
                }
                control.finish_one();
                r.created(path)?;
            }
            Self::Rename(pairs) => {
                let mut pairs = pairs
                    .into_iter()
                    .filter(|(a, b)| a.as_os_str() != b.as_os_str())
                    .collect::<Vec<_>>();
                batch_rename(&pairs, control)?;
                for (old, new) in &mut pairs {
                    r.outputs.push(new.clone());
                    std::mem::swap(old, new)
                }
                if !pairs.is_empty() {
                    r.reverse.push(Inverse::Rename(pairs))
                }
            }
            Self::Send(paths, target, how) => {
                let paths = top_level(paths)?;
                let folder = fs::canonicalize(&target)?;
                ensure!(folder.is_dir(), "请选择目标文件夹");
                let mut used = HashSet::new();
                for path in paths {
                    control.check()?;
                    let item = Item::from_path(&path)?;
                    if item.is_folder() {
                        let canonical = fs::canonicalize(&path)?;
                        ensure!(!contains(&canonical, &folder), "不能放进自身或子文件夹");
                    }
                    if how == Transfer::Move
                        && path
                            .parent()
                            .is_some_and(|p| fs::canonicalize(p).ok().as_ref() == Some(&folder))
                    {
                        continue;
                    }
                    let to = names::vacant(
                        &target,
                        path.file_name().context("不能移动驱动器")?,
                        item.is_folder(),
                        &mut used,
                    )?;
                    match how {
                        Transfer::Move => {
                            control.plan(1, item.size);
                            control.current(&path);
                            move_path(&path, &to, control)?;
                            r.moved(&path, &to)?;
                            control.finish_one();
                        }
                        Transfer::Copy => {
                            ensure!(!item.link(), "链接请使用系统菜单复制");
                            copy(&path, &to, control)?;
                            r.created(to)?;
                        }
                    }
                }
            }
            Self::Trash(paths) => recycle(top_level(paths)?, control, r)?,
            Self::Restore(items) => {
                let mut seen = HashSet::new();
                control.plan(items.len() as _, 0);
                for record in &items {
                    let dest = record.original_path();
                    ensure!(
                        !names::exists(&dest)? && seen.insert(names::key(&dest)),
                        "已经存在 {}，请先移开同名文件",
                        dest.display()
                    );
                }
                for record in items {
                    control.check()?;
                    let path = record.original_path();
                    control.current(&path);
                    trash::os_limited::restore_all([record])?;
                    r.created(path)?;
                    control.finish_one()
                }
            }
            Self::Archive(inputs, path) => {
                crate::archives::pack(&top_level(inputs)?, &path, control)?;
                r.created(path)?;
            }
            Self::AddToZip { file, sub, paths } => {
                let old = crate::archives::append_zip(&file, &sub, &top_level(paths)?, control)?;
                r.revised(&file, old)?;
            }
            Self::Expand(archive, dir, selection) => {
                crate::archives::unpack(&archive, &dir, selection.as_deref(), control)?;
                r.created(dir)?;
            }
            Self::Reverse(undo) => {
                for step in undo.0.iter().rev() {
                    control.check()?;
                    match step {
                        Inverse::Trash(stamps) => {
                            for s in stamps {
                                s.verify()?;
                            }
                            recycle(stamps.iter().map(|s| s.path.clone()).collect(), control, r)?;
                        }
                        Inverse::Move(stamp, to) => {
                            stamp.verify()?;
                            control.current(&stamp.path);
                            control.plan(1, 0);
                            move_path(&stamp.path, to, control)?;
                            r.moved(&stamp.path, to)?;
                            control.finish_one();
                        }
                        Inverse::Zip(file, backup, old) => {
                            file.verify()?;
                            backup.verify()?;
                            let previous = crate::archives::restore_zip(&file.path, old)?;
                            r.revised(&file.path, previous)?;
                        }
                        Inverse::Rename(pairs) => {
                            Self::Rename(pairs.clone()).perform(control, r)?
                        }
                        Inverse::Restore(records) => {
                            Self::Restore(records.clone()).perform(control, r)?
                        }
                    }
                }
            }
        }
        Ok(())
    }
}

#[derive(Debug, Default)]
pub struct Report {
    pub outputs: Vec<PathBuf>,
    pub error: Option<String>,
    reverse: Vec<Inverse>,
}
#[derive(Debug, Clone)]
pub struct Undo(Vec<Inverse>);
#[derive(Debug, Clone)]
enum Inverse {
    Zip(Stamp, Stamp, crate::archives::Revision),
    Trash(Vec<Stamp>),
    Move(Stamp, PathBuf),
    Rename(Vec<(PathBuf, PathBuf)>),
    Restore(Vec<trash::TrashItem>),
}
impl Report {
    pub fn action(&self) -> Option<Undo> {
        (!self.reverse.is_empty()).then(|| Undo(self.reverse.clone()))
    }
    fn created(&mut self, p: PathBuf) -> Result<()> {
        self.outputs.push(p.clone());
        let stamp = Stamp::read(&p)?;
        if let Some(Inverse::Trash(items)) = self.reverse.last_mut() {
            items.push(stamp)
        } else {
            self.reverse.push(Inverse::Trash(vec![stamp]))
        }
        Ok(())
    }
    fn revised(&mut self, file: &Path, old: crate::archives::Revision) -> Result<()> {
        self.reverse.push(Inverse::Zip(
            Stamp::read(file)?,
            Stamp::read(&old.path())?,
            old,
        ));
        Ok(())
    }
    fn moved(&mut self, src: &Path, dst: &Path) -> Result<()> {
        self.outputs.push(dst.to_path_buf());
        self.reverse
            .push(Inverse::Move(Stamp::read(dst)?, src.into()));
        Ok(())
    }
}
/// Refuse undo if another application has since modified the destination.
/// Recording children catches edits that don't change a directory timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    entries: BTreeMap<PathBuf, (u64, SystemTime, SystemTime, u32)>,
}
impl Stamp {
    fn read(root: &Path) -> Result<Self> {
        use std::os::windows::fs::MetadataExt;
        let mut entries = BTreeMap::new();
        let mut pending = vec![root.to_owned()];
        while let Some(p) = pending.pop() {
            let m = fs::symlink_metadata(&p)?;
            let attr = m.file_attributes();
            if m.is_dir() && attr & FILE_ATTRIBUTE_REPARSE_POINT.0 == 0 {
                for c in fs::read_dir(&p)? {
                    pending.push(c?.path())
                }
            }
            entries.insert(
                p.strip_prefix(root)?.to_owned(),
                (m.len(), m.created()?, m.modified()?, attr),
            );
        }
        Ok(Self {
            path: root.to_owned(),
            entries,
        })
    }
    fn verify(&self) -> Result<()> {
        ensure!(
            Self::read(&self.path)?.entries == self.entries,
            "{} 已被其他操作更改，无法安全撤销",
            self.path.display()
        );
        Ok(())
    }
}
fn contains(root: &Path, child: &Path) -> bool {
    let a = names::key(root);
    let b = names::key(child);
    a == b || b.strip_prefix(&a).is_some_and(|s| s.starts_with('\\'))
}
pub fn top_level(mut paths: Vec<PathBuf>) -> Result<Vec<PathBuf>> {
    ensure!(!paths.is_empty(), "请选择文件或文件夹");
    for p in &paths {
        ensure!(
            p.is_absolute()
                && p.file_name().is_some()
                && p.components()
                    .all(|c| !matches!(c, std::path::Component::ParentDir)),
            "不能操作根目录或相对路径"
        );
    }
    let mut seen = HashSet::new();
    paths.retain(|p| seen.insert(names::key(p)));
    paths.retain(|p| {
        !p.ancestors()
            .skip(1)
            .any(|parent| seen.contains(&names::key(parent)))
    });
    Ok(paths)
}
// Explorer resolves short directory aliases (e.g. ADMINI~1). The leaf may
// already be in the recycle bin, so only canonicalize the existing parent.
fn original_name(input: &Path) -> String {
    if let (Some(parent), Some(leaf)) = (input.parent(), input.file_name())
        && let Ok(real) = parent.canonicalize()
    {
        return names::key(&real.join(leaf));
    }
    names::key(input)
}
fn recycle(paths: Vec<PathBuf>, control: &Progress, r: &mut Report) -> Result<()> {
    use trash::os_limited::list;
    if paths.is_empty() {
        return Ok(());
    }
    control.plan(paths.len() as _, 0);
    for path in &paths {
        ensure!(names::exists(path)?, "项目不存在");
        ensure!(
            unsafe {
                GetDriveTypeW(&parsing_name(
                    path.ancestors().last().context("无法确定磁盘")?,
                ))
            } == 3,
            "此位置无法使用回收站，请通过系统菜单操作"
        );
    }
    let old = list()?.into_iter().map(|v| v.id).collect::<HashSet<_>>();
    control.check()?;
    control.current(&paths[0]);
    let result = trash::delete_all(&paths);
    let mut candidates = list()?
        .into_iter()
        .filter(|v| !old.contains(&v.id))
        .collect::<Vec<_>>();
    let mut restored = Vec::new();
    for path in &paths {
        if names::exists(path)? {
            continue;
        }
        control.finish_one();
        let original = original_name(path);
        if let Some(i) = candidates
            .iter()
            .position(|t| original_name(&t.original_path()) == original)
        {
            restored.push(candidates.swap_remove(i))
        }
    }
    let n = restored.len();
    if n > 0 {
        r.reverse.push(Inverse::Restore(restored))
    }
    result?;
    ensure!(
        n == paths.len(),
        "有项目没有找到对应的回收站记录，请在回收站核对"
    );
    Ok(())
}

struct Tracker<'a> {
    watch: &'a Progress,
    sent: u64,
}
// The Windows functions call the progress routine synchronously before returning.
// The pointer is borrowed only for the duration of this call; no Rust unwinding.
unsafe extern "system" fn transferred(
    _: i64,
    done: i64,
    _: i64,
    _: i64,
    _: u32,
    _: LPPROGRESS_ROUTINE_CALLBACK_REASON,
    _: HANDLE,
    _: HANDLE,
    data: *const c_void,
) -> COPYPROGRESSROUTINE_PROGRESS {
    let Some(t) = (unsafe { data.cast_mut().cast::<Tracker>().as_mut() }) else {
        return PROGRESS_CANCEL;
    };
    if t.watch.check().is_err() {
        return PROGRESS_CANCEL;
    }
    let now = done.max(0) as u64;
    t.watch.advance(now.saturating_sub(t.sent));
    t.sent = now;
    PROGRESS_CONTINUE
}
pub(crate) fn rename_only(src: &Path, dst: &Path) -> Result<()> {
    unsafe {
        MoveFileExW(
            &parsing_name(src),
            &parsing_name(dst),
            MOVEFILE_WRITE_THROUGH,
        )
    }
    .with_context(|| format!("无法将 {} 移到 {}", src.display(), dst.display()))
}
fn move_path(src: &Path, dst: &Path, control: &Progress) -> Result<()> {
    ensure!(!names::exists(dst)?, "目标已存在");
    let mut t = Tracker {
        watch: control,
        sent: 0,
    };
    unsafe {
        MoveFileWithProgressW(
            &parsing_name(src),
            &parsing_name(dst),
            Some(transferred),
            Some((&raw mut t).cast()),
            MOVEFILE_COPY_ALLOWED | MOVEFILE_WRITE_THROUGH,
        )
    }
    .with_context(|| format!("无法移动 {}，跨磁盘文件夹可用复制后确认", src.display()))?;
    ensure!(!names::exists(src)?, "文件已复制，源文件无法移走");
    Ok(())
}
pub(crate) fn staging(dst: &Path) -> Result<tempfile::TempDir> {
    let parent = dst.parent().context("请指定目标位置")?;
    ensure!(dst.is_absolute() && parent.is_dir(), "目标位置不存在");
    ensure!(!names::exists(dst)?, "目标已存在");
    Ok(tempfile::Builder::new().prefix(".md-").tempdir_in(parent)?)
}
fn copy(src: &Path, dst: &Path, control: &Progress) -> Result<()> {
    use rayon::prelude::*;
    let tmp = staging(dst)?;
    let staged = tmp.path().join("content");
    let mut pending = vec![(src.to_path_buf(), staged.clone())];
    let mut batch = Vec::new();
    while let Some((from, to)) = pending.pop() {
        control.check()?;
        let item = Item::from_path(&from)?;
        ensure!(
            !item.link(),
            "目录中包含链接 {}，请用系统菜单复制",
            from.display()
        );
        if item.is_folder() {
            fs::create_dir(&to)?;
            control.plan(1, 0);
            for child in fs::read_dir(&from)? {
                let child = child?;
                pending.push((child.path(), to.join(child.file_name())))
            }
            control.finish_one()
        } else {
            batch.push((from, to));
            control.plan(1, item.size)
        }
    }
    let one = |(from, to): &(PathBuf, PathBuf)| -> Result<()> {
        control.check()?;
        control.current(from);
        let mut t = Tracker {
            watch: control,
            sent: 0,
        };
        unsafe {
            CopyFileExW(
                &parsing_name(from),
                &parsing_name(to),
                Some(transferred),
                Some((&raw mut t).cast()),
                None,
                COPY_FILE_FAIL_IF_EXISTS,
            )
        }
        .with_context(|| format!("无法复制 {}", from.display()))?;
        control.finish_one();
        Ok(())
    };
    if batch.len() >= 16 {
        // A small independent pool keeps paused tasks off the UI and search workers.
        rayon::ThreadPoolBuilder::new()
            .num_threads(4)
            .build()?
            .install(|| batch.par_iter().try_for_each(one))?;
    } else {
        batch.iter().try_for_each(one)?;
    }
    control.check()?;
    rename_only(&staged, dst)
}

fn batch_rename(pairs: &[(PathBuf, PathBuf)], control: &Progress) -> Result<()> {
    if pairs.is_empty() {
        return Ok(());
    }
    let mut originals = HashSet::new();
    let mut targets = HashSet::new();
    for (src, dst) in pairs {
        ensure!(
            src.is_absolute() && src.parent().is_some() && src.parent() == dst.parent(),
            "重命名仅能在原位置进行"
        );
        names::validate(
            dst.file_name()
                .and_then(|n| n.to_str())
                .context("目标名称无效")?,
        )?;
        ensure!(
            names::exists(src)? && originals.insert(names::key(src)),
            "原始文件不存在或重复"
        );
        ensure!(targets.insert(names::key(dst)), "目标文件名重复");
    }
    for (src, dst) in pairs {
        ensure!(
            !src.ancestors()
                .skip(1)
                .any(|p| originals.contains(&names::key(p))),
            "不能同时重命名文件夹和它的内容"
        );
        ensure!(
            originals.contains(&names::key(dst)) || !names::exists(dst)?,
            "已存在 {}",
            dst.display()
        );
    }
    // Two phases allow swapping names and changing case. Temporary names
    // are siblings, never inside a recursively cleaned temporary directory.
    let nonce = SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)?
        .as_nanos();
    let mut log: Vec<(PathBuf, PathBuf)> = Vec::with_capacity(pairs.len() * 2);
    control.plan(pairs.len() as u64, 0);
    let staging_name = |i: usize, p: &Path| p.with_file_name(format!(".md-{nonce:x}-{i:x}.tmp"));
    let mut apply = || -> Result<()> {
        for (i, (p, _)) in pairs.iter().enumerate() {
            control.check()?;
            let t = staging_name(i, p);
            rename_only(p, &t)?;
            log.push((t, p.clone()));
        }
        for (i, (p, dst)) in pairs.iter().enumerate() {
            control.check()?;
            let t = staging_name(i, p);
            control.current(dst);
            rename_only(&t, dst)?;
            log.push((dst.clone(), t));
            control.finish_one();
        }
        Ok(())
    };
    if let Err(err) = apply() {
        let mut recovery = Vec::new();
        for (from, to) in log.into_iter().rev() {
            if rename_only(&from, &to).is_err() {
                recovery.push(from.display().to_string())
            }
        }
        if !recovery.is_empty() {
            bail!("{err:#}。请检查未能恢复的项目 {}", recovery.join("、"))
        }
        return Err(err);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    fn run(op: Job) -> Report {
        let r = op.run(&Progress::default());
        assert!(r.error.is_none(), "{r:?}");
        r
    }
    #[test]
    fn copy_directory_pause_resume_cancel_and_edited_undo() {
        let d = tempfile::tempdir().unwrap();
        let folder = d.path().join("A");
        fs::create_dir(&folder).unwrap();
        for i in 0..65 {
            fs::write(folder.join(format!("{i}.txt")), format!("内容 {i}")).unwrap()
        }
        let dest = d.path().to_path_buf();
        let progress = Progress::default();
        let job = Job::Send(
            vec![folder.clone(), folder.join("1.txt")],
            dest.clone(),
            Transfer::Copy,
        );
        progress.pause(true);
        let p = progress.clone();
        let j = job.clone();
        let t = std::thread::spawn(move || j.run(&p));
        std::thread::sleep(std::time::Duration::from_millis(25));
        assert!(!t.is_finished());
        progress.cancel();
        assert!(t.join().unwrap().error.is_some());
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 1);
        let p = Progress::default();
        p.pause(true);
        let p2 = p.clone();
        let t = std::thread::spawn(move || job.run(&p2));
        p.pause(false);
        let out = t.join().unwrap();
        assert!(out.error.is_none(), "{out:?}");
        let root = dest.join("A (2)");
        assert_eq!(out.outputs.as_slice(), std::slice::from_ref(&root));
        let snapshot = p.snapshot();
        assert_eq!(snapshot.count, 66);
        assert_eq!(snapshot.completed, 66);
        assert!(snapshot.done > 0);
        assert_eq!(fs::read_to_string(root.join("12.txt")).unwrap(), "内容 12");
        fs::write(root.join("12.txt"), "edited!").unwrap();
        assert!(
            Job::Reverse(out.action().unwrap())
                .run(&p)
                .error
                .unwrap()
                .contains("更改")
        );
        assert_eq!(fs::read_to_string(root.join("12.txt")).unwrap(), "edited!");
    }
    #[test]
    fn swap_names_case_change_undo_redo() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a");
        let b = d.path().join("b");
        let c = d.path().join("C");
        fs::write(&a, "A").unwrap();
        fs::write(&b, "B").unwrap();
        fs::write(&c, "C").unwrap();
        assert!(
            Job::Rename(vec![(a.clone(), b.clone())])
                .run(&Progress::default())
                .error
                .is_some()
        );
        let swapped = run(Job::Rename(vec![
            (a.clone(), b.clone()),
            (b.clone(), a.clone()),
            (c.clone(), c.with_file_name("c")),
        ]));
        assert_eq!(fs::read_to_string(&a).unwrap(), "B");
        let back = run(Job::Reverse(swapped.action().unwrap()));
        assert_eq!(fs::read_to_string(&a).unwrap(), "A");
        run(Job::Reverse(back.action().unwrap()));
        assert_eq!(fs::read_to_string(&b).unwrap(), "A");
        assert_eq!(fs::read_dir(d.path()).unwrap().count(), 3);
    }
    #[test]
    fn cross_tab_move_and_restore_preserves_other_copies() {
        let d = tempfile::tempdir().unwrap();
        let a = d.path().join("a.md");
        let target = d.path().join("备份");
        fs::write(&a, "新").unwrap();
        fs::create_dir(&target).unwrap();
        fs::write(target.join("a.md"), "旧").unwrap();
        let m = run(Job::Send(vec![a.clone()], target.clone(), Transfer::Move));
        assert_eq!(fs::read_to_string(target.join("a (2).md")).unwrap(), "新");
        assert!(!a.exists());
        run(Job::Reverse(m.action().unwrap()));
        assert_eq!(fs::read_to_string(a).unwrap(), "新");
        assert_eq!(fs::read_to_string(target.join("a.md")).unwrap(), "旧");
        assert!(
            Job::Send(vec![d.path().into()], target, Transfer::Copy)
                .run(&Progress::default())
                .error
                .is_some()
        );
    }
    #[test]
    fn never_overwrite() {
        let d = tempfile::tempdir().unwrap();
        let f = d.path().join("doc.txt");
        fs::write(&f, "原文件").unwrap();
        assert!(
            Job::Create(f.clone(), false)
                .run(&Progress::default())
                .error
                .is_some()
        );
        assert_eq!(fs::read_to_string(f).unwrap(), "原文件");
    }
}

#[test]
#[ignore = "uses Windows recycle bin only for a generated test document, then restores it"]
fn real_recycle_undo() {
    let root = tempfile::tempdir().unwrap();
    let p = root.path().join("Desktop 试验 临时文件.txt");
    fs::write(&p, "文件管理器测试").unwrap();
    let r = Job::Trash(vec![p.clone()]).run(&Progress::default());
    assert!(r.error.is_none(), "{:?}", r.error);
    assert!(!p.exists());
    let restore = Job::Reverse(r.action().unwrap()).run(&Progress::default());
    assert!(restore.error.is_none(), "{:?}", restore.error);
    assert_eq!(fs::read_to_string(p).unwrap(), "文件管理器测试")
}
