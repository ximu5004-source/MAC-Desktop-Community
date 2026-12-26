//! All codecs feed the same path checks and writer. Never ask a shell to
//! expand an untrusted pathname on disk. Stage next to the intended target.
use crate::{
    Item,
    jobs::{Progress, rename_only, staging},
    names,
};
use anyhow::{Context, Result, bail, ensure};
use flate2::{Compression, read::MultiGzDecoder, write::GzEncoder};
use sevenz_rust2::{ArchiveEntry, ArchiveReader, ArchiveWriter, Password};
use std::{
    collections::HashSet,
    fs::{self, File},
    io::{self, BufReader, Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
mod change;
mod edit;
// Only serialize the final comparison and swap; large disk reads stay concurrent.
pub(crate) fn publish_lock() -> std::sync::MutexGuard<'static, ()> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    LOCK.lock().unwrap_or_else(|e| e.into_inner())
}
pub use change::Change;
pub(crate) use change::rewrite;
pub(crate) use edit::{Revision, append_zip, restore_zip};
use std::sync::{Arc, LazyLock, Mutex};
use zeroize::Zeroizing;
type Key = Arc<Zeroizing<String>>;
static KEYS: LazyLock<Mutex<std::collections::HashMap<PathBuf, Key>>> =
    LazyLock::new(Default::default);

pub fn set_password(file: &Path, value: Zeroizing<String>) {
    let mut keys = KEYS.lock().unwrap_or_else(|e| e.into_inner());
    if value.is_empty() {
        keys.remove(file);
    } else {
        if keys.len() > 32 {
            keys.clear()
        }
        keys.insert(file.to_path_buf(), Arc::new(value));
    }
}
fn password(file: &Path) -> Option<Key> {
    KEYS.lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(file)
        .cloned()
}
pub fn editable(file: &Path) -> bool {
    Codec::detect(file).ok() == Some(Codec::Zip)
}
pub fn can_unlock(file: &Path) -> bool {
    matches!(Codec::detect(file), Ok(Codec::Zip | Codec::Seven))
}
const MAX_ENTRIES: usize = 200_000;
const UNPACK_LIMIT: u64 = 64 * 1024 * 1024 * 1024;
#[derive(Clone, Debug)]
pub struct Member {
    pub packed: Option<u64>,
    pub encrypted: bool,
    pub path: String,
    pub folder: bool,
    pub bytes: u64,
}
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Codec {
    Zip,
    Seven,
    Tar,
    Tgz,
    System,
}
impl Codec {
    // Limit probing to a single block on a worker. Directory rendering and
    // output format selection must never open an offline file or hydrate it.
    fn from_file(file: &mut File, path: &Path) -> Result<Self> {
        use std::io::Seek;
        let mut first = [0u8; 512];
        let n = file.read(&mut first)?;
        file.rewind()?;
        let h = &first[..n];
        if h.starts_with(b"PK\x03\x04")
            || h.starts_with(b"PK\x05\x06")
            || h.starts_with(b"PK\x07\x08")
        {
            Ok(Self::Zip)
        } else if h.starts_with(b"7z\xbc\xaf\x27\x1c") {
            Ok(Self::Seven)
        } else if h.starts_with(b"\x1f\x8b\x08") {
            Ok(Self::Tgz)
        } else if h.get(257..262) == Some(b"ustar") {
            Ok(Self::Tar)
        } else if [
            b"Rar!\x1a\x07".as_slice(),
            b"\xfd7zXZ\0",
            b"BZh",
            b"\x28\xb5\x2f\xfd",
            b"MSCF",
            b"MSWIM\0",
        ]
        .iter()
        .any(|magic| h.starts_with(magic))
        {
            Ok(Self::System)
        } else {
            Self::detect(path)
        }
    }
    fn detect(path: &Path) -> Result<Self> {
        let s = path
            .file_name()
            .unwrap_or_default()
            .to_string_lossy()
            .to_lowercase();
        Ok(if s.ends_with(".zip") {
            Self::Zip
        } else if s.ends_with(".7z") {
            Self::Seven
        } else if s.ends_with(".tar") {
            Self::Tar
        } else if s.ends_with(".tgz") || s.ends_with(".tar.gz") {
            Self::Tgz
        } else if [
            ".rar", ".tar.zst", ".tar.xz", ".tar.bz2", ".tbz", ".txz", ".cab", ".iso", ".xar",
            ".cpio", ".wim",
        ]
        .iter()
        .any(|v| s.ends_with(v))
        {
            Self::System
        } else {
            bail!("请用此文件的默认应用打开")
        })
    }
}
pub fn supported(path: &Path) -> bool {
    Codec::detect(path).is_ok()
}
pub fn dest(path: &Path) -> Result<PathBuf> {
    let ext = path
        .extension()
        .unwrap_or_default()
        .to_string_lossy()
        .to_ascii_lowercase();
    let mut base = path.with_extension("");
    if matches!(ext.as_str(), "gz" | "zst" | "xz" | "bz2")
        && base
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("tar"))
    {
        base.set_extension("");
    }
    names::vacant(
        path.parent().context("没有上级文件夹")?,
        base.file_name().context("压缩包名称无效")?,
        true,
        &mut HashSet::new(),
    )
}
fn safe_relative(input: &str) -> Result<String> {
    ensure!(
        input.len() <= 32767 && !input.starts_with(['\\', '/']),
        "压缩包中包含绝对路径或过长路径"
    );
    let mut parts = Vec::new();
    for part in input.split(['\\', '/']) {
        if part.is_empty() || part == "." {
            continue;
        }
        names::validate(part)?;
        parts.push(part)
    }
    ensure!(parts.len() <= 256, "压缩包中的目录层级过深");
    Ok(parts.join("/"))
}
struct Sink<'a> {
    path: Option<&'a Path>,
    selection: Option<&'a [String]>,
    control: &'a Progress,
    seen: HashSet<String>,
    entries: Vec<Member>,
    total: u64,
    single: Option<&'a str>,
    budget: Option<u64>,
    zone: Vec<u8>,
}
impl Sink<'_> {
    fn wanted(&self, path: &str) -> bool {
        if let Some(only) = self.single {
            return path == only;
        }
        self.selection.is_none_or(|names| {
            names.iter().any(|name| {
                name == path || path.strip_prefix(name).is_some_and(|r| r.starts_with('/'))
            })
        })
    }
    fn put(&mut self, path: &str, dir: bool, bytes: u64, stream: &mut dyn Read) -> Result<()> {
        self.control.check()?;
        let path = safe_relative(path)?;
        if path.is_empty() && dir {
            return Ok(());
        }
        ensure!(!path.is_empty(), "压缩目录没有名称");
        ensure!(self.entries.len() < MAX_ENTRIES, "压缩包文件数量过多");
        self.total = self
            .total
            .checked_add(bytes)
            .context("解压后大小超出范围")?;
        ensure!(
            self.total <= UNPACK_LIMIT || self.path.is_none(),
            "解压后将超过 64 GB，请使用专用工具"
        );
        self.entries.push(Member {
            packed: None,
            encrypted: false,
            path: path.clone(),
            folder: dir,
            bytes,
        });
        let Some(root) = self.path else { return Ok(()) };
        if !self.wanted(&path) {
            return Ok(());
        }
        if let Some(left) = self.budget.as_mut() {
            ensure!(self.seen.len() < 4096, "项目过多，请使用解压功能");
            *left = left
                .checked_sub(bytes)
                .context("超过 256 MB，请使用解压功能")?;
        }
        if self.single.is_some() {
            ensure!(!dir && bytes <= 32 << 20, "解压后可以预览此文件")
        }
        ensure!(self.seen.insert(path.to_lowercase()), "发现重复名称 {path}");
        let target = root.join(&path);
        self.control.plan(1, bytes);
        self.control.current(&target);
        if dir {
            fs::create_dir_all(&target)?;
        } else {
            fs::create_dir_all(target.parent().context("目录无效")?)?;
            let mut file = File::create_new(&target)?;
            let read = io::copy(&mut Meter(stream.take(bytes), self.control), &mut file)?;
            ensure!(read == bytes, "{path} 长度不匹配");
            // A final read is needed for decoders that check CRC at EOF.
            ensure!(stream.read(&mut [0; 1])? == 0, "{path} 长度超过目录声明");
            drop(file);
            crate::origin::attach(&target, &self.zone)?;
        }
        self.control.finish_one();
        Ok(())
    }
    fn tar(&mut self, reader: impl Read) -> Result<()> {
        let mut tar = tar::Archive::new(reader);
        for entry in tar.entries()? {
            let mut entry = entry?;
            let raw = entry.path_bytes();
            let path = std::str::from_utf8(&raw)
                .context("当前不支持这种路径编码")?
                .to_owned();
            let ty = entry.header().entry_type();
            ensure!(ty.is_dir() || ty.is_file(), "压缩包包含特殊文件或链接");
            self.put(&path, ty.is_dir(), entry.size(), &mut entry)?;
        }
        Ok(())
    }
    fn system(&mut self, source: &Path) -> Result<()> {
        // Windows bsdtar can stream other archive formats as PAX. It is
        // never given an output directory or invoked through a command shell.
        let exe = PathBuf::from(std::env::var_os("SystemRoot").context("找不到 Windows 目录")?)
            .join("System32/tar.exe");
        let mut member = std::ffi::OsString::from("@");
        member.push(source.as_os_str());
        let mut cmd = Command::new(exe);
        cmd.args(["-cf", "-", "--format", "pax"])
            .arg(member)
            .creation_flags(0x08000000)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        let mut child = cmd.spawn().context("无法加载 Windows 归档工具")?;
        let mut stream = BufReader::new(child.stdout.take().context("系统归档流不可用")?);
        let result = self.tar(&mut stream).and_then(|_| {
            io::copy(&mut stream, &mut io::sink())?;
            Ok(())
        });
        if result.is_err() {
            let _ = child.kill();
        }
        let status = child.wait()?;
        result?;
        ensure!(
            status.success(),
            "系统未能读取该压缩包，请检查文件格式或密码"
        );
        Ok(())
    }
    fn run(&mut self, path: &Path) -> Result<()> {
        let mut file = File::open(path)?;
        if self.path.is_some() {
            self.zone = crate::origin::read(path)?;
        }
        let pass = password(path);
        match Codec::from_file(&mut file, path)? {
            Codec::Zip => {
                let mut zip = zip::ZipArchive::new(BufReader::new(file))?;
                ensure!(zip.len() <= MAX_ENTRIES, "压缩包文件数量过多");
                for i in 0..zip.len() {
                    let info = zip.by_index_raw(i)?;
                    ensure!(!info.is_symlink(), "压缩包包含符号链接");
                    let name = safe_relative(info.name())?;
                    let encrypted = info.encrypted();
                    if self.path.is_none() || !self.wanted(&name) {
                        self.put(&name, info.is_dir(), info.size(), &mut io::empty())?;
                        if !info.is_dir()
                            && let Some(last) = self.entries.last_mut()
                        {
                            last.packed = Some(info.compressed_size());
                            last.encrypted = encrypted;
                        }
                        continue;
                    }
                    drop(info);
                    let mut entry = if encrypted {
                        let key = pass.as_ref().context("请点“输入密码”解锁压缩包")?;
                        zip.by_index_decrypt(i, key.as_bytes())
                            .context("请检查压缩包密码")?
                    } else {
                        zip.by_index(i)?
                    };
                    self.put(&name, entry.is_dir(), entry.size(), &mut entry)?;
                }
            }
            Codec::Seven => {
                let mut a = ArchiveReader::new_with_memory_limit(
                    BufReader::new(file),
                    pass.as_ref()
                        .map(|key| Password::from(key.as_str()))
                        .unwrap_or_else(Password::empty),
                    256 * 1024,
                )?;
                if self.path.is_none() {
                    for job in &a.archive().files {
                        self.put(job.name(), job.is_directory(), job.size(), &mut io::empty())?
                    }
                } else {
                    let mut bad = None;
                    a.for_each_entries(|entry, s| {
                        let outcome = self.put(entry.name(), entry.is_directory(), entry.size(), s);
                        if let Err(error) = outcome {
                            bad = Some(error);
                            return Ok(false);
                        }
                        Ok(true)
                    })?;
                    if let Some(e) = bad {
                        return Err(e);
                    }
                }
            }
            Codec::Tar => self.tar(BufReader::new(file))?,
            Codec::Tgz => self.tar(MultiGzDecoder::new(BufReader::new(file)))?,
            Codec::System => self.system(path)?,
        }
        Ok(())
    }
}
pub fn inspect(input: &Path, control: &Progress) -> Result<Vec<Member>> {
    let mut sink = Sink {
        path: None,
        selection: None,
        control,
        seen: HashSet::new(),
        entries: vec![],
        total: 0,
        single: None,
        budget: None,
        zone: Vec::new(),
    };
    sink.run(input)?;
    Ok(sink.entries)
}
pub(crate) fn for_preview(
    input: &Path,
    member: &str,
    into: &Path,
    ctrl: &Progress,
) -> Result<PathBuf> {
    let name = safe_relative(member)?;
    ensure!(!name.is_empty(), "没有选择要预览的文件");
    let mut sink = Sink {
        path: Some(into),
        selection: None,
        control: ctrl,
        seen: HashSet::new(),
        entries: vec![],
        total: 0,
        single: Some(&name),
        budget: None,
        zone: Vec::new(),
    };
    sink.run(input)?;
    ensure!(sink.seen.len() == 1, "未找到压缩包成员");
    ctrl.check()?;
    Ok(into.join(name))
}

