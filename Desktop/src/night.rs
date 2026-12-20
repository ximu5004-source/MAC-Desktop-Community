//! Night Light (blue light reduction) settings/state, read from and written to the
//! registry blobs decoded by [`cloudstore`] and [`bond`].
//!
//! Field layouts adapted from <https://github.com/kvnxiao/win-nightlight-cli>.

#[path = "../../MAC-UI/src/background/modules/system_settings/nightlight/bond/mod.rs"]
#[allow(dead_code)]
pub(crate) mod bond;
#[path = "../../MAC-UI/src/background/modules/system_settings/nightlight/cloudstore.rs"]
mod cloudstore;
use bond::{BondType, CompactBinaryReader, CompactBinaryWriter, FieldHeader};
use winreg::{RegKey, enums::HKEY_CURRENT_USER};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const NIGHT_LIGHT_STATE_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\CloudStore\Store\DefaultAccount\Current\default$windows.data.bluelightreduction.bluelightreductionstate\windows.data.bluelightreduction.bluelightreductionstate";
const NIGHT_LIGHT_REG_VALUE_NAME: &str = "Data";
/// Seconds between the Windows FILETIME epoch (1601-01-01) and the Unix epoch (1970-01-01).
const FILETIME_UNIX_EPOCH_OFFSET_SECS: u64 = 11_644_473_600;
/// Number of 100-nanosecond intervals per second.
const FILETIME_TICKS_PER_SEC: u64 = 10_000_000;

/// Converts a Unix timestamp (seconds + sub-second nanoseconds) into a Windows FILETIME:
/// the number of 100-nanosecond intervals since 1601-01-01 UTC.
fn unix_to_filetime(secs: u64, subsec_nanos: u32) -> u64 {
    (secs + FILETIME_UNIX_EPOCH_OFFSET_SECS) * FILETIME_TICKS_PER_SEC
        + u64::from(subsec_nanos / 100)
}

fn now_unix() -> (u64, u32) {
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default();
    (now.as_secs(), now.subsec_nanos())
}

fn read_reg_blob(subkey: &str) -> Result<Vec<u8>> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey(subkey)?;
    Ok(key
        .get_raw_value(NIGHT_LIGHT_REG_VALUE_NAME)?
        .bytes
        .into_owned())
}

fn write_reg_blob(subkey: &str, bytes: &[u8]) -> Result<()> {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    let key = hkcu.open_subkey_with_flags(subkey, winreg::enums::KEY_SET_VALUE)?;
    key.set_raw_value(
        NIGHT_LIGHT_REG_VALUE_NAME,
        &winreg::RegValue {
            bytes: bytes.into(),
            vtype: winreg::enums::REG_BINARY,
        },
    )?;
    Ok(())
}

/// The Night Light *state* blob (force on/off), decoded from its CloudStore/Bond
/// CompactBinary registry representation. Field layout:
/// - Field 0:  int32  — enabled flag (presence = force-enabled)
/// - Field 10: int32  — initialized marker (always 1)
/// - Field 20: uint64 — last transition FILETIME
struct NightLightStateBlob {
    timestamp: u64,
    is_enabled: bool,
    initialized: i32,
    last_transition_filetime: u64,
}
fn deserialize_night_light_state(data: &[u8]) -> Result<NightLightStateBlob> {
    let (timestamp, inner_payload) = cloudstore::cloudstore_unwrap(data)?;

    let mut reader = CompactBinaryReader::new(inner_payload);
    reader.read_marshaled_header()?;

    let mut is_enabled = false;
    let mut initialized: i32 = 0;
    let mut last_transition_filetime: u64 = 0;

    loop {
        match reader.read_field_header()? {
            FieldHeader::Stop => break,
            FieldHeader::StopBase => continue,
            FieldHeader::Field {
                id: 0,
                bond_type: BondType::Int32,
            } => {
                let _ = reader.read_int32()?;
                is_enabled = true; // presence is the signal
            }
            FieldHeader::Field {
                id: 10,
                bond_type: BondType::Int32,
            } => {
                initialized = reader.read_int32()?;
            }
            FieldHeader::Field {
                id: 20,
                bond_type: BondType::UInt64,
            } => {
                last_transition_filetime = reader.read_uint64()?;
            }
            FieldHeader::Field { bond_type, .. } => {
                reader.skip_value(bond_type)?;
            }
        }
    }

    Ok(NightLightStateBlob {
        timestamp,
        is_enabled,
        initialized,
        last_transition_filetime,
    })
}

fn serialize_night_light_state(state: &NightLightStateBlob) -> Vec<u8> {
    let mut inner = CompactBinaryWriter::new();
    inner.write_marshaled_header();

    if state.is_enabled {
        inner.write_field_header(0, BondType::Int32);
        inner.write_int32(0);
    }
    inner.write_field_header(10, BondType::Int32);
    inner.write_int32(state.initialized);
    inner.write_field_header(20, BondType::UInt64);
    inner.write_uint64(state.last_transition_filetime);
    inner.write_stop();

    cloudstore::cloudstore_wrap(state.timestamp, &inner.into_bytes())
}

pub fn get_enabled() -> Result<bool> {
    let state = deserialize_night_light_state(&read_reg_blob(NIGHT_LIGHT_STATE_KEY)?)?;
    Ok(state.is_enabled)
}
pub fn set_enabled(enabled: bool) -> Result<()> {
    let blob = read_reg_blob(NIGHT_LIGHT_STATE_KEY)?;
    let mut state = deserialize_night_light_state(&blob)?;
    if state.is_enabled == enabled {
        return Ok(());
    }
    if serialize_night_light_state(&state) != blob {
        return Err("该系统的夜间模式数据格式不受支持".into());
    }
    let (s, ns) = now_unix();
    state.timestamp = s;
    state.last_transition_filetime = unix_to_filetime(s, ns);
    state.is_enabled = enabled;
    write_reg_blob(NIGHT_LIGHT_STATE_KEY, &serialize_night_light_state(&state))?;
    crate::system::broadcast();
    Ok(())
}
#[test]
fn roundtrip() {
    for enabled in [false, true] {
        let x = NightLightStateBlob {
            timestamp: 234,
            is_enabled: enabled,
            initialized: 1,
            last_transition_filetime: 888,
        };
        let bytes = serialize_night_light_state(&x);
        let y = deserialize_night_light_state(&bytes).unwrap();
        assert_eq!(y.is_enabled, enabled);
        assert_eq!(serialize_night_light_state(&y), bytes);
    }
}
