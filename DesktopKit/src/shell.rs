//! Windows Shell parsing and OLE file selection. Preserve UTF-16 filenames,
//! spaces and namespace identifiers. Shell APIs don't accept mixed separators.
use std::{
    ffi::{OsStr, OsString},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::E_INVALIDARG,
        System::Com::{CoTaskMemFree, IDataObject},
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, SHCreateShellItemArrayFromIDLists,
            SHParseDisplayName,
        },
    },
    core::{HSTRING, Result},
};

pub fn native_path(path: impl AsRef<OsStr>) -> OsString {
    let s = path.as_ref();
    if !s.as_encoded_bytes().contains(&b'/') || !Path::new(s).is_absolute() {
        return s.to_owned();
    }
    OsString::from_wide(
        &s.encode_wide()
            .map(|c| if c == 47 { 92 } else { c })
            .collect::<Vec<_>>(),
    )
}
pub fn parsing_name(path: impl AsRef<OsStr>) -> HSTRING {
    let s = path.as_ref();
    if !s.as_encoded_bytes().contains(&b'/') {
        HSTRING::from(s)
    } else {
        HSTRING::from(native_path(s).as_os_str())
    }
}

struct Addresses(Vec<*const ITEMIDLIST>);
impl Drop for Addresses {
    fn drop(&mut self) {
        for address in self.0.drain(..) {
            unsafe { CoTaskMemFree(Some(address.cast())) }
        }
    }
}
/// Build a standard shell data object usable by both clipboard and native drag.
pub fn file_selection(paths: &[PathBuf]) -> Result<IDataObject> {
    if paths.is_empty()
        || paths
            .iter()
            .any(|p| !p.is_absolute() || p.as_os_str().as_encoded_bytes().contains(&0))
    {
        return Err(E_INVALIDARG.into());
    }
    let mut addresses = Addresses(Vec::with_capacity(paths.len()));
    unsafe {
        for path in paths {
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&parsing_name(path), None, &mut id, 0, None)?;
            addresses.0.push(id);
        }
        SHCreateShellItemArrayFromIDLists(&addresses.0)?.BindToHandler(None, &BHID_DataObject)
    }
}
/// Shared boundary between the file browser and the read-only file-owner query.
/// Never silently truncate a long selection or combine paths in a command string.
pub fn lock_arguments(paths: &[PathBuf]) -> anyhow::Result<Vec<OsString>> {
    anyhow::ensure!(
        (1..=64).contains(&paths.len()),
        "请选择 1 至 64 个本地文件或文件夹"
    );
    let mut words = vec![OsString::from("--locks")];
    let mut n = std::env::current_exe()?.as_os_str().encode_wide().count() + 16;
    for path in paths {
        anyhow::ensure!(
            path.is_absolute() && path.as_os_str().as_encoded_bytes().get(1) == Some(&b':'),
            "请先将项目保存到本机"
        );
        let clean = native_path(path);
        n += clean.encode_wide().count() + 4;
        anyhow::ensure!(n < 32_767, "所选文件路径太长，请分批查看");
        words.push(clean)
    }
    Ok(words)
}

pub fn show_file_owners(paths: &[PathBuf]) -> anyhow::Result<()> {
    let args = lock_arguments(paths)?;
    let app = std::env::current_exe()?.with_file_name("desktop-activity.exe");
    anyhow::ensure!(
        app.is_file(),
        "缺少内置活动监视器，请将 desktop-activity.exe 放到同一目录"
    );
    std::process::Command::new(app).args(args).spawn()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn file_owner_queries_are_explicit_and_bounded() {
        let a = PathBuf::from(r"C:\数据\A & B.md");
        let b = PathBuf::from(r"D:\中文\二.txt");
        let args = lock_arguments(&[a.clone(), b.clone()]).unwrap();
        assert_eq!(
            args,
            vec![
                OsString::from("--locks"),
                a.clone().into_os_string(),
                b.into_os_string()
            ]
        );
        assert!(lock_arguments(&[]).is_err());
        assert!(lock_arguments(&vec![a; 65]).is_err());
        assert!(lock_arguments(&[PathBuf::from("--page")]).is_err());
        assert!(lock_arguments(&[PathBuf::from(r"\\offline\share\doc")]).is_err());
    }
    #[test]
    fn mixed_separators_and_unpaired_utf16() {
        assert_eq!(
            native_path(r"E:\设计/动效 制作/a.txt"),
            OsStr::new(r"E:\设计\动效 制作\a.txt")
        );
        assert_eq!(
            native_path("//server/share/项目"),
            OsStr::new(r"\\server\share\项目")
        );
        assert_eq!(
            native_path("shell:AppsFolder/some"),
            OsStr::new("shell:AppsFolder/some")
        );
        assert_eq!(native_path("https://host/"), OsStr::new("https://host/"));
        let raw = OsString::from_wide(&[69, 58, 47, 0xd8cd]);
        assert_eq!(
            native_path(raw).encode_wide().collect::<Vec<_>>(),
            [69, 58, 92, 0xd8cd]
        );
    }
}

/// GPUI represents an OLE file descriptor as a sentinel for just the duration
/// of the drop. It must never become a path in recent items or preferences.
pub fn provider_drop(paths: &[PathBuf]) -> bool {
    gpui_windows::is_virtual_drop(paths) || gpui_windows::is_shell_drop(paths)
}

/// Clipboard-like destinations only retain references to local files. Do not
/// confirm a move to a sender when the recipient only reads the selection.
pub fn accepts_paths(paths: &[PathBuf]) -> bool {
    !paths.is_empty()
        && !provider_drop(paths)
        && paths.iter().all(|p| p.is_absolute())
        && gpui_windows::drop_allows(gpui_windows::DropEffect::Copy)
}

pub fn path_feedback(
    event: &gpui::DragMoveEvent<gpui::ExternalPaths>,
    _: &mut gpui::Window,
    _: &mut gpui::App,
) {
    if event.bounds.contains(&event.event.position) {
        let ok = event
            .dragged_item()
            .downcast_ref::<gpui::ExternalPaths>()
            .is_some_and(|p| accepts_paths(p.paths()));
        gpui_windows::set_drop_effect(ok.then_some(gpui_windows::DropEffect::Copy));
    }
}

#[cfg(test)]
#[test]
fn only_a_folder_target_can_receive_an_attachment() {
    for marker in [r"\\?\virtual-drop", r"\\?\shell-drop"] {
        let files = [PathBuf::from(marker)];
        assert!(provider_drop(&files));
        assert!(!accepts_paths(&files));
    }
    assert!(!accepts_paths(&[]));
    assert!(!accepts_paths(&[PathBuf::from("non-local")]));
    assert!(accepts_paths(&[PathBuf::from(r"C:\目录\附件.pdf")]));
}
