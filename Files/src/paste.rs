//! A paste is bound to the directory and bytes selected at the time of
//! Ctrl+V. Calling code must ask for a filename before scheduling a write.
use crate::{
    jobs::{self, Progress},
    names,
};
use anyhow::{Context, Result, bail, ensure};
use gpui::{ClipboardEntry, ClipboardItem, ImageFormat};
use std::{
    fs::File,
    io::{Cursor, Write},
    path::{Path, PathBuf},
    sync::Arc,
};
use zeroize::Zeroizing;
const LIMIT: usize = 128 << 20;
#[derive(Clone)]
pub struct Paste {
    data: Arc<Zeroizing<Vec<u8>>>,
    suffix: &'static str,
    bitmap: bool,
}
impl std::fmt::Debug for Paste {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Paste")
            .field("extension", &self.suffix)
            .field("length", &self.size())
            .finish()
    }
}
impl Paste {
    pub fn read(item: &ClipboardItem) -> Result<Self> {
        ensure!(
            !item
                .entries()
                .iter()
                .any(|e| matches!(e, ClipboardEntry::ExternalPaths(_))),
            "请重新复制文件"
        );
        let (bytes, suffix, bitmap) = if let Some(image) = item.entries().iter().find_map(|e| {
            if let ClipboardEntry::Image(img) = e {
                Some(img)
            } else {
                None
            }
        }) {
            ensure!(image.bytes.len() <= LIMIT, "剪贴板图像超过 128 MB");
            use ImageFormat::*;
            let ext = match image.format {
                Png | Bmp => "png",
                Jpeg => "jpg",
                Webp => "webp",
                Gif => "gif",
                Svg => "svg",
                Tiff => "tif",
                Ico => "ico",
                Pnm => "pnm",
            };
            (image.bytes.clone(), ext, image.format == Bmp)
        } else {
            let text = item.text().context("剪贴板中没有文件、图像或文本")?;
            ensure!(text.len() <= LIMIT, "剪贴板文字超过 128 MB");
            (text.into_bytes(), "txt", false)
        };
        ensure!(!bytes.is_empty(), "剪贴板为空");
        Ok(Self {
            data: Arc::new(Zeroizing::new(bytes)),
            suffix,
            bitmap,
        })
    }
    pub fn size(&self) -> u64 {
        self.data.len() as u64
    }
    pub fn kind(&self) -> &'static str {
        if self.suffix == "txt" {
            "文本"
        } else {
            "图像"
        }
    }
    pub fn default_name(&self) -> String {
        format!(
            "粘贴的{} {}.{}",
            self.kind(),
            chrono::Local::now().format("%Y%m%d-%H%M%S"),
            self.suffix
        )
    }
    pub fn destination(&self, dir: &Path, leaf: &str) -> Result<PathBuf> {
        names::validate(leaf)?;
        let mut target = dir.join(leaf);
        if target.extension().is_none() {
            target.set_extension(self.suffix);
        }
        ensure!(
            target
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(self.suffix)),
            "请使用 .{} 扩展名",
            self.suffix
        );
        names::validate(
            target
                .file_name()
                .and_then(|v| v.to_str())
                .context("名称无效")?,
        )?;
        Ok(target)
    }
    pub(crate) fn store(&self, to: &Path, p: &Progress) -> Result<()> {
        ensure!(
            to.extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case(self.suffix)),
            "目标类型不匹配"
        );
        p.plan(1, self.size());
        p.current(to);
        let temp = jobs::staging(to)?;
        let source = temp.path().join("content");
        let mut output = File::create_new(&source)?;
        if self.bitmap {
            let mut reader = image::ImageReader::with_format(
                Cursor::new(self.data.as_slice()),
                image::ImageFormat::Bmp,
            );
            let mut bounds = image::Limits::default();
            bounds.max_image_width = Some(16_384);
            bounds.max_image_height = Some(16_384);
            bounds.max_alloc = Some(256 << 20);
            reader.limits(bounds);
            let image = reader.decode().context("无法读取剪贴板位图")?;
            p.check()?;
            image.write_to(&mut output, image::ImageFormat::Png)?;
            p.advance(self.size());
        } else {
            if !matches!(self.suffix, "txt" | "svg")
                && image::guess_format(self.data.as_slice()).is_err()
            {
                bail!("剪贴板图像格式无效")
            }
            for chunk in self.data.chunks(1 << 20) {
                p.check()?;
                output.write_all(chunk)?;
                p.advance(chunk.len() as u64)
            }
        }
        output.sync_all()?;
        drop(output);
        if self.suffix == "svg" {
            crate::origin::attach(&source, crate::origin::INTERNET)?
        }
        p.check()?;
        jobs::rename_only(&source, to)?;
        p.finish_one();
        Ok(())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use jobs::Job;
    #[test]
    fn text_is_explicit_immutable_and_does_not_clobber() {
        let t = tempfile::tempdir().unwrap();
        let dir = t.path();
        let clip = Paste::read(&ClipboardItem::new_string("Hello!\r\n第一行".to_owned())).unwrap();
        assert!(!format!("{clip:?}").contains("Hello"));
        for leaf in ["..", "x.exe", "CON.txt", "notes.txt:stream", "a/b"] {
            assert!(clip.destination(dir, leaf).is_err())
        }
        let to = clip.destination(dir, "笔记").unwrap();
        assert_eq!(to, dir.join("笔记.txt"));
        let job = Job::Paste(to.clone(), clip);
        let p = Progress::default();
        p.cancel();
        assert!(job.clone().run(&p).error.is_some());
        assert!(!to.exists());
        let report = job.clone().run(&Progress::default());
        assert!(report.action().is_some());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "Hello!\r\n第一行");
        std::fs::write(&to, "Second").unwrap();
        assert!(job.run(&Progress::default()).error.is_some());
        assert_eq!(std::fs::read_to_string(&to).unwrap(), "Second");
    }
    #[test]
    fn special_clipboard_bitmap_becomes_png() {
        let t = tempfile::tempdir().unwrap();
        let pixels = image::RgbImage::from_pixel(33, 17, image::Rgb([19, 167, 20]));
        let mut bmp = Cursor::new(vec![]);
        pixels.write_to(&mut bmp, image::ImageFormat::Bmp).unwrap();
        let image = gpui::Image {
            format: ImageFormat::Bmp,
            bytes: bmp.into_inner(),
            id: 1,
        };
        let paste = Paste::read(&ClipboardItem::new_image(&image)).unwrap();
        let destination = paste.destination(t.path(), "图像").unwrap();
        let report = Job::Paste(destination.clone(), paste).run(&Progress::default());
        assert_eq!(report.error, None);
        assert_eq!(image::open(destination).unwrap().into_rgb8(), pixels)
    }
}
