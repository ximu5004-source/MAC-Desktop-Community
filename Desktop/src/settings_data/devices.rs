use super::*;
use crate::{inventory, preferences, system};
use std::env;
use windows::Win32::{
    Foundation::{ERROR_NO_MORE_ITEMS, LPARAM, WPARAM},
    Globalization::*,
    Graphics::Printing::*,
    System::Time::*,
    UI::WindowsAndMessaging::*,
};

const CONTROLS: &[(Pane, &str)] = &[
    (Pane::Hardware, "设备规格与显卡信息"),
    (Pane::Pasteboard, "历史记录与清除选项"),
    (Pane::Assist, "辅助工具与声音提醒"),
    (Pane::Explorer, "文件和文件夹的显示选项"),
    (Pane::Volumes, "磁盘格式与卷标"),
    (Pane::AudioDevices, "扬声器和麦克风"),
    (Pane::Mixer, "应用音量"),
    (Pane::Plans, "电源按钮与笔记本合盖"),
    (Pane::Pointer, "鼠标指针和数字小键盘"),
    (Pane::Typing, "文本光标与键盘辅助功能"),
    (Pane::Touchpad, "轻点、滚动和缩放"),
    (Pane::Effects, "窗口贴靠、动画与通知时长"),
    (Pane::Devices, "硬件和驱动程序"),
    (Pane::Printers, "打印和扫描"),
    (Pane::Programs, "管理桌面应用"),
    (Pane::Defaults, "文件与协议"),
    (Pane::Adapters, "网络连接"),
    (Pane::Firewall, "网络保护"),
    (Pane::Account, "用户和登录"),
    (Pane::Time, "时钟与时区"),
    (Pane::Region, "日期和时间格式"),
    (Pane::Fonts, "已安装字体"),
    (Pane::Access, "键盘、鼠标和视觉效果"),
    (Pane::Color, "显示器配置"),
    (Pane::Environment, "计算机信息和用户变量"),
    (Pane::Processes, "进程和内存"),
];

