use chrono::{DateTime, Local};
use serde::{Deserialize, Serialize};
use std::{
    cmp::Ordering,
    ffi::OsStr,
    fs,
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_DIRECTORY, FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_PINNED,
    FILE_ATTRIBUTE_READONLY, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS, FILE_ATTRIBUTE_RECALL_ON_OPEN,
    FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM, FILE_ATTRIBUTE_UNPINNED,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, Hash)]
pub enum Kind {
    Folder,
    Document,
    Image,
    Audio,
    Video,
    Archive,
    Code,
    App,
    Font,
    Other,
}
impl Kind {
    pub fn detect(dir: bool, suffix: &str) -> Self {
        if dir {
            return Self::Folder;
        }
        match suffix {
            "txt" | "text" | "pdf" | "doc" | "docx" | "docm" | "xls" | "xlsx" | "xlsm" | "ppt"
            | "pptx" | "pptm" | "md" | "mdx" | "markdown" | "rtf" | "odt" | "ods" | "odp"
            | "csv" | "tsv" | "epub" | "wps" | "et" | "dps" | "pages" | "one" | "log" => {
                Self::Document
            }
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "heif" | "heic" | "webp" | "ico" | "svg"
            | "tif" | "tiff" | "avif" | "jxl" | "jfif" | "psd" | "ai" | "dng" | "arw" | "raw"
            | "cr2" | "cr3" | "nef" | "rw2" | "orf" | "raf" | "pef" | "eps" => Self::Image,
            "mp3" | "aac" | "wav" | "ogg" | "flac" | "m4a" | "aiff" | "opus" | "wma" | "mid"
            | "midi" | "ape" | "amr" => Self::Audio,
            "mp4" | "m4v" | "mov" | "mkv" | "avi" | "flv" | "webm" | "mpeg" | "mpg" | "wmv"
            | "3gp" | "m2ts" | "vob" => Self::Video,
            "zip" | "7z" | "tar" | "tgz" | "rar" | "gz" | "xz" | "iso" | "cab" | "bz2" | "zst"
            | "lzma" | "jar" | "txz" | "tbz" => Self::Archive,
            "rs" | "c" | "cpp" | "cxx" | "css" | "cs" | "h" | "hpp" | "ts" | "tsx" | "jsx"
            | "js" | "svelte" | "vue" | "py" | "rb" | "go" | "sh" | "xml" | "config" | "sql"
            | "toml" | "lua" | "json" | "jsonl" | "yaml" | "yml" | "ini" | "html" | "htm"
            | "java" | "swift" | "kt" | "ps1" | "bat" | "cmd" | "php" | "zig" | "m" | "dart"
            | "r" => Self::Code,
            "exe" | "msix" | "lnk" | "url" | "appx" | "msi" | "msc" | "com" | "scr"
            | "appref-ms" | "apk" => Self::App,
            "ttf" | "ttc" | "otf" | "woff" | "woff2" => Self::Font,
            _ => Self::Other,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Folder => "文件夹",
            Self::Document => "文稿",
            Self::Image => "图像",
            Self::Audio => "音乐",
            Self::Video => "影片",
            Self::Archive => "压缩包",
            Self::Code => "代码",
            Self::App => "应用",
            Self::Font => "字体",
            Self::Other => "其他",
        }
    }
    pub fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "文件夹" | "目录" | "folder" | "dir" => Self::Folder,
            "文档" | "文稿" | "document" | "doc" => Self::Document,
            "图片" | "照片" | "图像" | "image" | "photo" | "pic" => Self::Image,
            "音乐" | "音频" | "music" | "audio" => Self::Audio,
            "视频" | "影片" | "video" | "movie" => Self::Video,
            "压缩" | "压缩包" | "archive" | "zip" => Self::Archive,
            "代码" | "code" | "source" => Self::Code,
            "程序" | "应用" | "app" | "application" => Self::App,
            "字体" | "font" => Self::Font,
            "其他" | "other" => Self::Other,
            _ => return None,
        })
    }
}

