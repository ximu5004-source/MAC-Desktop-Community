//! Shared Bluetooth snapshot and user-requested actions for Settings and the menu bar.

use std::{
    collections::BTreeMap,
    sync::{Mutex, mpsc},
    time::{Duration, Instant},
};

use windows::{
    Devices::{
        Bluetooth::{
            BluetoothDevice, BluetoothDeviceId, BluetoothLEDevice,
            GenericAttributeProfile::GattSession,
        },
        Enumeration::{
            DeviceInformation, DeviceInformationKind, DeviceInformationUpdate,
            DevicePairingResultStatus, DeviceWatcher,
        },
    },
    Foundation::{IPropertyValue, TypedEventHandler},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_ContainerId,
        Media::{Audio::*, KernelStreaming::*},
        System::Com::{
            CLSCTX_ALL, CoCreateInstance, CoTaskMemFree, STGM_READ,
            StructuredStorage::{PropVariantClear, PropVariantToGUID},
        },
    },
    core::{GUID, HSTRING, Interface, PCWSTR, Result as WinResult},
};
use windows_collections::IIterable;

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Device {
    pub id: String,
    pub info: DeviceInformation,
    pub name: String,
    pub paired: bool,
    pub can_pair: bool,
    pub connected: bool,
    pub can_connect: bool,
    pub can_disconnect: bool,
    pub is_audio: bool,
    pub is_low_energy: bool,
    container: Option<GUID>,
}

const CONNECTED: &str = "System.Devices.Aep.IsConnected";
const CONTAINER: &str = "System.Devices.Aep.ContainerId";
const ADDRESS: &str = "System.Devices.Aep.DeviceAddress";
const MAJOR: &str = "System.Devices.Aep.Bluetooth.Cod.Major";
const AUDIO: &str = "System.Devices.Aep.Bluetooth.Cod.Services.Audio";

fn properties() -> IIterable<HSTRING> {
    [CONNECTED, CONTAINER, ADDRESS, MAJOR, AUDIO]
        .map(HSTRING::from)
        .to_vec()
        .into()
}

fn property(info: &DeviceInformation, name: &str) -> WinResult<IPropertyValue> {
    info.Properties()?.Lookup(&HSTRING::from(name))?.cast()
}

// Only the GATT sessions explicitly requested by the user belong to us. Never
// disconnect a system-owned low energy link (e.g. a Bluetooth mouse).
static SESSIONS: Mutex<BTreeMap<String, GattSession>> = Mutex::new(BTreeMap::new());

fn actions(
    paired: bool,
    connected: Option<bool>,
    le: bool,
    audio: bool,
    owned: bool,
) -> (bool, bool) {
    let connect = paired && connected == Some(false) && (le || audio);
    let disconnect = paired && connected == Some(true) && if le { owned } else { audio };
    (connect, disconnect)
}

fn snapshot(info: DeviceInformation, le: bool) -> WinResult<Device> {
    let pairing = info.Pairing()?;
    let paired = pairing.IsPaired()?;
    let id = info.Id()?.to_string_lossy();
    let connected = property(&info, CONNECTED).and_then(|v| v.GetBoolean()).ok();
    let container = property(&info, CONTAINER)
        .and_then(|v| v.GetGuid())
        .ok()
        .filter(|v| *v != GUID::zeroed());
    let audio = !le
        && (property(&info, MAJOR).and_then(|v| v.GetUInt16()).ok() == Some(4)
            || property(&info, AUDIO)
                .and_then(|v| v.GetBoolean())
                .unwrap_or(false));
    let owned = le && SESSIONS.lock().is_ok_and(|s| s.contains_key(&id));
    let (can_connect, can_disconnect) = actions(paired, connected, le, audio, owned);
    Ok(Device {
        id,
        name: info.Name()?.to_string_lossy().trim().to_owned(),
        info,
        paired,
        can_pair: !paired && pairing.CanPair().unwrap_or(false),
        connected: connected.unwrap_or(false),
        can_connect,
        can_disconnect,
        is_audio: audio,
        is_low_energy: le,
        container,
    })
}

fn selectors(paired: bool) -> [(bool, WinResult<HSTRING>); 2] {
    [
        (
            false,
            BluetoothDevice::GetDeviceSelectorFromPairingState(paired),
        ),
        (
            true,
            BluetoothLEDevice::GetDeviceSelectorFromPairingState(paired),
        ),
    ]
}

fn address_suffix(address: &str) -> Option<String> {
    let hex: String = address.chars().filter(char::is_ascii_hexdigit).collect();
    (hex.len() == 12).then(|| hex[8..].to_ascii_uppercase())
}

