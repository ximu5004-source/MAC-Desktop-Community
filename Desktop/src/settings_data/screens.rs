use super::*;
use display::Source;
use std::{
    io::Read,
    path::{Path, PathBuf},
};
use windows::{
    Win32::{Devices::Display::*, Graphics::Gdi::*, UI::ColorSystem::*},
    core::{PWSTR, w},
};

const GPU: &str = r"Software\Microsoft\DirectX\UserGpuPreferences";
fn preference(value: &str) -> u8 {
    value
        .split(';')
        .find_map(|part| part.trim().strip_prefix("GpuPreference=")?.parse().ok())
        .unwrap_or_default()
}
fn replace_preference(value: &str, mode: u8) -> String {
    let mut other = value
        .split(';')
        .filter(|x| !x.trim().is_empty() && !x.trim().starts_with("GpuPreference="))
        .collect::<Vec<_>>()
        .join(";");
    if !other.is_empty() {
        other.push(';');
    }
    other.push_str(&format!("GpuPreference={mode};"));
    other
}
pub fn gpu(path: &str, mode: u8) -> R<()> {
    let exe = Path::new(path);
    if mode > 2
        || !exe.is_absolute()
        || !exe
            .extension()
            .is_some_and(|s| s.eq_ignore_ascii_case("exe"))
    {
        return Err("请选择应用程序的可执行文件".into());
    }
    let key = cu().create_subkey(GPU).map_err(err)?.0;
    let old = key.get_value::<String, _>(path).unwrap_or_default();
    key.set_value(path, &replace_preference(&old, mode))
        .map_err(err)
}

