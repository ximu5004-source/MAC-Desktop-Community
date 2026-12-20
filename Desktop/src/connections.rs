use std::{io, mem::size_of, net::Ipv4Addr};

mod bluetooth;
pub use bluetooth::{Device, bluetooth};

use windows::{
    Win32::{
        Foundation::{ERROR_BUFFER_OVERFLOW, ERROR_SUCCESS},
        NetworkManagement::{
            IpHelper::{
                GET_ADAPTERS_ADDRESSES_FLAGS, GetAdaptersAddresses, IP_ADAPTER_ADDRESSES_LH,
                IP_ADAPTER_UNICAST_ADDRESS_LH,
            },
            Rras::{
                ERROR_BUFFER_TOO_SMALL, RASCONNW, RASENTRYNAMEW, RASENTRYW, RASET_Vpn,
                RasEnumConnectionsW, RasEnumEntriesW, RasGetEntryPropertiesW,
            },
        },
        Networking::WinSock::{AF_INET, AF_UNSPEC, SOCKADDR_IN},
    },
    core::{PCWSTR, PWSTR},
};

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Adapter {
    pub name: String,
    pub description: String,
    pub ipv4: Vec<String>,
    pub up: bool,
    pub speed: u64,
}

pub fn adapters() -> Result<Vec<Adapter>, String> {
    let mut required_bytes = 0u32;
    let status = unsafe {
        GetAdaptersAddresses(
            AF_UNSPEC.0 as u32,
            GET_ADAPTERS_ADDRESSES_FLAGS(0),
            None,
            None,
            &mut required_bytes,
        )
    };
    if status != ERROR_BUFFER_OVERFLOW.0 && status != ERROR_SUCCESS.0 {
        return Err(win32_error(status));
    }
    if required_bytes == 0 {
        return Ok(Vec::new());
    }

    for _ in 0..3 {
        let words = (required_bytes as usize).div_ceil(size_of::<u64>());
        let mut storage = vec![0u64; words];
        let first = storage.as_mut_ptr().cast::<IP_ADAPTER_ADDRESSES_LH>();
        let mut actual_bytes = (storage.len() * size_of::<u64>()) as u32;
        let status = unsafe {
            GetAdaptersAddresses(
                AF_UNSPEC.0 as u32,
                GET_ADAPTERS_ADDRESSES_FLAGS(0),
                None,
                Some(first),
                &mut actual_bytes,
            )
        };
        if status == ERROR_BUFFER_OVERFLOW.0 {
            required_bytes = actual_bytes;
            continue;
        }
        if status != ERROR_SUCCESS.0 {
            return Err(win32_error(status));
        }

        let mut result = Vec::new();
        let mut current = first;
        while !current.is_null() {
            let adapter = unsafe { &*current };
            result.push(Adapter {
                name: wide_string(adapter.FriendlyName)?,
                description: wide_string(adapter.Description)?,
                ipv4: unsafe { ipv4_addresses(adapter.FirstUnicastAddress) },
                up: adapter.OperStatus.0 == 1,
                speed: adapter.TransmitLinkSpeed,
            });
            current = adapter.Next;
        }
        return Ok(result);
    }

    Err(win32_error(ERROR_BUFFER_OVERFLOW.0))
}

pub fn vpn() -> Result<Vec<(String, bool)>, String> {
    let entries = ras_entries()?
        .into_iter()
        .filter_map(|entry| match ras_entry_type(&entry.szEntryName) {
            Ok(entry_type) if entry_type == RASET_Vpn => Some(Ok(entry)),
            Ok(_) => None,
            Err(error) => Some(Err(error)),
        })
        .collect::<Result<Vec<_>, _>>()?;
    let connections = if entries.is_empty() {
        Vec::new()
    } else {
        ras_connections()?
    };
    let connected = connections
        .iter()
        .map(|connection| fixed_wide_string(&connection.szEntryName))
        .collect::<Vec<_>>();

    Ok(entries
        .into_iter()
        .map(|entry| {
            let name = fixed_wide_string(&entry.szEntryName);
            let is_connected = connected
                .iter()
                .any(|active| active.eq_ignore_ascii_case(&name));
            (name, is_connected)
        })
        .collect())
}

fn ras_entries() -> Result<Vec<RASENTRYNAMEW>, String> {
    let mut required_bytes = 0u32;
    let mut count = 0u32;
    let status = unsafe {
        RasEnumEntriesW(
            PCWSTR::null(),
            PCWSTR::null(),
            None,
            &mut required_bytes,
            &mut count,
        )
    };
    if status != ERROR_BUFFER_TOO_SMALL && status != ERROR_SUCCESS.0 {
        return Err(win32_error(status));
    }
    count = count.max((required_bytes as usize).div_ceil(size_of::<RASENTRYNAMEW>()) as u32);
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut entries = vec![RASENTRYNAMEW::default(); count as usize];
    loop {
        for entry in &mut entries {
            entry.dwSize = size_of::<RASENTRYNAMEW>() as u32;
        }
        let mut bytes = (entries.len() * size_of::<RASENTRYNAMEW>()) as u32;
        let mut actual_count = entries.len() as u32;
        let status = unsafe {
            RasEnumEntriesW(
                PCWSTR::null(),
                PCWSTR::null(),
                Some(entries.as_mut_ptr()),
                &mut bytes,
                &mut actual_count,
            )
        };
        if status == ERROR_SUCCESS.0 {
            entries.truncate(actual_count as usize);
            return Ok(entries);
        }
        if status != ERROR_BUFFER_TOO_SMALL {
            return Err(win32_error(status));
        }
        let required_count = (bytes as usize)
            .div_ceil(size_of::<RASENTRYNAMEW>())
            .max(actual_count as usize)
            .max(entries.len() + 1);
        entries.resize(required_count, RASENTRYNAMEW::default());
    }
}

