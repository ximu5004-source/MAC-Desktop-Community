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
#[cfg(test)]
mod tests {
    use super::*;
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