pub fn suffix(p: &Path) -> String {
    p.extension()
        .and_then(OsStr::to_str)
        .unwrap_or_default()
        .to_ascii_lowercase()
}
fn epoch(r: std::io::Result<SystemTime>) -> i64 {
    r.ok()
        .map(|t| match t.duration_since(UNIX_EPOCH) {
            Ok(dt) => dt.as_secs() as i64,
            Err(e) => -(e.duration().as_secs() as i64),
        })
        .unwrap_or(i64::MIN)
}
pub fn at(time: i64, format: &str) -> String {
    DateTime::from_timestamp(time, 0)
        .map(|t| t.with_timezone(&Local).format(format).to_string())
        .unwrap_or_else(|| "—".to_owned())
}
pub fn bytes(v: u64) -> String {
    let units = ["字节", "KB", "MB", "GB", "TB", "PB", "EB"];
    if v < 1024 {
        return format!("{v} 字节");
    }
    let mut a = v as f64;
    let mut index = 0;
    while a >= 1024. && index + 1 < units.len() {
        a /= 1024.;
        index += 1
    }
    if a >= 100. || a.fract() < 0.01 {
        format!("{a:.0} {}", units[index])
    } else {
        format!("{a:.1} {}", units[index])
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Item {
    pub path: PathBuf,
    pub name: String,
    pub folded: String,
    pub kind: Kind,
    pub extension: String,
    pub size: u64,
    pub modified: i64,
    pub created: i64,
    pub attributes: u32,
    pub details: Option<Box<crate::columns::Details>>,
}
impl Item {
    pub fn from_path(path: impl Into<PathBuf>) -> std::io::Result<Self> {
        let path = path.into();
        let meta = fs::symlink_metadata(&path)?;
        Ok(Self::new(path, &meta))
    }
    pub fn from_entry(entry: fs::DirEntry) -> std::io::Result<Self> {
        let meta = entry.metadata()?;
        Ok(Self::new(entry.path(), &meta))
    }
    pub fn new(path: PathBuf, meta: &fs::Metadata) -> Self {
        let attrs = meta.file_attributes();
        let folder = attrs & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
        let name = path
            .file_name()
            .unwrap_or_else(|| path.as_os_str())
            .to_string_lossy()
            .into_owned();
        let extension = if folder { String::new() } else { suffix(&path) };
        Self {
            folded: name.to_lowercase(),
            name,
            path,
            kind: Kind::detect(folder, &extension),
            extension,
            size: if folder { 0 } else { meta.len() },
            modified: epoch(meta.modified()),
            created: epoch(meta.created()),
            attributes: attrs,
            details: None,
        }
    }
    pub fn is_folder(&self) -> bool {
        self.kind == Kind::Folder
    }
    pub fn hidden(&self) -> bool {
        self.attributes & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0
    }
    pub fn link(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_REPARSE_POINT.0 != 0
    }
    pub fn readonly(&self) -> bool {
        self.attributes & FILE_ATTRIBUTE_READONLY.0 != 0
    }
    pub fn online_only(&self) -> bool {
        self.attributes
            & (FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
                | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
                | FILE_ATTRIBUTE_OFFLINE.0)
            != 0
    }
    pub fn cloud(&self) -> Option<&'static str> {
        if self.online_only() {
            Some("仅联机")
        } else if self.attributes & FILE_ATTRIBUTE_PINNED.0 != 0 {
            Some("始终可用")
        } else if self.attributes & FILE_ATTRIBUTE_UNPINNED.0 != 0 {
            Some("本地可用")
        } else {
            None
        }
    }
    pub fn display_kind(&self) -> String {
        if self.extension.is_empty() {
            self.kind.name().into()
        } else {
            format!("{} {}", self.extension.to_uppercase(), self.kind.name())
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Order {
    #[default]
    Name,
    Modified,
    Created,
    Size,
    Kind,
    Extension,
    Location,
    Dimensions,
    Length,
    Target,
    Packed,
    Ratio,
}
impl Order {
    pub const ALL: [Self; 12] = [
        Self::Name,
        Self::Modified,
        Self::Created,
        Self::Size,
        Self::Kind,
        Self::Extension,
        Self::Location,
        Self::Dimensions,
        Self::Length,
        Self::Target,
        Self::Packed,
        Self::Ratio,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Modified => "修改日期",
            Self::Created => "创建日期",
            Self::Size => "大小",
            Self::Kind => "种类",
            Self::Extension => "扩展名",
            Self::Location => "位置",
            Self::Dimensions => "尺寸",
            Self::Length => "时长",
            Self::Target => "链接目标",
            Self::Packed => "压缩后",
            Self::Ratio => "压缩率",
        }
    }
    pub fn cmp(self, a: &Item, b: &Item) -> Ordering {
        match self {
            Self::Name => Ordering::Equal,
            Self::Modified => a.modified.cmp(&b.modified),
            Self::Created => a.created.cmp(&b.created),
            Self::Size => a.size.cmp(&b.size),
            Self::Kind => a.kind.cmp(&b.kind),
            Self::Extension => a.extension.cmp(&b.extension),
            Self::Location => a.path.parent().cmp(&b.path.parent()),
            key => key.compare_detail(a, b),
        }
        .then_with(|| natural(&a.folded, &b.folded))
        .then_with(|| a.path.cmp(&b.path))
    }
}

/// Compare digit runs without converting them to an integer (a version tag or
/// barcode can be longer than u128). Compare length only for equal values.
pub fn natural(a: &str, b: &str) -> Ordering {
    let (mut a, mut b) = (a.as_bytes(), b.as_bytes());
    while let (Some(x), Some(y)) = (a.first(), b.first()) {
        if x.is_ascii_digit() && y.is_ascii_digit() {
            let n = a.iter().take_while(|n| n.is_ascii_digit()).count();
            let m = b.iter().take_while(|n| n.is_ascii_digit()).count();
            let left = &a[..n];
            let left = &left[left.iter().take_while(|x| **x == b'0').count()..];
            let right = &b[b[..m].iter().take_while(|x| **x == b'0').count()..m];
            let diff = left
                .len()
                .cmp(&right.len())
                .then_with(|| left.cmp(right))
                .then(n.cmp(&m));
            if diff != Ordering::Equal {
                return diff;
            }
            a = &a[n..];
            b = &b[m..];
        } else {
            if x != y {
                return x.cmp(y);
            }
            a = &a[1..];
            b = &b[1..];
        }
    }
    a.len().cmp(&b.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn natural_name_order_handles_long_ids() {
        let mut names = [
            "样稿10",
            "样稿2",
            "样稿1",
            "样稿02",
            "样稿002",
            "样稿10000000000000000000000000000",
        ];
        names.sort_by(|a, b| natural(a, b));
        assert_eq!(
            &names[..5],
            &["样稿1", "样稿2", "样稿02", "样稿002", "样稿10"]
        );
        assert_eq!(natural("x1.a5", "x1.a11"), Ordering::Less);
        assert_eq!(bytes(1536), "1.5 KB");
    }
    #[test]
    fn folder_suffix_does_not_change_type() {
        let r = tempfile::tempdir().unwrap();
        let p = r.path().join("绘图.png");
        fs::create_dir(&p).unwrap();
        let f = Item::from_path(&p).unwrap();
        assert!(f.is_folder() && f.extension.is_empty());
        assert_eq!(Kind::detect(false, "dng"), Kind::Image);
    }
}
