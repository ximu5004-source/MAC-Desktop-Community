use super::*;
use windows::{
    Security::Credentials::UI::{
        UserConsentVerifier, UserConsentVerifierAvailability as Availability,
    },
    Win32::{
        NetworkManagement::WindowsFirewall::*,
        System::{SecurityCenter::*, UpdateAgent::*},
    },
    core::BSTR,
};

fn hello() -> &'static str {
    match UserConsentVerifier::CheckAvailabilityAsync().and_then(|o| o.join()) {
        Ok(Availability::Available) => "可用",
        Ok(Availability::DeviceNotPresent) => "未检测到兼容设备",
        Ok(Availability::NotConfiguredForUser) => "当前用户尚未设置",
        Ok(Availability::DisabledByPolicy) => "已由组织策略禁用",
        Ok(Availability::DeviceBusy) => "设备正在使用",
        _ => "暂时无法读取",
    }
}
mod recent;
const PRIVACY: &[(&str, &str, &str)] = &[
    ("位置", "location", "location"),
    ("相机", "webcam", "webcam"),
    ("麦克风", "microphone", "microphone"),
    (
        "屏幕截图和录制",
        "graphicsCaptureProgrammatic",
        "graphicscaptureprogrammatic",
    ),
    (
        "截图边框",
        "graphicsCaptureWithoutBorder",
        "graphicscapturewithoutborder",
    ),
    ("通知", "userNotificationListener", "notifications"),
    ("任务", "userDataTasks", "tasks"),
    ("消息", "chat", "messaging"),
    ("电话呼叫", "phoneCall", "phonecalls"),
    ("音乐库", "musicLibrary", "musiclibrary"),
    ("下载文件夹", "downloadsFolder", "downloadsfolder"),
    ("应用诊断", "appDiagnostics", "appdiagnostics"),
    ("无线电", "radios", "radios"),
    ("眼动跟踪", "gazeInput", "eyetracker"),
    ("账户信息", "userAccountInformation", "accountinfo"),
    ("联系人", "contacts", "contacts"),
    ("日历", "appointments", "calendar"),
    ("通话记录", "phoneCallHistory", "callhistory"),
    ("电子邮件", "email", "email"),
    ("文档", "documentsLibrary", "documents"),
    ("图片", "picturesLibrary", "pictures"),
    ("视频", "videosLibrary", "videos"),
    ("文件系统", "broadFileSystemAccess", "broadfilesystemaccess"),
];
pub(super) fn focus(route: &str) -> Option<&'static str> {
    let id = route.strip_prefix("ms-settings:privacy-")?;
    PRIVACY
        .iter()
        .find(|(_, _, page)| *page == id)
        .map(|(label, _, _)| *label)
}

fn permissions(s: &mut Sheet) {
    let now = chrono::Utc::now().timestamp();
    s.note = "显示当前账户的权限记录。最近 7 天仅列出 Windows 留有时间的应用，每个应用显示最近一次。组织策略和单独授权可能影响实际权限。".into();
    for &(label, name, page) in PRIVACY {
        let root = format!(
            r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\{name}"
        );
        let key = cu().open_subkey(root).ok();
        let value = key
            .as_ref()
            .and_then(|k| k.get_value::<String, _>("Value").ok())
            .unwrap_or_default();
        let status = match value.as_str() {
            "Allow" => "允许",
            "Deny" => "不允许",
            "Prompt" => "使用时询问",
            _ => "系统默认或由策略管理",
        };
        let history = key
            .as_ref()
            .map(|k| recent::read(k, now))
            .unwrap_or_default();
        let note = match history.first() {
            Some((_, last)) => format!("{status}  ·  最近 {last}"),
            None => format!("{status}  ·  暂无近期记录"),
        };
        let mut row = line(label, note).button(
            "管理权限 ↗",
            Op::External(format!("ms-settings:privacy-{page}")),
        );
        row.history = history;
        s.add(row)
    }
}
fn health(s: &mut Sheet) {
    for (label, kind) in [
        ("防病毒", WSC_SECURITY_PROVIDER_ANTIVIRUS),
        ("防火墙", WSC_SECURITY_PROVIDER_FIREWALL),
        ("自动更新", WSC_SECURITY_PROVIDER_AUTOUPDATE_SETTINGS),
        ("用户账户控制", WSC_SECURITY_PROVIDER_USER_ACCOUNT_CONTROL),
        ("Internet 设置", WSC_SECURITY_PROVIDER_INTERNET_SETTINGS),
    ] {
        let mut state = WSC_SECURITY_PROVIDER_HEALTH_NOTMONITORED;
        let result = unsafe { WscGetSecurityProviderHealth(kind.0 as u32, &mut state) };
        let (text, indicator) = match (result, state) {
            (Err(_), _) => ("暂时无法读取", Indicator::Inactive),
            (_, WSC_SECURITY_PROVIDER_HEALTH_GOOD) => ("正常", Indicator::Active),
            (_, WSC_SECURITY_PROVIDER_HEALTH_POOR) => ("需要注意", Indicator::Attention),
            (_, WSC_SECURITY_PROVIDER_HEALTH_SNOOZE) => ("已暂停", Indicator::Attention),
            _ => ("系统未监视", Indicator::Inactive),
        };
        let mut entry = line(label, text).marked(indicator);
        if kind == WSC_SECURITY_PROVIDER_FIREWALL {
            entry = entry.button("查看", Op::Pane(Pane::Firewall))
        }
        if kind == WSC_SECURITY_PROVIDER_AUTOUPDATE_SETTINGS {
            entry = entry.button("查看", Op::Pane(Pane::Update))
        }
        s.add(entry)
    }
    s.system(Pane::Health, "病毒扫描、保护历史记录和设备安全");
}

