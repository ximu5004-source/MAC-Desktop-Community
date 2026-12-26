//! Metadata edits in ordinary ZIPs. Build and validate a replacement beside
//! the source before handing it to the same reversible publisher as append.
use super::*;
use std::{
    collections::HashMap,
    io::{Seek, SeekFrom},
    os::windows::fs::OpenOptionsExt,
};
use windows::Win32::Storage::FileSystem::{FILE_SHARE_DELETE, FILE_SHARE_READ};

#[derive(Debug, Clone)]
pub enum Change {
    Create {
        parent: String,
        name: String,
        folder: bool,
    },
    Rename {
        member: String,
        name: String,
    },
    Remove(Vec<String>),
}
impl Change {
    pub fn title(&self) -> &'static str {
        match self {
            Self::Create { folder: true, .. } => "在 ZIP 包中新建文件夹",
            Self::Create { .. } => "在 ZIP 包中新建文件",
            Self::Rename { .. } => "重命名 ZIP 项目",
            Self::Remove(_) => "移除 ZIP 项目",
        }
    }
}
struct ProgressReader<'a>(&'a mut File, &'a Progress);
impl Read for ProgressReader<'_> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.1.check().map_err(io::Error::other)?;
        self.0.read(buf)
    }
}
impl Seek for ProgressReader<'_> {
    fn seek(&mut self, from: SeekFrom) -> io::Result<u64> {
        self.0.seek(from)
    }
}

fn child_of<'a>(item: &'a str, dir: &str) -> Option<&'a str> {
    item.strip_prefix(dir)
        .filter(|rest| rest.is_empty() || rest.starts_with('/'))
}
fn parent(item: &str) -> &str {
    item.rsplit_once('/').map_or("", |(p, _)| p)
}
fn join(sub: &str, leaf: &str) -> Result<String> {
    names::validate(leaf)?;
    if sub.is_empty() {
        return Ok(leaf.to_owned());
    }
    safe_relative(&format!("{sub}/{leaf}"))
}
#[derive(Clone, Debug)]
struct Part {
    index: Option<usize>,
    name: String,
    dir: bool,
    bytes: u64,
    packed: u64,
    crc: u32,
}
fn occupied(list: &[Part]) -> Result<HashMap<String, bool>> {
    let mut explicit = HashSet::new();
    let mut all = HashMap::new();
    for item in list {
        let key = item.name.to_lowercase();
        ensure!(explicit.insert(key.clone()), "压缩包中有重复名称");
        for (i, _) in key.match_indices('/') {
            ensure!(
                *all.entry(key[..i].to_owned()).or_insert(true),
                "文件与目录同名"
            );
        }
        if let Some(dir) = all.insert(key, item.dir) {
            ensure!(item.dir && dir, "文件与目录同名");
        }
    }
    Ok(all)
}
fn plan(mut list: Vec<Part>, change: Change) -> Result<Vec<Part>> {
    let taken = occupied(&list)?;
    match change {
        Change::Create {
            parent,
            name,
            folder,
        } => {
            let p = safe_relative(&parent)?;
            ensure!(
                p.is_empty() || taken.get(&p.to_lowercase()) == Some(&true),
                "压缩包中的目标目录已移动"
            );
            let name = join(&p, &name)?;
            ensure!(!taken.contains_key(&name.to_lowercase()), "已经有同名项目");
            list.push(Part {
                index: None,
                name,
                dir: folder,
                bytes: 0,
                packed: 0,
                crc: 0,
            })
        }
        Change::Rename { member, name } => {
            let member = safe_relative(&member)?;
            ensure!(!member.is_empty(), "不能重命名根目录");
            let to = join(parent(&member), &name)?;
            ensure!(to != member, "名称没有变化");
            ensure!(
                to.to_lowercase() == member.to_lowercase()
                    || !taken.contains_key(&to.to_lowercase()),
                "已存在同名文件或文件夹"
            );
            let mut touched = false;
            for part in &mut list {
                if let Some(tail) = child_of(&part.name, &member) {
                    part.name = safe_relative(&format!("{to}{tail}"))?;
                    touched = true;
                }
            }
            ensure!(touched, "所选项目已被其他程序修改")
        }
        Change::Remove(names) => {
            let selected: HashSet<String> = names
                .iter()
                .map(|m| safe_relative(m))
                .collect::<Result<_>>()?;
            ensure!(
                !selected.is_empty() && !selected.contains(""),
                "请选择要移除的项目"
            );
            let mut found = HashSet::new();
            let mut parents = HashSet::new();
            list.retain(|part| {
                let mut key = part.name.as_str();
                while !key.is_empty() {
                    if selected.contains(key) {
                        found.insert(key.to_string());
                        let p = parent(key);
                        if !p.is_empty() {
                            parents.insert(p.to_owned());
                        }
                        return false;
                    }
                    key = parent(key)
                }
                true
            });
            ensure!(found == selected, "选中的项目已变化，请刷新后再试");
            let mut remaining = occupied(&list)?;
            for p in parents {
                if !remaining.contains_key(&p.to_lowercase())
                    && !selected
                        .iter()
                        .any(|ancestor| child_of(&p, ancestor).is_some())
                {
                    remaining.insert(p.to_lowercase(), true);
                    list.push(Part {
                        index: None,
                        name: p,
                        dir: true,
                        bytes: 0,
                        packed: 0,
                        crc: 0,
                    });
                }
            }
        }
    }
    ensure!(list.len() <= MAX_ENTRIES, "压缩包项目过多");
    occupied(&list)?;
    Ok(list)
}