pub(crate) fn ras_connections() -> Result<Vec<RASCONNW>, String> {
    let mut required_bytes = 0u32;
    let mut count = 0u32;
    let status = unsafe { RasEnumConnectionsW(None, &mut required_bytes, &mut count) };
    if status != ERROR_BUFFER_TOO_SMALL && status != ERROR_SUCCESS.0 {
        return Err(win32_error(status));
    }
    count = count.max((required_bytes as usize).div_ceil(size_of::<RASCONNW>()) as u32);
    if count == 0 {
        return Ok(Vec::new());
    }

    let mut connections = vec![RASCONNW::default(); count as usize];
    loop {
        for connection in &mut connections {
            connection.dwSize = size_of::<RASCONNW>() as u32;
        }
        let mut bytes = (connections.len() * size_of::<RASCONNW>()) as u32;
        let mut actual_count = connections.len() as u32;
        let status = unsafe {
            RasEnumConnectionsW(
                Some(connections.as_mut_ptr()),
                &mut bytes,
                &mut actual_count,
            )
        };
        if status == ERROR_SUCCESS.0 {
            connections.truncate(actual_count as usize);
            return Ok(connections);
        }
        if status != ERROR_BUFFER_TOO_SMALL {
            return Err(win32_error(status));
        }
        let required_count = (bytes as usize)
            .div_ceil(size_of::<RASCONNW>())
            .max(actual_count as usize)
            .max(connections.len() + 1);
        connections.resize(required_count, RASCONNW::default());
    }
}

fn ras_entry_type(name: &[u16]) -> Result<u32, String> {
    let mut entry_bytes = 0u32;
    let mut device_bytes = 0u32;
    let status = unsafe {
        RasGetEntryPropertiesW(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            None,
            &mut entry_bytes,
            None,
            Some(&mut device_bytes),
        )
    };
    if status != ERROR_BUFFER_TOO_SMALL && status != ERROR_SUCCESS.0 {
        return Err(win32_error(status));
    }

    let entry_words = (entry_bytes as usize)
        .div_ceil(size_of::<u64>())
        .max(size_of::<RASENTRYW>().div_ceil(size_of::<u64>()));
    let mut entry_storage = vec![0u64; entry_words];
    let entry = entry_storage.as_mut_ptr().cast::<RASENTRYW>();
    let mut device_storage = vec![0u8; device_bytes as usize];
    let mut actual_entry_bytes = (entry_storage.len() * size_of::<u64>()) as u32;
    let mut actual_device_bytes = device_storage.len() as u32;
    unsafe { (*entry).dwSize = size_of::<RASENTRYW>() as u32 };

    let status = unsafe {
        RasGetEntryPropertiesW(
            PCWSTR::null(),
            PCWSTR(name.as_ptr()),
            Some(entry),
            &mut actual_entry_bytes,
            (!device_storage.is_empty()).then_some(device_storage.as_mut_ptr()),
            (!device_storage.is_empty()).then_some(&mut actual_device_bytes),
        )
    };
    if status != ERROR_SUCCESS.0 {
        return Err(win32_error(status));
    }
    Ok(unsafe { (*entry).dwType })
}

unsafe fn ipv4_addresses(mut current: *mut IP_ADAPTER_UNICAST_ADDRESS_LH) -> Vec<String> {
    let mut addresses = Vec::new();
    while !current.is_null() {
        let unicast = unsafe { &*current };
        let address = unicast.Address;
        if !address.lpSockaddr.is_null() {
            let sockaddr = unsafe { &*address.lpSockaddr };
            if sockaddr.sa_family == AF_INET
                && address.iSockaddrLength as usize >= size_of::<SOCKADDR_IN>()
            {
                let ipv4 = unsafe { address.lpSockaddr.cast::<SOCKADDR_IN>().read_unaligned() };
                let bytes = unsafe { ipv4.sin_addr.S_un.S_addr.to_ne_bytes() };
                let text = Ipv4Addr::from(bytes).to_string();
                if !addresses.contains(&text) {
                    addresses.push(text);
                }
            }
        }
        current = unicast.Next;
    }
    addresses
}

fn wide_string(value: PWSTR) -> Result<String, String> {
    if value.0.is_null() {
        return Ok(String::new());
    }
    unsafe { value.to_string() }.map_err(|error| error.to_string())
}

fn fixed_wide_string(value: &[u16]) -> String {
    let length = value
        .iter()
        .position(|unit| *unit == 0)
        .unwrap_or(value.len());
    String::from_utf16_lossy(&value[..length])
}

fn win32_error(code: u32) -> String {
    io::Error::from_raw_os_error(code as i32).to_string()
}
#[test]
#[ignore = "Discovers nearby Bluetooth devices without pairing"]
fn read_bluetooth_endpoints() {
    let rows = crate::settings_data::com(|| bluetooth(true)).unwrap();
    eprintln!(
        "Bluetooth total {} paired {} pairable {}",
        rows.len(),
        rows.iter().filter(|v| v.paired).count(),
        rows.iter().filter(|v| v.can_pair).count()
    );
    assert!(rows.iter().all(|v| !v.id.is_empty()));
    let paired = std::thread::spawn(|| crate::settings_data::com(|| bluetooth(false)))
        .join()
        .expect("paired devices worker")
        .expect("second Bluetooth query");
    assert!(paired.iter().all(|v| !v.id.is_empty()));
}
