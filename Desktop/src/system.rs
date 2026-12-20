use windows::{
    Devices::Radios::*,
    Networking::{Connectivity::NetworkInformation, NetworkOperators::*},
    Win32::{
        Devices::{Display::*, FunctionDiscovery::PKEY_Device_FriendlyName},
        Foundation::*,
        Graphics::Gdi::*,
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
        System::{
            Com::{StructuredStorage::*, *},
            Power::*,
            SystemInformation::*,
            SystemServices::*,
        },
        UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
    },
    core::{HSTRING, PCWSTR, PWSTR, w},
};
use winreg::{RegKey, enums::*};
type Res<T> = Result<T, Box<dyn std::error::Error>>;
const THEME: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";

pub fn broadcast() {
    unsafe {
        let _ = SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            WPARAM(0),
            LPARAM(w!("ImmersiveColorSet").as_ptr() as isize),
            SMTO_ABORTIFHUNG,
            150,
            None,
        );
    }
}
pub fn dark() -> bool {
    RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(THEME)
        .and_then(|k| k.get_value::<u32, _>("AppsUseLightTheme"))
        .unwrap_or(1)
        == 0
}
pub fn set_dark(on: bool) -> Res<()> {
    let k = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(THEME, KEY_SET_VALUE | KEY_QUERY_VALUE)?;
    let old = k.get_value::<u32, _>("AppsUseLightTheme")?;
    let value = u32::from(!on);
    k.set_value("AppsUseLightTheme", &value)?;
    if let Err(e) = k.set_value("SystemUsesLightTheme", &value) {
        let _ = k.set_value("AppsUseLightTheme", &old);
        return Err(e.into());
    }
    broadcast();
    Ok(())
}

pub fn time() -> String {
    let t = unsafe { GetLocalTime() };
    format!(
        "{}月{}日周{}  {:02}:{:02}",
        t.wMonth,
        t.wDay,
        ["日", "一", "二", "三", "四", "五", "六"][t.wDayOfWeek as usize],
        t.wHour,
        t.wMinute
    )
}
pub fn physical_memory() -> Option<(u64, u64)> {
    let mut m = MEMORYSTATUSEX {
        dwLength: size_of::<MEMORYSTATUSEX>() as _,
        ..Default::default()
    };
    unsafe { GlobalMemoryStatusEx(&mut m) }.ok()?;
    (m.ullTotalPhys > 0).then_some((m.ullAvailPhys, m.ullTotalPhys))
}
pub fn memory() -> String {
    let Some((free, total)) = physical_memory() else {
        return "不可用".into();
    };
    format!(
        "{:.1} GB 可用，共 {:.1} GB",
        free as f64 / 1073741824.,
        total as f64 / 1073741824.
    )
}
pub fn power_state() -> (&'static str, Option<u8>) {
    let mut p = SYSTEM_POWER_STATUS::default();
    if unsafe { GetSystemPowerStatus(&mut p) }.is_err() {
        return ("电源状态未知", None);
    }
    let supply = match p.ACLineStatus {
        1 => "已接通电源",
        0 => "使用电池",
        _ => "电源状态未知",
    };
    (
        supply,
        (p.BatteryLifePercent <= 100 && p.BatteryFlag != 128).then_some(p.BatteryLifePercent),
    )
}
pub fn power() -> String {
    let (supply, percent) = power_state();
    if let Some(percent) = percent {
        format!("{percent}% · {supply}")
    } else {
        supply.into()
    }
}
pub fn network_profile() -> (String, bool) {
    NetworkInformation::GetInternetConnectionProfile()
        .and_then(|p| {
            Ok((
                p.ProfileName()?.to_string_lossy(),
                p.IsWlanConnectionProfile().unwrap_or(false),
            ))
        })
        .unwrap_or_else(|_| ("未连接".into(), false))
}
pub fn ipv4() -> String {
    NetworkInformation::GetHostNames()
        .ok()
        .into_iter()
        .flatten()
        .filter_map(|h| {
            h.CanonicalName()
                .ok()?
                .to_string_lossy()
                .parse::<std::net::Ipv4Addr>()
                .ok()
        })
        .find(|ip| !ip.is_loopback() && !ip.is_link_local())
        .map(|ip| ip.to_string())
        .unwrap_or_else(|| "未分配".into())
}
pub async fn request_radio_access() -> Result<(), String> {
    // The first request can prompt the user. Initiate it from the UI thread.
    let access = Radio::RequestAccessAsync()
        .map_err(|e| e.to_string())?
        .await
        .map_err(|e| e.to_string())?;
    if access == RadioAccessStatus::Allowed {
        Ok(())
    } else {
        Err("Windows 未授权控制无线设备，请检查无线电权限".into())
    }
}

