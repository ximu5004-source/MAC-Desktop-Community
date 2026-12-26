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
    verify: AtomicBool,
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
    pub fn verify_copy(&self, enabled: bool) {
        self.0.verify.store(enabled, Ordering::Relaxed);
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
    Group(Vec<PathBuf>, PathBuf),
    Paste(PathBuf, crate::paste::Paste),
    Links(Vec<PathBuf>, PathBuf),
    Send(Vec<PathBuf>, PathBuf, Transfer),
    Rename(Vec<(PathBuf, PathBuf)>),
    Trash(Vec<PathBuf>),
    Restore(Vec<trash::TrashItem>),
    Archive(Vec<PathBuf>, PathBuf),
    EditZip(PathBuf, crate::archives::Change),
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
            Self::Group(..) => "移入新文件夹",
            Self::Paste(..) => "粘贴为文件",
            Self::Create(_, true) => "新建文件夹",
            Self::Create(_, false) => "新建文件",
            Self::Links(..) => "创建快捷方式",
            Self::Send(_, _, Transfer::Copy) => "复制",
            Self::Send(_, _, Transfer::Move) => "移动",
            Self::Rename(_) => "重命名",
            Self::Trash(_) => "移到回收站",
            Self::Restore(_) => "还原",
            Self::Archive(..) => "压缩",
            Self::EditZip(_, edit) => edit.title(),
            Self::AddToZip { .. } => "添加到 ZIP 包",
            Self::Expand(..) => "解压缩",
            Self::Remote(crate::remote::Transfer::Download { .. }) => "下载",
            Self::Remote(crate::remote::Transfer::Upload { .. }) => "上传",
            Self::Remote(crate::remote::Transfer::NewFolder { .. }) => "新建远端文件夹",
            Self::Reverse(_) => "恢复文件操作",
        }
    }
    fn owner_candidates(&self) -> Vec<PathBuf> {
        match self {
            Self::Send(inputs, ..)
            | Self::Group(inputs, _)
            | Self::Trash(inputs)
            | Self::Archive(inputs, _)
                if inputs.len() <= 64 =>
            {
                inputs.clone()
            }
            Self::EditZip(path, _) | Self::Expand(path, ..) | Self::AddToZip { file: path, .. } => {
                vec![path.clone()]
            }
            Self::Rename(pairs) if pairs.len() <= 32 => pairs
                .iter()
                .flat_map(|(from, to)| [from.clone(), to.clone()])
                .collect(),
            _ => vec![],
        }
    }
    pub fn run(self, control: &Progress) -> Report {
        let candidates = self.owner_candidates();
        let mut report = Report::default();
        if let Err(e) = self.perform(control, &mut report) {
            if !control.snapshot().cancelled && !candidates.is_empty() {
                report.inspectable = candidates
                    .into_iter()
                    .filter(|p| crate::preview::fixed_drive(p) && p.exists())
                    .collect();
            }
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
            Self::Paste(path, paste) => {
                paste.store(&path, control)?;
                r.created(path)?;
            }
            Self::Links(files, dir) => {
                crate::native::apartment(|| -> Result<()> {
                    let mut used = HashSet::new();
                    for file in top_level(files)? {
                        control.check()?;
                        control.plan(1, 0);
                        control.current(&file);
                        let mut name = file
                            .file_name()
                            .context("请选择文件或文件夹")?
                            .to_os_string();
                        name.push(" - 快捷方式.lnk");
                        let target = names::vacant(&dir, &name, false, &mut used)?;
                        crate::native::make_shortcut(&file, &target)?;
                        r.created(target)?;
                        control.finish_one();
                    }
                    Ok(())
                })?;
            }
            Self::Group(files, dir) => gather(&top_level(files)?, &dir, control, r)?,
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
                    let versions = pairs
                        .iter()
                        .map(|(from, _)| RevisionStamp::read(from))
                        .collect::<Result<Vec<_>>>()?;
                    r.reverse.push(Inverse::Rename(pairs, versions))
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
            Self::EditZip(file, edit) => {
                let old = crate::archives::rewrite(&file, edit, control)?;
                r.revised(&file, old)?;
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
                        Inverse::Disperse(folder, files) => disperse(folder, files, control, r)?,
                        Inverse::Regroup(dir, files) => {
                            for file in files {
                                file.verify()?
                            }
                            let paths = files.iter().map(|s| s.path.clone()).collect::<Vec<_>>();
                            gather(&paths, dir, control, r)?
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
                            let _guard = crate::archives::publish_lock();
                            file.verify()?;
                            backup.verify()?;
                            let previous = crate::archives::restore_zip(&file.path, old)?;
                            r.revised(&file.path, previous)?;
                        }
                        Inverse::Rename(pairs, versions) => {
                            for ((src, _), version) in pairs.iter().zip(versions) {
                                ensure!(
                                    RevisionStamp::read(src)? == *version,
                                    "{} 已被替换或更改，未撤销重命名",
                                    src.display()
                                );
                            }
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
    pub inspectable: Vec<PathBuf>,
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
    Disperse(Stamp, Vec<PathBuf>),
    Regroup(PathBuf, Vec<Stamp>),
    Rename(Vec<(PathBuf, PathBuf)>, Vec<RevisionStamp>),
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
// A reused name can refer to a new file with matching timestamps. Prefer
// the 128-bit filesystem key. Conservative metadata comparison also works
// on providers which do not expose a file ID.
pub(crate) fn filesystem_id(path: &Path) -> Option<(u64, [u8; 16])> {
    use std::os::windows::fs::OpenOptionsExt;
    let file = File::options()
        .access_mode(0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)
        .ok()?;
    handle_id(&file)
}
pub(crate) fn handle_id(file: &File) -> Option<(u64, [u8; 16])> {
    use std::os::windows::io::AsRawHandle;
    let mut info = FILE_ID_INFO::default();
    unsafe {
        GetFileInformationByHandleEx(
            HANDLE(file.as_raw_handle()),
            FileIdInfo,
            (&raw mut info).cast(),
            size_of::<FILE_ID_INFO>() as u32,
        )
        .ok()?
    }
    Some((info.VolumeSerialNumber, info.FileId.Identifier))
}
#[derive(Debug, Clone, PartialEq, Eq)]
struct RevisionStamp {
    identity: Option<(u64, [u8; 16])>,
    length: u64,
    created: SystemTime,
    modified: SystemTime,
    attributes: u32,
}
impl RevisionStamp {
    fn read(path: &Path) -> Result<Self> {
        use std::os::windows::fs::MetadataExt;
        let meta = fs::symlink_metadata(path)?;
        Ok(Self {
            identity: filesystem_id(path),
            length: meta.len(),
            created: meta.created()?,
            modified: meta.modified()?,
            attributes: meta.file_attributes(),
        })
    }
}
/// Refuse undo if another application has since modified the destination.
/// Recording children catches edits that don't change a directory timestamp.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Stamp {
    path: PathBuf,
    identity: Option<(u64, [u8; 16])>,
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
            identity: filesystem_id(root),
            entries,
        })
    }
    fn verify(&self) -> Result<()> {
        ensure!(
            &Self::read(&self.path)? == self,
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
// Read the unnamed content stream back from the staged object. Nothing
// becomes visible under the final name until validation completes.
fn verify_content(src: &Path, dst: &Path, control: &Progress) -> Result<()> {
    use std::io::Read;
    let mut a = File::open(src)?;
    let mut b = File::open(dst)?;
    let mut pending = a.metadata()?.len();
    ensure!(
        pending == b.metadata()?.len(),
        "复制校验失败，文件大小不一致"
    );
    let mut left = vec![0u8; 512 << 10];
    let mut right = vec![0u8; left.len()];
    while pending > 0 {
        control.check()?;
        let n = pending.min(left.len() as u64) as usize;
        a.read_exact(&mut left[..n])?;
        b.read_exact(&mut right[..n])?;
        ensure!(left[..n] == right[..n], "复制校验失败，内容不一致");
        control.advance(n as u64);
        pending -= n as u64;
    }
    ensure!(
        a.read(&mut left[..1])? == 0 && b.read(&mut right[..1])? == 0,
        "校验期间文件发生变化"
    );
    Ok(())
}
fn copy(src: &Path, dst: &Path, control: &Progress) -> Result<()> {
    let verify = control.0.verify.load(Ordering::Relaxed);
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
            control.plan(
                1,
                if verify {
                    item.size.saturating_mul(2)
                } else {
                    item.size
                },
            )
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
        if verify {
            verify_content(from, to, control)
                .with_context(|| format!("无法验证 {}", from.display()))?;
        }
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

/// Move siblings as one operation. Undo removes only the empty directory
/// created here. No rollback ever deletes the moved data.
fn gather(files: &[PathBuf], dir: &Path, ctrl: &Progress, report: &mut Report) -> Result<()> {
    let parent = dir.parent().context("请选择文件夹位置")?;
    names::validate(
        dir.file_name()
            .and_then(|s| s.to_str())
            .context("名称无效")?,
    )?;
    ensure!(!files.is_empty() && dir.is_absolute(), "请选择项目");
    let mut pairs = Vec::with_capacity(files.len());
    for src in files {
        ensure!(
            src.parent() == Some(parent) && names::exists(src)?,
            "只能将当前目录下的项目移入新文件夹"
        );
        pairs.push((src.clone(), dir.join(src.file_name().context("名称无效")?)));
    }
    ctrl.check()?;
    fs::create_dir(dir)?;
    if let Err(e) = relocate(&pairs, ctrl, || Ok(())) {
        let _ = fs::remove_dir(dir);
        return Err(e);
    }
    report.outputs.push(dir.to_owned());
    report
        .reverse
        .push(Inverse::Disperse(Stamp::read(dir)?, files.to_vec()));
    Ok(())
}
fn disperse(folder: &Stamp, files: &[PathBuf], ctrl: &Progress, report: &mut Report) -> Result<()> {
    folder.verify()?;
    let mut pairs = Vec::with_capacity(files.len());
    for original in files {
        ensure!(
            !names::exists(original)?,
            "原位置已有同名项目 {}",
            original.display()
        );
        pairs.push((
            folder
                .path
                .join(original.file_name().context("项目名称无效")?),
            original.clone(),
        ));
    }
    relocate(&pairs, ctrl, || Ok(fs::remove_dir(&folder.path)?))?;
    report.outputs.extend_from_slice(files);
    let stamps = files
        .iter()
        .map(|p| Stamp::read(p))
        .collect::<Result<Vec<_>>>()?;
    report
        .reverse
        .push(Inverse::Regroup(folder.path.clone(), stamps));
    Ok(())
}
fn relocate(
    pairs: &[(PathBuf, PathBuf)],
    ctrl: &Progress,
    finish: impl FnOnce() -> Result<()>,
) -> Result<()> {
    ctrl.plan(pairs.len() as u64, 0);
    let mut changed = 0;
    let result = (|| {
        for (from, to) in pairs {
            ctrl.check()?;
            ctrl.current(from);
            rename_only(from, to)?;
            changed += 1;
            ctrl.finish_one();
        }
        finish()
    })();
    if let Err(error) = result {
        let mut left = vec![];
        for (from, to) in pairs[..changed].iter().rev() {
            if rename_only(to, from).is_err() {
                left.push(to.display().to_string())
            }
        }
        if !left.is_empty() {
            bail!("{error:#}。以下项目仍在新位置 {}", left.join("、"))
        }
        return Err(error);
    }
    Ok(())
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
    fn group_siblings_undo_and_redo_stops_at_external_changes() {
        let root = tempfile::tempdir().unwrap();
        let p = |v: &str| root.path().join(v);
        fs::create_dir(p("pictures")).unwrap();
        fs::write(p("pictures/a"), "A").unwrap();
        fs::write(p("book"), "B").unwrap();
        let group = Job::Group(vec![p("book"), p("pictures")], p("项目"));
        let undo = run(group).action().unwrap();
        assert_eq!(fs::read(p("项目/pictures/a")).unwrap(), b"A");
        fs::write(p("book"), "external").unwrap();
        let denied = Job::Reverse(undo.clone()).run(&Progress::default());
        assert!(denied.error.is_some());
        assert!(p("项目/pictures").exists());
        fs::rename(p("book"), p("external")).unwrap();
        let redo = run(Job::Reverse(undo)).action().unwrap();
        assert!(p("pictures/a").is_file() && !p("项目").exists());
        let undo = run(Job::Reverse(redo)).action().unwrap();
        fs::write(p("项目/now"), "new").unwrap();
        assert!(Job::Reverse(undo).run(&Progress::default()).error.is_some());
        assert_eq!(fs::read(p("项目/book")).unwrap(), b"B");
        assert_eq!(fs::read(p("项目/now")).unwrap(), b"new");
        assert_eq!(fs::read(p("external")).unwrap(), b"external");
    }
    #[test]
    fn verify_after_copy_is_cancelable_and_rejects_single_byte_change() {
        let d = tempfile::tempdir().unwrap();
        let src = d.path().join("data");
        let to = d.path().join("copy");
        let mut payload = vec![0x50; 1024 * 1024 + 7];
        fs::write(&src, &payload).unwrap();
        let progress = Progress::default();
        progress.verify_copy(true);
        copy(&src, &to, &progress).unwrap();
        let r = progress.snapshot();
        assert_eq!(r.done, 2 * payload.len() as u64);
        let pos = payload.len() - 1;
        payload[pos] = 0x51;
        fs::write(&to, &payload).unwrap();
        assert!(verify_content(&src, &to, &progress).is_err());
        progress.cancel();
        assert!(verify_content(&src, &src, &progress).is_err());
    }
    #[test]
    fn relocate_restores_completed_steps_on_conflict() {
        let root = tempfile::tempdir().unwrap();
        let p = |v: &str| root.path().join(v);
        for k in ["1", "2", "B"] {
            fs::write(p(k), k).unwrap();
        }
        assert!(
            relocate(
                &[(p("1"), p("A")), (p("2"), p("B"))],
                &Progress::default(),
                || Ok(())
            )
            .is_err()
        );
        for k in ["1", "2", "B"] {
            assert_eq!(fs::read_to_string(p(k)).unwrap(), k);
        }
        assert!(!p("A").exists());
    }
    #[test]
    fn rename_undo_refuses_reused_name_before_changing_anything() {
        let dir = tempfile::tempdir().unwrap();
        let p = |leaf: &str| dir.path().join(leaf);
        fs::write(p("one"), "111").unwrap();
        fs::write(p("two"), "222").unwrap();
        let action = run(Job::Rename(vec![(p("one"), p("甲")), (p("two"), p("乙"))]))
            .action()
            .unwrap();
        let expected = RevisionStamp::read(&p("乙")).unwrap();
        fs::rename(p("乙"), p("elsewhere")).unwrap();
        fs::write(p("乙"), "333").unwrap();
        let actual = RevisionStamp::read(&p("乙")).unwrap();
        if expected.identity.is_some() {
            assert_ne!(expected.identity, actual.identity);
        }
        let reply = Job::Reverse(action).run(&Progress::default());
        assert!(reply.error.is_some());
        assert!(!p("one").exists() && !p("two").exists());
        assert_eq!(fs::read_to_string(p("甲")).unwrap(), "111");
        assert_eq!(fs::read_to_string(p("乙")).unwrap(), "333");
        assert_eq!(fs::read_to_string(p("elsewhere")).unwrap(), "222");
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

#[cfg(test)]
#[test]
fn sharing_failure_can_be_inspected_then_retried() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let doc = dir.path().join("绘图 & 发布.txt");
    let out = dir.path().join("备份");
    fs::write(&doc, b"123").unwrap();
    fs::create_dir(&out).unwrap();
    let held = File::options().read(true).share_mode(0).open(&doc).unwrap();
    let job = Job::Send(vec![doc.clone()], out.clone(), Transfer::Copy);
    let initial = job.clone().run(&Progress::default());
    assert!(initial.error.is_some());
    assert_eq!(initial.inspectable, vec![doc.clone()]);
    assert_eq!(fs::read_dir(&out).unwrap().count(), 0);
    drop(held);
    let success = job.run(&Progress::default());
    assert!(success.error.is_none() && success.inspectable.is_empty());
    assert_eq!(fs::read(&success.outputs[0]).unwrap(), b"123");
}
