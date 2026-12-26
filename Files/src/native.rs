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
    drag_allowing(
        owner,
        paths,
        DROPEFFECT_COPY | DROPEFFECT_MOVE | DROPEFFECT_LINK,
    )
}
pub fn drag_copies(owner: Option<HWND>, paths: &[PathBuf]) -> Result<DROPEFFECT> {
    drag_allowing(owner, paths, DROPEFFECT_COPY)
}
fn drag_allowing(
    owner: Option<HWND>,
    paths: &[PathBuf],
    effects: DROPEFFECT,
) -> Result<DROPEFFECT> {
    let obj = file_selection(paths)?;
    let _modal = gpui_windows::begin_modal_drag();
    Ok(unsafe { SHDoDragDrop(owner, &obj, None, effects) }?)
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

#[cfg(test)]
#[test]
#[ignore = "uses a Windows Shell drop target in a temporary directory"]
fn shell_folder_accepts_multi_file_drag() {
    use std::{
        fs, thread,
        time::{Duration, Instant},
    };
    use windows::Win32::{
        Foundation::POINTL,
        System::SystemServices::{MK_CONTROL, MK_LBUTTON},
    };
    struct Joined;
    impl Drop for Joined {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    unsafe {
        OleInitialize(None).unwrap();
        let _apartment = Joined;
        let directory = tempfile::tempdir().unwrap();
        let src = directory.path().join("发送");
        let dest = directory.path().join("接收");
        fs::create_dir(&src).unwrap();
        fs::create_dir(&dest).unwrap();
        let list = (1..=16)
            .map(|i| {
                let file = src.join(format!("项目 {i:02} · 测试.txt"));
                fs::write(&file, format!("文稿 {i}")).unwrap();
                file
            })
            .collect::<Vec<_>>();
        let object = file_selection(&list).unwrap();
        let folder: IShellItem = SHCreateItemFromParsingName(&parsing_name(&dest), None).unwrap();
        let target: IDropTarget = folder.BindToHandler(None, &BHID_SFUIObject).unwrap();
        let position = POINTL { x: 97, y: 100 };
        let mut effect = DROPEFFECT_COPY;
        target
            .DragEnter(&object, MK_LBUTTON | MK_CONTROL, position, &mut effect)
            .unwrap();
        target
            .DragOver(MK_LBUTTON | MK_CONTROL, position, &mut effect)
            .unwrap();
        target.DragLeave().unwrap();
        assert_eq!(fs::read_dir(&dest).unwrap().count(), 0);
        let mut effect = DROPEFFECT_COPY;
        target
            .DragEnter(&object, MK_LBUTTON | MK_CONTROL, position, &mut effect)
            .unwrap();
        assert_eq!(effect.0 & DROPEFFECT_COPY.0, DROPEFFECT_COPY.0);
        for x in 98..=250 {
            effect = DROPEFFECT_COPY;
            target
                .DragOver(
                    MK_LBUTTON | MK_CONTROL,
                    POINTL { x, ..position },
                    &mut effect,
                )
                .unwrap();
            assert_eq!(effect.0 & DROPEFFECT_COPY.0, DROPEFFECT_COPY.0);
        }
        effect = DROPEFFECT_COPY;
        target
            .Drop(&object, MK_CONTROL, position, &mut effect)
            .unwrap();
        let start = Instant::now();
        while fs::read_dir(&dest).unwrap().count() < list.len()
            && start.elapsed() < Duration::from_secs(8)
        {
            thread::sleep(Duration::from_millis(32))
        }
        for file in &list {
            let out = dest.join(file.file_name().unwrap());
            assert_eq!(fs::read(out).unwrap(), fs::read(file).unwrap());
        }
        eprintln!(
            "Windows folder accepted 16 Unicode files; 1 cancel and 153 moves; source intact"
        );
    }
}

/// Resolve a shortcut without running its command. Only a regular, local
/// executable without preconfigured switches can be offered for "Open with".
#[derive(Debug, Clone)]
pub struct Program {
    pub path: PathBuf,
    file: (u64, [u8; 16]),
    modified: std::time::SystemTime,
}
pub enum Destination {
    Folder(PathBuf),
    Program(Program),
}
pub fn destination(path: &Path) -> Result<Destination> {
    use crate::{Item, preview};
    ensure!(preview::fixed_drive(path), "请选择本机的应用或快捷方式");
    let mut f = Item::from_path(path)?;
    ensure!(preview::local(&f), "无法将文件拖到此项目");
    if f.extension == "lnk" {
        let link = apartment(|| shortcut(path))?;
        ensure!(
            link.arguments.trim().is_empty() && preview::fixed_drive(&link.target),
            "快捷方式含启动参数或指向非本地位置，请改用“打开方式”"
        );
        f = Item::from_path(link.target)?;
        ensure!(preview::local(&f), "无法自动访问快捷方式的目标");
        if f.is_folder() {
            return Ok(Destination::Folder(f.path));
        }
    }
    ensure!(
        f.extension == "exe" && !f.is_folder(),
        "请选择指向文件夹或应用的快捷方式"
    );
    let file = crate::jobs::filesystem_id(&f.path).context("无法核实应用所在位置")?;
    Ok(Destination::Program(Program {
        modified: f.path.metadata()?.modified()?,
        path: f.path,
        file,
    }))
}

impl Program {
    fn check(&self) -> Result<std::fs::File> {
        use std::os::windows::fs::OpenOptionsExt;
        let handle = std::fs::File::options()
            .read(true)
            .share_mode(windows::Win32::Storage::FileSystem::FILE_SHARE_READ.0)
            .open(&self.path)?;
        ensure!(
            Some(self.file) == crate::jobs::handle_id(&handle)
                && handle.metadata()?.modified()? == self.modified,
            "应用已被替换或修改，请重新选择"
        );
        Ok(handle)
    }
    pub fn open(&self, files: &[PathBuf]) -> Result<()> {
        ensure!(
            !files.is_empty()
                && files
                    .iter()
                    .all(|f| f.is_absolute() && f.file_name().is_some() && f != &self.path),
            "请选择要用此应用打开的文件"
        );
        let _guard = self.check()?;
        // Hand an IDataObject to the Shell's application drop handler.
        // No command text, shell expansion or extra shortcut arguments.
        apartment(|| unsafe {
            let data = file_selection(files)?;
            let app: IShellItem = SHCreateItemFromParsingName(&parsing_name(&self.path), None)?;
            let handler: IDropTarget = app
                .BindToHandler(None, &BHID_SFUIObject)
                .context("应用不支持拖放，请使用“打开方式”")?;
            use windows::Win32::{
                Foundation::POINTL,
                System::SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
            };
            let pt = POINTL::default();
            let allowed = DROPEFFECT_COPY | DROPEFFECT_LINK;
            let mut effect = allowed;
            handler.DragEnter(&data, MK_LBUTTON, pt, &mut effect)?;
            if effect.0 & allowed.0 == 0 {
                handler.DragLeave()?;
                anyhow::bail!("应用不接受此类文件")
            }
            effect = allowed;
            handler.Drop(&data, MODIFIERKEYS_FLAGS(0), pt, &mut effect)?;
            Ok(())
        })
    }
}
#[cfg(test)]
#[test]
fn drop_to_shortcut_does_not_follow_arbitrary_files_or_changed_programs() {
    use std::fs;
    let t = tempfile::tempdir().unwrap();
    let target = t.path().join("资料");
    let program = t.path().join("示例.exe");
    let book = t.path().join("画册.txt");
    fs::create_dir(&target).unwrap();
    fs::write(&program, "fixture").unwrap();
    fs::write(&book, "preview").unwrap();
    for (path, kind) in [(&target, 0), (&program, 1), (&book, 2)] {
        let lnk = t.path().join(format!("测试{kind}.lnk"));
        apartment(|| make_shortcut(path, &lnk)).unwrap();
        match (kind, destination(&lnk)) {
            (0, Ok(Destination::Folder(at))) => {
                assert_eq!(at.canonicalize().unwrap(), target.canonicalize().unwrap())
            }
            (1, Ok(Destination::Program(p))) => {
                assert!(p.check().is_ok());
                fs::rename(&program, t.path().join("old")).unwrap();
                fs::write(&program, "fixture").unwrap();
                assert!(p.check().is_err())
            }
            (2, Err(_)) => {}
            _ => panic!("wrong shell target: {kind}"),
        }
    }
    assert!(destination(Path::new(r"\\remote\something\test.lnk")).is_err());
}

#[cfg(test)]
#[test]
#[ignore = "builds a dedicated, no-UI local drop receiver with rustc"]
fn shell_app_receives_document() {
    use std::{
        fs,
        process::Command,
        thread,
        time::{Duration, Instant},
    };
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("receiver.rs");
    fs::write(
        &src,
        r#"#![windows_subsystem="windows"]
fn main(){
    let e=std::env::current_exe().unwrap();
    for (i,f) in std::env::args_os().skip(1).enumerate(){
        let output=e.with_extension(i.to_string());
        std::fs::write(output,f.to_string_lossy().as_bytes()).unwrap();
    }
}"#,
    )
    .unwrap();
    let exe = tmp.path().join("测试接收器.exe");
    let status = Command::new("rustc")
        .args(["--edition", "2024"])
        .arg(&src)
        .arg("-o")
        .arg(&exe)
        .status()
        .unwrap();
    assert!(status.success());
    let input = tmp.path().join("示例 & space (01).txt");
    fs::write(&input, "fixture").unwrap();
    let Destination::Program(app) = destination(&exe).unwrap() else {
        panic!()
    };
    unsafe { OleInitialize(None).unwrap() }
    let result = app.open(std::slice::from_ref(&input));
    unsafe { OleUninitialize() }
    result.unwrap();
    let saved = exe.with_extension("0");
    let start = Instant::now();
    while !saved.exists() && start.elapsed() < Duration::from_secs(5) {
        thread::sleep(Duration::from_millis(40))
    }
    let arg = fs::read_to_string(saved).unwrap();
    assert_eq!(
        Path::new(&arg).canonicalize().unwrap(),
        input.canonicalize().unwrap()
    );
    assert!(!exe.with_extension("1").exists());
    eprintln!("Dedicated local receiver saw one complete Unicode document path");
}

/// Delegate provider-owned bytes to the destination folder. The virtual-file
/// descriptor may have no on-disk path, and only the Shell extension knows how
/// to retrieve shell-only media. Never advertise a move back to the sender.
pub fn copy_provider_files(folder: &Path, data: &IDataObject) -> Result<()> {
    use windows::Win32::{
        Foundation::POINTL,
        System::SystemServices::{MK_CONTROL, MK_LBUTTON},
    };
    ensure!(
        folder.is_absolute() && folder.is_dir(),
        "请把附件拖入本地文件夹"
    );
    let _drag = gpui_windows::begin_modal_drag();
    unsafe {
        let node: IShellItem = SHCreateItemFromParsingName(&parsing_name(folder), None)?;
        let target: IDropTarget = node.BindToHandler(None, &BHID_SFUIObject)?;
        let mut cursor = POINT::default();
        let _ = GetCursorPos(&mut cursor);
        let point = POINTL {
            x: cursor.x,
            y: cursor.y,
        };
        let mut effect = DROPEFFECT_COPY;
        let keys = MK_LBUTTON | MK_CONTROL;
        target.DragEnter(data, keys, point, &mut effect)?;
        if effect.0 & DROPEFFECT_COPY.0 == 0 {
            let _ = target.DragLeave();
            anyhow::bail!("目标文件夹无法接收此附件");
        }
        effect = DROPEFFECT_COPY;
        if let Err(e) = target.DragOver(keys, point, &mut effect) {
            let _ = target.DragLeave();
            return Err(e.into());
        }
        if effect.0 & DROPEFFECT_COPY.0 == 0 {
            let _ = target.DragLeave();
            anyhow::bail!("来源应用不允许复制此附件");
        }
        effect = DROPEFFECT_COPY;
        target
            .Drop(data, MK_CONTROL, point, &mut effect)
            .context("Windows 未能接收拖入的文件")?;
        ensure!(effect.0 & DROPEFFECT_COPY.0 != 0, "附件传输已取消");
    }
    Ok(())
}

#[cfg(test)]
#[test]
#[ignore = "an in-memory attachment and a Windows Shell drop target in a temporary directory"]
fn receives_virtual_document() {
    use std::time::{Duration, Instant};
    fn attach(obj: &IDataObject, kind: PCWSTR, index: i32, bytes: &[u8]) {
        unsafe {
            let fmt = FORMATETC {
                cfFormat: RegisterClipboardFormatW(kind) as u16,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: index,
                tymed: TYMED_HGLOBAL.0 as u32,
                ..Default::default()
            };
            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len()).unwrap();
            let p = GlobalLock(h);
            assert!(!p.is_null());
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), p.cast(), bytes.len());
            let _ = GlobalUnlock(h);
            let med = STGMEDIUM {
                tymed: TYMED_HGLOBAL.0 as u32,
                u: STGMEDIUM_0 { hGlobal: h },
                ..Default::default()
            };
            obj.SetData(&fmt, &med, true).unwrap();
        }
    }
    struct Join;
    impl Drop for Join {
        fn drop(&mut self) {
            unsafe { OleUninitialize() }
        }
    }
    unsafe {
        OleInitialize(None).unwrap();
        let _joined = Join;
        let dest = tempfile::tempdir().unwrap();
        let data: IDataObject = SHCreateDataObject(None, None, None).unwrap();
        let name = "草稿 附件.txt";
        let contents = "独立附件测试 1127".as_bytes();
        let mut title = [0u16; 260];
        for (v, u) in title.iter_mut().zip(name.encode_utf16()) {
            *v = u;
        }
        let descriptor = FILEGROUPDESCRIPTORW {
            cItems: 1,
            fgd: [FILEDESCRIPTORW {
                dwFlags: (FD_ATTRIBUTES.0 | FD_UNICODE.0 | FD_FILESIZE.0) as u32,
                dwFileAttributes: 0x80,
                nFileSizeLow: contents.len() as u32,
                cFileName: title,
                ..Default::default()
            }],
        };
        attach(
            &data,
            CFSTR_FILEDESCRIPTORW,
            -1,
            std::slice::from_raw_parts(
                (&raw const descriptor).cast::<u8>(),
                size_of::<FILEGROUPDESCRIPTORW>(),
            ),
        );
        attach(&data, CFSTR_FILECONTENTS, 0, contents);
        let paths = gpui_windows::drop_paths(&data).unwrap();
        assert!(gpui_windows::is_virtual_drop(&paths), "{paths:?}");
        copy_provider_files(dest.path(), &data).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while std::fs::read(dest.path().join(name)).ok().as_deref() != Some(contents) {
            assert!(Instant::now() < until, "attachment did not arrive");
            std::thread::sleep(Duration::from_millis(20));
        }
        assert_eq!(std::fs::read_dir(dest.path()).unwrap().count(), 1);
    }
}
