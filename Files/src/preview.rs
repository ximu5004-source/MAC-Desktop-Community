//! One preview request at a time per pane. The caller owns cancellation.
//! Avoid opening online-only, network, removable and linked content by default.
use super::{
    Item, Kind, archives, content,
    jobs::Progress,
    native::{self, Shortcut},
};
use anyhow::{Context, Result, ensure};
use desktop_kit::{
    picture::{self, Kind as Picture},
    shell::parsing_name,
};
use gpui::RenderImage;
use std::{
    fs::{self, File},
    io::{BufReader, Cursor, Read},
    path::Path,
    sync::Arc,
};
use windows::{
    Data::Pdf::{PdfDocument, PdfPageRenderOptions},
    Storage::{
        StorageFile,
        Streams::{DataReader, InMemoryRandomAccessStream},
    },
    Win32::Storage::FileSystem::GetDriveTypeW,
};
#[derive(Default, Clone)]
pub struct Preview {
    pub image: Option<Arc<RenderImage>>,
    pub text: String,
    pub note: String,
    pub details: Vec<(String, String)>,
    pub contents: Vec<(String, bool, u64)>,
    pub page: u32,
    pub pages: u32,
    pub link: Option<Shortcut>,
}
pub fn local(item: &Item) -> bool {
    !item.online_only() && !item.link() && fixed_drive(&item.path)
}
pub fn fixed_drive(path: &Path) -> bool {
    path.is_absolute()
        && path.as_os_str().as_encoded_bytes().get(1) == Some(&b':')
        && path
            .ancestors()
            .last()
            .is_some_and(|root| unsafe { GetDriveTypeW(&parsing_name(root)) } == 3)
}
// Resolve at most one Shell link. Never ask a thumbnail handler to follow
// an arbitrary shortcut, cloud placeholder or junction on our behalf.
fn link_source(target: &Path) -> Option<Item> {
    if !fixed_drive(target)
        || matches!(
            crate::item::suffix(target).as_str(),
            "lnk" | "url" | "appref-ms"
        )
    {
        return None;
    }
    let parents = target.parent()?.ancestors().collect::<Vec<_>>();
    for dir in parents.into_iter().rev().skip(1) {
        let d = Item::from_path(dir).ok()?;
        if d.link() || d.online_only() {
            return None;
        }
    }
    let item = Item::from_path(target).ok()?;
    local(&item).then_some(item)
}
pub fn thumbnail(item: &Item, side: i32) -> Option<Arc<RenderImage>> {
    if !local(item) {
        return None;
    }
    let side = side.clamp(16, 512);
    native::apartment(|| {
        let target;
        let item = if item.extension == "lnk" {
            target = link_source(&native::shortcut(&item.path).ok()?.target)?;
            &target
        } else if matches!(item.extension.as_str(), "url" | "appref-ms") {
            return None;
        } else {
            item
        };
        if matches!(item.extension.as_str(), "svg")
            && item.size <= 4 * 1024 * 1024
            && let Ok(icon) = vector(&item.path, side as u32)
        {
            return Some(icon);
        }
        picture::load(&item.path, side, Picture::Thumbnail).or_else(|| {
            if matches!(item.kind, Kind::Image)
                && item.size <= 40 << 20
                && let Ok((image, _)) = decode_file(&item.path, side as u32)
            {
                return Some(image);
            }
            if item.extension == "pdf" && item.size <= 32 << 20 {
                return pdf(&item.path, 0, side as u32).ok().map(|p| p.0);
            }
            if item.extension == "epub" && item.size <= 32 << 20 {
                return epub(item, side as u32);
            }
            if matches!(item.kind, Kind::App | Kind::Other) {
                return picture::load(&item.path, side.min(256), Picture::Icon);
            }
            None
        })
    })
}
fn pixels(mut buf: image::RgbaImage) -> Arc<RenderImage> {
    for p in buf.pixels_mut() {
        p.0.swap(0, 2)
    }
    Arc::new(RenderImage::new(vec![image::Frame::new(buf)]))
}
fn vector_tree(p: &Path) -> Result<resvg::usvg::Tree> {
    let svg = fs::read(p)?;
    let mut opt = resvg::usvg::Options::default();
    // No external files in previews. Preserve inline data if supported.
    opt.image_href_resolver.resolve_string = Box::new(|_, _| None);
    Ok(resvg::usvg::Tree::from_data(&svg, &opt)?)
}
pub(crate) fn vector_size(p: &Path) -> Option<(u32, u32)> {
    let size = vector_tree(p).ok()?.size().to_int_size();
    Some((size.width(), size.height()))
}
fn vector(p: &Path, side: u32) -> Result<Arc<RenderImage>> {
    let tree = vector_tree(p)?;
    let size = tree.size();
    let scale = side.clamp(16, 2048) as f32 / size.width().max(size.height());
    let w = (size.width() * scale).ceil().clamp(1., 2048.) as u32;
    let h = (size.height() * scale).ceil().clamp(1., 2048.) as u32;
    let mut out = resvg::tiny_skia::Pixmap::new(w, h).context("无法分配图像")?;
    resvg::render(
        &tree,
        resvg::tiny_skia::Transform::from_scale(scale, scale),
        &mut out.as_mut(),
    );
    let data = out.take();
    let mut rgba = image::RgbaImage::from_raw(w, h, data).context("像素数量无效")?;
    for p in rgba.pixels_mut() {
        if p[3] != 0 && p[3] != 255 {
            for i in 0..3 {
                p[i] = ((p[i] as u32 * 255) / p[3] as u32).min(255) as u8
            }
        }
    }
    Ok(pixels(rgba))
}
fn decode(
    reader: impl std::io::BufRead + std::io::Seek,
    side: u32,
) -> Result<(Arc<RenderImage>, (u32, u32))> {
    use image::ImageDecoder;
    let mut decoder = image::ImageReader::new(reader)
        .with_guessed_format()?
        .into_decoder()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(30000);
    limits.max_image_height = Some(30000);
    limits.max_alloc = Some(192 * 1024 * 1024);
    decoder.set_limits(limits)?;
    ensure!(
        decoder.total_bytes() <= 192 * 1024 * 1024,
        "图像太大，已限制预览"
    );
    let orientation = decoder.orientation().ok();
    let mut image = image::DynamicImage::from_decoder(decoder)?;
    if let Some(orient) = orientation {
        image.apply_orientation(orient)
    }
    let (w, h) = (image.width(), image.height());
    let image = if w.max(h) > side {
        image.thumbnail(side, side)
    } else {
        image
    };
    Ok((pixels(image.into_rgba8()), (w, h)))
}
fn decode_file(p: &Path, side: u32) -> Result<(Arc<RenderImage>, (u32, u32))> {
    decode(BufReader::new(File::open(p)?), side)
}
fn embedded_jpeg(p: &Path, side: u32) -> Option<Arc<RenderImage>> {
    let mut data = Vec::new();
    File::open(p)
        .ok()?
        .take(32 << 20)
        .read_to_end(&mut data)
        .ok()?;
    let mut starts = Vec::new();
    let mut candidates = Vec::new();
    for (i, pair) in data.windows(2).enumerate() {
        if pair == [255, 216] && data.get(i + 2) == Some(&255) {
            starts.push(i);
            if starts.len() > 512 {
                break;
            }
        }
        if pair == [255, 217]
            && let Some(start) = starts.pop()
            && i > start + 4096
        {
            candidates.push((i + 2 - start, start))
        }
    }
    candidates.sort_unstable();
    for (size, start) in candidates.into_iter().rev().take(4) {
        if let Ok((im, _)) = decode(Cursor::new(&data[start..start + size]), side) {
            return Some(im);
        }
    }
    None
}
fn pdf(p: &Path, page: u32, side: u32) -> Result<(Arc<RenderImage>, u32)> {
    let file = StorageFile::GetFileFromPathAsync(&parsing_name(p))?.join()?;
    let doc = PdfDocument::LoadFromFileAsync(&file)?.join()?;
    let count = doc.PageCount()?;
    ensure!(page < count, "页码超出范围");
    let current = doc.GetPage(page)?;
    let size = current.Size()?;
    let scale = side as f32 / size.Width.max(size.Height).max(1.);
    let opts = PdfPageRenderOptions::new()?;
    opts.SetDestinationWidth((size.Width * scale).max(1.) as u32)?;
    opts.SetDestinationHeight((size.Height * scale).max(1.) as u32)?;
    let stream = InMemoryRandomAccessStream::new()?;
    current
        .RenderWithOptionsToStreamAsync(&stream, &opts)?
        .join()?;
    let length = stream.Size()?;
    ensure!(length <= 32 * 1024 * 1024, "页面过大");
    let reader = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
    let len = reader.LoadAsync(length as u32)?.join()?;
    let mut data = vec![0; len as usize];
    reader.ReadBytes(&mut data)?;
    current.Close()?;
    Ok((decode(Cursor::new(&data), side)?.0, count))
}
fn epub(item: &Item, side: u32) -> Option<Arc<RenderImage>> {
    let mut file = zip::ZipArchive::new(File::open(&item.path).ok()?).ok()?;
    let mut images = file
        .file_names()
        .filter(|v| {
            matches!(
                crate::item::suffix(Path::new(v)).as_str(),
                "jpg" | "png" | "jpeg" | "webp"
            )
        })
        .map(String::from)
        .take(1024)
        .collect::<Vec<_>>();
    images.sort_by_key(|s| !s.to_ascii_lowercase().contains("cover"));
    let mut bytes = Vec::new();
    file.by_name(images.first()?)
        .ok()?
        .take(12 << 20)
        .read_to_end(&mut bytes)
        .ok()?;
    decode(Cursor::new(bytes), side).ok().map(|v| v.0)
}
fn dimensions(label: &str, dim: (u32, u32)) -> (String, String) {
    (label.into(), format!("{} × {}", dim.0, dim.1))
}
pub fn duration(seconds: u64) -> String {
    if seconds >= 3600 {
        format!(
            "{}:{:02}:{:02}",
            seconds / 3600,
            seconds % 3600 / 60,
            seconds % 60
        )
    } else {
        format!("{}:{:02}", seconds / 60, seconds % 60)
    }
}
impl Preview {
    pub fn archived(input: &Path, member: &str, page: u32, side: u32, progress: &Progress) -> Self {
        let read = || -> Result<Self> {
            let parent = Item::from_path(input)?;
            ensure!(local(&parent), "此位置不自动读取预览");
            let tmp = tempfile::tempdir()?;
            let path = archives::for_preview(input, member, tmp.path(), progress)?;
            let item = Item::from_path(path)?;
            ensure!(
                matches!(item.kind, Kind::Code | Kind::Image | Kind::Document),
                "请解压后打开此文件"
            );
            Ok(Self::of(&item, page, side, progress))
        };
        read().unwrap_or_else(|e| Self {
            note: e.to_string(),
            ..Default::default()
        })
    }
    pub fn of(item: &Item, page: u32, side: u32, progress: &Progress) -> Self {
        let mut data = Self::default();
        if !local(item) {
            data.note = "此位置不自动读取预览".into();
            return data;
        }
        if let Err(e) = native::apartment(|| data.load(item, page, side.clamp(64, 2048), progress))
        {
            data.note = if item.kind == Kind::Image {
                "此图像格式需要相应的系统解码器".into()
            } else {
                format!("{e}")
            }
        }
        data
    }
    fn load(&mut self, item: &Item, page: u32, side: u32, progress: &Progress) -> Result<()> {
        use windows::Win32::Storage::EnhancedStorage::*;
        progress.check()?;
        let ext = item.extension.as_str();
        let p = item.path.as_path();
        if item.is_folder() {
            for entry in fs::read_dir(p)?.take(80) {
                progress.check()?;
                if let Ok(v) = entry.and_then(Item::from_entry)
                    && !v.hidden()
                {
                    self.contents.push((v.name.clone(), v.is_folder(), v.size))
                }
            }
            self.contents
                .sort_by(|a, b| b.1.cmp(&a.1).then_with(|| crate::item::natural(&a.0, &b.0)));
            if self.contents.is_empty() {
                self.note = "文件夹为空".into()
            }
            return Ok(());
        }
        if item.kind == Kind::Archive && archives::supported(p) {
            let entries = archives::inspect(p, progress)?;
            self.details
                .push(("包含".into(), format!("{} 项", entries.len())));
            self.contents = entries
                .into_iter()
                .take(300)
                .map(|m| (m.path, m.folder, m.bytes))
                .collect();
            return Ok(());
        }
        if ext == "lnk" {
            let target = native::shortcut(p)?;
            self.details
                .push(("目标".into(), target.target.display().to_string()));
            if !target.arguments.is_empty() {
                self.details.push(("参数".into(), target.arguments.clone()))
            }
            if !target.working.as_os_str().is_empty() {
                self.details
                    .push(("起始位置".into(), target.working.display().to_string()))
            }
            self.link = Some(target);
        }
        if ext == "pdf" && item.size < 256 << 20 {
            match pdf(p, page, side) {
                Ok((image, count)) => {
                    self.image = Some(image);
                    self.page = page;
                    self.pages = count;
                    self.details.push(("页数".into(), count.to_string()));
                    return Ok(());
                }
                Err(_) if page == 0 => (),
                Err(e) => return Err(e),
            }
        }
        if ext == "epub" && item.size <= 64 << 20 {
            self.image = epub(item, side);
            return Ok(());
        }
        if ext == "svg" && item.size <= 4 << 20 {
            self.image = Some(vector(p, side)?);
            return Ok(());
        }
        if ext == "gz" && !archives::supported(p) {
            let mut data = vec![];
            flate2::read::GzDecoder::new(File::open(p)?)
                .take(48 << 10)
                .read_to_end(&mut data)?;
            self.text = content::decode(&data)?;
            return Ok(());
        }
        if matches!(item.kind, Kind::Image | Kind::Audio | Kind::Video) {
            let (mut dims, length) = native::dimensions_duration(p);
            if item.kind == Kind::Image
                && item.size <= 80 << 20
                && let Ok((image, actual)) = decode_file(p, side)
            {
                self.image = Some(image);
                dims = Some(actual);
            }
            if self.image.is_none()
                && matches!(
                    ext,
                    "arw"
                        | "nef"
                        | "cr2"
                        | "cr3"
                        | "dng"
                        | "raf"
                        | "orf"
                        | "rw2"
                        | "pef"
                        | "srw"
                        | "raw"
                )
            {
                self.image = embedded_jpeg(p, side);
            }
            if let Some(dim) = dims {
                self.details.push(dimensions("尺寸", dim))
            }
            if let Some(seconds) = length {
                self.details.push(("时长".into(), duration(seconds)))
            }
            if item.kind == Kind::Image {
                use windows::Win32::{
                    System::Com::CoTaskMemFree,
                    UI::Shell::{IShellItem2, SHCreateItemFromParsingName},
                };
                unsafe {
                    if let Ok(info) =
                        SHCreateItemFromParsingName::<_, _, IShellItem2>(&parsing_name(p), None)
                    {
                        if let Ok(text) = info.GetString(&PKEY_Photo_CameraModel) {
                            let s = text.to_string().unwrap_or_default();
                            CoTaskMemFree(Some(text.0.cast()));
                            if !s.is_empty() {
                                self.details.push(("相机".into(), s))
                            }
                        }
                        if let Ok(n) = info.GetUInt32(&PKEY_Photo_ISOSpeed)
                            && n > 0
                        {
                            self.details.push(("感光度".into(), format!("ISO {n}")))
                        }
                    }
                }
            }
        }
        if matches!(item.kind, Kind::Code | Kind::Document | Kind::Other) {
            match content::extract(item, 128 * 1024) {
                Ok(text) => {
                    self.text = text;
                    return Ok(());
                }
                Err(e) if item.kind != Kind::Other => return Err(e),
                _ => (),
            }
        }
        progress.check()?;
        if self.image.is_none() {
            self.image = picture::load(p, side.min(1500) as i32, Picture::Thumbnail)
                .or_else(|| picture::load(p, 128, Picture::Icon));
        }
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shortcut_thumbnail_is_local_and_never_recurses() {
        let temp = tempfile::tempdir().unwrap();
        let pic = temp.path().join("源.svg");
        fs::write(&pic,r#"<svg xmlns="http://www.w3.org/2000/svg" width="16" height="16"><rect width="16" height="16" fill="blue"/></svg>"#).unwrap();
        let l = temp.path().join("别名.lnk");
        native::apartment(|| native::make_shortcut(&pic, &l)).unwrap();
        let i = Item::from_path(&l).unwrap();
        assert!(thumbnail(&i, 64).is_some());
        assert!(link_source(&l).is_none());
        assert!(link_source(Path::new(r"\\server\share\img.png")).is_none());
        assert!(link_source(Path::new(r"relative\img.png")).is_none());
        fs::remove_file(pic).unwrap();
        assert!(thumbnail(&i, 64).is_none());
    }
    #[test]
    fn preview_color_orientation_and_selection() {
        let tmp = tempfile::tempdir().unwrap();
        let file = tmp.path().join("示例.png");
        image::RgbaImage::from_pixel(160, 120, image::Rgba([255, 0, 0, 255]))
            .save(&file)
            .unwrap();
        let data = Preview::of(&Item::from_path(file).unwrap(), 0, 96, &Progress::default());
        assert!(data.image.is_some());
        assert_eq!(data.details[0].1, "160 × 120");
        let svg = tmp.path().join("图标.svg");
        fs::write(&svg,r#"<svg xmlns="http://www.w3.org/2000/svg" width="24" height="20"><path d="M1 1h22v18H1z" fill="blue"/></svg>"#).unwrap();
        assert!(
            Preview::of(&Item::from_path(svg).unwrap(), 0, 96, &Progress::default())
                .image
                .is_some()
        );
    }
}
