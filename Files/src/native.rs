//! Shell interoperability. UI thread for native menus and OLE drag/drop;
//! blocking file launches, property probes, and thumbnails on COM workers.
use crate::jobs::Transfer;
use anyhow::{Context, Result, ensure};
use desktop_kit::shell::{file_selection, parsing_name};
use std::{
    ffi::OsString,
    os::windows::ffi::OsStringExt,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{
        Foundation::{GlobalFree, HWND, POINT},
        System::{Com::*, DataExchange::RegisterClipboardFormatW, Memory::*, Ole::*},
        UI::{Shell::*, WindowsAndMessaging::*},
    },
    core::{Interface, PCSTR, PCWSTR},
};
pub fn apartment<T>(job: impl FnOnce() -> T) -> T {
    struct Joined;
    impl Drop for Joined {
        fn drop(&mut self) {
            unsafe { CoUninitialize() }
        }
    }
    let ready =
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.is_ok();
    let _guard = ready.then(|| Joined);
    job()
}
pub fn open(p: &Path) -> Result<()> {
    ensure!(p.is_absolute(), "请选择本机文件");
    let text = parsing_name(p);
    let dir = p.parent().map(parsing_name);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpFile: PCWSTR(text.as_ptr()),
        nShow: SW_SHOWNORMAL.0,
        ..Default::default()
    };
    if let Some(cwd) = &dir {
        info.lpDirectory = PCWSTR(cwd.as_ptr())
    }
    apartment(|| unsafe { ShellExecuteExW(&mut info) })?;
    Ok(())
}
pub fn chooser(owner: Option<HWND>, p: &Path) -> Result<()> {
    let file = parsing_name(p);
    let params = OPENASINFO {
        pcszFile: PCWSTR(file.as_ptr()),
        oaifInFlags: OAIF_EXEC | OAIF_ALLOW_REGISTRATION,
        ..Default::default()
    };
    unsafe { SHOpenWithDialog(owner, &params)? };
    Ok(())
}
pub fn properties(owner: Option<HWND>, files: &[PathBuf]) -> Result<()> {
    ensure!(!files.is_empty(), "没有选中项目");
    if files.len() == 1 {
        unsafe { SHObjectProperties(owner, SHOP_FILEPATH, &parsing_name(&files[0]), None).ok()? }
    } else {
        unsafe { SHMultiFileProperties(&file_selection(files)?, 0)? }
    }
    Ok(())
}
pub fn show_menu(owner: HWND, paths: &[PathBuf]) -> Result<()> {
    let selection = file_selection(paths)?;
    let items: IShellItemArray = unsafe { SHCreateShellItemArrayFromDataObject(&selection)? };
    let handler: IContextMenu = unsafe { items.BindToHandler(None, &BHID_SFUIObject)? };
    let mut point = POINT::default();
    struct Popup(HMENU);
    impl Drop for Popup {
        fn drop(&mut self) {
            unsafe {
                let _ = DestroyMenu(self.0);
            }
        }
    }
    unsafe {
        GetCursorPos(&mut point)?;
        let menu = Popup(CreatePopupMenu()?);
        handler
            .QueryContextMenu(menu.0, 0, 1, 0x6fff, CMF_NORMAL)
            .ok()?;
        let answer = TrackPopupMenu(
            menu.0,
            TPM_RETURNCMD | TPM_RIGHTBUTTON,
            point.x,
            point.y,
            None,
            owner,
            None,
        )
        .0;
        if (1..=0x6fff).contains(&answer) {
            let command = CMINVOKECOMMANDINFO {
                cbSize: size_of::<CMINVOKECOMMANDINFO>() as u32,
                hwnd: owner,
                lpVerb: PCSTR((answer as usize - 1) as *const u8),
                nShow: SW_SHOWNORMAL.0,
                ..Default::default()
            };
            handler.InvokeCommand(&command)?;
        }
    }
    Ok(())
}
pub fn drag(owner: Option<HWND>, paths: &[PathBuf]) -> Result<DROPEFFECT> {
    let obj = file_selection(paths)?;
    Ok(unsafe {
        SHDoDragDrop(
            owner,
            &obj,
            None,
            DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
        )
    }?)
}
fn drop_format() -> FORMATETC {
    FORMATETC {
        cfFormat: unsafe { RegisterClipboardFormatW(CFSTR_PREFERREDDROPEFFECT) } as u16,
        dwAspect: DVASPECT_CONTENT.0,
        lindex: -1,
        tymed: TYMED_HGLOBAL.0 as u32,
        ..Default::default()
    }
}
fn set_effect(obj: &IDataObject, how: Transfer) -> Result<()> {
    let effect = if how == Transfer::Move {
        DROPEFFECT_MOVE
    } else {
        DROPEFFECT_COPY
    };
    unsafe {
        let h = GlobalAlloc(GMEM_MOVEABLE, size_of::<u32>())?;
        let p = GlobalLock(h);
        if p.is_null() {
            let _ = GlobalFree(Some(h));
            anyhow::bail!("无法分配剪贴板空间")
        }
        p.cast::<u32>().write_unaligned(effect.0);
        let _ = GlobalUnlock(h);
        let mut medium = STGMEDIUM {
            tymed: TYMED_HGLOBAL.0 as u32,
            u: STGMEDIUM_0 { hGlobal: h },
            ..Default::default()
        };
        if let Err(e) = obj.SetData(&drop_format(), &medium, true) {
            ReleaseStgMedium(&mut medium);
            return Err(e.into());
        }
    }
    Ok(())
}
fn read_effect(obj: &IDataObject) -> Transfer {
    unsafe {
        let Ok(mut medium) = obj.GetData(&drop_format()) else {
            return Transfer::Copy;
        };
        let mut result = Transfer::Copy;
        if medium.tymed == TYMED_HGLOBAL.0 as u32 {
            let global = medium.u.hGlobal;
            if GlobalSize(global) >= size_of::<u32>() {
                let p = GlobalLock(global);
                if !p.is_null() {
                    if p.cast::<u32>().read_unaligned() == DROPEFFECT_MOVE.0 {
                        result = Transfer::Move
                    }
                    let _ = GlobalUnlock(global);
                }
            }
        }
        ReleaseStgMedium(&mut medium);
        result
    }
}
pub fn clipboard(files: &[PathBuf], how: Transfer) -> Result<()> {
    let obj = file_selection(files)?;
    set_effect(&obj, how)?;
    unsafe {
        OleSetClipboard(&obj)?;
        OleFlushClipboard()?
    };
    Ok(())
}
fn get_files(data: &IDataObject) -> Result<Vec<PathBuf>> {
    let mut list = vec![];
    unsafe {
        let items: IShellItemArray = SHCreateShellItemArrayFromDataObject(data)?;
        for i in 0..items.GetCount()? {
            let path = items.GetItemAt(i)?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let name = OsString::from_wide(path.as_wide());
            CoTaskMemFree(Some(path.0.cast()));
            let p = PathBuf::from(name);
            ensure!(p.is_absolute(), "剪贴板中包含无效路径");
            list.push(p)
        }
    }
    ensure!(!list.is_empty(), "剪贴板中没有文件");
    Ok(list)
}
pub fn paste() -> Result<(Vec<PathBuf>, Transfer)> {
    let obj = unsafe { OleGetClipboard()? };
    Ok((
        get_files(&obj).context("请先复制文件或文件夹")?,
        read_effect(&obj),
    ))
}