pub(crate) fn rewrite(file: &Path, change: Change, ctrl: &Progress) -> Result<Revision> {
    let item = Item::from_path(file)?;
    ensure!(
        editable(file) && !item.readonly() && crate::preview::local(&item),
        "请选择可写的本地 ZIP 文件"
    );
    let mut handle = File::options()
        .read(true)
        .share_mode(FILE_SHARE_READ.0 | FILE_SHARE_DELETE.0)
        .open(file)?;
    let id = crate::jobs::handle_id(&handle).context("无法核对 ZIP 文件标识")?;
    let date = handle.metadata()?.modified()?;
    let mut input = zip::ZipArchive::new(ProgressReader(&mut handle, ctrl))?;
    ensure!(
        input.offset() == 0 && input.len() <= MAX_ENTRIES,
        "暂不支持编辑此压缩包"
    );
    let mut list = Vec::with_capacity(input.len());
    for i in 0..input.len() {
        ctrl.check()?;
        let f = input.by_index_raw(i)?;
        ensure!(
            !f.encrypted() && !f.is_symlink() && f.comment().is_empty(),
            "含密码、链接或项目注释的 ZIP 包只能浏览和解压"
        );
        let name = safe_relative(f.name())?;
        ensure!(
            !name.is_empty() && !name.contains('\u{fffd}'),
            "压缩包文件名无效"
        );
        list.push(Part {
            index: Some(i),
            name,
            dir: f.is_dir(),
            bytes: f.size(),
            packed: f.compressed_size(),
            crc: f.crc32(),
        });
    }
    let plan = plan(list, change)?;
    let staging = super::edit::folder(file)?;
    let next = staging.path().join("edit.zip");
    let mut writer = zip::ZipWriter::new(File::create_new(&next)?);
    writer.set_raw_comment(input.comment().into());
    writer.set_raw_zip64_comment(input.zip64_comment().map(Into::into));
    let opts =
        zip::write::SimpleFileOptions::default().compression_method(zip::CompressionMethod::Stored);
    let total = plan
        .iter()
        .try_fold(0u64, |sum, p| sum.checked_add(p.packed))
        .context("压缩包数据量过大")?;
    ensure!(total <= item.size, "压缩包成员范围重叠");
    ctrl.plan(plan.len() as u64, total);
    for part in &plan {
        ctrl.check()?;
        let name = if part.dir {
            format!("{}/", part.name)
        } else {
            part.name.clone()
        };
        if let Some(i) = part.index {
            writer.raw_copy_file_rename(input.by_index_raw(i)?, name)?;
        } else if part.dir {
            writer.add_directory(name, opts)?;
        } else {
            writer.start_file(name, opts)?;
        }
        ctrl.advance(part.packed);
        ctrl.finish_one();
    }
    writer.finish()?.sync_all()?;
    let mut result = zip::ZipArchive::new(File::open(&next)?)?;
    ensure!(
        result.len() == plan.len() && result.comment() == input.comment(),
        "压缩包结构校验失败"
    );
    for (i, part) in plan.iter().enumerate() {
        ctrl.check()?;
        let f = result.by_index_raw(i)?;
        ensure!(
            safe_relative(f.name())? == part.name
                && part.dir == f.is_dir()
                && part.bytes == f.size()
                && part.crc == f.crc32()
                && part.packed == f.compressed_size(),
            "项目校验失败，已保留原 ZIP 文件"
        );
    }
    drop(result);
    drop(input);
    let _guard = publish_lock();
    ctrl.check()?;
    ensure!(
        crate::jobs::filesystem_id(file) == Some(id) && file.metadata()?.modified()? == date,
        "压缩包已经改变，未写回"
    );
    super::edit::install(file, &next)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::jobs::Job;
    #[test]
    fn rename_implicit_folder_with_comment_and_undo_revision() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("项目.zip");
        let mut w = zip::ZipWriter::new(File::create_new(&path).unwrap());
        w.set_comment("设计存档");
        for name in ["插画/成品/a.txt", "插画/成品/子目录/b.txt", "笔记.txt"] {
            w.start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            w.write_all("插画 · contents".as_bytes()).unwrap();
        }
        w.finish().unwrap();
        let original = fs::read(&path).unwrap();
        let apply = |change| Job::EditZip(path.clone(), change).run(&Progress::default());
        let edit = apply(Change::Rename {
            member: "插画/成品".into(),
            name: "发布".into(),
        });
        assert!(edit.error.is_none(), "{:?}", edit.error);
        let rename_bytes = fs::read(&path).unwrap();
        let old = Job::Reverse(edit.action().unwrap()).run(&Progress::default());
        assert_eq!(fs::read(&path).unwrap(), original);
        let redo = Job::Reverse(old.action().unwrap()).run(&Progress::default());
        assert!(redo.error.is_none());
        assert_eq!(fs::read(&path).unwrap(), rename_bytes);
        let text = apply(Change::Create {
            parent: "插画/发布".into(),
            name: "变更.txt".into(),
            folder: false,
        });
        assert!(text.error.is_none(), "{:?}", text.error);
        let folder = apply(Change::Create {
            parent: String::new(),
            name: "待审".into(),
            folder: true,
        });
        assert!(folder.error.is_none(), "{:?}", folder.error);
        let check = fs::read(&path).unwrap();
        for edit in [
            Change::Create {
                parent: "插画".into(),
                name: "发布".into(),
                folder: true,
            },
            Change::Remove(vec!["不存在".into()]),
            Change::Rename {
                member: "插画".into(),
                name: "待审".into(),
            },
            Change::Rename {
                member: "笔记.txt".into(),
                name: "../覆盖".into(),
            },
            Change::Remove(vec!["".into()]),
        ] {
            assert!(apply(edit).error.is_some());
            assert_eq!(fs::read(&path).unwrap(), check)
        }
        let removed = apply(Change::Remove(vec![
            "插画/发布/子目录".into(),
            "待审".into(),
        ]));
        assert!(removed.error.is_none(), "{:?}", removed.error);
        let mut z = zip::ZipArchive::new(File::open(path).unwrap()).unwrap();
        assert_eq!(z.len(), 3);
        assert_eq!(z.comment(), "设计存档".as_bytes());
        let mut data = String::new();
        z.by_name("插画/发布/a.txt")
            .unwrap()
            .read_to_string(&mut data)
            .unwrap();
        assert_eq!(data, "插画 · contents");
    }
    #[test]
    fn cancelled_zip_change_leaves_exact_input() {
        let t = tempfile::tempdir().unwrap();
        let z = t.path().join("cancel.zip");
        zip::ZipWriter::new(File::create_new(&z).unwrap())
            .finish()
            .unwrap();
        let input = fs::read(&z).unwrap();
        let ctrl = Progress::default();
        ctrl.cancel();
        assert!(
            rewrite(
                &z,
                Change::Create {
                    parent: "".into(),
                    name: "目录".into(),
                    folder: true
                },
                &ctrl
            )
            .is_err()
        );
        assert_eq!(fs::read(&z).unwrap(), input);
    }
}
