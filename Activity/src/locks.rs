//! Windows Restart Manager provides owners for registered **files**. Folders
//! are expanded with an explicit limit, skipping reparse points, and a partial
//! result is never displayed as proof that an entire tree is free.
use crate::{Identity, native::*};
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    collections::{HashSet, VecDeque},
    os::windows::{ffi::OsStrExt, fs::MetadataExt},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::ERROR_MORE_DATA, Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT,
        System::RestartManager::*,
    },
    core::{PCWSTR, PWSTR},
};

#[derive(Clone, Debug, Default)]
pub struct Report {
    pub checked: usize,
    pub partial: bool,
    pub owners: Vec<(Identity, String)>,
}

struct Session(u32);
impl Drop for Session {
    fn drop(&mut self) {
        let _ = unsafe { RmEndSession(self.0) };
    }
}
impl Session {
    fn open() -> Result<Self> {
        let mut key = [0u16; 33];
        let mut h = 0;
        unsafe { RmStartSession(&mut h, None, PWSTR(key.as_mut_ptr())) }
            .ok()
            .context("无法创建文件占用查询")?;
        Ok(Self(h))
    }
    fn scan(&self, files: &[PathBuf]) -> Result<Vec<(Identity, String)>> {
        let encoded = files
            .iter()
            .map(|p| p.as_os_str().encode_wide().chain([0]).collect::<Vec<_>>())
            .collect::<Vec<_>>();
        let ptrs = encoded
            .iter()
            .map(|v| PCWSTR(v.as_ptr()))
            .collect::<Vec<_>>();
        unsafe { RmRegisterResources(self.0, Some(&ptrs), None, None) }
            .ok()
            .context("无法检查此位置")?;
        let mut found = Vec::<RM_PROCESS_INFO>::new();
        for _ in 0..6 {
            let mut required = 0;
            let mut count = found.len() as u32;
            let mut why = 0;
            let buf = (!found.is_empty()).then_some(found.as_mut_ptr());
            let code = unsafe { RmGetList(self.0, &mut required, &mut count, buf, &mut why) };
            if code == ERROR_MORE_DATA {
                ensure!(required < 65536, "返回的进程数量超出范围");
                found.resize(required as usize + 8, RM_PROCESS_INFO::default());
                continue;
            }
            code.ok()?;
            let mut out = Vec::new();
            let mut seen = HashSet::new();
            for row in found.iter().take(count as usize) {
                let id = Identity {
                    pid: row.Process.dwProcessId,
                    created: stamp(row.Process.ProcessStartTime),
                };
                if seen.insert(id) {
                    let title = value(&row.strAppName);
                    out.push((
                        id,
                        if title.is_empty() {
                            format!("PID {}", id.pid)
                        } else {
                            title
                        },
                    ))
                }
            }
            return Ok(out);
        }
        bail!("文件使用情况一直在变，请再次尝试")
    }
}
const MAX_FILES: usize = 2048;
fn gather(paths: &[PathBuf]) -> Result<(Vec<PathBuf>, bool)> {
    ensure!(!paths.is_empty(), "请指定文件或文件夹");
    let mut todo = VecDeque::new();
    let mut files = Vec::new();
    let mut partial = false;
    for p in paths.iter().take(MAX_FILES) {
        ensure!(
            p.is_absolute() && !p.as_os_str().encode_wide().any(|c| c == 0),
            "文件路径无效"
        );
        todo.push_back(p.clone())
    }
    partial |= paths.len() > MAX_FILES;
    let mut visited = HashSet::new();
    while let Some(item) = todo.pop_front() {
        if !visited.insert(item.clone()) {
            continue;
        }
        if visited.len() > MAX_FILES * 2 || files.len() >= MAX_FILES {
            partial = true;
            break;
        }
        let Ok(meta) = std::fs::symlink_metadata(&item) else {
            partial = true;
            continue;
        };
        if meta.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0 {
            partial = true;
            continue;
        }
        if meta.is_file() {
            files.push(item);
            continue;
        }
        if meta.is_dir() {
            let Ok(entries) = std::fs::read_dir(&item) else {
                partial = true;
                continue;
            };
            for entry in entries {
                if todo.len() + visited.len() >= MAX_FILES * 2 {
                    partial = true;
                    break;
                }
                match entry {
                    Ok(e) => todo.push_back(e.path()),
                    Err(_) => partial = true,
                }
            }
        }
    }
    Ok((files, partial))
}
pub fn inspect(paths: &[PathBuf]) -> Result<Report> {
    let (files, partial) = gather(paths)?;
    if files.is_empty() {
        ensure!(!partial, "没有可以检查的文件");
        return Ok(Report::default());
    }
    let mut owners = Session::open()?.scan(&files)?;
    owners.sort_by_key(|row| row.0.pid);
    Ok(Report {
        checked: files.len(),
        partial,
        owners,
    })
}
pub fn caption(paths: &[PathBuf]) -> String {
    if let [one] = paths {
        Path::new(one)
            .file_name()
            .unwrap_or(one.as_os_str())
            .to_string_lossy()
            .into_owned()
    } else {
        format!("{} 个位置", paths.len())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::fs::OpenOptionsExt;
    #[test]
    fn skips_duplicate_empty_missing_and_invalid() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().to_owned();
        assert!(gather(&["a".into()]).is_err());
        assert!(inspect(&[d.path().join("not-there")]).is_err());
        assert_eq!(inspect(std::slice::from_ref(&path)).unwrap().checked, 0);
        let file = path.join("sample");
        std::fs::write(&file, b"a").unwrap();
        assert_eq!(gather(&[path, file.clone(), file]).unwrap().0.len(), 1);
    }
    #[test]
    #[ignore = "queries Restart Manager in a temporary directory only"]
    fn live_locked_file() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("占用 测试 (1).txt");
        let locked = std::fs::OpenOptions::new()
            .create_new(true)
            .write(true)
            .share_mode(0)
            .open(&path)
            .unwrap();
        let me = identity(std::process::id()).unwrap();
        let report = inspect(&[dir.path().to_owned()]).unwrap();
        assert!(
            report.owners.iter().any(|(id, _)| *id == me),
            "count={}",
            report.owners.len()
        );
        assert_eq!(report.checked, 1);
        assert!(!report.partial);
        drop(locked);
        assert!(
            !inspect(&[path])
                .unwrap()
                .owners
                .iter()
                .any(|(id, _)| *id == me)
        );
    }
}
