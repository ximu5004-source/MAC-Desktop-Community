//! Extra columns are optional. Never open a network item or hydrate a cloud
//! placeholder to paint a row. Query the property store off the UI thread.
use crate::{Item, Kind, item::Order, native, preview};
use std::{cmp::Ordering, fs::File, io::Read, path::Path};

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Details {
    pub packed: Option<u64>,
    pub encrypted: bool,
    pub pixels: Option<(u32, u32)>,
    pub seconds: Option<u64>,
    pub target: Option<String>,
}
impl Details {
    pub fn read(item: &Item) -> Self {
        let mut out = Self::default();
        if !preview::local(item) {
            return out;
        }
        let p = &item.path;
        match item.extension.as_str() {
            "lnk" => {
                out.target = native::shortcut(p)
                    .ok()
                    .map(|lnk| lnk.target.display().to_string())
                    .filter(|v| !v.is_empty())
            }
            "url" => out.target = web_link(p),
            "svg" if item.size <= 2 << 20 => {
                out.pixels = preview::vector_size(p);
            }
            _ if matches!(item.kind, Kind::Image | Kind::Audio | Kind::Video) => {
                (out.pixels, out.seconds) = native::dimensions_duration(p);
                if item.kind == Kind::Image && out.pixels.is_none() {
                    out.pixels = image::image_dimensions(p).ok();
                }
            }
            _ => {}
        }
        out
    }
}
fn web_link(path: &Path) -> Option<String> {
    let mut bytes = Vec::new();
    File::open(path)
        .ok()?
        .take(65537)
        .read_to_end(&mut bytes)
        .ok()?;
    if bytes.len() > 65536 {
        return None;
    }
    let body = crate::content::decode(&bytes).ok()?;
    let mut shortcut = false;
    for line in body.lines().map(str::trim) {
        if line.starts_with('[') {
            shortcut = line.eq_ignore_ascii_case("[InternetShortcut]");
            continue;
        }
        if shortcut
            && let Some((k, v)) = line.split_once('=')
            && k.trim().eq_ignore_ascii_case("URL")
        {
            let mut u = url::Url::parse(v.trim()).ok()?;
            if !matches!(u.scheme(), "http" | "https" | "ftp" | "file") {
                return None;
            }
            let _ = u.set_password(None);
            let _ = u.set_username("");
            return Some(u.into());
        }
    }
    None
}

impl Order {
    pub fn archive_column(self) -> bool {
        matches!(self, Self::Packed | Self::Ratio)
    }
    pub fn available(self, place: &crate::model::Place) -> bool {
        if !self.archive_column() {
            true
        } else {
            matches!(place,crate::model::Place::Archive{file,..} if crate::archives::editable(file))
        }
    }
    pub fn extra(self) -> bool {
        matches!(self, Self::Dimensions | Self::Length | Self::Target)
    }
    pub fn requires(self, f: &Item) -> bool {
        !f.is_folder()
            && match self {
                Self::Dimensions => matches!(f.kind, Kind::Image | Kind::Video),
                Self::Length => matches!(f.kind, Kind::Audio | Kind::Video),
                Self::Target => matches!(f.extension.as_str(), "lnk" | "url"),
                _ => false,
            }
    }
    pub fn detail(self, f: &Item) -> Option<String> {
        let d = f.details.as_ref()?;
        match self {
            Self::Dimensions => d.pixels.map(|(w, h)| format!("{w} × {h}")),
            Self::Length => d.seconds.map(preview::duration),
            Self::Target => d.target.clone(),
            Self::Packed => d.packed.map(crate::item::bytes),
            Self::Ratio => d
                .packed
                .filter(|_| f.size > 0)
                .map(|v| format!("{:.0}%", (v as f64 / f.size as f64) * 100.)),
            _ => None,
        }
    }
    pub(crate) fn compare_detail(self, a: &Item, b: &Item) -> Ordering {
        let (left, right) = (a.details.as_deref(), b.details.as_deref());
        match self {
            Self::Dimensions => left
                .and_then(|v| v.pixels)
                .cmp(&right.and_then(|v| v.pixels)),
            Self::Length => left
                .and_then(|v| v.seconds)
                .cmp(&right.and_then(|v| v.seconds)),
            Self::Target => left
                .and_then(|v| v.target.as_deref())
                .cmp(&right.and_then(|v| v.target.as_deref())),
            Self::Packed => left
                .and_then(|v| v.packed)
                .cmp(&right.and_then(|v| v.packed)),
            Self::Ratio => {
                let x = left
                    .and_then(|v| v.packed)
                    .filter(|_| a.size > 0)
                    .map(|v| v as u128 * b.size.max(1) as u128);
                let y = right
                    .and_then(|v| v.packed)
                    .filter(|_| b.size > 0)
                    .map(|v| v as u128 * a.size.max(1) as u128);
                x.cmp(&y)
            }
            _ => Ordering::Equal,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    #[test]
    fn real_link_metadata_and_offline_guard() {
        let t = tempfile::tempdir().unwrap();
        let root = t.path();
        let url = root.join("站点.url");
        fs::write(
            &url,
            "[InternetShortcut]\r\nURL=https://name:password@example.org/work\r\n",
        )
        .unwrap();
        let mut item = Item::from_path(&url).unwrap();
        assert!(Order::Target.requires(&item));
        item.details = Some(Box::new(Details::read(&item)));
        assert_eq!(
            Order::Target.detail(&item).as_deref(),
            Some("https://example.org/work")
        );
        let lnk = root.join("文档.lnk");
        native::apartment(|| {
            native::make_shortcut(&url, &lnk).unwrap();
            let f = Item::from_path(&lnk).unwrap();
            assert_eq!(
                fs::canonicalize(Details::read(&f).target.unwrap()).unwrap(),
                fs::canonicalize(url).unwrap()
            );
        });
        item.attributes |= windows::Win32::Storage::FileSystem::FILE_ATTRIBUTE_OFFLINE.0;
        assert_eq!(Details::read(&item), Details::default());
        item.path = Path::new(r"\\offline\share\站点.url").to_owned();
        item.attributes = 0;
        assert_eq!(Details::read(&item), Details::default());
    }
    #[test]
    fn sort_pixel_widths_numerically_and_report_duration() {
        let t = tempfile::tempdir().unwrap();
        let read = |width: u32| {
            let path = t.path().join(format!("{width}.svg"));
            fs::write(&path,format!(r#"<svg xmlns="http://www.w3.org/2000/svg" width="{width}" height="150"><circle cx="30" cy="30" r="25"/></svg>"#)).unwrap();
            let mut item = Item::from_path(path).unwrap();
            item.details = Some(Box::new(Details::read(&item)));
            item
        };
        let a = read(210);
        let mut b = read(1024);
        assert_eq!(Order::Dimensions.detail(&b).as_deref(), Some("1024 × 150"));
        assert_eq!(Order::Dimensions.cmp(&a, &b), Ordering::Less);
        b.details.as_mut().unwrap().seconds = Some(4509);
        assert_eq!(Order::Length.detail(&b).as_deref(), Some("1:15:09"));
    }
}
