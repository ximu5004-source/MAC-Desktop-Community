use std::{
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Devices::WiFi::{
        WiFiAccessStatus, WiFiAdapter, WiFiAvailableNetwork, WiFiConnectionStatus,
        WiFiReconnectionKind,
    },
    Networking::Connectivity::NetworkAuthenticationType,
    Security::Credentials::PasswordCredential,
    Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_INVALID_PARAMETER, ERROR_INVALID_STATE, HANDLE},
        NetworkManagement::WiFi::*,
    },
    core::{GUID, HSTRING, PCWSTR},
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WifiAction {
    Disconnect,
    Connect,
    Password,
    System,
}

#[derive(Clone)]
pub struct Network {
    interface: GUID,
    ssid: Vec<u8>,
    bss: DOT11_BSS_TYPE,
    auth: DOT11_AUTH_ALGORITHM,
    secured: bool,
    pub name: String,
    pub profile: String,
    pub connected: bool,
    pub signal: u32,
}

struct Client(HANDLE);
impl Client {
    fn open() -> Result<Self, String> {
        let mut handle = HANDLE::default();
        let mut version = 0;
        check(unsafe { WlanOpenHandle(2, None, &mut version, &mut handle) })?;
        Ok(Self(handle))
    }

    // Read only the selected adapter. The internet profile may still be Ethernet.
    fn current(&self, interface: &GUID) -> Result<Option<WLAN_CONNECTION_ATTRIBUTES>, String> {
        let mut size = 0;
        let mut data = std::ptr::null_mut();
        let code = unsafe {
            WlanQueryInterface(
                self.0,
                interface,
                wlan_intf_opcode_current_connection,
                None,
                &mut size,
                &mut data,
                None,
            )
        };
        if code == ERROR_INVALID_STATE.0 {
            return Ok(None);
        }
        check(code)?;
        if data.is_null() {
            return Err("无法确认 Wi-Fi 连接状态".into());
        }
        // This opcode returns a single WLAN_CONNECTION_ATTRIBUTES, owned by wlanapi.
        let state = unsafe {
            let state = (size as usize >= size_of::<WLAN_CONNECTION_ATTRIBUTES>())
                .then(|| data.cast::<WLAN_CONNECTION_ATTRIBUTES>().read());
            WlanFreeMemory(data);
            state
        };
        state
            .map(Some)
            .ok_or_else(|| "无线网卡返回了不完整的连接状态".into())
    }

    fn available(
        &self,
        interface: GUID,
        mut visit: impl FnMut(&WLAN_AVAILABLE_NETWORK),
    ) -> Result<(), String> {
        unsafe {
            let mut available = std::ptr::null_mut();
            check(WlanGetAvailableNetworkList(
                self.0,
                &interface,
                0,
                None,
                &mut available,
            ))?;
            let networks = std::slice::from_raw_parts(
                (&raw const (*available).Network).cast::<WLAN_AVAILABLE_NETWORK>(),
                (*available).dwNumberOfItems as usize,
            );
            for network in networks {
                visit(network);
            }
            WlanFreeMemory(available.cast());
        }
        Ok(())
    }

    fn adapters(&self) -> Result<Vec<GUID>, String> {
        unsafe {
            let mut list = std::ptr::null_mut();
            check(WlanEnumInterfaces(self.0, None, &mut list))?;
            // The WLAN API returns a count followed by a variable-length array.
            let adapters = std::slice::from_raw_parts(
                (&raw const (*list).InterfaceInfo).cast::<WLAN_INTERFACE_INFO>(),
                (*list).dwNumberOfItems as usize,
            )
            .iter()
            .map(|i| i.InterfaceGuid)
            .collect();
            WlanFreeMemory(list.cast());
            Ok(adapters)
        }
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        unsafe {
            WlanCloseHandle(self.0, None);
        }
    }
}

const DENIED: &str = "无法访问 Wi-Fi，请检查 Windows 的位置和无线网络权限";
const TIMED_OUT: &str = "Wi-Fi 连接超时，请刷新后重试";
const UNAVAILABLE: &str = "未找到对应的 Wi-Fi 网络，请刷新后重试";
const SCAN_TIMEOUT: Duration = Duration::from_secs(12);
static BUSY: parking_lot::Mutex<()> = parking_lot::Mutex::new(());