pub fn read(p: Pane, s: &mut Sheet) -> R<()> {
    use Pane::*;
    match p {
        Devices => {
            let rows = inventory::devices()?;
            s.note = format!("已连接的设备  ·  {} 项", rows.len());
            s.head(line("打印机和扫描仪", "").button("查看", Op::Pane(Printers)));
            s.system(p, "更新驱动程序、启用或禁用设备");
            for device in rows {
                let mut item = line(
                    device.name,
                    if device.detail.is_empty() {
                        device.status
                    } else {
                        format!("{}   ·   {}", device.status, device.detail)
                    },
                );
                if !device.instance.is_empty() {
                    item = item.button("复制实例 ID", Op::Clipboard(device.instance))
                }
                s.add(item)
            }
            s.empty = "没有检测到设备";
        }
        Printers => {
            s.system(p, "扫描设备和其他打印选项");
            super::printing::add_printers(s)?;
            if let Ok(rows) = inventory::devices() {
                for device in rows {
                    if device
                        .detail
                        .split(" / ")
                        .next()
                        .is_some_and(|v| v.eq_ignore_ascii_case("Image"))
                    {
                        s.add(line(
                            device.name,
                            format!("扫描仪或图像设备  ·  {}", device.status),
                        ));
                    }
                }
            }
            s.empty = "未找到打印机或扫描设备";
        }
        Time => clock(s)?,
        Region => region(s),
        Languages => {
            s.head(options::toggle(
                "每个应用窗口使用不同的输入法",
                "per_window_input",
            ));
            s.head(options::toggle("在可用时使用桌面语言栏", "language_bar"));
            s.head(line("区域格式", "日期、货币和度量单位").button("调整", Op::Pane(Region)));
            for source in crate::input::installed() {
                let mut state = source.language;
                if source.selected {
                    state.push_str(" · 正在使用");
                }
                if source.default == Some(source.key) {
                    state.push_str(" · 语言默认");
                }
                let mut row = line(&source.name, state);
                if !source.selected {
                    row = row.button("切换", Op::InputSource(source.key));
                }
                if let Some(old) = source.default
                    && old != source.key
                {
                    row = row.button(
                        "设为默认…",
                        Op::LanguageDefault(old, source.key, source.name),
                    );
                }
                s.add(row);
            }
            s.empty = "没有可切换的输入法";
            s.system(p, "安装语言包、键盘和第三方输入法");
        }
        Fonts => {
            s.system(p, "安装、卸载字体和管理可选字体");
            for (name, path) in inventory::fonts() {
                let mut file = std::path::PathBuf::from(&path);
                if file.is_relative() && file.components().count() == 1 {
                    file = std::path::PathBuf::from(env::var_os("SystemRoot").unwrap_or_default())
                        .join("Fonts")
                        .join(&path);
                }
                let mut row = line(&name, &path).button("预览", Op::FontSample(name));
                if file.is_absolute()
                    && file.extension().is_some_and(|e| {
                        ["ttf", "otf", "ttc"]
                            .iter()
                            .any(|x| e.eq_ignore_ascii_case(x))
                    })
                    && file.is_file()
                {
                    row = row.button(
                        "字体文件 ↗",
                        Op::External(file.to_string_lossy().into_owned()),
                    );
                }
                s.add(row);
            }
            s.empty = "没有找到已安装的字体";
        }
        Access => {
            for &(label, id) in ACCESSIBILITY {
                s.head(match preferences::access(id, None) {
                    Ok(on) => line(label, yn(on)).button(action(on), Op::Access(id, !on)),
                    Err(_) => line(label, "系统未提供状态"),
                });
            }
            s.add(line("鼠标与键盘", "指针、双击与滚轮").button("调整", Op::Page(Page::Input)));
            for target in [Pointer, Typing, Effects, Assist] {
                s.add(line(target.title(), target.summary()).button("调整", Op::Pane(target)));
            }
            s.add(line("显示缩放", "更改显示内容大小").button("调整", Op::Pane(Scale)));
        }
        Environment => environment(s)?,
        Processes => {
            let mut rows = inventory::processes()?;
            rows.sort_by_key(|r| std::cmp::Reverse(r.bytes));
            let tasks = shell::tasks();
            s.note = format!(
                "{} 个进程  ·  按内存工作集排序，条形长度以占用最多的进程为准",
                rows.len()
            );
            s.head(line("内存", system::memory()));
            let native = shell::windows_tasks();
            if native {
                s.head(
                    line("Windows 任务管理器", "查看性能图表、服务和进程")
                        .button("打开任务管理器", Op::External(p.route().into())),
                );
            } else {
                use shell::ActivityView::*;
                s.head(
                    line("Argus", "选择要查看的内容")
                        .button("进程", Op::Activity(Tasks))
                        .button("性能", Op::Activity(Performance))
                        .button("服务", Op::Activity(Services))
                        .button("历史", Op::Activity(History)),
                );
                s.system(p, "性能图表、服务和进程的高级管理");
            }
            let peak = rows.first().map_or(0, |r| r.bytes);
            for inventory::ProcessInfo {
                name,
                pid,
                bytes,
                created,
            } in rows
            {
                let memory = if bytes == 0 {
                    "不可用".to_owned()
                } else {
                    format!("{:.1} MiB", bytes as f64 / 1048576.)
                };
                let mut row = line(name, format!("PID {pid}   ·   {memory}"));
                if peak > 0 && bytes > 0 {
                    row = row.marked(Indicator::Fraction(bytes as f32 / peak as f32));
                }
                if created != 0 {
                    // FILETIME is a count of 100ns ticks since 1601.
                    let unix = (created / 10_000_000) as i64 - 11_644_473_600;
                    if let Some(start) = chrono::DateTime::from_timestamp(unix, 0) {
                        row.value.push_str(&format!(
                            "   ·   启动于 {}",
                            start.with_timezone(&chrono::Local).format("%m/%d %H:%M")
                        ));
                    }
                }
                if let Some(t) = tasks.iter().find(|t| t.pid == pid) {
                    row.value.push_str(&format!("   ·   {}", t.title));
                    row = row.button(
                        "关闭窗口",
                        Op::CloseWindow(t.handle, t.pid, t.title.clone()),
                    );
                }
                s.add(row);
            }
        }
        Control => {
            s.note = "按名称查找设置，或选择一个项目进行管理。".into();
            for &(dest, description) in CONTROLS {
                s.add(line(dest.title(), description).button("打开", Op::Pane(dest)))
            }
            for (label, page) in [
                ("声音", Page::Sound),
                ("电源选项", Page::Power),
                ("鼠标和键盘", Page::Input),
                ("存储空间", Page::Storage),
                ("所有设置", Page::Index),
            ] {
                s.add(line(label, "").button("打开", Op::Page(page)));
            }
            s.add(
                line("其他控制面板项目", "第三方设备工具和经典管理项")
                    .button("控制面板 ↗", Op::External(p.route().into())),
            );
        }
        _ => return Err("设置页面不可用".into()),
    }
    Ok(())
}

