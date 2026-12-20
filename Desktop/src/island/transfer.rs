use super::*;
use windows::{
    Win32::{
        Foundation::{E_INVALIDARG, HWND},
        System::{
            Com::{CoTaskMemFree, IDataObject},
            Ole::{DROPEFFECT_COPY, OleFlushClipboard, OleSetClipboard},
        },
        UI::Shell::{
            BHID_DataObject, Common::ITEMIDLIST, SHCreateShellItemArrayFromIDLists, SHDoDragDrop,
            SHParseDisplayName,
        },
    },
    core::{HSTRING, Result},
};

struct Ids(Vec<*const ITEMIDLIST>);
impl Drop for Ids {
    fn drop(&mut self) {
        for id in self.0.drain(..) {
            unsafe { CoTaskMemFree(Some(id.cast())) }
        }
    }
}
fn data(paths: &[PathBuf]) -> Result<IDataObject> {
    if paths.is_empty() {
        return Err(E_INVALIDARG.into());
    }
    let mut ids = Ids(Vec::with_capacity(paths.len()));
    unsafe {
        for path in paths {
            if !path.is_absolute() || path.as_os_str().as_encoded_bytes().contains(&0) {
                return Err(E_INVALIDARG.into());
            }
            let mut id = std::ptr::null_mut();
            SHParseDisplayName(&HSTRING::from(path.as_os_str()), None, &mut id, 0, None)?;
            ids.0.push(id);
        }
        SHCreateShellItemArrayFromIDLists(&ids.0)?.BindToHandler(None, &BHID_DataObject)
    }
}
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

#[derive(Clone, PartialEq)]
pub(super) enum Value {
    Text(String),
    Files(Vec<PathBuf>),
}
impl Value {
    pub(super) fn read(cx: &App) -> Option<Self> {
        let item = cx.read_from_clipboard()?;
        for entry in item.entries() {
            if let ClipboardEntry::ExternalPaths(paths) = entry
                && !paths.0.is_empty()
            {
                return Some(Self::Files(paths.0.to_vec()));
            }
        }
        item.text()
            .filter(|text| !text.is_empty() && text.len() <= 1024 * 1024)
            .map(Self::Text)
    }
    pub(super) fn label(&self) -> String {
        match self {
            Self::Text(s) => text_clip(s, 100).replace(['\r', '\n'], " "),
            Self::Files(paths) => format!(
                "{} 项文件    {}",
                paths.len(),
                paths
                    .first()
                    .map_or_else(String::new, |p| p.to_string_lossy().into_owned())
            ),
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
                let object =
                    data(&[here.join("Cargo.toml"), here.join("src").join("island.rs")]).unwrap();
                let format = FORMATETC {
                    cfFormat: CF_HDROP.0,
                    dwAspect: DVASPECT_CONTENT.0,
                    lindex: -1,
                    tymed: TYMED_HGLOBAL.0 as u32,
                    ..Default::default()
                };
                assert!(object.QueryGetData(&format).is_ok());
            }
            OleUninitialize();
        }
    }
}
