//! Opt-in passive FTP. Data connections always go to the control peer.
use super::*;
use anyhow::anyhow;
use std::{
    io::{BufRead, BufReader},
    net::{SocketAddr, TcpStream, ToSocketAddrs},
};
const MAX_REPLY: u64 = 32 * 1024;
struct Connection {
    stream: BufReader<TcpStream>,
    gbk: bool,
}
impl Connection {
    fn open(site: &Site) -> Result<Self> {
        let port = site.base.port().unwrap_or(21);
        let to = (site.host().as_str(), port)
            .to_socket_addrs()?
            .find_map(|addr| TcpStream::connect_timeout(&addr, TIME).ok())
            .context("FTP 服务器未响应")?;
        to.set_read_timeout(Some(TIME))?;
        to.set_write_timeout(Some(TIME))?;
        let mut c = Self {
            stream: BufReader::new(to),
            gbk: site.gbk,
        };
        c.require(&[220])?;
        let user = if site.user.is_empty() {
            "anonymous"
        } else {
            site.user.as_str()
        };
        if c.command("USER", user, &[230, 331])?.0 == 331 {
            c.command("PASS", site.password.as_str(), &[230])?;
        }
        c.command("TYPE", "I", &[200])?;
        if !site.gbk {
            c.raw("OPTS", "UTF8 ON")?;
            c.reply()?;
        }
        Ok(c)
    }
    fn reply(&mut self) -> Result<(u16, String)> {
        let mut first = None;
        for _ in 0..128 {
            let mut line = Vec::new();
            let length = Read::by_ref(&mut self.stream)
                .take(MAX_REPLY)
                .read_until(b'\n', &mut line)?;
            ensure!(length >= 2 && (length as u64) < MAX_REPLY, "FTP 响应无效");
            let msg = String::from_utf8_lossy(&line);
            let code = msg.get(..3).and_then(|s| s.parse::<u16>().ok());
            let separator = line.get(3).copied();
            if let Some(n) = first {
                if code == Some(n) && separator == Some(b' ') {
                    return Ok((n, msg.into_owned()));
                }
            } else {
                let n = code.context("无效 FTP 消息")?;
                if separator != Some(b'-') {
                    return Ok((n, msg.into_owned()));
                }
                first = Some(n)
            }
        }
        bail!("FTP 响应过长")
    }
    fn raw(&mut self, verb: &str, value: &str) -> Result<()> {
        ensure!(!value.chars().any(char::is_control), "FTP 参数无效");
        let w = self.stream.get_mut();
        w.write_all(verb.as_bytes())?;
        if !value.is_empty() || verb == "PASS" {
            w.write_all(b" ")?;
            if self.gbk {
                let (data, _, err) = encoding_rs::GBK.encode(value);
                ensure!(!err, "此名称不适用 GBK");
                w.write_all(&data)?
            } else {
                w.write_all(value.as_bytes())?
            }
        }
        w.write_all(b"\r\n")?;
        w.flush()?;
        Ok(())
    }
    fn require(&mut self, allow: &[u16]) -> Result<(u16, String)> {
        let (status, msg) = self.reply()?;
        ensure!(allow.contains(&status), "FTP 请求未完成 · {status}");
        Ok((status, msg))
    }
    fn command(&mut self, verb: &str, query: &str, allow: &[u16]) -> Result<(u16, String)> {
        self.raw(verb, query)?;
        self.require(allow)
    }
    fn data(&mut self) -> Result<TcpStream> {
        let peer = self.stream.get_ref().peer_addr()?.ip();
        self.raw("EPSV", "")?;
        let (status, msg) = self.reply()?;
        let port = if status == 229 {
            endpoint(&msg, true)?
        } else {
            ensure!(peer.is_ipv4(), "服务器未提供 IPv6 数据通道");
            endpoint(&self.command("PASV", "", &[227])?.1, false)?
        };
        let stream = TcpStream::connect_timeout(&SocketAddr::new(peer, port), TIME)?;
        stream.set_write_timeout(Some(TIME))?;
        stream.set_read_timeout(Some(TIME))?;
        Ok(stream)
    }
}
fn endpoint(msg: &str, extended: bool) -> Result<u16> {
    let token = msg
        .split_once('(')
        .and_then(|a| a.1.split_once(')'))
        .map(|a| a.0)
        .context("服务器未提供数据端口")?;
    let port = if extended {
        let sep = token.chars().next().context("无端口")?;
        token.split(sep).nth(3).context("无端口")?.parse::<u16>()?
    } else {
        let values = token
            .split(',')
            .map(|v| v.trim().parse::<u8>())
            .collect::<Result<Vec<_>, _>>()?;
        ensure!(values.len() == 6, "FTP 数据端口无效");
        u16::from_be_bytes([values[4], values[5]])
    };
    ensure!(port >= 1024, "FTP 服务器提供了不适用的数据端口");
    Ok(port)
}
fn parse_mlsd(line: &str) -> Option<Node> {
    let (fields, name) = line.trim_start().split_once(' ')?;
    let mut folder = None;
    let (mut size, mut when) = (0, 0);
    for field in fields.split(';').filter(|s| !s.is_empty()) {
        let (k, v) = field.split_once('=')?;
        match k.to_ascii_lowercase().as_str() {
            "type" => {
                folder = match v.to_ascii_lowercase().as_str() {
                    "dir" => Some(true),
                    "file" => Some(false),
                    _ => return None,
                }
            }
            "size" => size = v.parse().ok()?,
            "modify" => {
                when = v
                    .get(..14)
                    .and_then(|s| chrono::NaiveDateTime::parse_from_str(s, "%Y%m%d%H%M%S").ok())
                    .map(|d| d.and_utc().timestamp())
                    .unwrap_or_default()
            }
            _ => (),
        }
    }
    Node::new(name.into(), folder?, size, when)
}
fn parse_list(line: &str) -> Option<Node> {
    static UNIX: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"^([d-])\S+\s+\S+\s+\S+\s+\S+\s+(\d+)\s+\S+\s+\S+\s+\S+\s+(.+)$")
            .unwrap()
    });
    static DOS: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)^\d{2}[-/]\d{2}[-/]\d{2,4}\s+\S+\s+(<dir>|\d+)\s+(.+)$").unwrap()
    });
    if let Some(c) = UNIX.captures(line) {
        return Node::new(c[3].to_owned(), &c[1] == "d", c[2].parse().ok()?, 0);
    }
    let c = DOS.captures(line)?;
    Node::new(
        c[2].to_owned(),
        c[1].eq_ignore_ascii_case("<dir>"),
        c[1].parse().unwrap_or_default(),
        0,
    )
}
pub(super) fn call(site: &Site, sub: &str, op: Request<'_>, p: &Progress) -> Result<Vec<Node>> {
    let mut c = Connection::open(site)?;
    let path = site.path(sub)?;
    p.check()?;
    let mut out = vec![];
    match op {
        Request::List => {
            c.command("CWD", &path, &[250])?;
            let mut data = c.data()?;
            c.raw("MLSD", "")?;
            let (status, _) = c.reply()?;
            let modern = matches!(status, 125 | 150);
            if !modern {
                drop(data);
                data = c.data()?;
                c.command("LIST", "", &[125, 150])?;
            }
            let mut raw = vec![];
            data.take(16 * 1024 * 1024 + 1).read_to_end(&mut raw)?;
            ensure!(raw.len() <= 16 * 1024 * 1024, "服务器目录过大");
            c.require(&[226, 250])?;
            let (text, errors) = if site.gbk {
                encoding_rs::GBK
            } else {
                encoding_rs::UTF_8
            }
            .decode_without_bom_handling(&raw);
            ensure!(!errors, "无法解码目录，请切换 FTP 文件名编码");
            for line in text.lines() {
                if let Some(entry) = if modern {
                    parse_mlsd(line)
                } else {
                    parse_list(line)
                } {
                    ensure!(out.len() < MAX_LIST, "目录项目过多");
                    out.push(entry);
                }
            }
        }
        Request::Get(f) => {
            let data = c.data()?;
            c.command("RETR", &path, &[125, 150])?;
            copy(data, f, p)?;
            c.require(&[226, 250])?;
        }
        Request::Put(f) => {
            let data = c.data()?;
            // STOU asks the server for a unique file and never overwrites
            // an existing remote name even if the directory changed.
            c.command("STOU", &path, &[125, 150])
                .map_err(|_| anyhow!("服务器不支持无覆盖上传"))?;
            copy(File::open(f)?, data, p)?;
            c.require(&[226, 250])?;
        }
        Request::Create => {
            c.command("MKD", &path, &[250, 257])?;
        }
    }
    let _ = c.raw("QUIT", "");
    Ok(out)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn listing_dialects() {
        assert_eq!(
            parse_mlsd("type=file;size=14;modify=20260101000000; 目录 notes.txt")
                .unwrap()
                .bytes,
            14
        );
        assert!(parse_mlsd("type=cdir; .").is_none());
        assert_eq!(
            parse_list("-rw-r--r--  1 x   y    512 Jan 1 23:55 my song.txt")
                .unwrap()
                .name,
            "my song.txt"
        );
        assert!(
            parse_list("02-20-25  07:04PM       <DIR>    目录")
                .unwrap()
                .folder
        );
        assert_eq!(endpoint("229 (|||50000|)", true).unwrap(), 50000);
        assert_eq!(endpoint("227 (1,2,3,4,128,1)", false).unwrap(), 32769);
        assert!(endpoint("229 (|||0|)", true).is_err());
    }
}