fn check(code: u32) -> Result<(), String> {
    if code == 0 {
        Ok(())
    } else if code == ERROR_ACCESS_DENIED.0 {
        Err(DENIED.into())
    } else if code == ERROR_INVALID_PARAMETER.0 {
        Err("无线网卡或连接配置已更改，请刷新后重试".into())
    } else {
        Err(std::io::Error::from_raw_os_error(code as i32).to_string())
    }
}

fn winrt_error(err: windows::core::Error) -> String {
    // Authentication errors should never echo arbitrary data from the credential provider.
    match err.code().0 as u32 {
        0x80070005 => DENIED.to_owned(),
        0x80070057 => "无法使用此连接配置，请检查密码和网络安全类型".into(),
        code => format!("Windows 无法完成 Wi-Fi 操作（0x{code:08X}）"),
    }
}

fn scan_result<T>(
    rx: mpsc::Receiver<windows::core::Result<T>>,
    deadline: Instant,
    cancel: impl FnOnce(),
) -> Result<T, String> {
    rx.recv_timeout(deadline.saturating_duration_since(Instant::now()))
        .map_err(|_| {
            cancel();
            "Wi-Fi 扫描超时，请刷新后重试"
        })?
        .map_err(winrt_error)
}

fn wifi_adapters(deadline: Instant) -> Result<Vec<WiFiAdapter>, String> {
    let access = WiFiAdapter::RequestAccessAsync().map_err(winrt_error)?;
    let (tx, rx) = mpsc::channel();
    access
        .when(move |result| {
            let _ = tx.send(result);
        })
        .map_err(winrt_error)?;
    if scan_result(rx, deadline, || {
        let _ = access.Cancel();
    })? != WiFiAccessStatus::Allowed
    {
        return Err(DENIED.into());
    }
    let adapters = WiFiAdapter::FindAllAdaptersAsync().map_err(winrt_error)?;
    let (tx, rx) = mpsc::channel();
    adapters
        .when(move |result| {
            let _ = tx.send(result.map(|adapters| adapters.into_iter().collect()));
        })
        .map_err(winrt_error)?;
    scan_result(rx, deadline, || {
        let _ = adapters.Cancel();
    })
}

fn scan(adapter: &WiFiAdapter, deadline: Instant) -> Result<(), String> {
    let scan = adapter.ScanAsync().map_err(winrt_error)?;
    let (tx, rx) = mpsc::channel();
    scan.when(move |result| {
        let _ = tx.send(result);
    })
    .map_err(winrt_error)?;
    scan_result(rx, deadline, || {
        let _ = scan.Cancel();
    })
}

// Explicit refresh only. Opening a panel or updating a readout uses the WLAN cache.
pub fn scan_networks() -> Result<Vec<Network>, String> {
    let _operation = BUSY.try_lock().ok_or("Wi-Fi 正忙，请稍候")?;
    let deadline = Instant::now() + SCAN_TIMEOUT;
    let mut result = Err("未找到无线网卡，请检查 Wi-Fi 开关".to_owned());
    for adapter in wifi_adapters(deadline)? {
        result = result.or(scan(&adapter, deadline));
        if Instant::now() >= deadline {
            break;
        }
    }
    result?;
    networks()
}

pub fn networks() -> Result<Vec<Network>, String> {
    let client = Client::open()?;
    let mut result = Vec::new();
    let mut error = None;
    for interface in client.adapters()? {
        if let Err(e) = client.available(interface, |network| {
            if let Some(row) = Network::read(interface, network) {
                result.push(row);
            }
        }) {
            error = Some(e);
        }
    }
    if result.is_empty()
        && let Some(message) = error
    {
        return Err(message);
    }
    result.sort_by_key(|n| {
        (
            !n.connected,
            n.profile.is_empty(),
            std::cmp::Reverse(n.signal),
        )
    });
    let mut names = std::collections::HashSet::new();
    result.retain(|n| names.insert(n.ssid.clone()));
    Ok(result)
}

fn ssid_bytes(ssid: &DOT11_SSID) -> &[u8] {
    ssid.ucSSID
        .get(..ssid.uSSIDLength as usize)
        .unwrap_or_default()
}

