//! A non-input desktop has no reliable pointer for DoDragDrop. Hit-test the
//! private editor and call its registered drop target through a COM proxy.
use crate::native::{start_key::editor_stress::editor_message, stress};
use std::{
    cell::RefCell,
    fs,
    io::Write,
    os::windows::ffi::OsStrExt,
    path::PathBuf,
    sync::atomic::{AtomicUsize, Ordering},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, POINT, POINTL, WPARAM},
        Graphics::Gdi::ClientToScreen,
        System::{
            Com::{DVASPECT_CONTENT, FORMATETC, IDataObject, TYMED_HGLOBAL},
            Ole::*,
            SystemServices::{MK_LBUTTON, MODIFIERKEYS_FLAGS},
        },
        UI::{
            Accessibility::{LresultFromObject, ObjectFromLresult},
            Shell::{
                BHID_DataObject, DefSubclassProc, DragQueryFileW, HDROP, IShellItem,
                SHCreateItemFromParsingName, SetWindowSubclass,
            },
            WindowsAndMessaging::*,
        },
    },
    core::{Interface, Ref, Result, implement},
};

const TARGET: u32 = WM_APP + 271;
const COUNT: u32 = WM_APP + 272;
const CONTENT: &[u8] = b"private desktop file drop";
thread_local! {
    static REGISTERED: RefCell<Option<IDropTarget>> = const { RefCell::new(None) };
}
// A marshalled callback may run on the COM worker instead of the editor thread.
static ACCEPTED: AtomicUsize = AtomicUsize::new(0);

fn file() -> PathBuf {
    PathBuf::from(std::env::var_os("MAC_DESKTOP_PROFILE").unwrap()).join("拖放 测试.txt")
}

#[implement(IDropTarget)]
struct Editor;

#[allow(non_snake_case)]
impl IDropTarget_Impl for Editor_Impl {
    fn DragEnter(
        &self,
        _: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        _: *mut DROPEFFECT,
    ) -> Result<()> {
        Ok(())
    }
    fn DragOver(&self, _: MODIFIERKEYS_FLAGS, _: &POINTL, _: *mut DROPEFFECT) -> Result<()> {
        Ok(())
    }
    fn DragLeave(&self) -> Result<()> {
        Ok(())
    }
    fn Drop(
        &self,
        object: Ref<IDataObject>,
        _: MODIFIERKEYS_FLAGS,
        _: &POINTL,
        effect: *mut DROPEFFECT,
    ) -> Result<()> {
        let expected = PathBuf::from(desktop_kit::shell::native_path(file()));
        let mut path = [0u16; 1024];
        unsafe {
            *effect = DROPEFFECT_NONE;
            let mut medium = object.ok()?.GetData(&FORMATETC {
                cfFormat: CF_HDROP.0,
                dwAspect: DVASPECT_CONTENT.0,
                lindex: -1,
                tymed: TYMED_HGLOBAL.0 as u32,
                ..Default::default()
            })?;
            let drop = HDROP(medium.u.hGlobal.0);
            let count = DragQueryFileW(drop, u32::MAX, None);
            let len = DragQueryFileW(drop, 0, Some(&mut path)) as usize;
            ReleaseStgMedium(&mut medium);
            if count == 1
                && len < path.len()
                && expected
                    .as_os_str()
                    .encode_wide()
                    .eq(path[..len].iter().copied())
                && fs::read(expected).is_ok_and(|bytes| bytes == CONTENT)
            {
                ACCEPTED.fetch_add(1, Ordering::SeqCst);
                *effect = DROPEFFECT_COPY;
            }
        }
        Ok(())
    }
}

unsafe extern "system" fn query(
    h: HWND,
    msg: u32,
    w: WPARAM,
    l: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    unsafe {
        match msg {
            TARGET => {
                return REGISTERED.with_borrow(|t| {
                    t.as_ref()
                        .map_or(LRESULT(0), |t| LresultFromObject(&IDropTarget::IID, w, t))
                });
            }
            COUNT => return LRESULT(ACCEPTED.load(Ordering::SeqCst) as isize),
            WM_DESTROY => {
                let _ = RevokeDragDrop(h);
                drop(REGISTERED.take());
                OleUninitialize();
            }
            _ => {}
        }
        DefSubclassProc(h, msg, w, l)
    }
}

pub(super) fn install(frame: HWND) {
    stress::assert_worker_desktop();
    unsafe {
        OleInitialize(None).unwrap();
        let target: IDropTarget = Editor.into();
        RegisterDragDrop(frame, &target).unwrap();
        REGISTERED.set(Some(target));
        assert!(SetWindowSubclass(frame, Some(query), 71, 0).as_bool());
    }
}

pub(super) fn run(frame: HWND) {
    stress::assert_worker_desktop();
    let message = |msg| editor_message(frame, msg, WPARAM(0), LPARAM(0));
    let path = file();
    fs::File::create_new(&path)
        .unwrap()
        .write_all(CONTENT)
        .unwrap();
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(frame, Some(&mut pid));
        assert_ne!(pid, 0);
        assert_ne!(pid, std::process::id());
        OleInitialize(None).unwrap();
        {
            let token = LRESULT(message(TARGET) as isize);
            let mut raw = std::ptr::null_mut();
            ObjectFromLresult(token, &IDropTarget::IID, WPARAM(0), &mut raw).unwrap();
            assert!(!raw.is_null());
            let target = IDropTarget::from_raw(raw);
            let item: IShellItem =
                SHCreateItemFromParsingName(&desktop_kit::shell::parsing_name(&path), None)
                    .unwrap();
            let data: IDataObject = item.BindToHandler(None, &BHID_DataObject).unwrap();
            let before = message(COUNT);
            // The visible EDIT is at (10, 10) with a 650 x 38 client area.
            // Resolve its root just as a drop on a child finds the frame.
            for i in 0..8 {
                let mut point = POINT {
                    x: 120 + i * 60,
                    y: 28,
                };
                assert!(ClientToScreen(frame, &mut point).as_bool());
                assert_eq!(
                    GetAncestor(WindowFromPoint(point), GA_ROOT),
                    frame,
                    "editor covered at {point:?}"
                );
                let at = POINTL {
                    x: point.x,
                    y: point.y,
                };
                let mut effect = DROPEFFECT_COPY;
                target
                    .DragEnter(&data, MK_LBUTTON, at, &mut effect)
                    .unwrap();
                target.DragOver(MK_LBUTTON, at, &mut effect).unwrap();
                target
                    .Drop(&data, MODIFIERKEYS_FLAGS(0), at, &mut effect)
                    .unwrap();
                assert_eq!(effect, DROPEFFECT_COPY);
            }
            let accepted = message(COUNT) - before;
            assert_eq!(accepted, 8);
            println!(
                "private_editor_drop accepted={accepted} before={before} hit_test=true com_proxy=true"
            );
        }
        OleUninitialize();
    }
    fs::remove_file(path).unwrap();
}
