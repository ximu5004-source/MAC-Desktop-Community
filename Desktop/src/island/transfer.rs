use super::*;
use desktop_kit::shell::file_selection as data;
use std::os::windows::ffi::OsStringExt;
use windows::Win32::{
    Foundation::HGLOBAL,
    System::{
        DataExchange::{
            CloseClipboard, GetClipboardData, GetClipboardSequenceNumber,
            IsClipboardFormatAvailable, OpenClipboard,
        },
        Memory::{GlobalLock, GlobalSize, GlobalUnlock},
        Ole::{CF_HDROP, CF_UNICODETEXT},
    },
    UI::Shell::{DragQueryFileW, HDROP},
};
use windows::{
    Win32::{
        Foundation::HWND,
        System::Ole::{DROPEFFECT_COPY, OleFlushClipboard, OleSetClipboard},
        UI::Shell::SHDoDragDrop,
    },
    core::Result,
};
pub(super) fn copy(paths: &[PathBuf]) -> Result<()> {
    let files = data(paths)?;
    unsafe {
        OleSetClipboard(&files)?;
        OleFlushClipboard()
    }
}
pub(super) fn drag(hwnd: isize, path: PathBuf) -> Result<()> {
    let files = data(&[path])?;
    let _guard = gpui_windows::begin_modal_drag();
    unsafe {
        SHDoDragDrop(Some(HWND(hwnd as _)), &files, None, DROPEFFECT_COPY)?;
    }
    Ok(())
}

pub(super) fn sequence() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

// DragQueryFileW takes the original HDROP, not the pointer obtained after GlobalLock.
fn paths(drop: HDROP) -> Option<Vec<PathBuf>> {
    let count = unsafe { DragQueryFileW(drop, u32::MAX, None) };
    if !(1..=4096).contains(&count) {
        return None;
    }
    let mut paths = Vec::with_capacity(count as usize);
    for i in 0..count {
        let len = unsafe { DragQueryFileW(drop, i, None) };
        if !(1..=32767).contains(&len) {
            return None;
        }
        let mut buf = vec![0; len as usize + 1];
        if unsafe { DragQueryFileW(drop, i, Some(&mut buf)) } != len {
            return None;
        }
        let path = PathBuf::from(std::ffi::OsString::from_wide(&buf[..len as usize]));
        if !path.is_absolute() {
            return None;
        }
        paths.push(path);
    }
    Some(paths)
}

struct Guard;
impl Drop for Guard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseClipboard();
        }
    }
}

// Only request the two formats this tab supports. An image, HTML or delayed
// shell rendering must never be decoded on the desktop's UI thread.
pub(super) fn read() -> Result<(u32, Option<Value>)> {
    unsafe {
        let mut attempt = 0;
        loop {
            match OpenClipboard(None) {
                Ok(()) => break,
                Err(_) if attempt < 3 => {
                    attempt += 1;
                    std::thread::sleep(Duration::from_millis(12));
                }
                Err(e) => return Err(e),
            }
        }
        let _guard = Guard;
        let value = if IsClipboardFormatAvailable(CF_HDROP.0 as u32).is_ok() {
            let raw = GetClipboardData(CF_HDROP.0 as u32)?;
            Some(Value::Files(paths(HDROP(raw.0)).ok_or_else(|| {
                windows::core::Error::from(windows::Win32::Foundation::E_INVALIDARG)
            })?))
        } else if IsClipboardFormatAvailable(CF_UNICODETEXT.0 as u32).is_ok() {
            let handle = HGLOBAL(GetClipboardData(CF_UNICODETEXT.0 as u32)?.0);
            let units = GlobalSize(handle) / 2;
            let base = GlobalLock(handle) as *const u16;
            if base.is_null() {
                return Err(windows::core::Error::from_thread());
            }
            let data = std::slice::from_raw_parts(base, units.min(1024 * 1024 + 1));
            let text = data
                .iter()
                .position(|v| *v == 0)
                .map(|end| String::from_utf16_lossy(&data[..end]).replace("\r\n", "\n"));
            let _ = GlobalUnlock(handle);
            text.filter(|s| !s.is_empty() && s.len() <= 1024 * 1024)
                .map(Value::Text)
        } else {
            None
        };
        Ok((sequence(), value))
    }
}