fn profile_name(network: &WLAN_AVAILABLE_NETWORK) -> String {
    // strProfileName is a NUL-terminated string, not a zero-padded buffer.
    // Garbage after the first NUL must never turn a new network into a saved one.
    if network.dwFlags & WLAN_AVAILABLE_NETWORK_HAS_PROFILE == 0 {
        return String::new();
    }
    let buf = &network.strProfileName;
    buf.iter()
        .position(|c| *c == 0)
        .and_then(|end| String::from_utf16(&buf[..end]).ok())
        .unwrap_or_default()
}

impl Network {
    fn read(interface: GUID, row: &WLAN_AVAILABLE_NETWORK) -> Option<Self> {
        let ssid = ssid_bytes(&row.dot11Ssid);
        if ssid.is_empty() {
            return None;
        }
        Some(Self {
            interface,
            ssid: ssid.to_vec(),
            bss: row.dot11BssType,
            auth: row.dot11DefaultAuthAlgorithm,
            secured: row.bSecurityEnabled.as_bool(),
            name: String::from_utf8_lossy(ssid).into_owned(),
            profile: profile_name(row),
            signal: row.wlanSignalQuality.min(100),
            connected: row.dwFlags & WLAN_AVAILABLE_NETWORK_CONNECTED != 0,
        })
    }

    pub fn same_target(&self, other: &Self) -> bool {
        self.interface == other.interface
            && self.ssid == other.ssid
            && self.auth == other.auth
            && self.bss == other.bss
            && self.secured == other.secured
    }

    pub fn action(&self) -> WifiAction {
        if self.connected {
            WifiAction::Disconnect
        } else if !self.profile.is_empty() {
            WifiAction::Connect
        } else if self.can_enter_password() {
            WifiAction::Password
        } else if self.winrt_auth().is_some() {
            WifiAction::Connect
        } else {
            WifiAction::System
        }
    }

    pub fn can_enter_password(&self) -> bool {
        matches!(
            self.winrt_auth(),
            Some(
                NetworkAuthenticationType::WpaPsk
                    | NetworkAuthenticationType::RsnaPsk
                    | NetworkAuthenticationType::Wpa3Sae
            )
        )
    }

    fn winrt_auth(&self) -> Option<NetworkAuthenticationType> {
        use NetworkAuthenticationType as Auth;
        if self.bss != dot11_BSS_type_infrastructure
            || self.name.as_bytes() != self.ssid
            || self.ssid.contains(&0)
        {
            return None;
        }
        match self.auth {
            DOT11_AUTH_ALGO_80211_OPEN if !self.secured => Some(Auth::Open80211),
            DOT11_AUTH_ALGO_OWE => Some(Auth::Owe),
            DOT11_AUTH_ALGO_WPA_PSK => Some(Auth::WpaPsk),
            DOT11_AUTH_ALGO_RSNA_PSK => Some(Auth::RsnaPsk),
            DOT11_AUTH_ALGO_WPA3_SAE => Some(Auth::Wpa3Sae),
            _ => None,
        }
    }

    fn matches_connection(&self, state: &WLAN_CONNECTION_ATTRIBUTES) -> bool {
        let wlan = &state.wlanAssociationAttributes;
        state.isState == wlan_interface_state_connected
            && self.ssid == ssid_bytes(&wlan.dot11Ssid)
            && self.bss == wlan.dot11BssType
            && self.secured == state.wlanSecurityAttributes.bSecurityEnabled.as_bool()
    }

    fn saved_parameters(&self, profile: &HSTRING) -> WLAN_CONNECTION_PARAMETERS {
        WLAN_CONNECTION_PARAMETERS {
            wlanConnectionMode: wlan_connection_mode_profile,
            strProfile: PCWSTR(profile.as_ptr()),
            dot11BssType: self.bss,
            ..Default::default()
        }
    }

