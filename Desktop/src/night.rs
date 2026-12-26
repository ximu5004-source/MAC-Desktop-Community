//! Night Light on Windows. Accept a single known CloudStore record shape
//! observed on Windows 11. Leave unfamiliar records and scheduling data alone.
//! The only mutable fields are a presence flag and the two modification times.
use winreg::{RegKey, RegValue, enums::*};

type Answer<T> = Result<T, Box<dyn std::error::Error>>;
const RECORD: &str = "windows.data.bluelightreduction.bluelightreductionstate";
const START: &[u8] = b"CB\x01\0\x0a\x02\x01\0\x2a\x06";
const LIST: &[u8] = &[42, 43, 14];
const HEADER: &[u8] = b"CB\x01\0";
const ACTIVE: &[u8] = &[16, 0];
const FORMAT: &str = "无法识别当前版本的夜间模式数据，未更改设置";

struct Snapshot<'a> {
    enabled: bool,
    fields: &'a [u8],
    stamp: u64,
    revision: u64,
}
fn number(input: &mut &[u8]) -> Option<u64> {
    let mut result = 0;
    for shift in (0..=63).step_by(7) {
        let (byte, rest) = input.split_first()?;
        if shift == 63 && *byte > 1 {
            return None;
        }
        *input = rest;
        result |= u64::from(byte & 127) << shift;
        if byte & 128 == 0 {
            if shift > 0 && *byte == 0 {
                return None;
            }
            return Some(result);
        }
    }
    None
}
fn put(buffer: &mut Vec<u8>, mut n: u64) {
    while n >= 128 {
        buffer.push((n as u8) | 128);
        n >>= 7
    }
    buffer.push(n as u8)
}
impl<'a> Snapshot<'a> {
    fn parse(data: &'a [u8]) -> Option<Self> {
        let mut tail = data.strip_prefix(START)?;
        let revision = number(&mut tail)?;
        tail = tail.strip_prefix(LIST)?;
        let size = usize::try_from(number(&mut tail)?).ok()?;
        let payload = tail.strip_suffix(&[0, 0, 0])?;
        if size != payload.len() {
            return None;
        }
        let mut content = payload.strip_prefix(HEADER)?;
        let enabled = content.starts_with(ACTIVE);
        if enabled {
            content = &content[ACTIVE.len()..]
        }
        let fields = content.get(..5)?;
        if !matches!(fields, [208, 10, 0 | 2, 198, 20]) {
            return None;
        }
        let mut time = &content[fields.len()..];
        let stamp = number(&mut time)?;
        (time == [0]).then_some(Self {
            enabled,
            fields,
            revision,
            stamp,
        })
    }
    fn bytes(&self, enabled: bool, revision: u64, stamp: u64) -> Vec<u8> {
        let mut inner = HEADER.to_vec();
        if enabled {
            inner.extend(ACTIVE)
        }
        inner.extend(self.fields);
        put(&mut inner, stamp);
        inner.push(0);
        let mut output = START.to_vec();
        put(&mut output, revision);
        output.extend(LIST);
        put(&mut output, inner.len() as u64);
        output.extend(inner);
        output.extend([0; 3]);
        output
    }
}
fn state(writable: bool) -> Answer<RegKey> {
    let path = format!(
        r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default${RECORD}\{RECORD}"
    );
    let rights = KEY_QUERY_VALUE | if writable { KEY_SET_VALUE } else { 0 };
    Ok(RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(path, rights)?)
}
fn read(key: &RegKey) -> Answer<Vec<u8>> {
    let value = key.get_raw_value("Data")?;
    if value.vtype != REG_BINARY {
        return Err(FORMAT.into());
    }
    Ok(value.bytes.into_owned())
}
pub fn get_enabled() -> Answer<bool> {
    let data = read(&state(false)?)?;
    Ok(Snapshot::parse(&data).ok_or(FORMAT)?.enabled)
}
pub fn set_enabled(enabled: bool) -> Answer<()> {
    let key = state(true)?;
    let data = read(&key)?;
    let current = Snapshot::parse(&data).ok_or(FORMAT)?;
    if enabled == current.enabled {
        return Ok(());
    }
    if current.bytes(current.enabled, current.revision, current.stamp) != data {
        return Err(FORMAT.into());
    }
    let now = unsafe { windows::Win32::System::SystemInformation::GetSystemTimeAsFileTime() };
    let ticks = u64::from(now.dwLowDateTime) | (u64::from(now.dwHighDateTime) << 32);
    let since_epoch = std::time::UNIX_EPOCH.elapsed()?.as_secs();
    let out = current.bytes(enabled, since_epoch, ticks);
    if read(&key)? != data {
        return Err("夜间模式刚刚发生变化，请刷新后重试".into());
    }
    key.set_raw_value(
        "Data",
        &RegValue {
            vtype: REG_BINARY,
            bytes: out.into(),
        },
    )?;
    if get_enabled()? != enabled {
        return Err("Windows 未接受夜间模式更改".into());
    }
    crate::system::broadcast();
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn validate_layout_and_lengths_before_writing() {
        let record = Snapshot {
            enabled: false,
            fields: &[208, 10, 2, 198, 20],
            revision: 1,
            stamp: 8,
        };
        for on in [true, false] {
            let data = record.bytes(on, 1_758_000_000, 134_432_593_000_000_000);
            let view = Snapshot::parse(&data).unwrap();
            assert_eq!(view.enabled, on);
            assert_eq!(view.bytes(on, view.revision, view.stamp), data);
            for n in 0..data.len() {
                assert!(Snapshot::parse(&data[..n]).is_none())
            }
            let mut bad = data.clone();
            bad[18] += 1;
            assert!(Snapshot::parse(&bad).is_none());
            let mut bad = data;
            bad.push(0);
            assert!(Snapshot::parse(&bad).is_none());
        }
    }
    #[test]
    #[ignore = "host CloudStore probe, no writes"]
    fn readonly_probe() {
        let raw = read(&state(false).unwrap()).unwrap();
        let v = Snapshot::parse(&raw).expect("unrecognized record");
        assert_eq!(v.bytes(v.enabled, v.revision, v.stamp), raw);
        let changed = v.bytes(!v.enabled, v.revision, v.stamp);
        let back = Snapshot::parse(&changed).unwrap();
        assert_ne!(back.enabled, v.enabled);
        assert_eq!(back.bytes(v.enabled, v.revision, v.stamp), raw);
    }
}