fn distinguish_names(rows: &mut [Device]) {
    let mut counts = BTreeMap::new();
    for row in rows.iter() {
        *counts.entry(row.name.to_lowercase()).or_insert(0) += 1;
    }
    for (index, row) in rows.iter_mut().enumerate() {
        if !row.name.is_empty() && counts[&row.name.to_lowercase()] == 1 {
            continue;
        }
        let label = if row.name.is_empty() {
            "未命名蓝牙设备"
        } else {
            &row.name
        };
        let suffix = property(&row.info, ADDRESS)
            .and_then(|v| v.GetString())
            .ok()
            .and_then(|s| address_suffix(&s.to_string_lossy()))
            .unwrap_or_else(|| format!("#{}", index + 1));
        row.name = format!("{label} · {suffix}");
    }
}

pub fn bluetooth(scan: bool) -> Result<Vec<Device>, String> {
    let mut devices = BTreeMap::new();
    // Read known endpoints last so their state is fresh after a long scan.
    if scan {
        discover(&mut devices)?;
    }
    let mut success = false;
    for (le, selector) in selectors(true) {
        let Ok(rows) = selector.and_then(|s| {
            DeviceInformation::FindAllAsyncWithKindAqsFilterAndAdditionalProperties(
                &s,
                &properties(),
                DeviceInformationKind::AssociationEndpoint,
            )?
            .join()
        }) else {
            continue;
        };
        success = true;
        for info in rows {
            if let Ok(row) = snapshot(info, le)
                && !row.id.is_empty()
            {
                devices.insert(row.id.clone(), row);
            }
        }
    }
    if !success {
        return Err("无法读取蓝牙设备，请检查蓝牙开关和设备权限".into());
    }
    let mut rows = devices.into_values().collect::<Vec<_>>();
    distinguish_names(&mut rows);
    rows.sort_by_key(|d| (!d.connected, !d.paired, d.name.to_lowercase()));
    Ok(rows)
}

fn discover(devices: &mut BTreeMap<String, Device>) -> Result<(), String> {
    enum Seen {
        Added(DeviceInformation, bool),
        Changed(DeviceInformationUpdate),
        Removed(DeviceInformationUpdate),
    }
    let mut watchers = vec![];
    let (tx, rx) = mpsc::channel();
    for (le, selector) in selectors(false) {
        let Ok(selector) = selector else { continue };
        let Ok(watcher) = DeviceInformation::CreateWatcherWithKindAqsFilterAndAdditionalProperties(
            &selector,
            &properties(),
            DeviceInformationKind::AssociationEndpoint,
        ) else {
            continue;
        };
        let sender = tx.clone();
        let listener =
            TypedEventHandler::<DeviceWatcher, DeviceInformation>::new(move |_, info| {
                if let Some(info) = info.as_ref() {
                    let _ = sender.send(Seen::Added(info.clone(), le));
                }
                Ok(())
            });
        // The name and CanPair often arrive after the first BLE advertisement.
        let sender = tx.clone();
        let changed =
            TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    let _ = sender.send(Seen::Changed(update.clone()));
                }
                Ok(())
            });
        let sender = tx.clone();
        let removed =
            TypedEventHandler::<DeviceWatcher, DeviceInformationUpdate>::new(move |_, update| {
                if let Some(update) = update.as_ref() {
                    let _ = sender.send(Seen::Removed(update.clone()));
                }
                Ok(())
            });
        if let Ok(token) = watcher.Added(&listener) {
            let updates = watcher.Updated(&changed).ok();
            let removals = watcher.Removed(&removed).ok();
            if watcher.Start().is_ok() {
                watchers.push((watcher, token, updates, removals));
            } else {
                let _ = watcher.RemoveAdded(token);
                if let Some(t) = updates {
                    let _ = watcher.RemoveUpdated(t);
                }
                if let Some(t) = removals {
                    let _ = watcher.RemoveRemoved(t);
                }
            }
        }
    }
    if watchers.is_empty() {
        return Err("无法启动蓝牙设备搜索，请检查蓝牙开关".into());
    }
    let deadline = Instant::now() + Duration::from_millis(6500);
    let mut found = BTreeMap::new();
    while let Some(wait) = deadline.checked_duration_since(Instant::now()) {
        let Ok(event) = rx.recv_timeout(wait) else {
            break;
        };
        match event {
            Seen::Added(info, le) => {
                if let Ok(id) = info.Id() {
                    found.insert(id, (info, le));
                }
            }
            Seen::Changed(update) => {
                if let Ok(id) = update.Id()
                    && let Some((info, _)) = found.get(&id)
                {
                    let _ = info.Update(&update);
                }
            }
            Seen::Removed(update) => {
                if let Ok(id) = update.Id() {
                    found.remove(&id);
                }
            }
        }
    }
    for (watcher, token, updates, removals) in watchers {
        let _ = watcher.Stop();
        let _ = watcher.RemoveAdded(token);
        if let Some(t) = updates {
            let _ = watcher.RemoveUpdated(t);
        }
        if let Some(t) = removals {
            let _ = watcher.RemoveRemoved(t);
        }
    }
    for (info, le) in found.into_values() {
        if let Ok(row) = snapshot(info, le)
            && !row.id.is_empty()
        {
            devices.entry(row.id.clone()).or_insert(row);
        }
    }
    Ok(())
}