#[derive(Clone, PartialEq)]
pub(super) enum Value {
    Text(String),
    Files(Vec<PathBuf>),
}
impl Value {
    pub(super) fn label(&self) -> String {
        match self {
            Self::Text(text) => text_clip(text, 100).replace(['\r', '\n'], " "),
            Self::Files(paths) => {
                let name = paths
                    .first()
                    .map(|p| {
                        p.file_name()
                            .unwrap_or(p.as_os_str())
                            .to_string_lossy()
                            .into_owned()
                    })
                    .unwrap_or_default();
                if paths.len() > 1 {
                    format!("{} 项文件    {name}", paths.len())
                } else {
                    name
                }
            }
        }
    }
    pub(super) fn contains(&self, q: &str) -> bool {
        q.is_empty()
            || match self {
                Self::Text(s) => s.to_lowercase().contains(q),
                Self::Files(paths) => paths
                    .iter()
                    .any(|p| p.to_string_lossy().to_lowercase().contains(q)),
            }
    }
}
#[derive(Default)]
pub(super) struct History {
    pub items: Vec<(Value, bool)>,
    pub confirm: bool,
    pub visible: bool,
    pub seq: Option<u32>,
    pub busy: bool,
    pub failed: bool,
    pub generation: u64,
}
impl History {
    pub fn remember(&mut self, v: Value) {
        let pinned = self
            .items
            .iter()
            .position(|(old, _)| *old == v)
            .map(|i| self.items.remove(i).1)
            .unwrap_or(false);
        if self.items.len() >= 40 {
            let Some(i) = self.items.iter().rposition(|(_, p)| !*p) else {
                return;
            };
            self.items.remove(i);
        }
        self.items.insert(0, (v, pinned));
        self.items.sort_by_key(|(_, p)| !*p);
    }
}
pub(super) struct ShelfDrag;
impl Render for ShelfDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
    }
}

#[cfg(test)]
mod tests {
    use super::{History, Value, data};
    use std::path::PathBuf;
    #[test]
    fn compact_labels_do_not_modify_the_clipboard_contents() {
        let value = Value::Text("第一行\n第二行".into());
        assert_eq!(value.label(), "第一行 第二行");
        assert!(value.contains("第一行\n第二行"));
        let file = Value::Files(vec![PathBuf::from(r"C:\示例\说明.pdf")]);
        assert_eq!(file.label(), "说明.pdf");
        assert!(file.contains("示例"));
    }
    #[test]
    fn session_history_preserves_pins_and_caps_unpinned_items() {
        let mut h = History::default();
        let first = Value::Text("note".into());
        h.remember(first.clone());
        h.items[0].1 = true;
        for n in 0..60 {
            h.remember(Value::Text(n.to_string()));
        }
        h.remember(first.clone());
        assert_eq!(h.items.len(), 40);
        assert!(h.items[0].0 == first && h.items[0].1);
        h.items.retain(|(_, p)| *p);
        assert_eq!(h.items.len(), 1);
    }
    #[test]
    fn file_selection_has_shell_file_format() {
        use windows::Win32::System::{
            Com::{DVASPECT_CONTENT, FORMATETC, TYMED_HGLOBAL},
            Ole::{CF_HDROP, OleInitialize, OleUninitialize},
        };
        unsafe {
            OleInitialize(None).unwrap();
            {
                let here = PathBuf::from(env!("CARGO_MANIFEST_DIR"));
                let object = data(&[here.join("Cargo.toml"), here.join("src/island.rs")]).unwrap();
                let format = FORMATETC {
                    cfFormat: CF_HDROP.0,
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                    ..Default::default()
                };
                assert!(object.QueryGetData(&format).is_ok());
                let mut medium = object.GetData(&format).unwrap();
                let decoded = super::paths(super::HDROP(medium.u.hGlobal.0));
                windows::Win32::System::Ole::ReleaseStgMedium(&mut medium);
                assert_eq!(
                    decoded.unwrap(),
                    [here.join("Cargo.toml"), here.join("src/island.rs")]
                );
            }
            OleUninitialize();
        }
    }
}