fn firewall(s: &mut Sheet) -> windows::core::Result<()> {
    unsafe {
        let policy: INetFwPolicy2 = CoCreateInstance(&NetFwPolicy2, None, CLSCTX_INPROC_SERVER)?;
        let active = policy.CurrentProfileTypes()?;
        for (label, profile) in [
            ("域网络", NET_FW_PROFILE2_DOMAIN),
            ("专用网络", NET_FW_PROFILE2_PRIVATE),
            ("公用网络", NET_FW_PROFILE2_PUBLIC),
        ] {
            let enabled = policy
                .get_FirewallEnabled(profile)
                .map(|b| b.as_bool())
                .ok();
            let status = enabled.map(yn).unwrap_or("无法读取");
            let mut value = format!("Windows 防火墙{status}");
            if active & profile.0 != 0 {
                value.push_str("   ·   当前使用")
            }
            s.add(line(label, value).marked(match enabled {
                Some(true) => Indicator::Active,
                Some(false) => Indicator::Attention,
                None => Indicator::Inactive,
            }));
        }
    }
    Ok(())
}
fn searcher() -> windows::core::Result<IUpdateSearcher> {
    unsafe {
        let session: IUpdateSession = CoCreateInstance(&UpdateSession, None, CLSCTX_INPROC_SERVER)?;
        session.CreateUpdateSearcher()
    }
}
fn history(s: &mut Sheet) -> windows::core::Result<()> {
    unsafe {
        let agent = searcher()?;
        let count = agent.GetTotalHistoryCount()?.clamp(0, 100);
        if count == 0 {
            s.empty = "没有更新记录";
            return Ok(());
        }
        let items = agent.QueryHistory(0, count)?;
        for index in 0..items.Count()? {
            let item = items.get_Item(index)?;
            let state = match item.ResultCode()?.0 {
                2 => "成功",
                3 => "部分成功",
                4 => "失败",
                5 => "已取消",
                1 => "进行中",
                _ => "未开始",
            };
            let date = chrono::NaiveDate::from_ymd_opt(1899, 12, 30)
                .and_then(|base| base.checked_add_days(chrono::Days::new(item.Date().ok()? as u64)))
                .map(|v| v.to_string())
                .unwrap_or_default();
            let op = if item.Operation()?.0 == 2 {
                "卸载"
            } else {
                "安装"
            };
            s.add(line(
                item.Title()?.to_string(),
                format!("{date}   ·   {op}{state}"),
            ));
        }
    }
    Ok(())
}
pub fn scan() -> R<String> {
    let agent = searcher().map_err(err)?;
    let result =
        unsafe { agent.Search(&BSTR::from("IsInstalled=0 and IsHidden=0")) }.map_err(err)?;
    let (code, n) = unsafe {
        (
            result.ResultCode().map_err(err)?.0,
            result.Updates().and_then(|u| u.Count()).map_err(err)?,
        )
    };
    if code != 2 {
        return Err("未完成更新检查，请检查网络或更新服务".into());
    }
    Ok(if n == 0 {
        "没有可用更新".into()
    } else {
        format!("发现 {n} 项可用更新，可在 Windows 中选择并安装。")
    })
}
pub fn read(p: Pane, s: &mut Sheet) -> R<()> {
    use Pane::*;
    match p {
        Account => {
            let user = std::env::var("USERNAME").unwrap_or_default();
            let domain = std::env::var("USERDOMAIN").unwrap_or_default();
            let profile = std::env::var("USERPROFILE").unwrap_or_default();
            s.head(
                line("当前账户", &user)
                    .button("复制名称", Op::Clipboard(user.clone()))
                    .button("登录选项", Op::Pane(SignIn)),
            );
            s.add(line("账户所属计算机或域", domain));
            if !profile.is_empty() {
                s.add(
                    line("用户文件夹", &profile)
                        .button("复制路径", Op::Clipboard(profile.clone()))
                        .button("打开", Op::External(profile)),
                )
            }
            s.add(
                line(
                    "Windows 账户资料与登录头像",
                    "影响 Windows 登录界面和其他应用",
                )
                .button("账户管理 ↗", Op::External(p.route().into())),
            );
        }
        SignIn => {
            s.head(line("Windows Hello", hello()));
            s.add(line("当前账户", "").button("账户信息", Op::Pane(Account)));
            s.add(
                line("PIN、指纹、人脸识别和密码", "由 Windows 验证身份并保存凭据")
                    .button("登录设置 ↗", Op::External(p.route().into())),
            );
        }
        Privacy => permissions(s),
        Health => health(s),
        Firewall => {
            s.system(p, "允许应用通过防火墙和管理网络规则");
            if let Err(e) = firewall(s) {
                s.note = format!("暂时无法读取网络配置文件 · {e}")
            }
        }
        Update => {
            s.head(line("检查可用更新", "只检查，不下载或安装").button("检查更新", Op::UpdateScan));
            s.system(p, "下载、安装、暂停和安排重启");
            s.note = "更新历史记录  ·  最多显示最近 100 条".into();
            if let Err(e) = history(s) {
                s.note = format!("暂时无法读取更新历史 · {e}")
            }
        }
        _ => return Err("未知的账户或安全设置".into()),
    }
    Ok(())
}
