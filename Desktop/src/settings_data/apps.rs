use super::*;
use crate::app_inventory;
use std::path::Path;
use windows::Win32::UI::Shell::*;
pub(crate) mod login;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const NOTIFY: &str = r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";
const PUSH: &str = r"Software\Microsoft\Windows\CurrentVersion\PushNotifications";

fn msi_code(command: &str) -> Option<&str> {
    let c = command.trim();
    let (exe, args) = c.split_once(char::is_whitespace)?;
    if !exe.trim_matches('"').eq_ignore_ascii_case("msiexec.exe")
        && !exe.eq_ignore_ascii_case("msiexec")
    {
        return None;
    }
    let args = args.trim();
    let flag = args.get(..2)?;
    if !flag.eq_ignore_ascii_case("/i") && !flag.eq_ignore_ascii_case("/x") {
        return None;
    }
    let guid = args.get(2..)?.trim();
    let code = guid.strip_prefix('{')?.strip_suffix('}')?;
    if code.len() != 36
        || !code.bytes().enumerate().all(|(i, b)| {
            if [8, 13, 18, 23].contains(&i) {
                b == b'-'
            } else {
                b.is_ascii_hexdigit()
            }
        })
    {
        return None;
    }
    Some(guid)
}
pub fn maintenance(command: &str) -> R<String> {
    let product = msi_code(command).ok_or("无法识别安装包")?;
    let path = system_tool("msiexec.exe")?;
    std::process::Command::new(path)
        .args(["/i", product])
        .spawn()
        .map_err(err)?;
    Ok("已请求打开 Windows Installer，完成后可刷新列表".into())
}
fn installed(s: &mut Sheet, programs: bool) {
    if programs {
        s.system(
            Pane::Programs,
            "管理使用独立卸载程序的应用，以及 Windows 可选功能",
        );
    } else {
        s.head(
            line("桌面应用", "更改、修复或移除程序").button("程序和功能", Op::Pane(Pane::Programs)),
        );
        s.system(Pane::Installed, "管理商店应用、重置和卸载");
        for (name, id) in app_inventory::packages() {
            s.add(line(name, &id).button("复制标识", Op::Clipboard(id)))
        }
    }
    for app in app_inventory::programs() {
        let info = [app.publisher, app.version]
            .into_iter()
            .filter(|v| !v.is_empty())
            .collect::<Vec<_>>()
            .join("   ·   ");
        let mut row = line(&app.name, info);
        let path = Path::new(app.location.trim_matches('"'));
        if path.is_absolute() && path.is_dir() {
            row = row.button("位置", Op::External(path.to_string_lossy().into_owned()))
        }
        if let Some(command) = app
            .modify
            .into_iter()
            .chain(app.uninstall)
            .find(|c| msi_code(c).is_some())
        {
            row = row.button("维护 ↗", Op::Program(app.name, command))
        }
        s.add(row)
    }
    s.rows.sort_by_cached_key(|r| r.name.to_lowercase());
    s.empty = "没有找到已安装的应用";
}
pub fn choose(ext: &str, protocol: bool) -> R<String> {
    if ext.is_empty()
        || ext.contains(['\\', '/', '\0', ':'])
        || (!protocol && !ext.starts_with('.'))
    {
        return Err("无效的文件类型或协议".into());
    }
    let value = HSTRING::from(ext);
    let mut flags = OAIF_ALLOW_REGISTRATION | OAIF_REGISTER_EXT | OAIF_FORCE_REGISTRATION;
    if protocol {
        flags |= OAIF_URL_PROTOCOL
    }
    let info = OPENASINFO {
        pcszFile: PCWSTR(value.as_ptr()),
        oaifInFlags: flags,
        ..Default::default()
    };
    match unsafe { SHOpenWithDialog(None, &info) } {
        Ok(()) => Ok("已关闭应用选择器，正在刷新关联".into()),
        Err(e) if e.code().0 as u32 == 0x800704c7 => Ok("已取消".into()),
        Err(e) => Err(format!(
            "系统选择器不可用，可使用页面底部的默认应用设置 · {e}"
        )),
    }
}
fn startup_state(record: Option<&winreg::RegValue>) -> Option<bool> {
    match record {
        None => Some(true),
        Some(v) if v.vtype == REG_BINARY && v.bytes.len() == 12 && v.bytes[1..4] == [0, 0, 0] => {
            match v.bytes[0] {
                2 => Some(true),
                3 => Some(false),
                _ => None,
            }
        }
        _ => None,
    }
}
fn startup_rows(s: &mut Sheet) {
    s.system(
        Pane::Startup,
        "管理所有用户、应用包和由系统策略控制的启动项",
    );
    for (hive, own) in [(cu(), true), (lm(), false)] {
        for kind in ["Run", "Run32", "StartupFolder"] {
            if own && kind == "Run32" {
                continue;
            }
            let status = hive.open_subkey(format!(r"{APPROVED}\{kind}")).ok();
            let names = if kind == "StartupFolder" {
                let dir = std::env::var_os(if own { "APPDATA" } else { "ProgramData" })
                    .map(std::path::PathBuf::from)
                    .unwrap_or_default()
                    .join(r"Microsoft\Windows\Start Menu\Programs\Startup");
                std::fs::read_dir(dir)
                    .into_iter()
                    .flatten()
                    .flatten()
                    .filter(|e| e.path().is_file())
                    .map(|e| e.file_name().to_string_lossy().into_owned())
                    .filter(|n| !n.eq_ignore_ascii_case("desktop.ini"))
                    .collect::<Vec<_>>()
            } else {
                let view = if kind == "Run32" {
                    KEY_WOW64_32KEY
                } else {
                    KEY_WOW64_64KEY
                };
                let Ok(run) = hive.open_subkey_with_flags(RUN, KEY_READ | view) else {
                    continue;
                };
                run.enum_values()
                    .flatten()
                    .map(|(name, _)| name)
                    .filter(|n| !n.is_empty())
                    .collect()
            };
            for name in names {
                let value = status.as_ref().and_then(|k| k.get_raw_value(&name).ok());
                let state = startup_state(value.as_ref());
                let detail = format!(
                    "{}   ·   {}",
                    if own { "当前账户" } else { "所有用户" },
                    state.map(yn).unwrap_or("由系统管理")
                );
                let mut item = line(&name, detail);
                if own && let Some(on) = state {
                    item = item.button(
                        if on { "禁用" } else { "启用" },
                        Op::Startup(kind.into(), name, !on),
                    )
                }
                s.add(item);
            }
        }
    }
    s.empty = "没有找到注册的启动项";
}
pub fn startup(kind: &str, name: &str, on: bool) -> R<()> {
    set_startup(&cu(), kind, name, on)
}
fn set_startup(root: &RegKey, kind: &str, name: &str, on: bool) -> R<()> {
    if !matches!(kind, "Run" | "StartupFolder") || name.is_empty() {
        return Err("无法更改此启动项".into());
    }
    let k = root
        .create_subkey(format!(r"{APPROVED}\{kind}"))
        .map_err(err)?
        .0;
    let old = match k.get_raw_value(name) {
        Ok(v) => Some(v),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(err(e)),
    };
    if startup_state(old.as_ref()).is_none() {
        return Err("此启动项由系统管理".into());
    }
    let mut bytes = vec![0u8; 12];
    bytes[0] = if on { 2 } else { 3 };
    if !on {
        let stamp = (chrono::Utc::now().timestamp_millis() + 11644473600000) * 10_000;
        bytes[4..].copy_from_slice(&stamp.to_le_bytes());
    }
    k.set_raw_value(
        name,
        &winreg::RegValue {
            bytes: bytes.into(),
            vtype: REG_BINARY,
        },
    )
    .map_err(err)
}
pub fn toast(on: bool) -> R<()> {
    cu().create_subkey(PUSH)
        .map_err(err)?
        .0
        .set_value("ToastEnabled", &(on as u32))
        .map_err(err)
}
pub fn notify(id: &str, on: bool) -> R<()> {
    if id.is_empty() || id.contains(['\0', '\\']) {
        return Err("无效的应用标识".into());
    }
    cu().open_subkey_with_flags(format!(r"{NOTIFY}\{id}"), KEY_SET_VALUE)
        .map_err(err)?
        .set_value("Enabled", &(on as u32))
        .map_err(err)
}
fn notifications(s: &mut Sheet) {
    let on = cu()
        .open_subkey(PUSH)
        .and_then(|k| k.get_value::<u32, _>("ToastEnabled"))
        .unwrap_or(1)
        != 0;
    s.head(line("通知横幅", yn(on)).button(action(on), Op::Toast(!on)));
    s.note = "显示当前账户的通知偏好。勿扰模式、组织策略和应用内设置也会影响通知。".into();
    if let Ok(root) = cu().open_subkey(NOTIFY) {
        for id in root.enum_keys().flatten() {
            let Ok(k) = root.open_subkey(&id) else {
                continue;
            };
            let enabled = k.get_value::<u32, _>("Enabled").unwrap_or(1) != 0;
            s.add(line(&id, yn(enabled)).button(action(enabled), Op::Notify(id, !enabled)))
        }
    }
    s.empty = "还没有应用注册通知偏好";
}
pub fn read(p: Pane, s: &mut Sheet) -> R<()> {
    match p {
        Pane::Installed | Pane::Programs => installed(s, p == Pane::Programs),
        Pane::Defaults => {
            s.system(p, "查找更多文件类型和按应用设置默认值");
            for (key, value) in app_inventory::associations() {
                let Some((kind, ext)) = key.split_once(':') else {
                    continue;
                };
                let protocol = kind == "protocol";
                s.add(
                    line(
                        ext,
                        format!("{}  ·  {value}", if protocol { "协议" } else { "文件类型" }),
                    )
                    .button("选择应用 ↗", Op::Default(ext.into(), protocol)),
                );
            }
            s.empty = "当前账户尚未指定文件或协议的默认应用";
        }
        Pane::Startup => startup_rows(s),
        Pane::Notifications => notifications(s),
        _ => return Err("未知的应用设置".into()),
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_product_identifiers_reach_the_installer() {
        let id = "{12345678-ABCD-4abc-BEEF-012345678901}";
        assert_eq!(msi_code(&format!("MsiExec.exe /X{id}")), Some(id));
        for cmd in [
            format!("msiexec /i {id} /quiet"),
            format!("cmd /x {id}"),
            "msiexec /x {test}".into(),
        ] {
            assert!(msi_code(&cmd).is_none())
        }
    }
    #[test]
    fn unknown_startup_formats_are_not_editable() {
        assert_eq!(startup_state(None), Some(true));
        for (b, state) in [(2, Some(true)), (3, Some(false)), (7, None)] {
            let mut bytes = vec![0; 12];
            bytes[0] = b;
            assert_eq!(
                startup_state(Some(&winreg::RegValue {
                    bytes: bytes.into(),
                    vtype: REG_BINARY
                })),
                state
            );
        }
    }
}
