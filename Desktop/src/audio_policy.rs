//! Private Windows endpoint switching ABI. Only activate it after the caller
//! has asked for a particular MMDevice. Never change the communications role.
use windows::Win32::{
    Media::Audio::{ERole, eConsole, eMultimedia},
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
};
use windows_core::{GUID, HRESULT, IUnknown_Vtbl, Interface, PCWSTR};

const CLIENT: GUID = GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9);
windows_core::imp::define_interface!(
    EndpointClient,
    EndpointTable,
    0xf8679f50_850a_41cf_9c72_430f290290c8
);
#[repr(C)]
pub struct EndpointTable {
    base: IUnknown_Vtbl,
    // Format, processing period, share mode and property accessors.
    reserved: [*const std::ffi::c_void; 10],
    choose: unsafe extern "system" fn(*mut std::ffi::c_void, PCWSTR, ERole) -> HRESULT,
}
fn open() -> windows_core::Result<EndpointClient> {
    unsafe { CoCreateInstance(&CLIENT, None, CLSCTX_INPROC_SERVER) }
}
pub fn select(id: &str) -> Result<(), Box<dyn std::error::Error>> {
    if id.is_empty() || id.contains('\0') {
        return Err("无效的音频设备".into());
    }
    let device: Vec<u16> = id.encode_utf16().chain([0]).collect();
    let policy = open()?;
    for role in [eMultimedia, eConsole] {
        unsafe {
            (policy.vtable().choose)(policy.as_raw(), PCWSTR(device.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn invalid_device_never_reaches_windows() {
        assert!(select("").is_err());
        assert!(select("abc\0x").is_err());
        assert_eq!(
            std::mem::offset_of!(EndpointTable, choose),
            size_of::<usize>() * 13
        );
    }
    #[test]
    #[ignore = "host check: activate interface only"]
    fn available() {
        use windows::Win32::System::Com::*;
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        let client = open().map(drop);
        unsafe { CoUninitialize() }
        assert!(client.is_ok(), "{client:?}");
    }
}
