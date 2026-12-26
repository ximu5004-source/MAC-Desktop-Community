//! Local-only file information. Long reads run only on explicit request.
use crate::{
    Item, Kind,
    jobs::{Progress, handle_id},
};
use anyhow::{Context, Result, ensure};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File},
    io::Read,
    os::windows::{
        fs::{MetadataExt, OpenOptionsExt},
        io::AsRawHandle,
    },
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::HANDLE,
        Storage::FileSystem::*,
        UI::Shell::{ASSOCF_INIT_IGNOREUNKNOWN, ASSOCSTR_FRIENDLYAPPNAME, AssocQueryStringW},
    },
    core::{HSTRING, PWSTR},
};
type FileKey = (u64, [u8; 16]);

#[derive(Clone, Debug, Default)]
pub struct Facts {
    key: Option<FileKey>,
    pub default_app: Option<String>,
    pub allocation: Option<u64>,
    pub marked: bool,
}
fn open(path: &Path, write: bool) -> Result<File> {
    let rights = if write {
        FILE_READ_ATTRIBUTES | FILE_WRITE_ATTRIBUTES
    } else {
        FILE_READ_ATTRIBUTES
    };
    Ok(File::options()
        .access_mode(rights.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(path)?)
}
fn default_application(extension: &str) -> Option<String> {
    if extension.is_empty() || extension.encode_utf16().count() > 128 {
        return None;
    }
    let mut text = [0u16; 1024];
    let mut len = text.len() as u32;
    let ext = HSTRING::from(format!(".{extension}"));
    unsafe {
        AssocQueryStringW(
            ASSOCF_INIT_IGNOREUNKNOWN,
            ASSOCSTR_FRIENDLYAPPNAME,
            &ext,
            None,
            Some(PWSTR(text.as_mut_ptr())),
            &mut len,
        )
        .ok()
        .ok()?;
    }
    let pos = text.iter().position(|v| *v == 0).unwrap_or(text.len());
    (pos > 0).then(|| String::from_utf16_lossy(&text[..pos]))
}
impl Facts {
    pub fn query(item: &Item) -> Self {
        if !crate::preview::local(item) {
            return Self::default();
        }
        let mut info = Self::default();
        if let Ok(file) = open(&item.path, false) {
            info.key = handle_id(&file);
            let mut sizes = FILE_STANDARD_INFO::default();
            if !item.is_folder()
                && unsafe {
                    GetFileInformationByHandleEx(
                        HANDLE(file.as_raw_handle()),
                        FileStandardInfo,
                        (&raw mut sizes).cast(),
                        size_of::<FILE_STANDARD_INFO>() as u32,
                    )
                }
                .is_ok()
            {
                info.allocation = Some(sizes.AllocationSize.max(0) as u64)
            }
        }
        if !item.is_folder() {
            info.default_app = default_application(&item.extension);
            info.marked = crate::origin::read(&item.path).is_ok_and(|z| !z.is_empty());
        }
        info
    }
    pub fn editable(&self, item: &Item) -> bool {
        self.key.is_some()
            && item.path.parent().is_some()
            && item.attributes & FILE_ATTRIBUTE_SYSTEM.0 == 0
            && !item.online_only()
            && !item.link()
    }
    pub fn attribute(&self, item: &Item, which: Attribute, on: bool) -> Result<Item> {
        ensure!(self.editable(item), "此项目请使用 Windows 属性");
        ensure!(
            !item.is_folder() || which != Attribute::ReadOnly,
            "无法对文件夹设置只读"
        );
        let file = open(&item.path, true).context("无法修改项目属性")?;
        ensure!(handle_id(&file) == self.key, "项目已被替换，请重新选择");
        let mask = which.mask();
        let attr = file.metadata()?.file_attributes();
        ensure!(attr == item.attributes, "项目属性已经改变，请刷新");
        let mut value = if on { attr | mask } else { attr & !mask };
        value &= !FILE_ATTRIBUTE_NORMAL.0;
        if value == 0 {
            value = FILE_ATTRIBUTE_NORMAL.0
        }
        let update = FILE_BASIC_INFO {
            FileAttributes: value,
            ..Default::default()
        };
        unsafe {
            SetFileInformationByHandle(
                HANDLE(file.as_raw_handle()),
                FileBasicInfo,
                (&raw const update).cast(),
                size_of_val(&update) as u32,
            )?;
        }
        let after = file.metadata()?;
        ensure!(
            (after.file_attributes() & mask != 0) == on,
            "Windows 未应用新的属性"
        );
        Ok(Item::new(item.path.clone(), &after))
    }
    pub fn sha256(&self, item: &Item, ctrl: &Progress) -> Result<String> {
        ensure!(
            !item.is_folder() && crate::preview::local(item),
            "请选择本地普通文件"
        );
        let mut file = File::options()
            .read(true)
            .custom_flags((FILE_FLAG_OPEN_REPARSE_POINT | FILE_FLAG_SEQUENTIAL_SCAN).0)
            .open(&item.path)?;
        let md = file.metadata()?;
        let id = handle_id(&file);
        ensure!(
            md.is_file() && id == self.key && Item::new(item.path.clone(), &md) == *item,
            "文件已更换，请刷新"
        );
        ctrl.check()?;
        ctrl.plan(1, md.len());
        let mut hash = Sha256::new();
        let mut bytes = vec![0u8; 512 << 10];
        let mut read = 0;
        loop {
            ctrl.check()?;
            let n = file.read(&mut bytes)?;
            if n == 0 {
                break;
            }
            hash.update(&bytes[..n]);
            ctrl.advance(n as u64);
            read += n as u64;
        }
        let current = open(&item.path, false)?;
        let new = current.metadata()?;
        ensure!(
            id == handle_id(&current)
                && read == md.len()
                && md.len() == new.len()
                && md.modified()? == new.modified()?
                && md.created()? == new.created()?,
            "校验时文件发生变化，请重试"
        );
        ctrl.finish_one();
        Ok(format!("{:x}", hash.finalize()))
    }
}
#[derive(Copy, Clone, Debug, PartialEq)]
pub enum Attribute {
    Hidden,
    ReadOnly,
}
impl Attribute {
    fn mask(self) -> u32 {
        match self {
            Self::Hidden => FILE_ATTRIBUTE_HIDDEN.0,
            Self::ReadOnly => FILE_ATTRIBUTE_READONLY.0,
        }
    }
}
#[derive(Default, Debug)]
pub struct Count {
    pub files: u64,
    pub bytes: u64,
}
#[derive(Default, Debug)]
pub struct Footprint {
    pub files: u64,
    pub folders: u64,
    pub bytes: u64,
    pub skipped: u64,
    pub kinds: BTreeMap<Kind, Count>,
    pub largest: Vec<(String, u64)>,
}
pub fn measure(item: &Item, ctrl: &Progress) -> Result<Footprint> {
    ensure!(
        crate::preview::local(item) && item.is_folder(),
        "请选择本机文件夹"
    );
    let mut result = Footprint::default();
    let mut stack: Vec<(PathBuf, Option<usize>)> = vec![(item.path.clone(), None)];
    let mut children = vec![];
    while let Some((folder, root)) = stack.pop() {
        ctrl.check()?;
        if !Item::from_path(&folder).is_ok_and(|m| m.is_folder() && !m.link() && !m.online_only()) {
            result.skipped += 1;
            continue;
        }
        let entries = match fs::read_dir(&folder) {
            Ok(entries) => entries,
            Err(e) if root.is_none() => return Err(e.into()),
            Err(_) => {
                result.skipped += 1;
                continue;
            }
        };
        for entry in entries {
            ctrl.check()?;
            let Ok(input) = entry.and_then(Item::from_entry) else {
                result.skipped += 1;
                continue;
            };
            if input.link() || input.online_only() {
                result.skipped += 1;
                continue;
            }
            let child = root.unwrap_or_else(|| {
                children.push((input.name, 0u64));
                children.len() - 1
            });
            if input.kind == Kind::Folder {
                stack.push((input.path, Some(child)));
                result.folders += 1;
            } else {
                result.files += 1;
                result.bytes = result.bytes.saturating_add(input.size);
                let cell = result.kinds.entry(input.kind).or_default();
                cell.files += 1;
                cell.bytes = cell.bytes.saturating_add(input.size);
                children[child].1 = children[child].1.saturating_add(input.size);
                ctrl.finish_one()
            }
        }
    }
    let n = children.len().min(6);
    if children.len() > n {
        children.select_nth_unstable_by(n, |a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        children.truncate(n)
    }
    children.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    result.largest = children;
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn attributes_are_independent_and_stale_file_rejected() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("笔记.txt");
        fs::write(&path, "abc").unwrap();
        let file = Item::from_path(&path).unwrap();
        let state = Facts::query(&file);
        assert!(state.editable(&file));
        let expected = state.sha256(&file, &Progress::default()).unwrap();
        assert_eq!(
            expected,
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        let hidden = state.attribute(&file, Attribute::Hidden, true).unwrap();
        assert!(hidden.hidden());
        let read = state.attribute(&hidden, Attribute::ReadOnly, true).unwrap();
        assert!(read.hidden() && read.readonly());
        let plain = state.attribute(&read, Attribute::ReadOnly, false).unwrap();
        let reset = state.attribute(&plain, Attribute::Hidden, false).unwrap();
        assert_eq!(reset.attributes, file.attributes);
        fs::rename(&path, dir.path().join("saved.txt")).unwrap();
        fs::write(&path, "xyz").unwrap();
        assert!(state.sha256(&file, &Progress::default()).is_err());
        assert!(state.attribute(&file, Attribute::Hidden, true).is_err());
        assert!(!Item::from_path(path).unwrap().hidden());
    }
    #[test]
    fn folder_measures_immediate_children_recursively() {
        let dir = tempfile::tempdir().unwrap();
        let item = Item::from_path(dir.path()).unwrap();
        let sub = dir.path().join("folder");
        fs::create_dir(&sub).unwrap();
        for i in 1..=8u8 {
            fs::write(dir.path().join(format!("{i}.rs")), vec![20; i as usize]).unwrap();
        }
        fs::write(sub.join("a.png"), [1; 11]).unwrap();
        fs::write(sub.join("b.png"), [1; 12]).unwrap();
        let r = measure(&item, &Progress::default()).unwrap();
        assert_eq!((r.bytes, r.files, r.folders, r.skipped), (59, 10, 1, 0));
        assert_eq!(r.kinds[&Kind::Image].bytes, 23);
        assert_eq!(r.largest.len(), 6);
        assert_eq!(r.largest[0], ("folder".into(), 23));
        let cancelled = Progress::default();
        cancelled.cancel();
        assert!(measure(&item, &cancelled).is_err());
    }
}