    // Called only on a background worker. The native API only queues requests, so
    // do not report success until this adapter has reached the requested state.
    pub fn change(&self, password: Option<&str>) -> Result<(), String> {
        if self.connected && password.is_some() {
            return Err("此网络已经连接，请刷新网络列表".into());
        }
        if !self.connected && (self.profile.is_empty() || password.is_some()) {
            self.check_password(password)?;
        }
        let _operation = BUSY.try_lock().ok_or("Wi-Fi 正忙，请稍候")?;
        let client = Client::open()?;
        let current = client.current(&self.interface)?;
        let active = current.as_ref().is_some_and(|s| self.matches_connection(s));
        if self.connected {
            // WlanDisconnect operates on the entire adapter. A stale row must
            // not disconnect a different network chosen elsewhere.
            if !active {
                return Err("此网络已不再连接，请刷新网络列表".into());
            }
            check(unsafe { WlanDisconnect(client.0, &self.interface, None) })?;
        } else if active {
            return Ok(());
        } else if !self.profile.is_empty() && password.is_none() {
            let profile = HSTRING::from(&self.profile);
            let params = self.saved_parameters(&profile);
            check(unsafe { WlanConnect(client.0, &self.interface, &params, None) })?;
        } else {
            self.connect_new(password)?;
        }

        let deadline = Instant::now() + Duration::from_secs(if self.connected { 6 } else { 15 });
        loop {
            let state = client.current(&self.interface)?;
            if self.connected {
                if state.is_none()
                    || state.is_some_and(|s| s.isState == wlan_interface_state_disconnected)
                {
                    return Ok(());
                }
            } else if state.as_ref().is_some_and(|s| self.matches_connection(s)) {
                return Ok(());
            }
            if Instant::now() >= deadline {
                return Err(if self.connected {
                    "Wi-Fi 尚未断开，请刷新后重试"
                } else if !self.profile.is_empty() {
                    "无法连接，请检查网络状态或重新输入密码"
                } else {
                    TIMED_OUT
                }
                .into());
            }
            thread::sleep(Duration::from_millis(250));
        }
    }

    fn find_network(&self) -> Result<(WiFiAdapter, WiFiAvailableNetwork), String> {
        let auth = self
            .winrt_auth()
            .ok_or("此网络需要通过 Windows 完成身份验证")?;
        let deadline = Instant::now() + SCAN_TIMEOUT;
        let adapter = wifi_adapters(deadline)?
            .into_iter()
            .find(|a| {
                a.NetworkAdapter().and_then(|n| n.NetworkAdapterId()).ok() == Some(self.interface)
            })
            .ok_or("找不到所选无线网卡，请检查 Wi-Fi 开关")?;

        scan(&adapter, deadline)?;
        let available = adapter
            .NetworkReport()
            .and_then(|report| report.AvailableNetworks())
            .map_err(winrt_error)?;
        // Never send credentials to a same-name AP with a different auth type.
        let network = available
            .into_iter()
            .filter(|net| {
                net.Ssid()
                    .is_ok_and(|name| name.to_string_lossy() == self.name)
                    && net
                        .SecuritySettings()
                        .and_then(|security| security.NetworkAuthenticationType())
                        .ok()
                        == Some(auth)
            })
            .max_by_key(|net| net.SignalBars().unwrap_or_default())
            .ok_or(UNAVAILABLE)?;
        Ok((adapter, network))
    }

    fn connect_new(&self, password: Option<&str>) -> Result<(), String> {
        let (adapter, network) = self.find_network()?;
        let mode = WiFiReconnectionKind::Automatic;
        let op = if let Some(password) = password {
            let credential = PasswordCredential::new().map_err(winrt_error)?;
            credential
                .SetPassword(&HSTRING::from(password))
                .map_err(winrt_error)?;
            adapter.ConnectWithPasswordCredentialAsync(&network, mode, &credential)
        } else {
            adapter.ConnectAsync(&network, mode)
        }
        .map_err(winrt_error)?;
        let (tx, rx) = mpsc::channel();
        op.when(move |result| {
            let _ = tx.send(result.and_then(|r| r.ConnectionStatus()));
        })
        .map_err(winrt_error)?;
        let status = rx
            .recv_timeout(Duration::from_secs(25))
            .map_err(|_| {
                let _ = op.Cancel();
                TIMED_OUT
            })?
            .map_err(winrt_error)?;
        connection_result(status)
    }

    fn check_password(&self, password: Option<&str>) -> Result<(), String> {
        if self.can_enter_password() {
            let key = password
                .filter(|key| !key.is_empty())
                .ok_or("请输入 Wi-Fi 密码")?;
            let sae = self.auth == DOT11_AUTH_ALGO_WPA3_SAE;
            let hex_psk = !sae && key.len() == 64 && key.bytes().all(|b| b.is_ascii_hexdigit());
            if key.contains('\0') || (!hex_psk && (key.len() > 63 || (!sae && key.len() < 8))) {
                return Err(if sae {
                    "请检查 WPA3 密码格式"
                } else {
                    "请检查 Wi-Fi 密码，应为 8 至 63 字节或 64 位十六进制密钥"
                }
                .into());
            }
        } else if password.is_some() || self.winrt_auth().is_none() {
            return Err("此网络需要通过 Windows 完成身份验证".into());
        }
        Ok(())
    }
}

