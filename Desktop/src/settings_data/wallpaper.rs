//! Explicit system wallpaper controls. This never writes to the MAC Desktop
//! image library or restarts / hides an active live wallpaper provider.
use super::*;
use std::path::Path;
use windows::{
    Win32::UI::Shell::{
        DESKTOP_WALLPAPER_POSITION as Position, DSS_SLIDESHOW, DWPOS_CENTER, DWPOS_FILL, DWPOS_FIT,
        DWPOS_SPAN, DWPOS_STRETCH, DWPOS_TILE, DesktopWallpaper, IDesktopWallpaper,
    },
    core::PWSTR,
};

const MODES: [(Position, &str); 6] = [
    (DWPOS_FILL, "填充"),
    (DWPOS_FIT, "适应"),
    (DWPOS_STRETCH, "拉伸"),
    (DWPOS_TILE, "平铺"),
    (DWPOS_CENTER, "居中"),
    (DWPOS_SPAN, "跨屏"),
];

fn host() -> R<IDesktopWallpaper> {
    unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }.map_err(err)
}
fn string(p: PWSTR) -> R<String> {
    if p.is_null() {
        return Ok(String::new());
    }
    let text = unsafe { p.to_string() };
    unsafe { CoTaskMemFree(Some(p.0.cast())) };
    text.map_err(err)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    id: String,
    label: String,
    path: String,
    slideshow: bool,
    position: Position,
}

fn connected(wall: &IDesktopWallpaper, position: Position) -> R<Vec<Target>> {
    let count = unsafe { wall.GetMonitorDevicePathCount() }.map_err(err)?;
    let slideshow = unsafe { wall.GetStatus() }.is_ok_and(|s| s.0 & DSS_SLIDESHOW.0 != 0);
    let mut targets = Vec::new();
    for i in 0..count.min(128) {
        let id = string(unsafe { wall.GetMonitorDevicePathAt(i) }.map_err(err)?)?;
        if id.is_empty() {
            continue;
        }
        let key = HSTRING::from(&id);
        // The API may include disconnected monitors that still have an assignment.
        let Ok(r) = (unsafe { wall.GetMonitorRECT(&key) }) else {
            continue;
        };
        if r.right <= r.left || r.bottom <= r.top {
            continue;
        }
        let label = if r.left == 0 && r.top == 0 {
            "主显示器".into()
        } else {
            format!("显示器  ·  坐标 {}, {}", r.left, r.top)
        };
        let path = string(unsafe { wall.GetWallpaper(&key) }.map_err(err)?)?;
        targets.push(Target {
            id,
            label,
            path,
            slideshow,
            position,
        });
    }
    targets.sort_by_key(|t| t.label != "主显示器");
    Ok(targets)
}

/// Resolve the shell's actual crop on each display, off the render thread.
/// Other layouts and slideshows use the live compositor exclusively.
pub(crate) fn static_backgrounds() -> R<Vec<([i32; 4], String)>> {
    com(|| {
        let wall = host()?;
        let position = unsafe { wall.GetPosition() }.map_err(err)?;
        if position != DWPOS_FILL {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for target in connected(&wall, position)? {
            if target.slideshow || target.path.is_empty() {
                continue;
            }
            let key = HSTRING::from(&target.id);
            if let Ok(r) = unsafe { wall.GetMonitorRECT(&key) } {
                out.push((
                    [r.left, r.top, r.right - r.left, r.bottom - r.top],
                    target.path,
                ));
            }
        }
        Ok(out)
    })
}

pub fn read(s: &mut Sheet) -> R<()> {
    let wall = host()?;
    let position = unsafe { wall.GetPosition() }.map_err(err)?;
    let mut fit = line("图片显示方式", "适用于所有显示器的 Windows 图片背景");
    for (mode, name) in MODES {
        fit = fit.option(
            name,
            (mode != position).then_some(Op::PaperFit(position, mode)),
        );
    }
    s.head(fit);
    s.note = "只影响 Windows 墙纸。若 MAC Desktop 正使用自定义墙纸，选“跟随系统”后可见。动态墙纸软件可能覆盖系统图片。".into();
    for target in connected(&wall, position)? {
        let filename = Path::new(&target.path)
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "未使用图片".into());
        let desc = if target.slideshow {
            format!("幻灯片  ·  {filename}")
        } else {
            filename
        };
        let row = line(&target.label, desc);
        // Spanned pictures use one virtual canvas. Avoid accidentally
        // overwriting a different screen's image.
        s.add(if position == DWPOS_SPAN {
            row
        } else {
            row.button("选取图片…", Op::ChoosePaper(Box::new(target)))
        });
    }
    if position == DWPOS_SPAN {
        s.note
            .push_str("跨屏模式共用一张画布。选择其他显示方式后可以单独设置图片。");
    }
    s.empty = "没有连接可设置墙纸的显示器";
    Ok(())
}