const SCALES: [u32; 12] = [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 450, 500];
#[repr(C)]
#[derive(Default)]
struct Range {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    min: i32,
    current: i32,
    max: i32,
}
#[repr(C)]
#[derive(Default)]
struct Request {
    header: DISPLAYCONFIG_DEVICE_INFO_HEADER,
    value: i32,
}
fn header<T>(src: Source, kind: i32) -> DISPLAYCONFIG_DEVICE_INFO_HEADER {
    DISPLAYCONFIG_DEVICE_INFO_HEADER {
        r#type: DISPLAYCONFIG_DEVICE_INFO_TYPE(kind),
        size: size_of::<T>() as _,
        adapterId: src.adapter,
        id: src.id,
    }
}
// These per-source requests are version-dependent. Reject custom or unknown step tables.
fn scale_range(src: Source) -> Option<Range> {
    let mut query = Range {
        header: header::<Range>(src, -3),
        ..Default::default()
    };
    let ok = unsafe { DisplayConfigGetDeviceInfo(&mut query.header) } == 0;
    (ok && (-11..=0).contains(&query.min)
        && (0..=11).contains(&query.max)
        && query.max - query.min < SCALES.len() as i32
        && (query.min..=query.max).contains(&query.current))
    .then_some(query)
}
fn check(src: Source) -> R<()> {
    if display::sources()?
        .iter()
        .any(|(s, _)| s.adapter == src.adapter && s.id == src.id && s.device == src.device)
    {
        Ok(())
    } else {
        Err("显示器连接已更改，请刷新".into())
    }
}
pub fn set_scale(src: Source, value: i32) -> R<()> {
    check(src)?;
    let r = scale_range(src).ok_or("此显示器不支持标准缩放")?;
    if !(r.min..=r.max).contains(&value) {
        return Err("缩放比例不可用".into());
    }
    let request = Request {
        header: header::<Request>(src, -4),
        value,
    };
    let code = unsafe { DisplayConfigSetDeviceInfo(&request.header) };
    if code != 0 {
        return Err(format!("显示器拒绝了所选比例（{code}）"));
    }
    if scale_range(src).is_none_or(|now| now.current != value) {
        return Err("系统未确认所选缩放比例，请刷新".into());
    }
    Ok(())
}
fn color_dir() -> R<PathBuf> {
    let mut bytes = 0;
    unsafe {
        let _ = GetColorDirectoryW(PCWSTR::null(), None, &mut bytes);
    }
    if !(2..=65536).contains(&bytes) {
        return Err("找不到系统色彩配置目录".into());
    }
    let mut path = vec![0u16; bytes as usize];
    unsafe { GetColorDirectoryW(PCWSTR::null(), Some(PWSTR(path.as_mut_ptr())), &mut bytes) }
        .ok()
        .map_err(err)?;
    Ok(PathBuf::from(wide(&path)))
}
fn monitor_profile(path: &Path) -> bool {
    let mut bytes = [0u8; 40];
    path.extension()
        .is_some_and(|e| e.eq_ignore_ascii_case("icm") || e.eq_ignore_ascii_case("icc"))
        && std::fs::File::open(path)
            .and_then(|mut f| f.read_exact(&mut bytes))
            .is_ok()
        && &bytes[12..16] == b"mntr"
        && &bytes[16..20] == b"RGB "
        && &bytes[36..40] == b"acsp"
}
fn current_profile(src: Source) -> Option<String> {
    let mut buf = [0u16; 2048];
    let mut len = buf.len() as u32;
    unsafe {
        let dc = CreateDCW(
            w!("DISPLAY"),
            PCWSTR(src.device.as_ptr()),
            PCWSTR::null(),
            None,
        );
        if dc.is_invalid() {
            return None;
        }
        let ok = GetICMProfileW(dc, &mut len, Some(PWSTR(buf.as_mut_ptr()))).as_bool();
        let _ = DeleteDC(dc);
        if !ok {
            return None;
        }
    }
    Some(
        Path::new(&wide(&buf))
            .file_name()?
            .to_string_lossy()
            .into_owned(),
    )
}
pub fn profile(src: Source, name: &str) -> R<()> {
    check(src)?;
    if Path::new(name).file_name().is_none_or(|n| n != name)
        || !monitor_profile(&color_dir()?.join(name))
    {
        return Err("色彩配置文件已更改".into());
    }
    let profile = HSTRING::from(name);
    let scope = WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER;
    unsafe {
        ColorProfileSetDisplayDefaultAssociation(
            scope,
            &profile,
            CPT_ICC,
            CPST_STANDARD_DISPLAY_COLOR_MODE,
            src.adapter,
            src.id,
        )
        .or_else(|_| {
            ColorProfileAddDisplayAssociation(scope, &profile, src.adapter, src.id, true, false)
        })
        .map_err(err)
    }
}
pub fn read(p: Pane, device: Option<[u16; 32]>, s: &mut Sheet) -> R<()> {
    if p == Pane::Graphics {
        s.note = "为桌面应用选择图形处理器。实际使用的显卡由驱动和应用共同决定。".into();
        s.head(line("桌面应用", "选择 .exe 文件").button("添加应用", Op::SelectExe));
        if let Ok(k) = cu().open_subkey(GPU) {
            for (path, _) in k.enum_values().flatten() {
                let file = Path::new(&path);
                if !file.is_absolute()
                    || !file
                        .extension()
                        .is_some_and(|v| v.eq_ignore_ascii_case("exe"))
                {
                    continue;
                }
                let value = k.get_value::<String, _>(&path).unwrap_or_default();
                let mode = match preference(&value) {
                    1 => "节能",
                    2 => "高性能",
                    _ => "让 Windows 决定",
                };
                s.add(
                    line(format!("{}  ·  {mode}", shell::label(&path)), &path)
                        .button("更改", Op::Gpu(path, 0)),
                );
            }
        }
        s.empty = "尚未设置应用图形首选项";
        return Ok(());
    }
    let sources = display::sources()?;
    let device = device.or_else(|| display::Mode::current().map(|m| m.device));
    let mut selected = None;
    for (src, name) in sources {
        if let Some(mode) = display::Mode::active(src.device) {
            let active = Some(src.device) == device;
            let item = line(
                if active {
                    format!("{name}   ·   当前选择")
                } else {
                    name
                },
                mode.label(),
            );
            s.head(if active {
                selected = Some(src);
                item
            } else {
                item.button("选择", Op::Monitor(mode))
            })
        }
    }
    let src = selected.ok_or("显示器连接已变化，请重新选择显示器")?;
    match p {
        Pane::Scale => {
            if let Some(r) = scale_range(src) {
                for step in r.min..=r.max {
                    let value = SCALES[(step - r.min) as usize];
                    let name = if step == 0 {
                        format!("{value}%   ·   推荐")
                    } else {
                        format!("{value}%")
                    };
                    s.add(if step == r.current {
                        line(name, "正在使用").marked(Indicator::Active)
                    } else {
                        line(name, "").button("使用", Op::Scale(src, step, value))
                    });
                }
                s.note =
                    "选择分辨率和方向后点击应用，15 秒内未确认将恢复。缩放比例可单独选择。".into();
            } else {
                s.system(
                    p,
                    "系统使用自定义缩放或显示驱动未提供标准比例，缩放需在 Windows 中更改。",
                )
            }
        }
        Pane::Refresh => {
            let m = display::Mode::active(src.device).ok_or("无法读取显示模式")?;
            let mut dev = DISPLAY_DEVICEW {
                cb: size_of::<DISPLAY_DEVICEW>() as _,
                ..Default::default()
            };
            for i in 0..64 {
                if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut dev, 0) }.as_bool() {
                    break;
                }
                if dev.DeviceName == src.device {
                    s.add(line("显示适配器", wide(&dev.DeviceString)));
                    break;
                }
            }
            s.add(line("当前显示模式", m.label()));
            s.add(line(
                "方向",
                ["横向", "纵向", "横向翻转", "纵向翻转"][m.orientation.min(3) as usize],
            ));
            s.add(line("缩放与方向", "").button("调整", Op::Pane(Pane::Scale)));
            s.add(line("色彩管理", "").button("查看", Op::Pane(Pane::Color)));
        }
        Pane::Color => {
            let current = current_profile(src);
            s.head(line(
                "当前 ICC 配置",
                current.as_deref().unwrap_or("由显示驱动管理"),
            ));
            s.note =
                "显示已安装的 RGB 显示器配置。选择与显示器匹配的配置，HDR 校准使用单独的配置。"
                    .into();
            for entry in std::fs::read_dir(color_dir()?).map_err(err)?.flatten() {
                if monitor_profile(&entry.path()) {
                    let name = entry.file_name().to_string_lossy().into_owned();
                    s.add(
                        if current
                            .as_ref()
                            .is_some_and(|x| x.eq_ignore_ascii_case(&name))
                        {
                            line(name, "正在使用")
                        } else {
                            line(&name, "ICC 显示器配置").button("设为默认", Op::Profile(src, name))
                        },
                    );
                }
            }
            s.empty = "没有找到可用的显示器色彩配置";
        }
        _ => {}
    }
    Ok(())
}
#[test]
fn gpu_choice_keeps_other_app_settings() {
    assert_eq!(
        replace_preference("AutoHDREnable=1;GpuPreference=1;", 2),
        "AutoHDREnable=1;GpuPreference=2;"
    );
}