pub fn unpack(
    input: &Path,
    into: &Path,
    selection: Option<&[String]>,
    ctrl: &Progress,
) -> Result<()> {
    let staging = staging(into)?;
    let root = staging.path().join("unpacked");
    fs::create_dir(&root)?;
    let mut sink = Sink {
        path: Some(&root),
        selection,
        control: ctrl,
        seen: HashSet::new(),
        entries: vec![],
        total: 0,
        single: None,
        budget: None,
        zone: Vec::new(),
    };
    sink.run(input)?;
    ensure!(
        selection.is_none() || !sink.seen.is_empty(),
        "未在压缩包中找到选中项目"
    );
    ctrl.check()?;
    rename_only(&root, into)
}

struct Meter<'a, R>(R, &'a Progress);
impl<R: Read> Read for Meter<'_, R> {
    fn read(&mut self, b: &mut [u8]) -> io::Result<usize> {
        self.1.check().map_err(io::Error::other)?;
        let n = self.0.read(b)?;
        self.1.advance(n as u64);
        Ok(n)
    }
}
struct Source {
    path: PathBuf,
    name: String,
    folder: bool,
}
fn add_tar<T: Write>(mut writer: tar::Builder<T>, list: &[Source], ctrl: &Progress) -> Result<T> {
    for src in list {
        ctrl.check()?;
        ctrl.current(&src.path);
        let meta = fs::symlink_metadata(&src.path)?;
        let mut header = tar::Header::new_gnu();
        header.set_metadata(&meta);
        if src.folder {
            writer.append_data(&mut header, &src.name, io::empty())?;
        } else {
            writer.append_data(&mut header, &src.name, Meter(File::open(&src.path)?, ctrl))?;
        }
        ctrl.finish_one()
    }
    Ok(writer.into_inner()?)
}
pub fn pack(paths: &[PathBuf], target: &Path, ctrl: &Progress) -> Result<()> {
    let fmt = Codec::detect(target)?;
    ensure!(fmt != Codec::System, "请选择 zip、7z、tar 或 tar.gz");
    let list = collect_sources(paths, ctrl)?;
    write_bundle(fmt, target, list, ctrl)
}
fn collect_sources(paths: &[PathBuf], ctrl: &Progress) -> Result<Vec<Source>> {
    let mut names = HashSet::new();
    let mut list = Vec::new();
    let mut queue = paths.to_vec();
    while let Some(p) = queue.pop() {
        let parent = p.parent().context("不能直接压缩盘符")?;
        let mut pending = vec![p.clone()];
        while let Some(path) = pending.pop() {
            ctrl.check()?;
            ensure!(list.len() < MAX_ENTRIES, "项目太多");
            let item = Item::from_path(&path)?;
            ensure!(
                !item.link() && !item.online_only(),
                "请先本地保存，或移除链接项目 {}",
                path.display()
            );
            let name = safe_relative(path.strip_prefix(parent)?.to_str().context("无效文件名")?)?;
            ensure!(
                names.insert(name.to_lowercase()),
                "压缩包中有重名项目 {name}"
            );
            if item.is_folder() {
                for child in fs::read_dir(&path)? {
                    pending.push(child?.path())
                }
            }
            ctrl.plan(1, item.size);
            list.push(Source {
                path,
                name,
                folder: item.is_folder(),
            });
        }
    }
    Ok(list)
}
fn write_bundle(fmt: Codec, target: &Path, list: Vec<Source>, ctrl: &Progress) -> Result<()> {
    let temp = staging(target)?;
    let tmp = temp.path().join("bundle");
    let file = File::create_new(&tmp)?;
    let mut file = match fmt {
        Codec::Zip => {
            let mut a = zip::ZipWriter::new(file);
            let options = zip::write::SimpleFileOptions::default().large_file(true);
            for s in list {
                ctrl.check()?;
                ctrl.current(&s.path);
                if s.folder {
                    a.add_directory(&s.name, options)?
                } else {
                    a.start_file(&s.name, options)?;
                    io::copy(&mut Meter(File::open(&s.path)?, ctrl), &mut a)?;
                }
                ctrl.finish_one();
            }
            a.finish()?
        }
        Codec::Seven => {
            let mut a = ArchiveWriter::new(file)?;
            for s in list {
                ctrl.check()?;
                ctrl.current(&s.path);
                let entry = ArchiveEntry::from_path(&s.path, s.name);
                let input = if s.folder {
                    None
                } else {
                    Some(Meter(File::open(&s.path)?, ctrl))
                };
                a.push_archive_entry(entry, input)?;
                ctrl.finish_one();
            }
            a.finish()?
        }
        Codec::Tar => add_tar(tar::Builder::new(file), &list, ctrl)?,
        Codec::Tgz => add_tar(
            tar::Builder::new(GzEncoder::new(file, Compression::fast())),
            &list,
            ctrl,
        )?
        .finish()?,
        Codec::System => bail!("格式不支持"),
    };
    file.flush()?;
    file.sync_all()?;
    drop(file);
    ctrl.check()?;
    rename_only(&tmp, target)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn names_are_relative_and_contained() {
        for n in [
            "/bad",
            r"\bad",
            r"\\host\file",
            r"C:\bad",
            r"..\file",
            "../file",
            "a/../b",
            "a/file:stream",
            "NUL",
            "////",
        ] {
            assert!(safe_relative(n).is_err(), "{n}")
        }
        assert_eq!(safe_relative("./作品/草图.svg").unwrap(), "作品/草图.svg");
    }
    #[test]
    fn four_round_trips_and_selective_restore() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let original = root.join("设计 项目");
        fs::create_dir(&original).unwrap();
        fs::create_dir(original.join("empty")).unwrap();
        fs::write(original.join("file.txt"), "中文 bytes").unwrap();
        fs::write(original.join("data"), [1, 2, 3]).unwrap();
        let p = Progress::default();
        for ext in ["zip", "7z", "tar", "tar.gz"] {
            let f = root.join(format!("导出.{ext}"));
            pack(std::slice::from_ref(&original), &f, &p).unwrap();
            let marker = crate::origin::INTERNET;
            assert!(crate::origin::read(&f).unwrap().is_empty());
            crate::origin::attach(&f, marker).unwrap();
            let list = inspect(&f, &p).unwrap();
            assert_eq!(list.len(), 4, "{ext} {list:?}");
            let out = root.join(format!("还原 {ext}"));
            unpack(&f, &out, None, &p).unwrap();
            assert!(out.join("设计 项目/empty").is_dir());
            assert_eq!(fs::read(out.join("设计 项目/data")).unwrap(), [1, 2, 3]);
            let single = root.join(format!("单个 {ext}"));
            unpack(&f, &single, Some(&["设计 项目/file.txt".to_owned()]), &p).unwrap();
            assert_eq!(
                fs::read_to_string(single.join("设计 项目/file.txt")).unwrap(),
                "中文 bytes"
            );
            assert!(!single.join("设计 项目/data").exists());
            assert_eq!(
                crate::origin::read(&out.join("设计 项目/data")).unwrap(),
                marker
            );
            assert_eq!(
                crate::origin::read(&single.join("设计 项目/file.txt")).unwrap(),
                marker
            );
            let mislabeled = root.join(format!(
                "伪扩展名 {ext}.{}",
                if ext == "tar" { "zip" } else { "tar" }
            ));
            fs::rename(f, &mislabeled).unwrap();
            assert_eq!(inspect(&mislabeled, &p).unwrap().len(), 4);
            let preview = tempfile::tempdir().unwrap();
            let text = for_preview(&mislabeled, "设计 项目/file.txt", preview.path(), &p).unwrap();
            assert_eq!(crate::origin::read(&text).unwrap(), marker);
            assert_eq!(fs::read_to_string(text).unwrap(), "中文 bytes");
        }
    }
    #[test]
    fn unsafe_archive_does_not_publish_partial_files() {
        let d = tempfile::tempdir().unwrap();
        let root = d.path();
        let f = root.join("demo.zip");
        let mut zip = zip::ZipWriter::new(File::create_new(&f).unwrap());
        for name in ["ok.txt", "../outside.txt"] {
            zip.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            zip.write_all(b"x").unwrap()
        }
        zip.finish().unwrap();
        let out = root.join("result");
        assert!(unpack(&f, &out, None, &Progress::default()).is_err());
        assert!(!out.exists());
        assert_eq!(fs::read_dir(root).unwrap().count(), 1);
    }
    #[test]
    fn windows_filter_pipes_to_private_reader() {
        let d = tempfile::tempdir().unwrap();
        let p = Progress::default();
        let base = d.path();
        let data = base.join("资料.txt");
        fs::write(&data, "备注").unwrap();
        let z = base.join("renamed.zip");
        pack(&[data], &z, &p).unwrap();
        let arc = z.with_extension("cab");
        fs::rename(z, &arc).unwrap();
        let out = base.join("test");
        unpack(&arc, &out, None, &p).unwrap();
        assert_eq!(fs::read_to_string(out.join("资料.txt")).unwrap(), "备注");
    }
}

