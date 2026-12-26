//! Construct an independent ZIP file, then publish with a reversible
//! ReplaceFile operation. Never re-encode existing compressed payloads.
use super::*;
use desktop_kit::shell::parsing_name;
use std::{
    io::{Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
};
use windows::Win32::Storage::FileSystem::{
    FILE_SHARE_DELETE, FILE_SHARE_READ, REPLACE_FILE_FLAGS, ReplaceFileW,
};

#[derive(Debug, Clone)]
pub(crate) struct Revision(Arc<tempfile::TempDir>);
impl Revision {
    pub(crate) fn path(&self) -> PathBuf {
        self.0.path().join("previous.zip")
    }
}
pub(super) fn folder(file: &Path) -> Result<tempfile::TempDir> {
    Ok(tempfile::Builder::new()
        .prefix(".files-edit-")
        .tempdir_in(file.parent().context("压缩包缺少父目录")?)?)
}
pub(super) fn install(file: &Path, staged: &Path) -> Result<Revision> {
    let backup = folder(file)?;
    let previous = backup.path().join("previous.zip");
    let result = unsafe {
        ReplaceFileW(
            &parsing_name(file),
            &parsing_name(staged),
            &parsing_name(&previous),
            REPLACE_FILE_FLAGS(0),
            None,
            None,
        )
    };
    if let Err(e) = result {
        if previous.try_exists().unwrap_or(true) {
            // Some filesystems have already moved the old file when a
            // subsequent step fails. Keep its only copy for recovery.
            let _ = backup.keep();
            if !file.try_exists().unwrap_or(true) && rename_only(&previous, file).is_ok() {
                bail!("ZIP 更新失败，已恢复原文件 · {e}")
            }
            bail!("ZIP 更新失败，请检查备份 {} · {e}", previous.display())
        }
        return Err(e.into());
    }
    Ok(Revision(Arc::new(backup)))
}
pub(crate) fn restore_zip(file: &Path, old: &Revision) -> Result<Revision> {
    let stored = old.path();
    ensure!(stored.is_file(), "未找到上一版 ZIP");
    install(file, &stored)
}
pub(crate) fn append_zip(
    file: &Path,
    sub: &str,
    paths: &[PathBuf],
    progress: &Progress,
) -> Result<Revision> {
    let prefix = safe_relative(sub)?;
    ensure!(
        editable(file) && !paths.is_empty(),
        "请选择 ZIP 包和要添加的项目"
    );
    let item = Item::from_path(file)?;
    ensure!(
        !item.link() && !item.online_only() && !item.readonly(),
        "需要可写的本地 ZIP 文件"
    );
    let mut input = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
        .open(file)?;
    let id = crate::jobs::handle_id(&input).context("无法核对 ZIP 文件标识")?;
    let length = input.metadata()?.len();
    let modified = input.metadata()?.modified()?;
    let mut list = collect_sources(paths, progress)?;
    let mut taken = HashSet::new();
    let mut regular = HashSet::new();
    {
        let mut old = zip::ZipArchive::new(&mut input)?;
        ensure!(old.len() + list.len() <= MAX_ENTRIES, "压缩包项目过多");
        for i in 0..old.len() {
            progress.check()?;
            let f = old.by_index_raw(i)?;
            ensure!(
                !f.encrypted() && !f.is_symlink(),
                "无法向有密码或链接的 ZIP 包添加文件"
            );
            let name = safe_relative(f.name())?.to_lowercase();
            ensure!(taken.insert(name.clone()), "ZIP 包中已有重复名称");
            if !f.is_dir() {
                regular.insert(name);
            }
        }
    }
    for entry in &mut list {
        ensure!(
            names::key(&entry.path) != names::key(file),
            "不能将 ZIP 包添加到自身"
        );
        if !prefix.is_empty() {
            entry.name = format!("{prefix}/{}", entry.name)
        }
        let key = entry.name.to_lowercase();
        ensure!(taken.insert(key.clone()), "ZIP 包中已有 {}", entry.name);
        for (idx, _) in key.match_indices('/') {
            ensure!(!regular.contains(&key[..idx]), "有同名文件占用子目录")
        }
        if !entry.folder {
            regular.insert(key);
        }
    }
    for key in &taken {
        for (idx, _) in key.match_indices('/') {
            ensure!(
                !regular.contains(&key[..idx]),
                "文件与目录同名，未更新 ZIP 包"
            );
        }
    }
    let tmp = folder(file)?;
    let next = tmp.path().join("next.zip");
    input.seek(SeekFrom::Start(0))?;
    progress.plan(1, length);
    let mut output = File::options()
        .create_new(true)
        .read(true)
        .write(true)
        .open(&next)?;
    io::copy(&mut Meter(&mut input, progress), &mut output)?;
    progress.finish_one();
    output.rewind()?;
    let mut writer = zip::ZipWriter::new_append(output)?;
    let options = zip::write::SimpleFileOptions::default().large_file(true);
    for entry in list {
        progress.check()?;
        progress.current(&entry.path);
        if entry.folder {
            writer.add_directory(entry.name, options)?
        } else {
            writer.start_file(entry.name, options)?;
            io::copy(&mut Meter(File::open(entry.path)?, progress), &mut writer)?;
        }
        progress.finish_one()
    }
    writer.finish()?.sync_all()?;
    let verified = zip::ZipArchive::new(File::open(&next)?)?;
    ensure!(verified.len() == taken.len(), "新 ZIP 包校验失败");
    drop(verified);
    progress.check()?;
    let _guard = publish_lock();
    let current = file.metadata()?;
    ensure!(
        crate::jobs::filesystem_id(file) == Some(id)
            && length == current.len()
            && modified == current.modified()?,
        "ZIP 包在操作期间已改变"
    );
    drop(input);
    install(file, &next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Job;
    #[test]
    fn zip_append_preserves_bytes_and_can_be_undone_once_per_revision() {
        let temp = tempfile::tempdir().unwrap();
        let d = temp.path();
        let first = d.join("older.txt");
        let next = d.join("新稿.txt");
        fs::write(&first, b"old").unwrap();
        fs::write(&next, b"new").unwrap();
        let path = d.join("studio.zip");
        pack(&[first], &path, &Progress::default()).unwrap();
        let original = fs::read(&path).unwrap();
        let edit = Job::AddToZip {
            file: path.clone(),
            sub: "草稿".into(),
            paths: vec![next.clone()],
        };
        let outcome = edit.clone().run(&Progress::default());
        assert!(outcome.error.is_none(), "{:?}", outcome.error);
        let changed = fs::read(&path).unwrap();
        assert_ne!(original, changed);
        let out = d.join("result");
        unpack(&path, &out, None, &Progress::default()).unwrap();
        assert_eq!(fs::read(out.join("草稿/新稿.txt")).unwrap(), b"new");
        assert_eq!(fs::read(out.join("older.txt")).unwrap(), b"old");
        assert!(edit.run(&Progress::default()).error.is_some());
        assert_eq!(fs::read(&path).unwrap(), changed);
        let undone = Job::Reverse(outcome.action().unwrap()).run(&Progress::default());
        assert!(undone.error.is_none(), "{:?}", undone.error);
        assert_eq!(fs::read(&path).unwrap(), original);
        let redone = Job::Reverse(undone.action().unwrap()).run(&Progress::default());
        assert!(redone.error.is_none(), "{:?}", redone.error);
        assert_eq!(fs::read(&path).unwrap(), changed);
        fs::write(&path, b"independent edit").unwrap();
        assert!(
            Job::Reverse(redone.action().unwrap())
                .run(&Progress::default())
                .error
                .is_some()
        );
        assert_eq!(fs::read(&path).unwrap(), b"independent edit")
    }
    #[test]
    fn encrypted_member_requires_the_supplied_password() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("fixture.zip");
        let mut w = zip::ZipWriter::new(File::create_new(&path).unwrap());
        let opt = zip::write::SimpleFileOptions::default()
            .with_aes_encryption(zip::AesMode::Aes256, "fixture");
        w.start_file("sample.txt", opt).unwrap();
        w.write_all(b"preserved").unwrap();
        w.finish().unwrap();
        let dest = dir.path().join("opened");
        assert_eq!(inspect(&path, &Progress::default()).unwrap().len(), 1);
        assert!(unpack(&path, &dest, None, &Progress::default()).is_err());
        assert!(!dest.exists());
        set_password(&path, Zeroizing::new("fixture".into()));
        unpack(&path, &dest, None, &Progress::default()).unwrap();
        set_password(&path, Zeroizing::default());
        assert_eq!(fs::read(dest.join("sample.txt")).unwrap(), b"preserved")
    }
}
