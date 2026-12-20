//! The current user's Run entry is the source of truth, including when
//! switching between an installed build and a portable copy.
use super::{APPROVED, R, RUN, cu, err, set_startup, startup_state};
use std::{io::ErrorKind, path::Path};
use winreg::{RegKey, RegValue, enums::*, types::FromRegValue};

const NAME: &str = "MAC Desktop";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum State {
    Off,
    On,
    Disabled,
    OtherCopy,
}

fn command(exe: &Path) -> R<String> {
    let path = exe.to_str().ok_or("无法读取程序路径")?;
    if !exe.is_absolute() || path.contains(['"', '\0']) {
        return Err("启动路径无效".into());
    }
    let value = format!("\"{path}\"");
    if value.encode_utf16().count() > 260 {
        return Err("程序路径过长，请将 MAC Desktop 移到较短的路径".into());
    }
    Ok(value)
}

fn value(root: &RegKey, path: &str) -> R<Option<RegValue<'static>>> {
    match root
        .open_subkey_with_flags(path, KEY_QUERY_VALUE)
        .and_then(|key| key.get_raw_value(NAME))
    {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
    }
}

fn inspect(root: &RegKey, cmd: &str) -> R<(State, bool)> {
    let approved = value(root, &format!(r"{APPROVED}\Run"))?;
    let allowed = startup_state(approved.as_ref()).ok_or("此启动项由 Windows 管理")?;
    let Some(v) = value(root, RUN)? else {
        return Ok((State::Off, allowed));
    };
    let conflict = "存在同名启动项，请先在 Windows 中检查";
    if v.vtype != REG_SZ {
        return Err(conflict.into());
    }
    let existing = String::from_reg_value(&v).map_err(err)?;
    let state = if existing.eq_ignore_ascii_case(cmd) {
        if allowed { State::On } else { State::Disabled }
    } else if existing
        .strip_prefix('"')
        .and_then(|s| s.strip_suffix('"'))
        .is_some_and(|path| {
            !path.contains(['"', '\0'])
                && Path::new(path).is_absolute()
                && Path::new(path)
                    .file_name()
                    .is_some_and(|f| f.eq_ignore_ascii_case("mac-desktop.exe"))
        })
    {
        State::OtherCopy
    } else {
        return Err(conflict.into());
    };
    Ok((state, allowed))
}

#[cfg(not(test))]
fn root() -> RegKey {
    cu()
}

#[cfg(test)]
fn root() -> RegKey {
    // Test builds must never register their own executable at login.
    thread_local! {
        static BASE: tests::Sandbox = tests::Sandbox::new();
    }
    BASE.with(|base| {
        cu().open_subkey_with_flags(&base.0, KEY_ALL_ACCESS)
            .unwrap()
    })
}

pub(crate) fn read() -> R<State> {
    let exe = std::env::current_exe().map_err(err)?;
    inspect(&root(), &command(&exe)?).map(|(state, _)| state)
}

pub(crate) fn set(expected: State, enable: bool) -> R<()> {
    let exe = std::env::current_exe().map_err(err)?;
    apply(&root(), &command(&exe)?, expected, enable)
}

fn apply(root: &RegKey, cmd: &str, expected: State, enable: bool) -> R<()> {
    let (state, allowed) = inspect(root, cmd)?;
    if state != expected {
        return Err("启动项已更改，请确认后重试".into());
    }
    if enable {
        if state != State::On && state != State::Disabled {
            let (run, _) = root
                .create_subkey_with_flags(RUN, KEY_SET_VALUE)
                .map_err(err)?;
            run.set_value(NAME, &cmd).map_err(err)?;
        }
        // Only reverse a recognized Windows disable on an explicit user click.
        if !allowed {
            set_startup(root, "Run", NAME, true)?;
        }
    } else if matches!(state, State::On | State::Disabled) {
        root.open_subkey_with_flags(RUN, KEY_SET_VALUE)
            .and_then(|run| run.delete_value(NAME))
            .map_err(err)?;
    }
    if inspect(root, cmd)?.0 != if enable { State::On } else { State::Off } {
        return Err("Windows 未应用启动设置".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests;
