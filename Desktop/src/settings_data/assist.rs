//! Keep the accessibility switches owned by Windows. Open only tools
//! installed in System32, never launch via search or a user-supplied path.
use super::*;
use windows::Win32::{
    Foundation::{HLOCAL, LocalFree},
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

const FLASH: &[(SOUNDSENTRY_WINDOWS_EFFECT, &str)] = &[
    (SSWF_NONE, "关闭"),
    (SSWF_TITLE, "标题栏"),
    (SSWF_WINDOW, "活动窗口"),
    (SSWF_DISPLAY, "整个屏幕"),
];

fn sentry() -> R<SOUNDSENTRYW> {
    let mut state = SOUNDSENTRYW {
        cbSize: size_of::<SOUNDSENTRYW>() as _,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETSOUNDSENTRY,
            state.cbSize,
            Some((&raw mut state).cast()),
            Default::default(),
        )
    }
    .map_err(err)?;
    if !state.dwFlags.contains(SSF_AVAILABLE) {
        return Err("此设备没有提供声音提醒选项".into());
    }
    Ok(state)
}

fn selected(state: &SOUNDSENTRYW) -> u32 {
    if state.dwFlags.contains(SSF_SOUNDSENTRYON) {
        state.iWindowsEffect.0
    } else {
        SSWF_NONE.0
    }
}

fn prepare_flash(state: &mut SOUNDSENTRYW, from: u32, to: u32) -> R<()> {
    if from != selected(state) {
        return Err("声音提醒已更改，请刷新后再试".into());
    }
    let selected = FLASH
        .iter()
        .find(|e| e.0.0 == to)
        .ok_or("无效的闪烁设置")?
        .0;
    if selected == SSWF_NONE {
        state.dwFlags.0 &= !SSF_SOUNDSENTRYON.0;
    } else {
        state.dwFlags.0 |= SSF_SOUNDSENTRYON.0;
        state.iWindowsEffect = selected;
    }
    Ok(())
}

pub(super) fn set_flash(from: u32, to: u32) -> R<()> {
    let mut state = sentry()?;
    prepare_flash(&mut state, from, to)?;
    if cfg!(test) {
        return Ok(());
    }
    unsafe {
        SystemParametersInfoW(
            SPI_SETSOUNDSENTRY,
            state.cbSize,
            Some((&raw mut state).cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    }
    .map_err(err)?;
    if selected(&sentry()?) != to {
        return Err("声音提醒未生效，请检查系统策略".into());
    }
    Ok(())
}

struct Contrast(HIGHCONTRASTW);

impl Drop for Contrast {
    fn drop(&mut self) {
        // SPI_GETHIGHCONTRAST may allocate the scheme even when only flags
        // were requested. Keep that exact scheme alive through the write.
        let ptr = self.0.lpszDefaultScheme.0;
        if !ptr.is_null() {
            unsafe {
                let _ = LocalFree(Some(HLOCAL(ptr.cast())));
            }
        }
    }
}

impl Contrast {
    fn read() -> R<Self> {
        let mut state = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as _,
            ..Default::default()
        };
        unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                state.cbSize,
                Some((&raw mut state).cast()),
                Default::default(),
            )
        }
        .map_err(err)?;
        let current = Self(state);
        if !current.0.dwFlags.contains(HCF_AVAILABLE) {
            return Err("高对比度不可用".into());
        }
        Ok(current)
    }
    fn on(&self) -> bool {
        self.0.dwFlags.contains(HCF_HIGHCONTRASTON)
    }
}

pub(super) fn set_contrast(on: bool) -> R<()> {
    let mut state = Contrast::read()?;
    if state.on() == on || cfg!(test) {
        return Ok(());
    }
    state.0.dwFlags.0 &= !(HCF_HIGHCONTRASTON.0 | HCF_OPTION_NOTHEMECHANGE.0);
    if on {
        state.0.dwFlags.0 |= HCF_HIGHCONTRASTON.0;
    }
    unsafe {
        SystemParametersInfoW(
            SPI_SETHIGHCONTRAST,
            state.0.cbSize,
            Some((&raw mut state.0).cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    }
    .map_err(err)?;
    if Contrast::read()?.on() != on {
        return Err("高对比度未生效，请检查系统主题".into());
    }
    Ok(())
}

pub(super) fn read(s: &mut Sheet) {
    for (name, exe, info) in [
        ("放大镜", "Magnify.exe", "Win + 加号放大，Win + Esc 退出"),
        ("屏幕键盘", "osk.exe", "Win + Ctrl + O"),
        ("讲述人", "Narrator.exe", "Win + Ctrl + Enter"),
    ] {
        s.head(match system_tool(exe) {
            Ok(path) => {
                line(name, info).button("打开", Op::External(path.to_string_lossy().into_owned()))
            }
            Err(_) => line(name, "此系统未安装"),
        });
    }
    let contrast = match Contrast::read() {
        Ok(state) => line("高对比度", yn(state.on())).button(
            if state.on() { "关闭…" } else { "开启…" },
            Op::Contrast(!state.on()),
        ),
        Err(_) => line("高对比度", "无法读取状态"),
    };
    s.add(contrast.button(
        "选择主题 ↗",
        Op::External("ms-settings:easeofaccess-highcontrast".into()),
    ));
    if let Ok(state) = sentry() {
        let current = selected(&state);
        let name = FLASH
            .iter()
            .find(|e| e.0.0 == current)
            .map_or("自定义", |e| e.1);
        let mut row = line("播放提示音时闪烁", name);
        for (effect, label) in FLASH {
            row = row.option(
                *label,
                (current != effect.0).then_some(Op::Flash(current, effect.0)),
            );
        }
        s.add(row);
    } else {
        s.add(line("播放提示音时闪烁", "此设备未提供选项"));
    }
    s.add(line("音频输出", "每个应用的音量和静音").button("调整", Op::Pane(Pane::Mixer)));
    s.add(line("键盘辅助功能", "粘滞键、筛选键和切换键").button("调整", Op::Pane(Pane::Typing)));
    s.system(Pane::Assist, "单声道音频与设备特有选项");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn changing_sound_cues_keeps_unrelated_flags_and_rejects_stale_state() {
        let mut state = SOUNDSENTRYW {
            dwFlags: SSF_AVAILABLE | SSF_INDICATOR,
            iWindowsEffect: SSWF_TITLE,
            ..Default::default()
        };
        assert_eq!(selected(&state), 0);
        assert!(prepare_flash(&mut state, 0, SSWF_CUSTOM.0).is_err());
        prepare_flash(&mut state, 0, SSWF_WINDOW.0).unwrap();
        assert_eq!(selected(&state), 2);
        assert!(prepare_flash(&mut state, 0, 1).is_err());
        assert!(state.dwFlags.contains(SSF_INDICATOR));
        prepare_flash(&mut state, 2, 0).unwrap();
        assert_eq!(state.dwFlags, SSF_AVAILABLE | SSF_INDICATOR);
        assert_eq!(state.iWindowsEffect, SSWF_WINDOW);
        assert!(Op::Flash(0, SSWF_DISPLAY.0).form().is_some());
        assert!(Op::Contrast(true).form().is_some());
    }
}