fn connection_result(status: WiFiConnectionStatus) -> Result<(), String> {
    use WiFiConnectionStatus as Status;
    match status {
        Status::Success => Ok(()),
        Status::InvalidCredential => Err("Wi-Fi 密码不正确，请重新输入".into()),
        Status::NetworkNotAvailable => Err(UNAVAILABLE.into()),
        Status::Timeout => Err(TIMED_OUT.into()),
        Status::AccessRevoked => Err(DENIED.into()),
        Status::UnsupportedAuthenticationProtocol => Err("该认证类型需要通过 Windows 连接".into()),
        _ => Err("未能连接到 Wi-Fi，请检查密码和网络状态".into()),
    }
}

#[cfg(test)]
pub(crate) fn test_personal_network() -> Network {
    let name = "工作室 Wi-Fi";
    Network {
        interface: GUID::zeroed(),
        ssid: name.as_bytes().to_owned(),
        bss: dot11_BSS_type_infrastructure,
        auth: DOT11_AUTH_ALGO_RSNA_PSK,
        secured: true,
        name: name.to_owned(),
        profile: String::new(),
        connected: false,
        signal: 93,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_scan_cancels_without_waiting_for_a_driver() {
        let (_tx, rx) = mpsc::channel::<windows::core::Result<()>>();
        let mut cancelled = false;
        assert!(scan_result(rx, Instant::now(), || cancelled = true).is_err());
        assert!(cancelled);
        assert_eq!(test_personal_network().action(), WifiAction::Password);
    }

    fn row(auth: DOT11_AUTH_ALGORITHM) -> WLAN_AVAILABLE_NETWORK {
        let mut row = WLAN_AVAILABLE_NETWORK {
            dot11BssType: dot11_BSS_type_infrastructure,
            dot11DefaultAuthAlgorithm: auth,
            bSecurityEnabled: (auth != DOT11_AUTH_ALGO_80211_OPEN).into(),
            ..Default::default()
        };
        row.dot11Ssid.ucSSID[..4].copy_from_slice(b"wifi");
        row.dot11Ssid.uSSIDLength = 4;
        row
    }

    fn network(row: &WLAN_AVAILABLE_NETWORK) -> Network {
        Network::read(GUID::zeroed(), row).unwrap()
    }

    #[test]
    fn profile_follows_flags_and_ends_at_the_first_nul() {
        let mut r = row(DOT11_AUTH_ALGO_RSNA_PSK);
        r.strProfileName.fill(42);
        r.strProfileName[0] = 0;
        assert_eq!(network(&r).action(), WifiAction::Password);
        r.dwFlags = WLAN_AVAILABLE_NETWORK_HAS_PROFILE;
        assert_eq!(network(&r).action(), WifiAction::Password);
        r.strProfileName[..4].copy_from_slice(&[97, 98, 99, 0]);
        let n = network(&r);
        assert_eq!(n.profile, "abc");
        assert_eq!(n.action(), WifiAction::Connect);
        let profile = HSTRING::from(&n.profile);
        let p = n.saved_parameters(&profile);
        assert_eq!(p.dot11BssType, dot11_BSS_type_infrastructure);
        assert_eq!(p.strProfile.0, profile.as_ptr());
        assert_eq!(p.wlanConnectionMode, wlan_connection_mode_profile);
        r.dwFlags = 0;
        assert!(network(&r).profile.is_empty());
        r.dwFlags = WLAN_AVAILABLE_NETWORK_CONNECTED;
        assert_eq!(network(&r).action(), WifiAction::Disconnect);
    }

    #[test]
    fn new_networks_never_guess_authentication_from_an_ssid() {
        for auth in [
            DOT11_AUTH_ALGO_WPA_PSK,
            DOT11_AUTH_ALGO_RSNA_PSK,
            DOT11_AUTH_ALGO_WPA3_SAE,
        ] {
            let n = network(&row(auth));
            assert_eq!(n.action(), WifiAction::Password);
            assert!(n.check_password(None).is_err());
            assert!(n.check_password(Some("     abc")).is_ok());
            assert!(n.check_password(Some("abc\0defg")).is_err());
            assert!(n.check_password(Some(&"A".repeat(63))).is_ok());
            assert_eq!(
                n.check_password(Some(&"A".repeat(64))).is_ok(),
                auth != DOT11_AUTH_ALGO_WPA3_SAE
            );
            assert!(n.check_password(Some(&"z".repeat(64))).is_err());
        }
        let personal = network(&row(DOT11_AUTH_ALGO_RSNA_PSK));
        assert!(personal.check_password(Some("1234567")).is_err());
        for auth in [DOT11_AUTH_ALGO_80211_OPEN, DOT11_AUTH_ALGO_OWE] {
            let n = network(&row(auth));
            assert_eq!(n.action(), WifiAction::Connect);
            assert!(n.check_password(None).is_ok());
            assert!(n.check_password(Some("dontsend")).is_err());
            assert!(!personal.same_target(&n));
        }
        for auth in [
            DOT11_AUTH_ALGO_RSNA,
            DOT11_AUTH_ALGO_WPA3_ENT,
            DOT11_AUTH_ALGO_80211_SHARED_KEY,
        ] {
            assert_eq!(network(&row(auth)).action(), WifiAction::System);
        }
        let mut wep = row(DOT11_AUTH_ALGO_80211_OPEN);
        wep.bSecurityEnabled = true.into();
        assert_eq!(network(&wep).action(), WifiAction::System);
    }

    #[test]
    fn stale_rows_and_lossy_names_do_not_target_another_network() {
        let mut r = row(DOT11_AUTH_ALGO_RSNA_PSK);
        let n = network(&r);
        let mut state = WLAN_CONNECTION_ATTRIBUTES {
            isState: wlan_interface_state_connected,
            wlanAssociationAttributes: WLAN_ASSOCIATION_ATTRIBUTES {
                dot11BssType: r.dot11BssType,
                dot11Ssid: r.dot11Ssid,
                ..Default::default()
            },
            wlanSecurityAttributes: WLAN_SECURITY_ATTRIBUTES {
                bSecurityEnabled: true.into(),
                dot11AuthAlgorithm: r.dot11DefaultAuthAlgorithm,
                ..Default::default()
            },
            ..Default::default()
        };
        assert!(n.matches_connection(&state));
        state.wlanAssociationAttributes.dot11Ssid.ucSSID[0] = b'W';
        assert!(!n.matches_connection(&state));
        r.dot11Ssid.ucSSID[0] = 0xFF;
        assert_eq!(network(&r).action(), WifiAction::System);
        let mut other = n.clone();
        other.interface = GUID::from_u128(1);
        assert!(!n.same_target(&other));
    }

    #[test]
    fn only_a_successful_authentication_can_proceed_to_verification() {
        assert!(connection_result(WiFiConnectionStatus::Success).is_ok());
        for status in [
            WiFiConnectionStatus::AccessRevoked,
            WiFiConnectionStatus::InvalidCredential,
            WiFiConnectionStatus::NetworkNotAvailable,
            WiFiConnectionStatus::Timeout,
            WiFiConnectionStatus::UnsupportedAuthenticationProtocol,
            WiFiConnectionStatus::UnspecifiedFailure,
        ] {
            assert!(connection_result(status).is_err());
        }
    }

    #[test]
    #[ignore = "requires a Wi-Fi adapter and location permission; scans without connecting"]
    fn read_wifi_endpoints() -> Result<(), String> {
        let client = Client::open()?;
        let ids = client.adapters()?;
        let mut stale_tail = 0;
        let mut active = 0;
        for id in &ids {
            if client.current(id)?.is_some() {
                active += 1;
            }
            client.available(*id, |row| {
                if row.strProfileName[0] == 0 && row.strProfileName.iter().any(|&x| x != 0) {
                    stale_tail += 1;
                }
            })?;
        }
        let rows = scan_networks()?;
        let secured = rows
            .iter()
            .filter(|n| n.action() == WifiAction::Password)
            .count();
        let saved = rows.iter().filter(|n| !n.profile.is_empty()).count();
        eprintln!(
            "adapters={} active={active} nearby={} saved={saved} password={secured} nonzero_tail={stale_tail}",
            ids.len(),
            rows.len()
        );
        let target = rows
            .iter()
            .find(|n| n.winrt_auth().is_some())
            .ok_or(UNAVAILABLE)?;
        let _ = target.find_network()?;
        Ok(())
    }
}