fn read_endpoint(id: &str) -> WinResult<DeviceInformation> {
    DeviceInformation::CreateFromIdAsyncWithKindAndAdditionalProperties(
        &HSTRING::from(id),
        &properties(),
        DeviceInformationKind::AssociationEndpoint,
    )?
    .join()
}

fn endpoint_filter(
    api: &IMMDeviceEnumerator,
    speaker: &IMMDevice,
    container: GUID,
) -> WinResult<Option<IKsControl>> {
    unsafe {
        let mut value = speaker
            .OpenPropertyStore(STGM_READ)?
            .GetValue(&PKEY_Device_ContainerId)?;
        let id = PropVariantToGUID(&value);
        let _ = PropVariantClear(&mut value);
        if id? != container {
            return Ok(None);
        }
        let topology: IDeviceTopology = speaker.Activate(CLSCTX_ALL, None)?;
        let id = topology.GetConnector(0)?.GetDeviceIdConnectedTo()?;
        let adapter = api.GetDevice(PCWSTR(id.0));
        CoTaskMemFree(Some(id.0.cast()));
        adapter?.Activate(CLSCTX_ALL, None).map(Some)
    }
}

fn filters(container: GUID) -> WinResult<Vec<IKsControl>> {
    // A name is not an identity. Use the association endpoint's parent
    // container to select only the audio filters for this physical device.
    let mut filters = vec![];
    unsafe {
        let api: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let endpoints = api.EnumAudioEndpoints(
            eAll,
            DEVICE_STATE(
                DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0 | DEVICE_STATE_NOTPRESENT.0,
            ),
        )?;
        for i in 0..endpoints.GetCount()? {
            if let Ok(speaker) = endpoints.Item(i)
                && let Ok(Some(ks)) = endpoint_filter(&api, &speaker, container)
            {
                filters.push(ks);
            }
        }
    }
    Ok(filters)
}

fn pair(info: &DeviceInformation) -> Result<(), String> {
    use DevicePairingResultStatus as S;
    // Ask Windows to perform the appropriate confirmation/PIN ceremony. Never
    // auto-accept requests from a discovery event.
    let status = info
        .Pairing()
        .and_then(|p| p.PairAsync())
        .and_then(|o| o.join())
        .and_then(|p| p.Status())
        .map_err(|e| format!("无法发起蓝牙配对，{e}"))?;
    match status {
        S::Paired | S::AlreadyPaired => Ok(()),
        S::PairingCanceled | S::RejectedByHandler => Err("配对已取消".into()),
        S::AuthenticationTimeout => Err("配对已超时，请在设备上确认后重试".into()),
        S::AuthenticationFailure => Err("配对验证失败，请检查配对码".into()),
        S::AccessDenied | S::AuthenticationNotAllowed => Err("Windows 未允许与此设备配对".into()),
        S::ConnectionRejected => Err("设备拒绝配对，请重新进入配对模式".into()),
        S::NoSupportedProfiles => Err("此设备没有 Windows 支持的蓝牙服务".into()),
        _ => Err(format!(
            "配对未成功，请确认设备处于配对模式（{}）",
            status.0
        )),
    }
}

fn audio_request(controller: &IKsControl, connect: bool) -> WinResult<()> {
    let op = if connect {
        KSPROPERTY_ONESHOT_RECONNECT
    } else {
        KSPROPERTY_ONESHOT_DISCONNECT
    };
    let mut property = KSIDENTIFIER::default();
    property.Anonymous.Anonymous = KSIDENTIFIER_0_0 {
        Set: KSPROPSETID_BtAudio,
        Id: op.0 as u32,
        Flags: KSPROPERTY_TYPE_GET,
    };
    let mut returned = 0;
    unsafe {
        controller.KsProperty(
            &property,
            size_of::<KSIDENTIFIER>() as u32,
            std::ptr::null_mut(),
            0,
            &mut returned,
        )
    }
}