pub fn radio(wifi: bool, change: Option<bool>) -> Res<bool> {
    let kind = if wifi {
        RadioKind::WiFi
    } else {
        RadioKind::Bluetooth
    };
    let mut found = false;
    let mut enabled = false;
    for r in Radio::GetRadiosAsync()?.join()? {
        if r.Kind()? != kind {
            continue;
        }
        found = true;
        if let Some(on) = change {
            let requested = if on { RadioState::On } else { RadioState::Off };
            if r.SetStateAsync(requested)?.join()? != RadioAccessStatus::Allowed {
                return Err("Windows 未允许更改无线设备状态".into());
            }
            // SetStateAsync acknowledges a queued change, not a completed one.
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while r.State()? != requested {
                if std::time::Instant::now() >= deadline {
                    return Err("设备未完成切换，请检查飞行模式或硬件开关".into());
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
        enabled |= r.State()? == RadioState::On;
    }
    if !found {
        return Err("未检测到设备".into());
    }
    Ok(enabled)
}
pub fn hotspot(change: Option<bool>) -> Res<bool> {
    let profile = NetworkInformation::GetInternetConnectionProfile()?;
    let m = NetworkOperatorTetheringManager::CreateFromConnectionProfile(&profile)?;
    if let Some(on) = change {
        let result = if on {
            m.StartTetheringAsync()?
        } else {
            m.StopTetheringAsync()?
        }
        .join()?;
        if result.Status()? != TetheringOperationStatus::Success {
            return Err("无法更改移动热点，请检查网络连接和设备权限".into());
        }
    }
    Ok(m.TetheringOperationalState()? == TetheringOperationalState::On)
}

pub fn audio(input: bool, level: Option<u32>, mute: Option<bool>) -> Res<(u32, bool)> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let dev = e.GetDefaultAudioEndpoint(if input { eCapture } else { eRender }, eMultimedia)?;
        let ep: IAudioEndpointVolume = dev.Activate(CLSCTX_ALL, None)?;
        if let Some(v) = level {
            ep.SetMasterVolumeLevelScalar(v.min(100) as f32 / 100., std::ptr::null())?;
        }
        if let Some(b) = mute {
            ep.SetMute(b, std::ptr::null())?;
        }
        Ok((
            (ep.GetMasterVolumeLevelScalar()? * 100.).round() as u32,
            ep.GetMute()?.as_bool(),
        ))
    }
}
fn take_string(p: PWSTR) -> String {
    unsafe {
        let value = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        value
    }
}
pub fn devices(input: bool) -> Res<Vec<(String, String, bool)>> {
    unsafe {
        let e: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let flow = if input { eCapture } else { eRender };
        let selected = take_string(e.GetDefaultAudioEndpoint(flow, eMultimedia)?.GetId()?);
        let mut items = vec![];
        let all = e.EnumAudioEndpoints(flow, DEVICE_STATE_ACTIVE)?;
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            let id = take_string(d.GetId()?);
            let store = d.OpenPropertyStore(STGM_READ)?;
            let mut value = store.GetValue(&PKEY_Device_FriendlyName)?;
            let name = PropVariantToStringAlloc(&value).map(take_string);
            let _ = PropVariantClear(&mut value);
            if let Ok(name) = name {
                items.push((name, id.clone(), id == selected));
            }
        }
        Ok(items)
    }
}
pub fn set_default(id: &str) -> Res<()> {
    use crate::audio_policy::{IPolicyConfig, PolicyConfig};
    unsafe {
        let p: IPolicyConfig = CoCreateInstance(&PolicyConfig, None, CLSCTX_ALL)?;
        for role in [eMultimedia, eConsole] {
            p.SetDefaultEndpoint(&HSTRING::from(id), role)?;
        }
    }
    Ok(())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Setting {
    Volume,
    Microphone,
    Mouse,
    Wheel,
    Double,
    Speed,
    Delay,
    ScreenOff,
    Sleep,
    Hibernate,
    BatteryScreenOff,
    BatterySleep,
    BatteryHibernate,
    Brightness,
}
impl Setting {
    fn steps(self) -> Option<&'static [u32]> {
        match self {
            Self::Wheel => Some(&[1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, u32::MAX]),
            Self::Sleep
            | Self::ScreenOff
            | Self::Hibernate
            | Self::BatterySleep
            | Self::BatteryScreenOff
            | Self::BatteryHibernate => Some(&[
                0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 75, 90,
                105, 120, 150, 180, 240, 300, 360, 480, 720, 1440,
            ]),
            _ => None,
        }
    }
    pub fn slider_position(self, n: u32) -> f32 {
        if let Some(values) = self.steps() {
            let index = values
                .iter()
                .enumerate()
                .min_by_key(|(_, v)| v.abs_diff(n))
                .map_or(0, |(i, _)| i);
            return index as f32 / (values.len() - 1) as f32;
        }
        let (min, max, _) = self.range();
        (n.saturating_sub(min) as f32 / (max - min) as f32).min(1.)
    }
    pub fn slider_value(self, v: f32) -> u32 {
        let v = v.clamp(0., 1.);
        if let Some(values) = self.steps() {
            return values[(v * (values.len() - 1) as f32).round() as usize];
        }
        let (min, max, step) = self.range();
        (min + (v * (max - min) as f32 / step as f32).round() as u32 * step).clamp(min, max)
    }
    pub fn range(self) -> (u32, u32, u32) {
        match self {
            Self::Mouse => (1, 20, 1),
            Self::Wheel => (1, 12, 1),
            Self::Double => (200, 900, 50),
            Self::Speed => (0, 31, 1),
            Self::Delay => (0, 3, 1),
            Self::Sleep
            | Self::ScreenOff
            | Self::Hibernate
            | Self::BatterySleep
            | Self::BatteryScreenOff
            | Self::BatteryHibernate => (0, 1440, 1),
            _ => (0, 100, 1),
        }
    }
    pub fn access(self, set: Option<u32>) -> Res<u32> {
        let (min, max, _) = self.range();
        if let Some(n) = set
            && !(min..=max).contains(&n)
            && !(self == Self::Wheel && n == u32::MAX)
        {
            return Err("数值超出允许范围".into());
        }
        let (get, put) = match self {
            Self::Volume | Self::Microphone => {
                return Ok(audio(self == Self::Microphone, set, None)?.0);
            }
            Self::Double => unsafe {
                if let Some(n) = set {
                    SetDoubleClickTime(n)?;
                }
                return Ok(GetDoubleClickTime());
            },
            Self::Mouse => (SPI_GETMOUSESPEED, SPI_SETMOUSESPEED),
            Self::Wheel => (SPI_GETWHEELSCROLLLINES, SPI_SETWHEELSCROLLLINES),
            Self::Speed => (SPI_GETKEYBOARDSPEED, SPI_SETKEYBOARDSPEED),
            Self::Delay => (SPI_GETKEYBOARDDELAY, SPI_SETKEYBOARDDELAY),
            Self::ScreenOff
            | Self::Sleep
            | Self::Hibernate
            | Self::BatterySleep
            | Self::BatteryScreenOff
            | Self::BatteryHibernate => return timeout(self, set),
            Self::Brightness => return brightness(None, set),
        };
        unsafe {
            if let Some(n) = set {
                let (v, p) = if self == Self::Mouse {
                    (0, Some(n as usize as *mut _))
                } else {
                    (n, None)
                };
                SystemParametersInfoW(put, v, p, SPIF_UPDATEINIFILE | SPIF_SENDCHANGE)?;
            }
            let mut n = 0u32;
            SystemParametersInfoW(get, 0, Some((&raw mut n).cast()), Default::default())?;
            Ok(n)
        }
    }
}
fn timeout(setting: Setting, change: Option<u32>) -> Res<u32> {
    unsafe {
        let mut raw = std::ptr::null_mut();
        PowerGetActiveScheme(None, &mut raw).ok()?;
        if raw.is_null() {
            return Err("未找到活动电源计划".into());
        }
        let scheme = *raw;
        let _ = LocalFree(Some(HLOCAL(raw.cast())));
        use Setting::*;
        let dc = matches!(setting, BatterySleep | BatteryScreenOff | BatteryHibernate);
        let (group, key) = match setting {
            Sleep | BatterySleep => (GUID_SLEEP_SUBGROUP, GUID_STANDBY_TIMEOUT),
            Hibernate | BatteryHibernate => (GUID_SLEEP_SUBGROUP, GUID_HIBERNATE_TIMEOUT),
            _ => (GUID_VIDEO_SUBGROUP, GUID_VIDEO_POWERDOWN_TIMEOUT),
        };
        let mut seconds = 0;
        if dc {
            WIN32_ERROR(PowerReadDCValueIndex(
                None,
                Some(&scheme),
                Some(&group),
                Some(&key),
                &mut seconds,
            ))
            .ok()?;
        } else {
            PowerReadACValueIndex(None, Some(&scheme), Some(&group), Some(&key), &mut seconds)
                .ok()?;
        }
        if let Some(n) = change {
            let write = |value| {
                if dc {
                    WIN32_ERROR(PowerWriteDCValueIndex(
                        None,
                        &scheme,
                        Some(&group),
                        Some(&key),
                        value,
                    ))
                    .ok()
                } else {
                    PowerWriteACValueIndex(None, &scheme, Some(&group), Some(&key), value).ok()
                }
            };
            write(n * 60)?;
            if let Err(err) = PowerSetActiveScheme(None, Some(&scheme)).ok() {
                let _ = write(seconds);
                return Err(err.into());
            }
            return Ok(n);
        }
        Ok(seconds / 60)
    }
}
pub fn display() -> String {
    let mut m = DEVMODEW {
        dmSize: size_of::<DEVMODEW>() as _,
        ..Default::default()
    };
    if unsafe { EnumDisplaySettingsW(PCWSTR::null(), ENUM_CURRENT_SETTINGS, &mut m) }.as_bool() {
        format!(
            "{} × {}   ·   {} Hz",
            m.dmPelsWidth, m.dmPelsHeight, m.dmDisplayFrequency
        )
    } else {
        "主显示器".into()
    }
}
pub fn hdr(device: Option<crate::display::Device>, change: Option<bool>) -> Res<bool> {
    unsafe {
        let (mut count, mut modes) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut modes).ok()?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
        let mut data = vec![DISPLAYCONFIG_MODE_INFO::default(); modes as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut count,
            paths.as_mut_ptr(),
            &mut modes,
            data.as_mut_ptr(),
            None,
        )
        .ok()?;
        let mut states = vec![];
        for path in paths.into_iter().take(count as usize) {
            if let Some(device) = device {
                let mut source = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
                source.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                    size: size_of_val(&source) as _,
                    adapterId: path.sourceInfo.adapterId,
                    id: path.sourceInfo.id,
                };
                if DisplayConfigGetDeviceInfo(&mut source.header) != 0
                    || source.viewGdiDeviceName != device
                {
                    continue;
                }
            }
            let target = path.targetInfo;
            let mut info = DISPLAYCONFIG_GET_ADVANCED_COLOR_INFO::default();
            info.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_ADVANCED_COLOR_INFO,
                size: size_of_val(&info) as _,
                adapterId: target.adapterId,
                id: target.id,
            };
            if DisplayConfigGetDeviceInfo(&mut info.header) != 0 || info.Anonymous.value & 1 == 0 {
                continue;
            }
            let current = info.Anonymous.value & 2 != 0;
            if let Some(on) = change
                && current != on
            {
                let mut cfg = DISPLAYCONFIG_SET_ADVANCED_COLOR_STATE::default();
                cfg.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                    r#type: DISPLAYCONFIG_DEVICE_INFO_SET_ADVANCED_COLOR_STATE,
                    size: size_of_val(&cfg) as _,
                    ..info.header
                };
                cfg.Anonymous.value = on as u32;
                if DisplayConfigSetDeviceInfo(&cfg.header) != 0 {
                    return Err("显示器拒绝了 HDR 切换请求".into());
                }
            }
            states.push(change.unwrap_or(current));
        }
        if states.is_empty() {
            return Err("未连接支持 HDR 的显示器".into());
        }
        Ok(states.into_iter().all(|b| b))
    }
}
#[cfg(test)]
#[test]
#[ignore = "reads DDC/CI on the connected displays, never writes an attribute"]
fn live_brightness_probe() {
    let screens = crate::display::screens();
    assert!(!screens.is_empty());
    for (n, screen) in screens.iter().enumerate() {
        let mon = HMONITOR(screen.handle as _);
        let mut count = 0;
        let started = std::time::Instant::now();
        unsafe {
            GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &mut count).unwrap();
            if !(1..=32).contains(&count) {
                println!("monitor={n} physical={count}");
                continue;
            }
            let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
            GetPhysicalMonitorsFromHMONITOR(mon, &mut monitors).unwrap();
            for monitor in &monitors {
                let h = monitor.hPhysicalMonitor;
                let (mut low, mut level, mut high) = (0, 0, 0);
                let ok = GetMonitorBrightness(h, &mut low, &mut level, &mut high);
                let code = if ok == 0 { GetLastError().0 } else { 0 };
                let mut kind = MC_VCP_CODE_TYPE::default();
                let (mut current, mut max) = (0, 0);
                let vcp = GetVCPFeatureAndVCPFeatureReply(
                    h,
                    0x10,
                    Some(&mut kind),
                    &mut current,
                    Some(&mut max),
                );
                let vcp_code = if vcp == 0 { GetLastError().0 } else { 0 };
                println!(
                    "screen={n} primary={} physical={count} high_level={ok}:{low}/{level}/{high} error={code} vcp={vcp}:{current}/{max} set_parameter={} error={vcp_code} elapsed_ms={}",
                    screen.primary,
                    kind == MC_SET_PARAMETER,
                    started.elapsed().as_millis()
                );
            }
            DestroyPhysicalMonitors(&monitors).unwrap();
        }
    }
}
pub fn brightness(device: Option<crate::display::Device>, change: Option<u32>) -> Res<u32> {
    unsafe {
        let mon = if let Some(device) = device {
            let screen = crate::display::screens()
                .into_iter()
                .find(|s| s.device == device)
                .ok_or("显示器已断开")?;
            HMONITOR(screen.handle as _)
        } else {
            MonitorFromPoint(POINT::default(), MONITOR_DEFAULTTOPRIMARY)
        };
        let mut count = 0;
        GetNumberOfPhysicalMonitorsFromHMONITOR(mon, &mut count)?;
        if !(1..=32).contains(&count) {
            return Err("无法读取亮度".into());
        }
        let mut monitors = vec![PHYSICAL_MONITOR::default(); count as usize];
        GetPhysicalMonitorsFromHMONITOR(mon, &mut monitors)?;
        let h = monitors[0].hPhysicalMonitor;
        let (mut min, mut val, mut max) = (0, 0, 0);
        let result = if GetMonitorBrightness(h, &mut min, &mut val, &mut max) == 0 || max <= min {
            Err("显示器未提供 DDC/CI 亮度控制".into())
        } else if let Some(n) = change {
            if SetMonitorBrightness(
                h,
                min + ((max - min) as f64 * n as f64 / 100.).round() as u32,
            ) == 0
            {
                Err("无法修改亮度".into())
            } else {
                Ok(n)
            }
        } else {
            Ok(((val.saturating_sub(min) as f64 / (max - min) as f64) * 100.).round() as u32)
        };
        let _ = DestroyPhysicalMonitors(&monitors);
        result
    }
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub id: u32,
    pub name: String,
    pub target: Option<String>,
    pub title: String,
    pub text: String,
    pub created: i64,
}
fn notification_target(id: &str) -> Option<String> {
    if id.is_empty() || id.contains(['\\', '/', ':', '\0']) || id == "." || id == ".." {
        return None;
    }
    Some(format!(r"shell:AppsFolder\{id}"))
}
impl Notice {
    pub fn elapsed(&self, now: i64) -> String {
        let seconds = now.saturating_sub(self.created).max(0);
        match seconds {
            _ if self.created <= 0 => String::new(),
            0..60 => "刚刚".into(),
            60..3600 => format!("{} 分钟前", seconds / 60),
            3600..86400 => format!("{} 小时前", seconds / 3600),
            _ => format!("{} 天前", seconds / 86400),
        }
    }
}
pub fn notifications() -> Result<Vec<Notice>, String> {
    use windows::UI::Notifications::{Management::*, NotificationKinds};
    crate::settings_data::com(|| {
        let listener =
            UserNotificationListener::Current().map_err(|_| "无法连接 Windows 通知服务")?;
        if listener.GetAccessStatus().ok() != Some(UserNotificationListenerAccessStatus::Allowed) {
            return Err("需要获得读取 Windows 通知的权限".into());
        }
        let entries = listener
            .GetNotificationsAsync(NotificationKinds::Toast)
            .and_then(|op| op.join())
            .map_err(|_| "暂时无法读取通知，请刷新重试")?;
        let mut items = vec![];
        for event in entries {
            let Ok(id) = event.Id() else { continue };
            let Ok(elements) = event
                .Notification()
                .and_then(|n| n.Visual())
                .and_then(|v| v.GetBinding(&HSTRING::from("ToastGeneric")))
                .and_then(|b| b.GetTextElements())
            else {
                continue;
            };
            let mut lines = elements
                .into_iter()
                .filter_map(|t| t.Text().ok())
                .map(|s| s.to_string_lossy())
                .filter(|s| !s.trim().is_empty());
            let Some(title) = lines.next() else { continue };
            let text = lines.collect::<Vec<_>>().join("\n");
            let app = event.AppInfo().ok();
            let name = app
                .as_ref()
                .and_then(|a| a.DisplayInfo().and_then(|i| i.DisplayName()).ok())
                .map(|n| n.to_string_lossy())
                .filter(|n| !n.is_empty())
                .unwrap_or_else(|| "Windows".into());
            let target = app
                .and_then(|a| a.AppUserModelId().ok())
                .and_then(|id| notification_target(&id.to_string_lossy()));
            let created = event
                .CreationTime()
                .map_or(0, |t| t.UniversalTime / 10_000_000 - 11_644_473_600);
            items.push(Notice {
                id,
                name,
                target,
                title,
                text,
                created,
            });
        }
        items.sort_by_key(|n| std::cmp::Reverse((n.created, n.id)));
        Ok(items)
    })
}

