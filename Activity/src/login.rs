//! Only the current user's explicit preference can register this executable.
//! Registry inspection treats a different path or command as another owner.
use anyhow::{Result, ensure};
use desktop_kit::startup::{self, RUN};
use std::{io::ErrorKind, path::Path};
use winreg::{RegKey, enums::*, types::FromRegValue};
const VALUE: &str = "MAC Desktop Activity";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum State {
    Absent,
    Active,
    Disabled,
}
fn line(file: &Path) -> Result<String> {
    let path = file
        .to_str()
        .ok_or_else(|| anyhow::anyhow!("程序路径无效"))?;
    ensure!(
        file.is_absolute() && !path.contains(['"', '\0']),
        "程序路径无效"
    );
    let s = format!(r#""{path}" --login"#);
    ensure!(
        s.encode_utf16().count() < 260,
        "请将活动监视器移到更短的路径"
    );
    Ok(s)
}
fn inspect(base: &RegKey, file: &Path) -> Result<State> {
    let expected = line(file)?;
    let actual = match base
        .open_subkey_with_flags(RUN, KEY_QUERY_VALUE | KEY_WOW64_64KEY)
        .and_then(|k| k.get_raw_value(VALUE))
    {
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(State::Absent),
        Err(e) => return Err(e.into()),
        Ok(value) => value,
    };
    ensure!(
        actual.vtype == REG_SZ && String::from_reg_value(&actual)?.eq_ignore_ascii_case(&expected),
        "登录启动项属于其他版本。请从相应版本关闭。"
    );
    match startup::state(base, "Run", VALUE) {
        Some(true) => Ok(State::Active),
        Some(false) => Ok(State::Disabled),
        None => anyhow::bail!("此启动项由 Windows 管理"),
    }
}
fn change(base: &RegKey, file: &Path, expected: State, enabled: bool) -> Result<()> {
    ensure!(
        inspect(base, file)? == expected,
        "登录项已经改变，请刷新后重试"
    );
    let key = || {
        base.create_subkey_with_flags(RUN, KEY_SET_VALUE | KEY_WOW64_64KEY)
            .map(|v| v.0)
    };
    if enabled {
        let active = startup::state(base, "Run", VALUE)
            .ok_or_else(|| anyhow::anyhow!("系统不允许更改此启动项"))?;
        if expected == State::Absent {
            key()?.set_value(VALUE, &line(file)?)?;
        }
        if !active && let Err(e) = startup::set(base, "Run", VALUE, true) {
            if expected == State::Absent && inspect(base, file).is_ok_and(|v| v == State::Disabled)
            {
                let _ = key()?.delete_value(VALUE);
            }
            anyhow::bail!(e)
        }
    } else if expected != State::Absent {
        key()?.delete_value(VALUE)?;
    }
    ensure!(
        inspect(base, file)?
            == if enabled {
                State::Active
            } else {
                State::Absent
            },
        "未能确认登录项"
    );
    Ok(())
}
pub fn read() -> Result<State> {
    inspect(
        &RegKey::predef(HKEY_CURRENT_USER),
        &std::env::current_exe()?,
    )
}
pub fn set(expected: State, enabled: bool) -> Result<()> {
    // Test binaries operate only on the disposable registry tree below.
    ensure!(!cfg!(test), "测试程序未注册到当前账户");
    change(
        &RegKey::predef(HKEY_CURRENT_USER),
        &std::env::current_exe()?,
        expected,
        enabled,
    )
}
pub fn uninstall() -> Result<()> {
    match read() {
        Ok(state @ (State::Disabled | State::Active)) => set(state, false),
        _ => Ok(()),
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn absolute_and_bounded_command() {
        assert!(line(Path::new("not-absolute")).is_err());
        assert!(line(Path::new(&format!(r"C:\{}\tool.exe", "程序".repeat(140)))).is_err());
        assert_eq!(
            line(Path::new(r"C:\文件 路径\monitor.exe")).unwrap(),
            r#""C:\文件 路径\monitor.exe" --login"#
        )
    }
    #[test]
    #[ignore = "uses a disposable test subkey unrelated to the real Run entry"]
    fn live_login_round_trip() {
        let hive = RegKey::predef(HKEY_CURRENT_USER);
        let name = format!(
            r"Software\ActivityUiTest-{:032x}",
            windows::core::GUID::new().unwrap().to_u128()
        );
        let (k, status) = hive.create_subkey(&name).unwrap();
        assert_eq!(status, REG_CREATED_NEW_KEY);
        struct Cleanup(RegKey, String);
        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = self.0.delete_subkey_all(&self.1);
            }
        }
        let _clean = Cleanup(hive, name);
        let a = Path::new(r"C:\工具\desktop-activity.exe");
        let b = Path::new(r"E:\副本\desktop-activity.exe");
        assert_eq!(inspect(&k, a).unwrap(), State::Absent);
        change(&k, a, State::Absent, true).unwrap();
        assert_eq!(inspect(&k, a).unwrap(), State::Active);
        assert!(change(&k, b, State::Active, false).is_err());
        startup::set(&k, "Run", VALUE, false).unwrap();
        assert_eq!(inspect(&k, a).unwrap(), State::Disabled);
        assert!(change(&k, a, State::Active, false).is_err());
        change(&k, a, State::Disabled, true).unwrap();
        change(&k, a, State::Active, false).unwrap();
        assert_eq!(inspect(&k, a).unwrap(), State::Absent);
    }
}