// Some classic headsets retain their ACL link after the audio endpoint stops.
// Target the paired audio device on the matching radio, without removing its
// pairing or changing any installed profiles.
fn disconnect_link(id: &str) -> Result<(), String> {
    use windows::Win32::{Devices::Bluetooth::*, Foundation::HANDLE, System::IO::DeviceIoControl};
    use windows::core::Owned;
    // bthioctl.h: BTH_CTL(BTH_IOCTL_BASE + 0x03).
    const IOCTL_BTH_DISCONNECT_DEVICE: u32 = 0x0041_000c;
    let address = BluetoothDevice::FromIdAsync(&HSTRING::from(id))
        .and_then(|op| op.join())
        .and_then(|d| d.BluetoothAddress())
        .map_err(|e| e.to_string())?;
    if address == 0 {
        return Err("无法确定蓝牙设备地址".into());
    }
    let args = BLUETOOTH_FIND_RADIO_PARAMS {
        dwSize: size_of::<BLUETOOTH_FIND_RADIO_PARAMS>() as u32,
    };
    let mut handle = HANDLE::default();
    unsafe {
        let search =
            Owned::new(BluetoothFindFirstRadio(&args, &mut handle).map_err(|e| e.to_string())?);
        loop {
            let radio = Owned::new(handle);
            let mut details = BLUETOOTH_DEVICE_INFO {
                dwSize: size_of::<BLUETOOTH_DEVICE_INFO>() as u32,
                ..Default::default()
            };
            details.Address.Anonymous.ullLong = address;
            if BluetoothGetDeviceInfo(Some(*radio), &mut details) == 0
                && details.fConnected.as_bool()
                && details.fAuthenticated.as_bool()
            {
                let mut bytes = 0;
                return DeviceIoControl(
                    *radio,
                    IOCTL_BTH_DISCONNECT_DEVICE,
                    Some((&raw const address).cast()),
                    size_of::<u64>() as u32,
                    None,
                    0,
                    Some(&mut bytes),
                    None,
                )
                .map_err(|e| format!("无法断开蓝牙音频，{e}"));
            }
            if BluetoothFindNextRadio(*search, &mut handle).is_err() {
                break;
            }
        }
    }
    Err("未找到对应的蓝牙音频连接".into())
}