#[test]
fn slider_steps_are_reversible_and_bounded() {
    use Setting::*;
    for setting in [
        Volume,
        Microphone,
        Mouse,
        Wheel,
        Double,
        Speed,
        Delay,
        ScreenOff,
        Sleep,
        Hibernate,
        BatteryScreenOff,
        BatterySleep,
        BatteryHibernate,
        Brightness,
    ] {
        let (min, max, step) = setting.range();
        let steps = setting
            .steps()
            .map(|v| v.to_vec())
            .unwrap_or_else(|| (min..=max).step_by(step as usize).collect());
        for n in steps {
            let f = setting.slider_position(n);
            assert!((0.0..=1.0).contains(&f));
            assert_eq!(setting.slider_value(f), n, "{setting:?}");
        }
        assert_eq!(setting.slider_value(-1.), min);
        assert_eq!(
            setting.slider_value(2.),
            if setting == Wheel { u32::MAX } else { max }
        );
    }
}
#[test]
fn notification_times_and_app_targets() {
    let n = Notice {
        id: 1,
        name: String::new(),
        target: None,
        title: String::new(),
        text: String::new(),
        created: 200,
    };
    for (seconds, text) in [
        (0, "刚刚"),
        (59, "刚刚"),
        (60, "1 分钟前"),
        (3600, "1 小时前"),
        (86400, "1 天前"),
    ] {
        assert_eq!(n.elapsed(n.created + seconds), text);
    }
    assert_eq!(
        notification_target("Vendor.App!App").as_deref(),
        Some(r"shell:AppsFolder\Vendor.App!App")
    );
    assert_eq!(notification_target(r"C:\program.exe"), None);
    assert_eq!(notification_target(""), None);
}
#[test]
fn reads_input_without_changing_it() {
    for s in [
        Setting::Mouse,
        Setting::Speed,
        Setting::Delay,
        Setting::Double,
    ] {
        let _ = s.access(None).unwrap();
        assert!(s.access(Some(u32::MAX)).is_err());
    }
}
