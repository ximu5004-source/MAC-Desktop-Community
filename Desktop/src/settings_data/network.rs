use super::*;
use crate::connections;
use windows::{
    Win32::{NetworkManagement::Rras::*, Networking::WinInet::*},
    core::PWSTR,
};
const INTERNET: &str = r"Software\Microsoft\Windows\CurrentVersion\Internet Settings";
pub fn read(p: Pane, s: &mut Sheet) -> R<()> {
    use Pane::*;
    match p {
        Wireless => s.note = "个人网络可直接输入密码连接。企业网络使用 Windows 身份验证。".into(),
        Pair => {
            s.note = "添加新设备前，请先将设备置于配对模式。鼠标等低功耗设备由系统管理连接。".into()
        }
        Adapters => {
            if !shell::windows_tasks() {
                s.head(
                    line("网络连接", "按应用查看正在使用的端口和远程地址").button(
                        "在活动监视器中查看",
                        Op::Activity(shell::ActivityView::Network),
                    ),
                );
            }
            s.system(p, "更改 IP、DNS 和适配器属性");
            let mut rows = connections::adapters()?;
            rows.sort_by_key(|a| !a.up);
            for a in rows {
                let address = a.ipv4.join("、");
                let mut state = if a.up {
                    "已连接".to_owned()
                } else {
                    "未连接".to_owned()
                };
                if a.up && a.speed > 0 && a.speed < u64::MAX {
                    state.push_str(&format!("  ·  {} Mbps", a.speed / 1_000_000))
                }
                if !address.is_empty() {
                    state.push_str(&format!("  ·  {address}"))
                }
                let mut item =
                    line(a.name, format!("{state}   ·   {}", a.description)).marked(if a.up {
                        Indicator::Active
                    } else {
                        Indicator::Inactive
                    });
                if !address.is_empty() {
                    item = item.button("复制 IP", Op::Clipboard(address))
                }
                s.add(item);
            }
            s.empty = "没有检测到网络适配器";
        }
        Proxy => {
            let k = cu().open_subkey(INTERNET).map_err(err)?;
            let flags = proxy_flags()?;
            let on = flags & PROXY_TYPE_PROXY != 0;
            let server = k.get_value::<String, _>("ProxyServer").unwrap_or_default();
            let bypass = k
                .get_value::<String, _>("ProxyOverride")
                .unwrap_or_default();
            let mut row = line("手动代理", yn(on)).button(
                if on { "编辑" } else { "设置" },
                Op::Proxy(server.clone(), bypass.clone(), true),
            );
            if on {
                row = row.button("关闭", Op::Proxy(String::new(), String::new(), false))
            }
            s.head(row);
            if !server.is_empty() {
                s.head(line(
                    "服务器",
                    if server.contains('@') {
                        "地址中包含凭据，已隐藏".into()
                    } else {
                        server
                    },
                ))
            }
            if !bypass.is_empty() {
                s.head(line("例外地址", bypass))
            }
            s.add(line(
                "自动检测设置",
                yn(flags & PROXY_TYPE_AUTO_DETECT != 0),
            ));
            s.add(
                line("使用设置脚本", yn(flags & PROXY_TYPE_AUTO_PROXY_URL != 0))
                    .button("自动配置 ↗", Op::External(p.route().into())),
            );
        }
        Vpn => {
            s.head(
                line("Windows VPN", "连接和编辑时由 Windows 处理身份验证")
                    .button("添加 VPN ↗", Op::VpnEdit(String::new())),
            );
            for (name, on) in connections::vpn()? {
                s.add(
                    line(&name, if on { "已连接" } else { "未连接" })
                        .button(
                            if on { "断开" } else { "连接 ↗" },
                            Op::Vpn(name.clone(), on),
                        )
                        .button("编辑 ↗", Op::VpnEdit(name)),
                );
            }
            s.empty = "尚未配置 Windows VPN";
        }
        _ => return Err("未知的网络设置".into()),
    }
    Ok(())
}
pub fn vpn(name: &str, disconnect: bool, edit: bool) -> R<String> {
    let n = HSTRING::from(name);
    let null = PCWSTR::null();
    if disconnect {
        for c in connections::ras_connections()? {
            let entry = c.szEntryName;
            if wide(&entry) == name {
                let code = unsafe { RasHangUpW(c.hrasconn) };
                if code == 0 {
                    return Ok("已请求断开 VPN".into());
                }
                return Err(format!("无法断开连接（{code}）"));
            }
        }
        return Err("此连接已经断开".into());
    }
    let (success, code) = if edit {
        let mut dlg = RASENTRYDLGW {
            dwSize: size_of::<RASENTRYDLGW>() as _,
            dwFlags: if name.is_empty() {
                RASEDFLAG_NewEntry | RASEDFLAG_NewTunnelEntry
            } else {
                0
            },
            ..Default::default()
        };
        let entry = if name.is_empty() {
            null
        } else {
            PCWSTR(n.as_ptr())
        };
        (
            unsafe { RasEntryDlgW(null, entry, &mut dlg) }.as_bool(),
            dlg.dwError,
        )
    } else {
        let mut dlg = RASDIALDLG {
            dwSize: size_of::<RASDIALDLG>() as _,
            ..Default::default()
        };
        (
            unsafe { RasDialDlgW(null, &n, null, &mut dlg) }.as_bool(),
            dlg.dwError,
        )
    };
    if success {
        Ok("VPN 状态已更新".into())
    } else if code == 0 {
        Ok("已取消".into())
    } else {
        Err(format!("VPN 操作未完成（{code}）"))
    }
}
fn proxy_flags() -> R<u32> {
    let mut opt = INTERNET_PER_CONN_OPTIONW {
        dwOption: INTERNET_PER_CONN(INTERNET_PER_CONN_FLAGS_UI),
        ..Default::default()
    };
    let mut size = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    let mut list = INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size,
        dwOptionCount: 1,
        pOptions: &raw mut opt,
        ..Default::default()
    };
    unsafe {
        InternetQueryOptionW(
            None,
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            Some((&raw mut list).cast()),
            &mut size,
        )
        .map_err(err)?;
        Ok(opt.Value.dwValue)
    }
}
fn valid_proxy(input: &str) -> bool {
    if input.is_empty()
        || input.contains(['@', '/', '\\', '?', '#', '\0'])
        || input.chars().any(char::is_whitespace)
    {
        return false;
    }
    input.trim_end_matches(';').split(';').all(|part| {
        let address = if let Some((scheme, addr)) = part.split_once('=') {
            if !["http", "https", "ftp", "socks"].contains(&scheme) {
                return false;
            }
            addr
        } else {
            part
        };
        let Some((host, port)) = address.rsplit_once(':') else {
            return false;
        };
        let host_ok = if host.starts_with('[') && host.ends_with(']') {
            host[1..host.len() - 1]
                .parse::<std::net::Ipv6Addr>()
                .is_ok()
        } else {
            !host.is_empty()
                && host.split('.').all(|s| {
                    !s.is_empty() && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
                })
        };
        host_ok && port.parse::<u16>().is_ok_and(|p| p != 0)
    })
}
pub fn set_proxy(on: bool, [server, bypass]: [String; 2]) -> R<()> {
    if on && (!valid_proxy(server.trim()) || bypass.contains(['\0', '\n', '\r'])) {
        return Err("请检查地址和端口，例如 127.0.0.1:8080".into());
    }
    let flags = proxy_flags()?;
    let mut opts = vec![INTERNET_PER_CONN_OPTIONW {
        dwOption: INTERNET_PER_CONN_FLAGS,
        Value: INTERNET_PER_CONN_OPTIONW_0 {
            dwValue: if on {
                flags | PROXY_TYPE_PROXY
            } else {
                (flags & !PROXY_TYPE_PROXY) | PROXY_TYPE_DIRECT
            },
        },
    }];
    let mut server: Vec<u16> = server.trim().encode_utf16().chain([0]).collect();
    let mut bypass: Vec<u16> = bypass.trim().encode_utf16().chain([0]).collect();
    if on {
        for (key, value) in [
            (INTERNET_PER_CONN_PROXY_SERVER, &mut server),
            (INTERNET_PER_CONN_PROXY_BYPASS, &mut bypass),
        ] {
            opts.push(INTERNET_PER_CONN_OPTIONW {
                dwOption: key,
                Value: INTERNET_PER_CONN_OPTIONW_0 {
                    pszValue: PWSTR(value.as_mut_ptr()),
                },
            });
        }
    }
    let size = size_of::<INTERNET_PER_CONN_OPTION_LISTW>() as u32;
    let list = INTERNET_PER_CONN_OPTION_LISTW {
        dwSize: size,
        dwOptionCount: opts.len() as _,
        pOptions: opts.as_mut_ptr(),
        ..Default::default()
    };
    unsafe {
        InternetSetOptionW(
            None,
            INTERNET_OPTION_PER_CONNECTION_OPTION,
            Some((&raw const list).cast()),
            size,
        )
        .map_err(err)?;
        InternetSetOptionW(None, INTERNET_OPTION_SETTINGS_CHANGED, None, 0).map_err(err)?;
        InternetSetOptionW(None, INTERNET_OPTION_REFRESH, None, 0).map_err(err)?;
    }
    if (proxy_flags()? & PROXY_TYPE_PROXY != 0) != on {
        return Err("代理设置未生效，请检查系统策略".into());
    }
    Ok(())
}

#[test]
fn manual_proxy_syntax() {
    for v in ["localhost:8080", "http=a:80;https=b:443", "[::1]:8888"] {
        assert!(valid_proxy(v))
    }
    for v in [
        "",
        "localhost:0",
        "foo:88888",
        "a:b@host:80",
        "http://local",
        "a\nb:20",
    ] {
        assert!(!valid_proxy(v))
    }
}