pub fn printer(name: &str) -> R<()> {
    if name.is_empty() || !inventory::printers()?.iter().any(|(n, _)| n == name) {
        return Err("未找到这台打印机".into());
    }
    unsafe { SetDefaultPrinterW(&HSTRING::from(name)) }
        .ok()
        .map_err(err)
}

fn zones() -> R<Vec<DYNAMIC_TIME_ZONE_INFORMATION>> {
    let mut result = vec![];
    for i in 0..1024 {
        let mut zone = Default::default();
        let code = unsafe { EnumDynamicTimeZoneInformation(i, &mut zone) };
        if code == ERROR_NO_MORE_ITEMS.0 {
            break;
        }
        if code != 0 {
            return Err(std::io::Error::from_raw_os_error(code as i32).to_string());
        }
        result.push(zone);
    }
    result.sort_by_key(|z| std::cmp::Reverse(z.Bias));
    Ok(result)
}
fn clock(s: &mut Sheet) -> R<()> {
    let mut current = DYNAMIC_TIME_ZONE_INFORMATION::default();
    if unsafe { GetDynamicTimeZoneInformation(&mut current) } == u32::MAX {
        return Err("无法读取时区".into());
    }
    let key = wide(&current.TimeZoneKeyName);
    s.head(line("本地时间", local_time()).button("更改格式", Op::Pane(Pane::Region)));
    s.head(line("当前时区", wide(&current.StandardName)));
    s.system(Pane::Time, "手动校时和 Internet 时间同步");
    for zone in zones()? {
        let name = wide(&zone.TimeZoneKeyName);
        if name.is_empty() {
            continue;
        }
        let mins = zone.Bias.unsigned_abs();
        let label = format!(
            "UTC{}{:02}:{:02}   {}",
            if zone.Bias > 0 { "−" } else { "+" },
            mins / 60,
            mins % 60,
            wide(&zone.StandardName)
        );
        s.add(if name == key {
            line(label, "正在使用")
        } else {
            line(label, &name).button("选择", Op::TimeZone(name))
        });
    }
    Ok(())
}
pub fn time_zone(name: &str) -> R<()> {
    use std::os::windows::process::CommandExt;
    if name.is_empty() || !zones()?.iter().any(|z| wide(&z.TimeZoneKeyName) == name) {
        return Err("时区不可用".into());
    }
    let status = std::process::Command::new(system_tool("tzutil.exe")?)
        .creation_flags(0x08000000)
        .args(["/s", name])
        .status()
        .map_err(err)?;
    let mut current = DYNAMIC_TIME_ZONE_INFORMATION::default();
    if !status.success()
        || unsafe { GetDynamicTimeZoneInformation(&mut current) } == u32::MAX
        || wide(&current.TimeZoneKeyName) != name
    {
        return Err("Windows 未应用该时区，请检查此账户的更改时区权限".into());
    }
    Ok(())
}

