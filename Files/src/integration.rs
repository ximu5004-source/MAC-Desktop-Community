//! Static shell verbs for real directories and drive roots. No resident
//! keyboard hooks, DLL injection or modification of Explorer's own verbs.
use super::*;
use anyhow::{Context as _, Result, ensure};
use desktop_kit::components::Button;
use std::io::{self, ErrorKind};
use windows::Win32::UI::Shell::{SHCNE_ASSOCCHANGED, SHCNF_IDLIST, SHChangeNotify};
use winreg::{RegKey, enums::HKEY_CURRENT_USER, transaction::Transaction};

const VERB: &str = "MACDesktop.Files";
const OWNER: &str = "DesktopFilesPath";
const OLD: &str = "PreviousAction";
const HAD: &str = "WasSet";
const BASE: &str = r"Software\Classes";
const KINDS: [&str; 2] = ["Directory", "Drive"];
#[derive(Clone, Copy, PartialEq, Eq, Default, Debug)]
pub(super) enum Mode {
    #[default]
    Off,
    Entry,
    Default,
}
impl Mode {
    fn label(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Entry => "仅显示在右键菜单",
            Self::Default => "默认打开",
        }
    }
}
#[derive(Default)]
pub(super) struct Options {
    busy: bool,
    state: Option<[Mode; 2]>,
    message: String,
}
fn absent<T>(r: io::Result<T>) -> Result<Option<T>> {
    match r {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn command(exe: &str) -> String {
    // A literal trailing backslash would escape the closing quote in a
    // Windows command line when the input is the root of a drive.
    format!(r#""{exe}" --folder "%1\.""#)
}
fn binding(key: &RegKey, exe: &str) -> Result<Mode> {
    let Some(entry) = absent(key.open_subkey(VERB))? else {
        return Ok(Mode::Off);
    };
    let path: String = entry.get_value(OWNER).context("同名菜单已被占用")?;
    ensure!(
        path.eq_ignore_ascii_case(exe),
        "该入口由另一份文件管理器注册，请从原位置关闭"
    );
    let target: String = entry.open_subkey("command")?.get_value("")?;
    ensure!(target == command(&path), "打开命令已被外部更改，请检查菜单");
    let used =
        absent(key.get_value::<String, _>(""))?.is_some_and(|s| s.eq_ignore_ascii_case(VERB));
    Ok(if used { Mode::Default } else { Mode::Entry })
}
fn read(exe: &str) -> Result<[Mode; 2]> {
    let user = RegKey::predef(HKEY_CURRENT_USER);
    let mut v = [Mode::Off; 2];
    for (i, kind) in KINDS.iter().enumerate() {
        if let Some(key) = absent(user.open_subkey(format!(r"{BASE}\{kind}\shell")))? {
            v[i] = binding(&key, exe)?
        }
    }
    Ok(v)
}
fn patch(root: &RegKey, base: &str, t: &Transaction, exe: &str, mode: Mode) -> Result<()> {
    configure(root, base, t, exe, mode, false)
}

fn configure(
    root: &RegKey,
    base: &str,
    t: &Transaction,
    exe: &str,
    mode: Mode,
    uninstall: bool,
) -> Result<()> {
    for kind in KINDS {
        let path = format!(r"{base}\{kind}\shell");
        if mode == Mode::Off && absent(root.open_subkey_transacted(&path, t))?.is_none() {
            continue;
        }
        let (parent, _) = root.create_subkey_transacted(&path, t)?;
        // The menu may be owned by a portable copy, even when the
        // other class still points to this installation.
        if uninstall {
            let Some(entry) = absent(parent.open_subkey_transacted(VERB, t))? else {
                continue;
            };
            let Some(owner) = absent(entry.get_value::<String, _>(OWNER))? else {
                continue;
            };
            if !owner.eq_ignore_ascii_case(exe) {
                continue;
            }
        }
        let current = binding(&parent, exe)?;
        if current == mode {
            continue;
        }
        let (entry, _) = parent.create_subkey_transacted(VERB, t)?;
        if current == Mode::Off {
            entry.set_value("", &"使用 MAC Desktop 文件管理器打开")?;
            entry.set_value(OWNER, &exe)?;
            entry.set_value("Icon", &format!("\"{exe}\",0"))?;
            let (cmd, _) = entry.create_subkey_transacted("command", t)?;
            cmd.set_value("", &command(exe))?
        }
        if mode == Mode::Default {
            if let Some(previous) = absent(parent.get_raw_value(""))? {
                entry.set_raw_value(OLD, &previous)?;
                entry.set_value(HAD, &1u32)?
            } else {
                entry.set_value(HAD, &0u32)?
            }
            parent.set_value("", &VERB)?
        } else if current == Mode::Default {
            let had: u32 = entry.get_value(HAD).context("找不到原有设置，已停止修改")?;
            match had {
                1 => parent.set_raw_value("", &entry.get_raw_value(OLD)?)?,
                0 => parent.delete_value("")?,
                _ => anyhow::bail!("原打开方式记录不完整"),
            }
        }
        if mode == Mode::Off {
            for value in entry.enum_values() {
                let (name, _) = value?;
                ensure!(
                    ["", OWNER, "Icon", OLD, HAD].contains(&name.as_str()),
                    "检测到外部菜单属性，已保留"
                );
            }
            let command_key = entry.open_subkey_transacted("command", t)?;
            ensure!(
                command_key.enum_values().count() == 1,
                "检测到外部菜单命令，已保留"
            );
            drop(command_key);
            entry.delete_subkey_transacted("command", t)?;
            drop(entry);
            parent.delete_subkey_transacted(VERB, t)?;
        }
    }
    Ok(())
}
fn update(mode: Option<Mode>) -> Result<[Mode; 2]> {
    let exe = std::env::current_exe()?;
    let exe = exe.to_str().context("本机程序路径不能用于菜单")?;
    if let Some(mode) = mode {
        let transaction = Transaction::new().context("无法开始 Windows 设置事务")?;
        patch(
            &RegKey::predef(HKEY_CURRENT_USER),
            BASE,
            &transaction,
            exe,
            mode,
        )?;
        transaction.commit().context("未提交菜单更改")?;
        unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    }
    read(exe)
}
pub(super) fn uninstall() -> Result<()> {
    let path = std::env::current_exe()?;
    let exe = path.to_str().context("无法辨认菜单位置")?;
    let t = Transaction::new()?;
    configure(
        &RegKey::predef(HKEY_CURRENT_USER),
        BASE,
        &t,
        exe,
        Mode::Off,
        true,
    )?;
    t.commit()?;
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
    Ok(())
}
impl Browser {
    pub(super) fn integration_action(&mut self, mode: Option<Mode>, cx: &mut Cx) {
        if self.integration.busy {
            return;
        }
        self.integration.busy = true;
        self.integration.message.clear();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let result = cx.background_spawn(async move { update(mode) }).await;
            let _ = weak.update(cx, |s, cx| {
                s.integration.busy = false;
                match result {
                    Ok(state) => s.integration.state = Some(state),
                    Err(e) => {
                        s.integration.state = None;
                        s.integration.message = format!("{e:#}")
                    }
                }
                cx.notify();
            });
        })
        .detach()
    }
    pub(super) fn integration_panel(&self, cx: &mut Cx) -> Div {
        let state = &self.integration;
        let title = if state.busy {
            "正在检查…".to_owned()
        } else if let Some([first, drives]) = state.state {
            if first == drives {
                first.label().to_owned()
            } else {
                format!("文件夹 · {}，磁盘 · {}", first.label(), drives.label())
            }
        } else {
            state.message.clone()
        };
        let mut rows = Vec::new();
        rows.push(
            row().h(px(42.)).child(label(title.clone()).flex_1()).child(
                Button::new("shell-refresh", "刷新")
                    .on_click(cx.listener(|s, _, _, cx| s.integration_action(None, cx))),
            ),
        );
        for (i, mode) in [Mode::Off, Mode::Entry, Mode::Default]
            .into_iter()
            .enumerate()
        {
            let selected = state.state == Some([mode; 2]);
            let desc = match mode {
                Mode::Off => "移除本副本添加的入口，恢复原默认操作",
                Mode::Entry => "保留原来的打开方式，右键时增加选项",
                Mode::Default => "用此应用打开调用默认操作的文件夹与磁盘",
            };
            rows.push(
                row()
                    .h(px(64.))
                    .gap(px(8.))
                    .child(
                        column()
                            .min_w_0()
                            .flex_1()
                            .gap(px(3.))
                            .child(label(mode.label()))
                            .child(quiet(desc)),
                    )
                    .when(selected, |d| d.child(mark(Icon::Check, 18., t::signal())))
                    .when(!selected && !state.busy && state.state.is_some(), |d| {
                        d.child(Button::new(("choose-shell", i), "选用").on_click(
                            cx.listener(move |s, _, _, cx| s.integration_action(Some(mode), cx)),
                        ))
                    }),
            );
        }
        column()
            .gap(px(10.))
            .child(self.group(
                "本机自动化",
                vec![self.switch(
                    "允许其他应用通过窗口消息读取选区和切换目录",
                    self.prefs.window_api,
                    |p, v| p.window_api = v,
                    cx,
                )],
            ))
            .child(quiet(
                "用于启动器和文件对话框。可读取标签、路径和选中项，不允许修改文件。",
            ))
            .child(self.group("Windows 文件夹菜单", rows))
            .child(quiet("仅应用于当前用户。移动便携版之前，请先关闭此选项。"))
            .child(quiet(
                "Win+E、虚拟文件夹和直接调用资源管理器的应用仍由 Windows 处理。",
            ))
            .when(!state.message.is_empty(), |d| {
                d.child(div().text_color(t::danger()).child(title))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn paths_with_drive_roots_and_spaces() {
        let s = Start::arguments(vec!["--folder".into(), r"C:\Program Files\.".into()]);
        assert!(matches!(s.place,Some(Place::Folder(p)) if p==Path::new(r"C:\Program Files")));
        let s = Start::arguments(vec!["--folder".into(), r"C:\\.".into()]);
        assert!(matches!(s.place,Some(Place::Folder(p)) if p==Path::new(r"C:\")));
        assert_eq!(
            command(r"C:\Test A\a.exe"),
            r#""C:\Test A\a.exe" --folder "%1\.""#
        );
    }
    #[::core::prelude::v1::test]
    #[ignore = "Uses an uncommitted registry transaction outside Shell keys"]
    fn only_owned_entries_and_defaults_are_restored() -> Result<()> {
        let user = RegKey::predef(HKEY_CURRENT_USER);
        let base = format!(
            r"Software\MAC-Desktop-Fixture-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_micros()
        );
        let exe = r"C:\测试 Files\app.exe";
        assert!(absent(user.open_subkey(&base))?.is_none());
        {
            let t = Transaction::new()?;
            let at = |class: &str| {
                user.create_subkey_transacted(format!(r"{base}\{class}\shell"), &t)
                    .map(|r| r.0)
            };
            let dirs = at("Directory")?;
            dirs.set_value("", &"previous")?;
            patch(&user, &base, &t, exe, Mode::Entry)?;
            assert_eq!(binding(&dirs, exe)?, Mode::Entry);
            assert_eq!(dirs.get_value::<String, _>("")?, "previous");
            let drives = at("Drive")?;
            patch(&user, &base, &t, exe, Mode::Default)?;
            assert_eq!(binding(&dirs, exe)?, Mode::Default);
            assert_eq!(binding(&drives, exe)?, Mode::Default);
            patch(&user, &base, &t, exe, Mode::Entry)?;
            assert!(absent(drives.get_raw_value(""))?.is_none());
            assert_eq!(dirs.get_value::<String, _>("")?, "previous");
            patch(&user, &base, &t, exe, Mode::Default)?;
            assert!(patch(&user, &base, &t, "unrelated", Mode::Off).is_err());
            dirs.set_value("", &"user-choice")?;
            patch(&user, &base, &t, exe, Mode::Off)?;
            assert_eq!(binding(&dirs, exe)?, Mode::Off);
            assert_eq!(dirs.get_value::<String, _>("")?, "user-choice");
            assert!(absent(drives.get_raw_value(""))?.is_none());
            patch(&user, &base, &t, exe, Mode::Default)?;
            let other = r"D:\便携版\desktop-files.exe";
            let entry = drives.open_subkey_transacted_with_flags(
                VERB,
                &t,
                winreg::enums::KEY_ALL_ACCESS,
            )?;
            entry.set_value(OWNER, &other)?;
            entry
                .open_subkey_transacted_with_flags("command", &t, winreg::enums::KEY_ALL_ACCESS)?
                .set_value("", &command(other))?;
            drop(entry);
            configure(&user, &base, &t, exe, Mode::Off, true)?;
            assert_eq!(dirs.get_value::<String, _>("")?, "user-choice");
            assert_eq!(binding(&dirs, exe)?, Mode::Off);
            assert_eq!(binding(&drives, other)?, Mode::Default);
        }
        assert!(absent(user.open_subkey(&base))?.is_none());
        Ok(())
    }
}
