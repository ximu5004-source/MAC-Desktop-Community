//! Preview readers never open the file's associated application. Only a bounded
//! sample is read and folders are inspected one level deep, off the UI thread.
use super::*;
use std::{
    io::{BufReader, Read},
    os::windows::fs::MetadataExt,
};
use windows::Win32::Storage::FileSystem::{
    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_OFFLINE, FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS,
    FILE_ATTRIBUTE_RECALL_ON_OPEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
};

mod vector;
const MAX_TEXT: usize = 64 * 1024;
const MAX_FOLDER: usize = 128;
const MAX_PIXELS: u32 = 1920;

pub(super) struct Child {
    pub name: String,
    pub folder: bool,
    pub size: String,
}
pub(super) enum Content {
    Text(String),
    Image(Picture),
    Folder(Vec<Child>),
    Info(&'static str),
}

pub(super) struct Preview {
    pub content: Content,
    pub detail: String,
    pub pages: u32,
}

fn unit(size: u64) -> String {
    if size < 1024 {
        return format!("{size} 字节");
    }
    let mut amount = size as f64;
    for suffix in ["KB", "MB", "GB", "TB"] {
        amount /= 1024.;
        if amount < 1024. || suffix == "TB" {
            return format!("{amount:.1} {suffix}");
        }
    }
    unreachable!()
}

fn skip(attrs: u32) -> bool {
    attrs
        & (FILE_ATTRIBUTE_OFFLINE.0
            | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
            | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
            | FILE_ATTRIBUTE_REPARSE_POINT.0)
        != 0
}

fn folder(path: &Path) -> std::io::Result<(Content, String)> {
    let mut items = Vec::new();
    let mut partial = false;
    for (index, entry) in fs::read_dir(path)?.enumerate() {
        if items.len() >= MAX_FOLDER || index >= MAX_FOLDER * 4 {
            partial = true;
            break;
        }
        let Ok(entry) = entry else {
            partial = true;
            continue;
        };
        let Ok(meta) = entry.metadata() else {
            partial = true;
            continue;
        };
        if meta.file_attributes() & (FILE_ATTRIBUTE_HIDDEN.0 | FILE_ATTRIBUTE_SYSTEM.0) != 0 {
            continue;
        }
        items.push(Child {
            name: entry.file_name().to_string_lossy().into_owned(),
            folder: meta.is_dir(),
            size: if meta.is_dir() {
                "文件夹".into()
            } else {
                unit(meta.len())
            },
        });
    }
    items.sort_by_cached_key(|e| (!e.folder, e.name.to_lowercase()));
    let detail = if partial {
        format!("已列出 {} 项", items.len())
    } else {
        format!("{} 项", items.len())
    };
    Ok((Content::Folder(items), detail))
}

// Old Windows text exports commonly have no BOM. Try a strict GB18030
// conversion only for known text formats when UTF-8 actually failed. A cut
// through a 2- or 4-byte character can leave at most three incomplete bytes.
fn legacy_text(bytes: &[u8], partial: bool) -> Option<String> {
    use windows::Win32::Globalization::{MB_ERR_INVALID_CHARS, MultiByteToWideChar};
    let mut wide = vec![0u16; bytes.len()];
    for trim in 0..=if partial { 3 } else { 0 } {
        let part = bytes.get(..bytes.len().checked_sub(trim)?)?;
        if part.is_empty() {
            return None;
        }
        let n = unsafe { MultiByteToWideChar(54936, MB_ERR_INVALID_CHARS, part, Some(&mut wide)) };
        if n > 0 {
            return String::from_utf16(&wide[..n as usize]).ok();
        }
    }
    None
}

fn decode(bytes: &[u8], partial: bool, ext: &str) -> Option<String> {
    let text = if bytes.starts_with(&[0xff, 0xfe]) || bytes.starts_with(&[0xfe, 0xff]) {
        let le = bytes[0] == 0xff;
        let words = bytes[2..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|w| {
                if le {
                    u16::from_le_bytes(*w)
                } else {
                    u16::from_be_bytes(*w)
                }
            })
            .collect::<Vec<_>>();
        String::from_utf16_lossy(&words)
    } else {
        let bom = bytes.strip_prefix(&[0xef, 0xbb, 0xbf]);
        let bytes = bom.unwrap_or(bytes);
        match std::str::from_utf8(bytes) {
            Ok(s) => s.to_owned(),
            Err(e) if partial && e.error_len().is_none() => {
                std::str::from_utf8(&bytes[..e.valid_up_to()])
                    .ok()?
                    .to_owned()
            }
            Err(_)
                if bom.is_none()
                    && matches!(
                        ext,
                        "txt" | "csv" | "tsv" | "ini" | "log" | "md" | "srt" | "ass"
                    ) =>
            {
                legacy_text(bytes, partial)?
            }
            _ => return None,
        }
    };
    if text
        .chars()
        .any(|c| c.is_control() && !matches!(c, '\n' | '\r' | '\t' | '\x0c'))
    {
        return None;
    }
    let mut out = text.replace("\r\n", "\n").replace('\r', "\n");
    if partial {
        out.push_str("\n\n… 仅预览开头部分");
    }
    Some(out)
}

pub(super) fn thumbnail(path: &Path) -> Option<Picture> {
    if !path.is_absolute() || path.as_os_str().to_string_lossy().starts_with(r"\\") {
        return None;
    }
    let ext = path.extension()?.to_str()?.to_ascii_lowercase();
    if !matches!(
        ext.as_str(),
        "png" | "webp" | "jpg" | "jpeg" | "bmp" | "gif" | "svg"
    ) {
        return None;
    }
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.is_file() || skip(meta.file_attributes()) || meta.len() > 24 * 1024 * 1024 {
        return None;
    }
    if ext == "svg" {
        return vector::render(path, 192);
    }
    raster(path, 192).map(|(image, _)| image)
}

fn raster(path: &Path, extent: u32) -> Option<(Picture, String)> {
    use image::ImageDecoder as _;
    let mut reader = image::ImageReader::new(BufReader::new(fs::File::open(path).ok()?))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(16_384);
    limits.max_image_height = Some(16_384);
    limits.max_alloc = Some(160 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().ok();
    let mut decoded = image::DynamicImage::from_decoder(decoder).ok()?;
    if let Some(rotation) = orientation {
        decoded.apply_orientation(rotation);
    }
    let size = format!("{} × {}", decoded.width(), decoded.height());
    if decoded.width().max(decoded.height()) > extent {
        decoded = decoded.thumbnail(extent, extent);
    }
    Some((art::from_rgba(decoded.into_rgba8()), size))
}

fn pdf_header(path: &Path) -> bool {
    let mut header = [0; 5];
    fs::File::open(path)
        .and_then(|mut file| file.read_exact(&mut header))
        .is_ok()
        && header == *b"%PDF-"
}

fn pdf(path: &Path, index: u32) -> Option<(Picture, u32)> {
    use windows::{
        Data::Pdf::{PdfDocument, PdfPageRenderOptions},
        Storage::{
            StorageFile,
            Streams::{DataReader, InMemoryRandomAccessStream},
        },
        Win32::System::WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        core::HSTRING,
    };
    struct Runtime;
    impl Drop for Runtime {
        fn drop(&mut self) {
            unsafe { RoUninitialize() };
        }
    }
    unsafe { RoInitialize(RO_INIT_MULTITHREADED) }.ok()?;
    let _runtime = Runtime;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))
        .ok()?
        .join()
        .ok()?;
    let document = PdfDocument::LoadFromFileAsync(&file).ok()?.join().ok()?;
    let count = document.PageCount().ok()?;
    let page = document.GetPage(index).ok()?;
    let opt = PdfPageRenderOptions::new().ok()?;
    let size = page.Size().ok()?;
    if !size.Width.is_finite() || !size.Height.is_finite() || size.Width <= 0. || size.Height <= 0.
    {
        return None;
    }
    let factor = MAX_PIXELS as f32 / size.Width.max(size.Height);
    opt.SetDestinationWidth((size.Width * factor).round().max(1.) as u32)
        .ok()?;
    opt.SetDestinationHeight((size.Height * factor).round().max(1.) as u32)
        .ok()?;
    let memory = InMemoryRandomAccessStream::new().ok()?;
    page.RenderWithOptionsToStreamAsync(&memory, &opt)
        .ok()?
        .join()
        .ok()?;
    let _ = page.Close();
    let len = memory.Size().ok()?;
    if len == 0 || len > 24 * 1024 * 1024 {
        return None;
    }
    memory.Seek(0).ok()?;
    let reader = DataReader::CreateDataReader(&memory).ok()?;
    if reader.LoadAsync(len as u32).ok()?.join().ok()? != len as u32 {
        return None;
    }
    let mut bytes = vec![0; len as usize];
    reader.ReadBytes(&mut bytes).ok()?;
    Some((art::png(&bytes)?, count))
}