const FORMATS: &[(u32, &str, &[&str])] = &[
    (
        LOCALE_IFIRSTDAYOFWEEK,
        "一周的第一天",
        &["0", "1", "2", "3", "4", "5", "6"],
    ),
    (
        LOCALE_SSHORTDATE,
        "短日期",
        &["yyyy-MM-dd", "yyyy/M/d", "M/d/yyyy", "dd/MM/yyyy"],
    ),
    (
        LOCALE_STIMEFORMAT,
        "时间",
        &["HH:mm:ss", "H:mm:ss", "tt h:mm:ss", "h:mm:ss tt"],
    ),
    (
        LOCALE_SLONGDATE,
        "长日期",
        &[
            "yyyy'年'M'月'd'日'",
            "yyyy'年'M'月'd'日' dddd",
            "dddd, MMMM d, yyyy",
            "d MMMM yyyy",
        ],
    ),
    (
        LOCALE_SSHORTTIME,
        "短时间",
        &["HH:mm", "H:mm", "tt h:mm", "h:mm tt"],
    ),
    (LOCALE_IMEASURE, "度量单位", &["0", "1"]),
    (
        LOCALE_IDIGITS,
        "数字小数位数",
        &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
    ),
    (
        LOCALE_SCURRENCY,
        "货币符号",
        &["¥", "￥", "$", "€", "£", "₩", "HK$", "NT$", "₹"],
    ),
    (
        LOCALE_ICURRDIGITS,
        "货币小数位数",
        &["0", "1", "2", "3", "4", "5", "6", "7", "8", "9"],
    ),
];
pub(super) fn format_label(key: u32, value: &str) -> String {
    let mut buf = [0u16; 128];
    let pattern = HSTRING::from(value);
    let result = match key {
        LOCALE_IMEASURE => {
            return match value {
                "0" => "公制".into(),
                "1" => "美制".into(),
                _ => value.to_owned(),
            };
        }
        LOCALE_IFIRSTDAYOFWEEK => {
            return value
                .parse::<usize>()
                .ok()
                .and_then(|i| {
                    [
                        "星期一",
                        "星期二",
                        "星期三",
                        "星期四",
                        "星期五",
                        "星期六",
                        "星期日",
                    ]
                    .get(i)
                })
                .copied()
                .unwrap_or(value)
                .to_owned();
        }
        LOCALE_IDIGITS | LOCALE_ICURRDIGITS => return format!("{value} 位"),
        LOCALE_STIMEFORMAT | LOCALE_SSHORTTIME => unsafe {
            GetTimeFormatEx(
                PCWSTR::null(),
                Default::default(),
                None,
                &pattern,
                Some(&mut buf),
            )
        },
        LOCALE_SLONGDATE | LOCALE_SSHORTDATE => unsafe {
            GetDateFormatEx(
                PCWSTR::null(),
                Default::default(),
                None,
                &pattern,
                Some(&mut buf),
                PCWSTR::null(),
            )
        },
        _ => 0,
    };
    if result > 0 { wide(&buf) } else { value.into() }
}
fn locale_value(id: u32) -> String {
    let mut buf = [0u16; 256];
    if unsafe { GetLocaleInfoEx(PCWSTR::null(), id, Some(&mut buf)) } != 0 {
        wide(&buf)
    } else {
        "未提供".into()
    }
}
fn region(s: &mut Sheet) {
    s.head(line("区域格式", locale_value(LOCALE_SLOCALIZEDDISPLAYNAME)));
    s.head(line("格式所属国家或地区", locale_value(LOCALE_SCOUNTRY)));
    for &(id, name, choices) in FORMATS {
        let current = locale_value(id);
        let mut item = line(name, format_label(id, &current));
        if current != "未提供" {
            for &value in choices {
                item = item.option(
                    format_label(id, value),
                    (value != current).then(|| Op::Locale(id, current.clone(), value.into())),
                );
            }
        }
        s.add(item);
    }
    s.add(
        line("系统区域和其他格式", "")
            .button("区域设置 ↗", Op::External(Pane::Region.route().into())),
    );
}
fn broadcast(topic: &str) {
    let text = HSTRING::from(topic);
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(text.as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            350,
            None,
        );
    }
}
pub fn locale(key: u32, expected: &str, value: &str) -> R<()> {
    if !FORMATS
        .iter()
        .any(|(flag, _, list)| key == *flag && list.contains(&value))
    {
        return Err("格式不可用".into());
    }
    if locale_value(key) != expected {
        return Err("当前区域格式已更改，请先刷新".into());
    }
    if cfg!(test) {
        return Ok(());
    }
    unsafe { SetLocaleInfoW(0x0400, key, &HSTRING::from(value)) }.map_err(err)?;
    broadcast("intl");
    if locale_value(key) != value {
        return Err("系统实际使用的格式不同，请刷新查看".into());
    }
    Ok(())
}
const ACCESSIBILITY: &[(&str, &str)] = &[
    ("窗口内的动画效果", "motion"),
    ("按 Ctrl 时显示指针位置", "sonar"),
    ("键入时隐藏指针", "vanish"),
    ("始终显示菜单访问键下划线", "cues"),
    ("粘滞键", "sticky"),
    ("筛选键", "filter"),
    ("切换键提示音", "toggle"),
    ("使用数字小键盘控制指针", "mousekeys"),
];
pub fn access(id: &str, on: bool) -> R<()> {
    // preferences::access accepts only its explicit set of identifiers.
    if preferences::access(id, None).map_err(err)? == on {
        return Err("设置已在其他窗口更改，请刷新后再试".into());
    }
    preferences::access(id, Some(on)).map_err(err)?;
    if preferences::access(id, None).map_err(err)? != on {
        return Err("Windows 未应用该选项".into());
    }
    Ok(())
}
fn private_name(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    [
        "token",
        "password",
        "passwd",
        "pwd",
        "passphrase",
        "secret",
        "credential",
        "key",
        "auth",
        "cookie",
        "connection_string",
    ]
    .iter()
    .any(|x| name.contains(x))
}
fn environment(s: &mut Sheet) -> R<()> {
    s.head(line(
        env::var("COMPUTERNAME").unwrap_or_default(),
        preferences::version(),
    ));
    s.head(line("处理器", preferences::cpu_name()));
    s.head(line("内存", system::memory()));
    s.head(
        line("用户环境变量", "变量值只在编辑时显示")
            .button("新建", Op::Variable(String::new(), String::new())),
    );
    s.system(Pane::Environment, "计算机名、性能和系统环境变量");
    let key = match cu().open_subkey("Environment") {
        Ok(key) => Some(key),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    for entry in key.iter().flat_map(|k| k.enum_values()) {
        let (name, raw) = entry.map_err(err)?;
        if private_name(&name) || !matches!(raw.vtype, REG_SZ | REG_EXPAND_SZ) {
            s.add(line(name, "受保护或特殊类型"));
            continue;
        }
        let v = <String as winreg::types::FromRegValue>::from_reg_value(&raw).map_err(err)?;
        s.add(
            line(
                &name,
                if raw.vtype == REG_EXPAND_SZ {
                    "用户变量  ·  可展开字符串"
                } else {
                    "用户变量  ·  字符串"
                },
            )
            .button("编辑", Op::Variable(name, v)),
        );
    }
    match lm().open_subkey(r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment") {
        Ok(system) => {
            for item in system.enum_values() {
                let (name, _) = item.map_err(err)?;
                s.add(line(name, "系统变量  ·  只读"));
            }
        }
        Err(e) => s.note = format!("无法读取系统变量 · {e}"),
    }
    s.empty = "没有环境变量";
    Ok(())
}
pub fn variable(key: &str, old: &str, [a, b]: [String; 2]) -> R<()> {
    let (name, value) = if key.is_empty() {
        (a.trim(), b)
    } else {
        (key, a.clone())
    };
    if name.is_empty()
        || name.contains(['=', '\0', '\n', '\r'])
        || private_name(name)
        || value.contains('\0')
        || value.is_empty()
        || value.encode_utf16().count() > 32766
    {
        return Err("请提供有效的变量名和非空值，凭据类变量请使用系统工具管理".into());
    }
    let vars = cu().create_subkey("Environment").map_err(err)?.0;
    let ty = match vars.get_raw_value(name) {
        Ok(_) if key.is_empty() => return Err("同名变量已存在，请选择编辑".into()),
        Ok(raw)
            if matches!(raw.vtype, REG_SZ | REG_EXPAND_SZ)
                && vars.get_value::<String, _>(name).is_ok_and(|v| v == old) =>
        {
            raw.vtype
        }
        Err(e) if key.is_empty() && e.kind() == std::io::ErrorKind::NotFound => {
            if value.contains('%') {
                REG_EXPAND_SZ
            } else {
                REG_SZ
            }
        }
        _ => return Err("变量已变化，请刷新后重新选择".into()),
    };
    let bytes = value
        .encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect();
    vars.set_raw_value(name, &winreg::RegValue { vtype: ty, bytes })
        .map_err(err)?;
    broadcast("Environment");
    Ok(())
}

#[test]
fn protected_variable_names_are_recognized() {
    assert!(
        private_name("MYSQL_PWD")
            && private_name("ACCESS_TOKEN")
            && private_name("Api_Key")
            && private_name("DbPassword")
    );
    assert!(!private_name("Path") && !private_name("JAVA_HOME"));
}
