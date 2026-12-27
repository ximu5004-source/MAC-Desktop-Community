//! Store only a small, upright, metadata-free copy in this desktop's profile.
use super::{Picture, decode_photo, from_rgba, png, windows_avatar};
use std::{
    fs,
    io::{Cursor, Write},
    path::{Path, PathBuf},
};

const SIDE: u32 = 192;

fn path() -> PathBuf {
    crate::config().with_file_name("account-picture.png")
}

fn fallback() -> Picture {
    windows_avatar().unwrap_or_else(|| {
        png(include_bytes!(
            "../../../MAC-UI/src/static/icons/mac-ui/128x128.png"
        ))
        .unwrap()
    })
}

pub(crate) fn current() -> Picture {
    let avatar = path();
    if let Ok(meta) = fs::metadata(&avatar)
        && meta.len() < 256 * 1024
        && let Some(image) = decode_photo(&avatar)
        && image.width() == SIDE
        && image.height() == SIDE
    {
        return from_rgba(image.into_rgba8());
    }
    fallback()
}
fn thumbnail(source: &Path) -> Result<image::RgbaImage, String> {
    let image = decode_photo(source).ok_or("无法读取此图片，请选择其他图片")?;
    let side = image.width().min(image.height());
    let thumbnail = image
        .crop_imm(
            (image.width() - side) / 2,
            (image.height() - side) / 2,
            side,
            side,
        )
        .resize_exact(SIDE, SIDE, image::imageops::FilterType::Lanczos3)
        .into_rgba8();
    if thumbnail.pixels().all(|p| p[3] == 0) {
        return Err("图片完全透明，请选择其他图片".into());
    }
    Ok(thumbnail)
}
fn persist(avatar: &Path, image: &image::RgbaImage) -> std::io::Result<()> {
    let mut bytes = Cursor::new(Vec::new());
    image
        .write_to(&mut bytes, image::ImageFormat::Png)
        .map_err(std::io::Error::other)?;
    if let Some(parent) = avatar.parent() {
        fs::create_dir_all(parent)?;
    }
    let tmp = avatar.with_extension(format!(
        "{}-{}.tmp",
        std::process::id(),
        chrono::Utc::now().timestamp_micros()
    ));
    let mut file = fs::File::create_new(&tmp)?;
    let result = file
        .write_all(bytes.get_ref())
        .and_then(|_| file.sync_all());
    drop(file);
    result
        .and_then(|_| fs::rename(&tmp, avatar))
        .inspect_err(|_| {
            let _ = fs::remove_file(&tmp);
        })
}
pub(crate) fn update(source: Option<PathBuf>) -> Result<Picture, String> {
    let file = path();
    if let Some(source) = source {
        let pixels = thumbnail(&source)?;
        persist(&file, &pixels).map_err(|e| format!("未能保存头像 · {e}"))?;
        Ok(from_rgba(pixels))
    } else {
        match fs::remove_file(file) {
            Ok(()) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("未能还原头像 · {e}")),
        }
        Ok(fallback())
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn crop_square_replaces_copy_and_leaves_the_original_intact() {
        let dir = std::env::temp_dir().join(format!(
            "mac-portrait-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        ));
        fs::create_dir(&dir).unwrap();
        let original = dir.join("宽图.png");
        let copy = dir.join("account-picture.png");
        let pixels = image::RgbaImage::from_fn(480, 80, |x, _| {
            image::Rgba(if (200..280).contains(&x) {
                [20, 110, 190, 255]
            } else {
                [255, 0, 0, 255]
            })
        });
        pixels.save(&original).unwrap();
        let bytes = fs::read(&original).unwrap();
        let avatar = thumbnail(&original).unwrap();
        assert_eq!(avatar.dimensions(), (SIDE, SIDE));
        assert!(avatar.pixels().all(|p| p[0] == 20 && p[2] == 190));
        persist(&copy, &avatar).unwrap();
        persist(&copy, &avatar).unwrap();
        assert_eq!(decode_photo(&copy).unwrap().into_rgba8(), avatar);
        assert_eq!(bytes, fs::read(&original).unwrap());
        fs::remove_file(copy).unwrap();
        fs::remove_file(original).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