pub(super) fn load(path: &Path, page: u32) -> Preview {
    let info = |message, detail| Preview {
        content: Content::Info(message),
        detail,
        pages: 1,
    };
    if !path.is_absolute() || path.as_os_str().to_string_lossy().starts_with(r"\\") {
        return info("请打开项目以查看内容", "网络或特殊位置".into());
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return info("项目已移动，或没有访问权限", "无法读取".into());
    };
    if skip(meta.file_attributes()) {
        return info("打开项目以访问原件", "云端项目或链接".into());
    }
    let stamp = meta
        .modified()
        .ok()
        .map(chrono::DateTime::<chrono::Local>::from)
        .map(|d| d.format("%Y年%-m月%-d日  %H:%M").to_string())
        .unwrap_or_default();
    let detail = |kind: String| {
        if stamp.is_empty() {
            kind
        } else {
            format!("{kind}   ·   {stamp}")
        }
    };
    if meta.is_dir() {
        return match folder(path) {
            Ok((content, size)) => Preview {
                content,
                detail: detail(size),
                pages: 1,
            },
            Err(_) => info("无法读取此文件夹", detail("文件夹".into())),
        };
    }
    let size = unit(meta.len());
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !meta.is_file() || meta.len() == 0 {
        return info("暂无内容", detail(size));
    }
    match ext.as_str() {
        "svg" => {
            if let Some(image) = vector::render(path, MAX_PIXELS) {
                return Preview {
                    content: Content::Image(image),
                    detail: detail(format!("SVG   ·   {size}")),
                    pages: 1,
                };
            }
            return info(
                "无法安全预览此矢量图，请在原应用中查看",
                detail(format!("SVG   ·   {size}")),
            );
        }
        "pdf" | "ai" if meta.len() <= 256 * 1024 * 1024 => {
            if (ext == "pdf" || pdf_header(path))
                && let Some((image, pages)) = pdf(path, page)
            {
                let format = if ext == "ai" {
                    "Illustrator（PDF 兼容）"
                } else {
                    "PDF"
                };
                return Preview {
                    content: Content::Image(image),
                    detail: detail(format!("{format}   ·   {size}")),
                    pages,
                };
            }
            if ext == "ai" {
                return info(
                    "需要存储为兼容 PDF 的 Illustrator 文件才能预览",
                    detail(size),
                );
            }
        }
        "png" | "webp" | "jpg" | "jpeg" | "bmp" | "gif" if meta.len() < 96 * 1024 * 1024 => {
            if let Some((image, dims)) = raster(path, MAX_PIXELS) {
                return Preview {
                    content: Content::Image(image),
                    detail: detail(format!("{dims}   ·   {size}")),
                    pages: 1,
                };
            }
        }
        "exe" | "lnk" | "url" | "bat" | "msi" | "com" | "sys" | "dll" | "pdf" | "ai" => {}
        _ => {
            let mut bytes = Vec::new();
            if let Ok(file) = fs::File::open(path)
                && file.take(MAX_TEXT as u64).read_to_end(&mut bytes).is_ok()
                && let Some(text) = decode(&bytes, meta.len() > MAX_TEXT as u64, &ext)
            {
                return Preview {
                    content: Content::Text(text),
                    detail: detail(size),
                    pages: 1,
                };
            }
        }
    }
    let kind = if ext.is_empty() {
        "文件".into()
    } else {
        format!("{} 文件", ext.to_uppercase())
    };
    info(
        "此项目没有可用的内容预览",
        detail(format!("{kind}   ·   {size}")),
    )
}