pub fn fit_form(value: Position) -> Option<Form> {
    let label = MODES.iter().find(|x| x.0 == value)?.1;
    Some(Form {
        title: format!("使用“{label}”显示 Windows 墙纸？"),
        note: "将改变所有显示器的系统图片布局。MAC Desktop 的自定义墙纸不受影响。".into(),
        fields: Vec::new(),
        submit: "更改布局",
    })
}
pub fn set_fit(expected: Position, value: Position) -> R<()> {
    let wall = host()?;
    if unsafe { wall.GetPosition() }.map_err(err)? != expected
        || !MODES.iter().any(|x| x.0 == value)
    {
        return Err("墙纸显示方式已变化，请刷新".into());
    }
    unsafe { wall.SetPosition(value) }.map_err(err)?;
    if unsafe { wall.GetPosition() }.map_err(err)? != value {
        return Err("Windows 未应用此布局，请检查系统策略".into());
    }
    Ok(())
}

fn image_path(path: &Path) -> bool {
    path.is_absolute()
        && path.extension().and_then(|s| s.to_str()).is_some_and(|s| {
            ["png", "jpeg", "jpg", "bmp"]
                .iter()
                .any(|e| s.eq_ignore_ascii_case(e))
        })
}
impl Target {
    pub fn form(&self, name: &str) -> Form {
        let file = Path::new(name)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let mut note = format!("将“{file}”设为{}的 Windows 图片背景。", self.label);
        if self.slideshow {
            note.push_str("更换单张图片可能停止系统墙纸轮换。");
        }
        Form {
            title: "更改 Windows 墙纸？".into(),
            note,
            submit: "设为墙纸",
            fields: vec![],
        }
    }
    pub fn apply(&self, image: &str) -> R<String> {
        let file = Path::new(image);
        if !image_path(file) || !file.is_file() {
            return Err("请选择可用的 PNG、JPEG 或 BMP 图片".into());
        }
        let wall = host()?;
        let position = unsafe { wall.GetPosition() }.map_err(err)?;
        if position == DWPOS_SPAN || !connected(&wall, position)?.contains(self) {
            return Err("显示器或系统墙纸已变化，请刷新后再试".into());
        }
        let key = HSTRING::from(&self.id);
        unsafe { wall.SetWallpaper(&key, &HSTRING::from(image)) }.map_err(err)?;
        let applied = string(unsafe { wall.GetWallpaper(&key) }.map_err(err)?)?;
        if applied.is_empty() {
            return Err("Windows 未确认墙纸变更，请刷新后核对".into());
        }
        Ok("已提交 Windows 墙纸，请在跟随系统时查看".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn fit_labels_and_confirmations_cover_the_six_system_layouts() {
        let mut seen = std::collections::HashSet::new();
        for (position, label) in MODES {
            assert!(seen.insert(position.0));
            let form = Op::PaperFit(DWPOS_FILL, position).form().unwrap();
            assert!(form.title.contains(label));
        }
        assert_eq!(seen.len(), 6);
        assert!(!image_path(Path::new("image.png")));
        assert!(image_path(Path::new(r"C:\Images\多屏.JPEG")));
        assert!(!image_path(Path::new(r"C:\Images\多屏.jpg.exe")));
    }

    #[test]
    fn monitor_or_wallpaper_changes_invalidate_a_pending_selection() {
        let a = Target {
            id: "device-a".into(),
            label: "主显示器".into(),
            path: "a".into(),
            slideshow: true,
            position: DWPOS_FIT,
        };
        let op = Op::SetPaper(Box::new(a.clone()), "new.jpg".into());
        assert!(op.form().unwrap().note.contains("轮换"));
        for other in [
            Target {
                id: "device-b".into(),
                ..a.clone()
            },
            Target {
                path: "b".into(),
                ..a.clone()
            },
            Target {
                position: DWPOS_SPAN,
                ..a.clone()
            },
        ] {
            assert!(![other].contains(&a));
        }
    }
}