#[cfg(test)]
#[test]
#[ignore = "requires the libarchive test_read_format_rar5_stored fixture"]
fn external_rar5_round_trip() {
    let path =
        PathBuf::from(std::env::var_os("DESKTOP_RAR5_SAMPLE").expect("set DESKTOP_RAR5_SAMPLE"));
    let ctrl = Progress::default();
    let members = inspect(&path, &ctrl).unwrap();
    assert_eq!(members.len(), 1);
    assert_eq!(members[0].bytes, 29);
    let temp = tempfile::tempdir().unwrap();
    let out = temp.path().join("还原");
    unpack(&path, &out, None, &ctrl).unwrap();
    assert_eq!(
        fs::read_to_string(out.join(&members[0].path))
            .unwrap()
            .trim(),
        "hello libarchive test suite!"
    );
}

/// A selection prepared for the Shell. Never pass a synthetic archive path to OLE.
/// Keeping the TempDir alive also keeps the selected data alive for delayed readers.
pub struct Export {
    _files: tempfile::TempDir,
    pub paths: Vec<PathBuf>,
}
pub fn export(input: &Path, picks: &[String], control: &Progress) -> Result<Export> {
    ensure!(
        !picks.is_empty() && picks.len() <= 4096,
        "请选择 1 至 4096 个项目"
    );
    ensure!(
        crate::preview::local(&Item::from_path(input)?),
        "请先将压缩包保存到本机"
    );
    let names = picks
        .iter()
        .map(|p| safe_relative(p))
        .collect::<Result<Vec<_>>>()?;
    ensure!(
        names.iter().all(|s| !s.is_empty()),
        "请选择压缩包内的文件或文件夹"
    );
    let temp = tempfile::Builder::new().prefix("files-drop-").tempdir()?;
    let mut sink = Sink {
        path: Some(temp.path()),
        selection: Some(&names),
        control,
        seen: HashSet::new(),
        entries: vec![],
        total: 0,
        single: None,
        budget: Some(256 << 20),
        zone: Vec::new(),
    };
    sink.run(input)?;
    control.check()?;
    let paths = names
        .into_iter()
        .map(|s| temp.path().join(s))
        .collect::<Vec<_>>();
    ensure!(
        paths.iter().all(|p| p.exists()),
        "未找到选中的项目，请刷新压缩包"
    );
    Ok(Export {
        _files: temp,
        paths,
    })
}

#[cfg(test)]
#[test]
fn copies_outlive_the_decoder_and_preserve_paths_until_released() {
    let t = tempfile::tempdir().unwrap();
    let dir = t.path().join("设计");
    fs::create_dir_all(dir.join("图标")).unwrap();
    fs::write(dir.join("记录.txt"), "记录 · 1").unwrap();
    fs::write(dir.join("图标").join("新.svg"), "<svg/>").unwrap();
    let file = t.path().join("资料.zip");
    pack(&[dir], &file, &Progress::default()).unwrap();
    let original = fs::read(&file).unwrap();
    let group = export(
        &file,
        &["设计/记录.txt".into(), "设计/图标".into()],
        &Progress::default(),
    )
    .unwrap();
    let copy = group.paths[0].clone();
    assert_eq!(fs::read_to_string(&copy).unwrap(), "记录 · 1");
    assert!(group.paths[1].join("新.svg").exists());
    assert_eq!(fs::read(&file).unwrap(), original);
    drop(group);
    assert!(!copy.exists());
    for bad in ["../设计", "设计/../无", "不存在", ""] {
        assert!(export(&file, &[bad.to_string()], &Progress::default()).is_err())
    }
}
