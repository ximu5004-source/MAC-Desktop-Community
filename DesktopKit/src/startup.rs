//! The same conservative interpretation is used in system settings and
//! Activity. Treat unsupported formats and failed reads as non-editable.
use std::{
    io::ErrorKind,
    time::{SystemTime, UNIX_EPOCH},
};
use winreg::{RegKey, RegValue, enums::*};
pub const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
pub const APPROVED: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved";
const KIND: &[&str] = &["Run", "Run32", "StartupFolder"];
pub fn decode(record: Option<&RegValue<'_>>) -> Option<bool> {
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
pub fn state(root: &RegKey, kind: &str, name: &str) -> Option<bool> {
    if !KIND.contains(&kind) || name.is_empty() || name.contains('\0') {
        return None;
    }
    match root
        .open_subkey_with_flags(
            format!(r"{APPROVED}\{kind}"),
            KEY_QUERY_VALUE | KEY_WOW64_64KEY,
        )
        .and_then(|k| k.get_raw_value(name))
    {
        Ok(record) => decode(Some(&record)),
        Err(e) if e.kind() == ErrorKind::NotFound => Some(true),
        Err(_) => None,
    }
}
pub fn set(root: &RegKey, kind: &str, name: &str, on: bool) -> Result<(), String> {
    if !KIND.contains(&kind) || name.is_empty() || name.contains('\0') {
        return Err("无法更改此启动项".into());
    }
    let k = root
        .create_subkey_with_flags(
            format!(r"{APPROVED}\{kind}"),
            KEY_SET_VALUE | KEY_QUERY_VALUE | KEY_WOW64_64KEY,
        )
        .map_err(|e| e.to_string())?
        .0;
    let old = match k.get_raw_value(name) {
        Ok(v) => Some(v),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => return Err(e.to_string()),
    };
    let Some(previous) = decode(old.as_ref()) else {
        return Err("此启动项由系统管理".into());
    };
    if previous == on {
        return Ok(());
    }
    let mut bytes = vec![0u8; 12];
    bytes[0] = if on { 2 } else { 3 };
    if !on {
        let unix = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?;
        let stamp = (unix.as_nanos() / 100) as u64 + 116_444_736_000_000_000;
        bytes[4..].copy_from_slice(&stamp.to_le_bytes())
    }
    k.set_raw_value(
        name,
        &RegValue {
            bytes: bytes.into(),
            vtype: REG_BINARY,
        },
    )
    .map_err(|e| e.to_string())?;
    if decode(Some(&k.get_raw_value(name).map_err(|e| e.to_string())?)) == Some(on) {
        Ok(())
    } else {
        Err("保存后未能确认启动状态".into())
    }
}