#[derive(Debug, Default, Clone)]
pub struct Shortcut {
    pub target: PathBuf,
    pub arguments: String,
    pub working: PathBuf,
}
fn trim(buf: &[u16]) -> OsString {
    OsString::from_wide(&buf[..buf.iter().position(|&v| v == 0).unwrap_or(buf.len())])
}
pub fn shortcut(file: &Path) -> Result<Shortcut> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        let persist: IPersistFile = l.cast()?;
        persist.Load(&parsing_name(file), STGM_READ)?;
        let mut buf = vec![0u16; 32768];
        l.GetPath(&mut buf, std::ptr::null_mut(), SLGP_RAWPATH.0 as u32)?;
        let target = PathBuf::from(trim(&buf));
        buf.fill(0);
        l.GetArguments(&mut buf)?;
        let arguments = trim(&buf).to_string_lossy().to_string();
        buf.fill(0);
        l.GetWorkingDirectory(&mut buf)?;
        let working = PathBuf::from(trim(&buf));
        Ok(Shortcut {
            target,
            arguments,
            working,
        })
    }
}
pub fn make_shortcut(path: &Path, dest: &Path) -> Result<()> {
    let temp = crate::jobs::staging(dest)?;
    let file = temp.path().join("new.lnk");
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&parsing_name(path))?;
        if let Some(cwd) = path.parent() {
            l.SetWorkingDirectory(&parsing_name(cwd))?
        }
        let persist: IPersistFile = l.cast()?;
        persist.Save(&parsing_name(&file), true)?;
    }
    crate::jobs::rename_only(&file, dest)
}
pub fn dimensions_duration(p: &Path) -> (Option<(u32, u32)>, Option<u64>) {
    use windows::Win32::Storage::EnhancedStorage::*;
    unsafe {
        let Ok(info) = SHCreateItemFromParsingName::<_, _, IShellItem2>(&parsing_name(p), None)
        else {
            return Default::default();
        };
        let dimensions = info
            .GetUInt32(&PKEY_Image_HorizontalSize)
            .ok()
            .zip(info.GetUInt32(&PKEY_Image_VerticalSize).ok())
            .or_else(|| {
                info.GetUInt32(&PKEY_Video_FrameWidth)
                    .ok()
                    .zip(info.GetUInt32(&PKEY_Video_FrameHeight).ok())
                    .map(|(width, height)| {
                        match info.GetUInt32(&PKEY_Video_Orientation).unwrap_or_default() % 360 {
                            90 | 270 => (height, width),
                            _ => (width, height),
                        }
                    })
            });
        let duration = info
            .GetUInt64(&PKEY_Media_Duration)
            .ok()
            .map(|ms| ms / 10_000_000);
        (dimensions, duration)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn local_ole_effects_and_mixed_paths_without_touching_clipboard() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("中文 目录");
        std::fs::create_dir(&p).unwrap();
        let f = p.join("资料.txt");
        std::fs::write(&f, "x").unwrap();
        let g = p.join("资料2.txt");
        std::fs::write(&g, "xx").unwrap();
        apartment(|| {
            let data = file_selection(&[f.clone(), g.clone()]).unwrap();
            set_effect(&data, Transfer::Move).unwrap();
            assert_eq!(read_effect(&data), Transfer::Move);
            set_effect(&data, Transfer::Copy).unwrap();
            assert_eq!(read_effect(&data), Transfer::Copy);
            let received = get_files(&data).unwrap();
            assert_eq!(received.len(), 2);
            for (src, dst) in [&f, &g].into_iter().zip(&received) {
                assert_eq!(
                    std::fs::canonicalize(src).unwrap(),
                    std::fs::canonicalize(dst).unwrap()
                )
            }
            let link = p.join("测试.lnk");
            make_shortcut(&f, &link).unwrap();
            let x = shortcut(&link).unwrap();
            assert_eq!(
                std::fs::canonicalize(x.target).unwrap(),
                std::fs::canonicalize(&f).unwrap()
            );
            assert_eq!(
                std::fs::canonicalize(x.working).unwrap(),
                std::fs::canonicalize(p).unwrap()
            );
        });
    }
}
