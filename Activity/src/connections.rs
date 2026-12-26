//! Local socket table only. Names are resolved against the process sample,
//! never by sending DNS requests or probing remote hosts.
use crate::{Identity, Snapshot, native};
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    ffi::c_void,
    net::{Ipv4Addr, Ipv6Addr, SocketAddr, SocketAddrV4, SocketAddrV6},
};
use windows::Win32::{
    Foundation::{ERROR_ACCESS_DENIED, ERROR_INSUFFICIENT_BUFFER, WIN32_ERROR},
    NetworkManagement::IpHelper::*,
    Networking::WinSock::{AF_INET, AF_INET6},
    System::Threading::PROCESS_QUERY_LIMITED_INFORMATION,
};
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub enum Filter {
    #[default]
    All,
    Listening,
    Connected,
    Tcp,
    Udp,
    V4,
    V6,
}
impl Filter {
    pub const ALL: [Self; 7] = [
        Self::All,
        Self::Listening,
        Self::Connected,
        Self::Tcp,
        Self::Udp,
        Self::V4,
        Self::V6,
    ];
    pub fn label(self) -> &'static str {
        match self {
            Self::All => "全部",
            Self::Listening => "监听",
            Self::Connected => "已建立",
            Self::Tcp => "TCP",
            Self::Udp => "UDP",
            Self::V4 => "IPv4",
            Self::V6 => "IPv6",
        }
    }
}
#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct Socket {
    pub local: SocketAddr,
    pub remote: Option<SocketAddr>,
    pub pid: u32,
    pub state: u32,
}
impl Socket {
    pub fn label(self) -> &'static str {
        match self.state {
            0 => "UDP 端点",
            1 => "已关闭",
            2 => "监听",
            3 => "等待确认",
            4 => "已收请求",
            5 => "已建立",
            6 | 7 => "等待关闭",
            8 => "等待本地关闭",
            9 => "正在关闭",
            10 => "等待应答",
            11 => "回收中",
            12 => "已中止",
            _ => "未知",
        }
    }
    pub fn kind(self) -> &'static str {
        match (self.state == 0, self.local.is_ipv4()) {
            (true, true) => "UDP 4",
            (true, false) => "UDP 6",
            (false, true) => "TCP 4",
            (false, false) => "TCP 6",
        }
    }
    pub fn can_disconnect(self) -> bool {
        self.pid > 4
            && self.local.is_ipv4()
            && self.remote.is_some_and(|p| p.is_ipv4())
            && self.state == 5
    }
    pub fn matches(self, f: Filter) -> bool {
        match f {
            Filter::All => true,
            Filter::Listening => self.state == 2,
            Filter::Connected => self.state == 5,
            Filter::Tcp => self.state != 0,
            Filter::Udp => self.state == 0,
            Filter::V4 => self.local.is_ipv4(),
            Filter::V6 => self.local.is_ipv6(),
        }
    }
}
fn v4(ip: u32, port: u32) -> SocketAddr {
    SocketAddr::V4(SocketAddrV4::new(
        Ipv4Addr::from(ip.to_ne_bytes()),
        u16::from_be(port as u16),
    ))
}
fn v6(ip: [u8; 16], port: u32, scope: u32) -> SocketAddr {
    SocketAddr::V6(SocketAddrV6::new(
        Ipv6Addr::from(ip),
        u16::from_be(port as u16),
        0,
        u32::from_be(scope),
    ))
}
fn read(tcp: bool, ipv6: bool) -> Result<Vec<Socket>> {
    let family = if ipv6 { AF_INET6 } else { AF_INET }.0 as u32;
    let mut storage = vec![0u32; 256];
    for _ in 0..5 {
        let mut bytes = (storage.len() * 4) as u32;
        let ptr = Some(storage.as_mut_ptr().cast::<c_void>());
        let result = WIN32_ERROR(unsafe {
            if tcp {
                GetExtendedTcpTable(ptr, &mut bytes, false, family, TCP_TABLE_OWNER_PID_ALL, 0)
            } else {
                GetExtendedUdpTable(ptr, &mut bytes, false, family, UDP_TABLE_OWNER_PID, 0)
            }
        });
        if result == ERROR_INSUFFICIENT_BUFFER {
            ensure!(bytes < 64 * 1024 * 1024, "连接数量过多");
            storage.resize((bytes as usize).div_ceil(4) + 256, 0);
            continue;
        }
        result.ok()?;
        let mut rows = Vec::new();
        let count = storage[0] as usize;
        macro_rules! rows {
            ($entry:ty,$table:ty,$item:ident,$app:expr) => {{
                let first = std::mem::offset_of!($table, table);
                let data = (bytes as usize).min(storage.len() * 4);
                ensure!(
                    count <= data.saturating_sub(first) / size_of::<$entry>(),
                    "Windows 返回的端点列表不完整"
                );
                for i in 0..count {
                    let p = first + i * size_of::<$entry>();
                    // Only fixed-size integer fields are copied. Check the flexible
                    // array against the allocated size as well as the API result.
                    let $item = unsafe {
                        storage
                            .as_ptr()
                            .cast::<u8>()
                            .add(p)
                            .cast::<$entry>()
                            .read_unaligned()
                    };
                    rows.push($app)
                }
            }};
        }
        match (tcp, ipv6) {
            (true, false) => rows!(
                MIB_TCPROW_OWNER_PID,
                MIB_TCPTABLE_OWNER_PID,
                r,
                Socket {
                    pid: r.dwOwningPid,
                    state: r.dwState,
                    local: v4(r.dwLocalAddr, r.dwLocalPort),
                    remote: (r.dwState != 2).then(|| v4(r.dwRemoteAddr, r.dwRemotePort))
                }
            ),
            (true, true) => rows!(
                MIB_TCP6ROW_OWNER_PID,
                MIB_TCP6TABLE_OWNER_PID,
                r,
                Socket {
                    pid: r.dwOwningPid,
                    state: r.dwState,
                    local: v6(r.ucLocalAddr, r.dwLocalPort, r.dwLocalScopeId),
                    remote: (r.dwState != 2).then(|| v6(
                        r.ucRemoteAddr,
                        r.dwRemotePort,
                        r.dwRemoteScopeId
                    ))
                }
            ),
            (false, false) => rows!(
                MIB_UDPROW_OWNER_PID,
                MIB_UDPTABLE_OWNER_PID,
                r,
                Socket {
                    pid: r.dwOwningPid,
                    state: 0,
                    local: v4(r.dwLocalAddr, r.dwLocalPort),
                    remote: None
                }
            ),
            (false, true) => rows!(
                MIB_UDP6ROW_OWNER_PID,
                MIB_UDP6TABLE_OWNER_PID,
                r,
                Socket {
                    pid: r.dwOwningPid,
                    state: 0,
                    local: v6(r.ucLocalAddr, r.dwLocalPort, r.dwLocalScopeId),
                    remote: None
                }
            ),
        }
        return Ok(rows);
    }
    bail!("端点列表一直在变，请再次刷新")
}
#[derive(Clone, Debug, Default)]
pub struct Table {
    pub rows: Vec<Socket>,
    pub warnings: Vec<String>,
}
#[derive(Clone, Debug)]
pub struct Endpoint {
    pub socket: Socket,
    pub owner: Option<Identity>,
    pub app: String,
}
impl Table {
    pub fn load() -> Self {
        let mut result = Self::default();
        for tcp in [true, false] {
            for v6 in [false, true] {
                match read(tcp, v6) {
                    Ok(rows) => result.rows.extend(rows),
                    Err(e) => result.warnings.push(format!(
                        "{} IPv{} · {e}",
                        if tcp { "TCP" } else { "UDP" },
                        if v6 { 6 } else { 4 }
                    )),
                }
            }
        }
        result
            .rows
            .sort_by_key(|r| (r.local.port(), r.local, r.remote, r.pid));
        result
    }
    pub fn project(
        &self,
        snap: &Snapshot,
        f: Filter,
        query: &str,
        group: bool,
        owned: bool,
    ) -> Vec<Endpoint> {
        let tasks = snap.by_pid();
        let q = query.trim().to_lowercase();
        let mut result = Vec::new();
        for &s in &self.rows {
            if !s.matches(f) {
                continue;
            }
            let task = tasks.get(&s.pid).filter(|t| t.id.pid > 0);
            if owned && task.is_none() {
                continue;
            }
            let app = task.map(|t| t.app_name()).unwrap_or("未知进程");
            if let Some(value) = q.strip_prefix("pid:") {
                if value.trim().parse::<u32>().ok() != Some(s.pid) {
                    continue;
                }
            } else if !q.is_empty()
                && !app.to_lowercase().contains(&q)
                && !s.local.to_string().contains(&q)
                && !s.remote.is_some_and(|ip| ip.to_string().contains(&q))
                && !s.pid.to_string().contains(&q)
                && !s.kind().to_lowercase().contains(&q)
                && !s.label().contains(&q)
            {
                continue;
            }
            result.push(Endpoint {
                socket: s,
                owner: task.map(|t| t.id),
                app: app.to_owned(),
            })
        }
        if group {
            result.sort_by_cached_key(|ep| ep.app.to_lowercase())
        }
        result
    }
}
pub fn disconnect(s: Socket, id: Identity) -> Result<String> {
    ensure!(
        s.can_disconnect() && id.pid == s.pid,
        "只能断开已建立的 IPv4 TCP 连接"
    );
    let _p = native::checked(id, PROCESS_QUERY_LIMITED_INFORMATION)?;
    ensure!(
        native::session(id.pid)
            .is_some_and(|sid| sid != 0 && Some(sid) == native::session(std::process::id())),
        "无法更改其他登录会话"
    );
    let (SocketAddr::V4(a), Some(SocketAddr::V4(b))) = (s.local, s.remote) else {
        bail!("端点地址无效")
    };
    ensure!(
        read(true, false)?.contains(&s),
        "所选连接已关闭或所有者已更换"
    );
    ensure!(native::elevated(), "断开连接需要管理员权限");
    let row = MIB_TCPROW_LH {
        Anonymous: MIB_TCPROW_LH_0 {
            State: MIB_TCP_STATE_DELETE_TCB,
        },
        dwLocalAddr: u32::from_ne_bytes(a.ip().octets()),
        dwRemoteAddr: u32::from_ne_bytes(b.ip().octets()),
        dwLocalPort: a.port().to_be() as u32,
        dwRemotePort: b.port().to_be() as u32,
    };
    let code = WIN32_ERROR(unsafe { SetTcpEntry(&row) });
    if code == ERROR_ACCESS_DENIED {
        bail!("Windows 要求管理员权限才能断开连接")
    }
    code.ok().context("未能断开连接")?;
    ensure!(
        !read(true, false)?.contains(&s),
        "连接仍存在，可能已被重新建立"
    );
    Ok("此连接已断开".into())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn task_link_never_matches_a_port_or_a_longer_pid() {
        let mut table = Table::default();
        for pid in [80, 800, 1380] {
            table.rows.push(Socket {
                local: "127.0.0.1:8080".parse().unwrap(),
                pid,
                state: 2,
                remote: None,
            });
        }
        let project = |q| table.project(&Snapshot::default(), Filter::All, q, false, false);
        assert_eq!(project("80").len(), 3);
        let exact = project("PID:80");
        assert_eq!(exact.len(), 1);
        assert_eq!(exact[0].socket.pid, 80);
        assert!(project("pid:").is_empty());
    }
    #[test]
    fn wrong_owner_or_state_blocked_before_disconnect() {
        let s = Socket {
            local: "127.0.0.1:8000".parse().unwrap(),
            pid: 80,
            state: 2,
            remote: None,
        };
        assert!(disconnect(s, Identity::default()).is_err());
        assert!(s.matches(Filter::Listening) && !s.matches(Filter::Udp));
        assert!(
            disconnect(
                Socket {
                    state: 5,
                    remote: Some(s.local),
                    ..s
                },
                Identity {
                    pid: 81,
                    created: 1
                }
            )
            .is_err()
        )
    }
    #[test]
    #[ignore = "checks owned IPv4, IPv6 loopback sockets only"]
    fn live_loopback() {
        for host in ["127.0.0.1:0", "[::1]:0"] {
            let server = std::net::TcpListener::bind(host).unwrap();
            let listener = server.local_addr().unwrap();
            let udp = std::net::UdpSocket::bind(host).unwrap();
            let client = std::net::TcpStream::connect(listener).unwrap();
            let (_hold, source) = server.accept().unwrap();
            assert_eq!(client.local_addr().unwrap(), source);
            let me = std::process::id();
            let table = Table::load();
            let sc = table
                .rows
                .iter()
                .find(|r| r.pid == me && r.local == source && r.remote == Some(listener))
                .unwrap();
            assert_eq!(sc.can_disconnect(), sc.local.is_ipv4());
            assert!(
                table
                    .rows
                    .iter()
                    .any(|r| r.pid == me && r.state == 2 && r.local == listener)
            );
            assert!(
                table
                    .rows
                    .iter()
                    .any(|r| r.pid == me && r.state == 0 && r.local == udp.local_addr().unwrap())
            );
            let q = listener.port().to_string();
            assert!(
                table
                    .project(&Snapshot::default(), Filter::Connected, &q, false, false)
                    .iter()
                    .any(|e| e.socket == *sc)
            );
            if sc.can_disconnect() {
                let result = disconnect(*sc, native::identity(me).unwrap());
                if let Err(e) = result {
                    assert!(e.to_string().contains("管理员"), "{e:?}");
                    eprintln!("standalone disconnect permission denied cleanly")
                } else {
                    eprintln!("dedicated self-loopback disconnected and verified")
                }
            }
        }
    }
}