fn has_state(id: &str, connected: bool, timeout: Duration) -> bool {
    let stop = Instant::now() + timeout;
    loop {
        let status = read_endpoint(id).and_then(|i| property(&i, CONNECTED)?.GetBoolean());
        if status.ok() == Some(connected) {
            return true;
        }
        if Instant::now() >= stop {
            return false;
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

fn change_audio(d: &Device, connect: bool) -> Result<(), String> {
    let controllers = d
        .container
        .and_then(|id| filters(id).ok())
        .unwrap_or_default();
    let mut accepted = false;
    for ks in &controllers {
        accepted |= audio_request(ks, connect).is_ok();
    }
    drop(controllers);
    // A successful IKsControl request means only that the driver will try.
    if connect {
        if !accepted {
            return Err("找不到可连接的蓝牙音频端点，请检查设备和音频驱动".into());
        }
        if has_state(&d.id, true, Duration::from_secs(12)) {
            return Ok(());
        }
        return Err("音频设备未连接，请确认设备已开机且未连接到其他主机".into());
    }
    if accepted && has_state(&d.id, false, Duration::from_secs(3)) {
        return Ok(());
    }
    let result = disconnect_link(&d.id);
    if has_state(&d.id, false, Duration::from_secs(4)) {
        return Ok(());
    }
    result?;
    Err("音频设备仍处于连接状态".into())
}

fn change_le(id: &str, connect: bool) -> Result<(), String> {
    // A pending MaintainConnection lives indefinitely. Release our request on
    // timeout so bringing a peripheral nearby later cannot wake it unexpectedly.
    let old = SESSIONS.lock().map_err(|_| "无法读取蓝牙会话")?.remove(id);
    if let Some(session) = old {
        let _ = session.SetMaintainConnection(false);
        let _ = session.Close();
    } else if !connect {
        return Err("此设备的连接由系统管理".into());
    }
    if !connect {
        return if has_state(id, false, Duration::from_secs(5)) {
            Ok(())
        } else {
            Err("已释放本应用的连接，系统或其他应用仍在使用此设备".into())
        };
    }
    let session = BluetoothDeviceId::FromId(&HSTRING::from(id))
        .and_then(|d| GattSession::FromDeviceIdAsync(&d))
        .and_then(|o| o.join())
        .map_err(|e| format!("无法创建低功耗蓝牙会话，{e}"))?;
    if !session.CanMaintainConnection().unwrap_or(false) {
        return Err("该设备的连接由系统管理，请唤醒设备后重试".into());
    }
    session
        .SetMaintainConnection(true)
        .map_err(|e| format!("无法请求连接，{e}"))?;
    if !has_state(id, true, Duration::from_secs(10)) {
        let _ = session.SetMaintainConnection(false);
        let _ = session.Close();
        return Err("连接超时，请唤醒设备并靠近电脑".into());
    }
    SESSIONS
        .lock()
        .map_err(|_| "无法保存蓝牙会话")?
        .insert(id.to_owned(), session);
    Ok(())
}

impl Device {
    pub fn change(&self) -> Result<(), String> {
        static BUSY: Mutex<()> = Mutex::new(());
        let _guard = BUSY
            .try_lock()
            .map_err(|_| "正在处理另一项蓝牙操作，请稍后重试")?;
        if self.can_pair && !self.paired {
            return pair(&self.info);
        }
        if !self.can_connect && !self.can_disconnect {
            return Err("此设备的连接由系统管理".into());
        }
        // Preserve the direction of the user's click even if another process
        // changed the state while the popup was open.
        let current = read_endpoint(&self.id)
            .and_then(|i| snapshot(i, self.is_low_energy))
            .map_err(|e| format!("无法读取蓝牙设备状态，{e}"))?;
        if current.id != self.id || !current.paired || current.container != self.container {
            return Err("蓝牙设备已变化，请刷新后重试".into());
        }
        let connect = self.can_connect;
        if !connect
            && current.is_low_energy
            && SESSIONS.lock().is_ok_and(|s| s.contains_key(&current.id))
        {
            return change_le(&current.id, false);
        }
        if property(&current.info, CONNECTED)
            .and_then(|v| v.GetBoolean())
            .ok()
            == Some(connect)
        {
            return Ok(());
        }
        if (connect && !current.can_connect) || (!connect && !current.can_disconnect) {
            return Err("此设备的连接由系统管理".into());
        }
        if current.is_low_energy {
            change_le(&current.id, connect)
        } else {
            change_audio(&current, connect)
        }
    }
}

#[test]
fn bluetooth_short_identifiers_preserve_only_the_suffix() {
    for address in ["00:11:22:33:ab:CD", "00-11-22-33-AB-CD", "00112233abcd"] {
        assert_eq!(address_suffix(address).as_deref(), Some("ABCD"));
    }
    assert_eq!(address_suffix(""), None);
    assert_eq!(address_suffix("12:34"), None);
}

#[test]
fn bluetooth_actions_respect_status_and_transport() {
    // Classic headset, connected and disconnected.
    assert_eq!(actions(true, Some(true), false, true, false), (false, true));
    assert_eq!(
        actions(true, Some(false), false, true, false),
        (true, false)
    );
    // The OS owns existing mouse and keyboard links. Only release our own BLE session.
    assert_eq!(
        actions(true, Some(true), true, false, false),
        (false, false)
    );
    assert_eq!(
        actions(true, Some(true), false, false, false),
        (false, false)
    );
    assert_eq!(actions(true, Some(true), true, false, true), (false, true));
    assert_eq!(
        actions(true, Some(false), true, false, false),
        (true, false)
    );
}

#[test]
fn bluetooth_no_link_action_for_new_or_unknown_devices() {
    for le in [false, true] {
        assert_eq!(actions(false, Some(false), le, true, false), (false, false));
        assert_eq!(actions(true, None, le, true, true), (false, false));
    }
}

#[test]
#[ignore = "Read-only paired device topology; no connection requests"]
fn bluetooth_audio_topology() {
    crate::settings_data::com(|| {
        let rows = bluetooth(false)?;
        eprintln!("Paired count {}", rows.len());
        for d in rows {
            let fresh = read_endpoint(&d.id).and_then(|info| snapshot(info, d.is_low_energy))
                .map_err(|e| format!("无法回读蓝牙设备，{e}"))?;
            assert!(fresh.id == d.id && fresh.container == d.container && fresh.paired);
            assert!(has_state(&d.id, fresh.connected, Duration::from_secs(1)));
            let filter_count = d.container.and_then(|c| filters(c).ok()).map(|v| v.len());
            eprintln!("paired {} le {} audio {} connected {} can_connect {} can_disconnect {} filters {:?}",
                d.paired, d.is_low_energy, d.is_audio, d.connected,d.can_connect,d.can_disconnect, filter_count);
            assert!(d.paired && !d.id.is_empty());
        }
        Ok(())
    }).unwrap();
}
