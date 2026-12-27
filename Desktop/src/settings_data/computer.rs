//! Read device information on demand. Never enumerate clipboard contents just
//! to draw a settings page.
use super::*;
use crate::{preferences, system};
use windows::{
    ApplicationModel::DataTransfer::Clipboard,
    Win32::{Graphics::Gdi::*, UI::WindowsAndMessaging::*},
};

fn pen_and_touch(flags: u32, points: i32) -> String {
    let mut inputs = vec![];
    if flags & NID_INTEGRATED_PEN != 0 {
        inputs.push("内置笔".to_string());
    }
    if flags & NID_EXTERNAL_PEN != 0 {
        inputs.push("外接笔".to_string());
    }
    if flags & NID_INTEGRATED_TOUCH != 0 {
        inputs.push("内置触控".to_string());
    }
    if flags & NID_EXTERNAL_TOUCH != 0 {
        inputs.push("外接触控".to_string());
    }
    if points > 0 {
        inputs.push(format!("最多 {points} 点触控"));
    }
    if inputs.is_empty() {
        return "未检测到笔或触控设备".into();
    }
    if flags & NID_READY == 0 {
        inputs.push("尚未就绪".to_string());
    }
    inputs.join("  ·  ")
}

pub(super) fn hardware(s: &mut Sheet) {
    let name = std::env::var("COMPUTERNAME").unwrap_or_else(|_| "这台电脑".into());
    let cpu = preferences::cpu_name();
    let windows = preferences::version();
    let memory = system::memory();
    let touch = unsafe {
        pen_and_touch(
            GetSystemMetrics(SM_DIGITIZER) as _,
            GetSystemMetrics(SM_MAXIMUMTOUCHES),
        )
    };
    let mut summary = vec![
        format!("设备名称  {name}"),
        windows.clone(),
        cpu.clone(),
        format!("内存  {memory}"),
        touch.clone(),
    ];
    s.head(line("设备名称", name));
    s.head(line("系统版本", windows));
    s.head(line("处理器", cpu));
    s.head(line("物理内存", memory));
    s.head(line("笔和触控", touch));
    // EnumDisplayDevices enumerates display paths. Two monitors driven by
    // the same adapter are not necessarily two different GPUs.
    let mut cards = Vec::<(String, usize)>::new();
    for index in 0..128 {
        let mut adapter = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as _,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut adapter, 0) }.as_bool() {
            break;
        }
        if adapter.StateFlags.contains(DISPLAY_DEVICE_MIRRORING_DRIVER) {
            continue;
        }
        let name = wide(&adapter.DeviceString);
        if name.trim().is_empty() {
            continue;
        }
        let connected = usize::from(
            adapter
                .StateFlags
                .contains(DISPLAY_DEVICE_ATTACHED_TO_DESKTOP),
        );
        if let Some((_, count)) = cards.iter_mut().find(|(n, _)| *n == name) {
            *count += connected;
        } else {
            cards.push((name, connected));
        }
    }
    cards.sort_by_key(|item| std::cmp::Reverse(item.1));
    for (adapter, outputs) in cards {
        summary.push(format!("显示适配器  {adapter}"));
        let title = if outputs == 0 {
            "显卡".into()
        } else {
            format!("显卡  ·  {outputs} 个显示输出")
        };
        s.add(line(title, adapter));
    }
    s.head(
        line("设备规格", "包含上方信息和显卡型号")
            .button("复制", Op::Clipboard(summary.join("\r\n"))),
    );
    s.add(line("显示器与刷新率", "分辨率、方向和缩放").button("查看", Op::Pane(Pane::Refresh)));
    s.add(line("设备管理器", "连接的硬件和驱动程序").button("查看", Op::Pane(Pane::Devices)));
    s.add(
        line("系统属性和环境变量", "用户变量和系统配置")
            .button("查看", Op::Pane(Pane::Environment)),
    );
}

pub(super) fn pasteboard(s: &mut Sheet) {
    s.head(super::options::toggle("Windows 剪贴板历史记录", "clip"));
    s.head(line(
        "跨设备同步",
        Clipboard::IsRoamingEnabled()
            .map(yn)
            .unwrap_or("当前不可用"),
    ));
    s.add(line("当前剪贴板", "清空当前可以粘贴的内容").button("清空…", Op::ClearCurrent));
    s.add(line("Windows 历史记录", "保留 Win + V 中固定的项目").button("清除…", Op::ClearHistory));
    s.add(line("灵动岛剪贴板", "仅清除本次运行中未固定的记录").button("清除…", Op::ClearIsland));
    s.system(Pane::Pasteboard, "跨设备同步和账户设置");
}

pub(super) fn clear_history() -> R<String> {
    if cfg!(test) {
        return Err("测试中不会清空剪贴板".into());
    }
    if Clipboard::ClearHistory().map_err(err)? {
        Ok("已清除 Windows 中未固定的剪贴板记录".into())
    } else {
        Err("Windows 未能清除历史记录，请检查剪贴板是否被占用".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tablet_only_reports_capabilities_present_on_this_machine() {
        assert!(pen_and_touch(0, 0).starts_with("未检测"));
        assert_eq!(pen_and_touch(NID_READY | NID_INTEGRATED_PEN, 0), "内置笔");
        assert_eq!(
            pen_and_touch(NID_READY | NID_EXTERNAL_TOUCH, 10),
            "外接触控  ·  最多 10 点触控"
        );
        assert!(pen_and_touch(NID_EXTERNAL_PEN, 0).contains("尚未就绪"));
    }
    #[test]
    fn clear_requests_are_separate_and_confirmed() {
        let mut titles = std::collections::HashSet::new();
        for op in [Op::ClearIsland, Op::ClearCurrent, Op::ClearHistory] {
            let form = op.form().expect("must confirm");
            assert!(form.fields.is_empty());
            assert!(titles.insert(form.title));
        }
        assert!(clear_history().is_err());
    }
}
