//! Optional, user-initiated connections. Serialized places contain an
//! address and a relative path only. Authentication and permission to use
//! clear text belong to one in-memory session. No reconnect on startup.
use crate::{jobs::Progress, model::Entry, names};
use anyhow::{Context as _, Result, bail, ensure};
use std::{
    collections::HashMap,
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{Arc, LazyLock, Mutex},
    time::Duration,
};
use url::Url;
use zeroize::Zeroizing;
mod dav;
mod ftp;
pub mod portable;
mod sftp;

const TIME: Duration = Duration::from_secs(12);
const MAX_LIST: usize = 65_536;
static SESSIONS: LazyLock<Mutex<HashMap<String, Arc<Site>>>> = LazyLock::new(Default::default);

#[derive(Clone, Debug)]
pub struct Node {
    pub name: String,
    pub folder: bool,
    pub bytes: u64,
    pub time: i64,
}
impl Node {
    fn new(name: String, folder: bool, bytes: u64, time: i64) -> Option<Self> {
        names::validate(&name).ok()?;
        Some(Self {
            name,
            folder,
            bytes,
            time,
        })
    }
}

struct Site {
    base: Url,
    user: String,
    password: Zeroizing<String>,
    gbk: bool,
}
enum Request<'a> {
    List,
    Get(&'a mut File),
    Put(&'a Path),
    Create,
}
fn valid_relative(name: &str) -> Result<()> {
    if !name.is_empty() {
        for part in name.split('/') {
            names::validate(part)?
        }
    }
    Ok(())
}
fn decoded(name: &str) -> Result<String> {
    Ok(percent_encoding::percent_decode_str(name)
        .decode_utf8()?
        .into_owned())
}
pub fn requires_consent(raw: &str) -> bool {
    let prefix = raw.trim().split_once(':').map(|p| p.0).unwrap_or_default();
    ["ftp", "http", "dav"]
        .iter()
        .any(|k| prefix.eq_ignore_ascii_case(k))
}
pub fn address(raw: &str) -> Result<Url> {
    ensure!(
        raw.len() <= 8192 && !raw.contains(['\n', '\0', '\r', '\\']),
        "无效地址"
    );
    let mut url = Url::parse(raw.trim()).context("请输入完整的服务器地址")?;
    ensure!(
        matches!(
            url.scheme(),
            "ftp" | "sftp" | "http" | "https" | "dav" | "davs"
        ),
        "请选择 SFTP、WebDAV 或 FTP"
    );
    ensure!(
        url.host().is_some()
            && url.password().is_none()
            && url.username().is_empty()
            && url.fragment().is_none()
            && url.query().is_none(),
        "请在单独的帐户和密码栏填写登录信息，地址只填写服务器和路径"
    );
    if matches!(url.scheme(), "dav" | "davs") {
        let (_, tail) = raw.trim().split_once(':').context("无效地址")?;
        url = Url::parse(&format!(
            "{}:{tail}",
            if url.scheme() == "dav" {
                "http"
            } else {
                "https"
            }
        ))?;
        ensure!(
            url.host().is_some() && url.username().is_empty() && url.password().is_none(),
            "无效的 WebDAV 地址"
        );
    }
    let path = decoded(url.path())?;
    ensure!(
        !path.chars().any(char::is_control) && !path.contains('\\'),
        "无效的远端路径"
    );
    if !url.path().ends_with('/') {
        url.path_segments_mut()
            .map_err(|_| anyhow::anyhow!("无效地址"))?
            .push("");
    }
    Ok(url)
}
impl Site {
    fn new(
        raw: &str,
        user: &str,
        password: Zeroizing<String>,
        clear: bool,
        gbk: bool,
    ) -> Result<Self> {
        let base = address(raw)?;
        ensure!(
            !matches!(base.scheme(), "ftp" | "http") || clear,
            "此连接未加密，请先确认"
        );
        ensure!(
            user.chars()
                .chain(password.chars())
                .all(|c| !c.is_control())
                && !user.contains(':'),
            "无效帐户或密码"
        );
        ensure!(!user.trim().is_empty() || password.is_empty(), "请输入帐户");
        ensure!(
            base.scheme() != "sftp" || !user.trim().is_empty(),
            "请输入 SFTP 帐户"
        );
        Ok(Self {
            base,
            user: user.trim().to_string(),
            password,
            gbk,
        })
    }
    fn host(&self) -> String {
        self.base
            .host_str()
            .unwrap_or_default()
            .trim_matches(['[', ']'])
            .to_string()
    }
    fn path(&self, sub: &str) -> Result<String> {
        valid_relative(sub)?;
        Ok(format!("{}{sub}", decoded(self.base.path())?))
    }
    fn request(&self, sub: &str, request: Request<'_>, progress: &Progress) -> Result<Vec<Node>> {
        progress.check()?;
        valid_relative(sub)?;
        let nodes = match self.base.scheme() {
            "https" | "http" => dav::call(self, sub, request, progress)?,
            "portable" => portable::call(self, sub, request, progress)?,
            "ftp" => ftp::call(self, sub, request, progress)?,
            "sftp" => sftp::call(self, sub, request, progress)?,
            _ => bail!("该协议不可用"),
        };
        progress.check()?;
        ensure!(
            nodes.len() <= MAX_LIST,
            "此目录项目过多，请选择较小的子目录"
        );
        Ok(nodes)
    }
}
pub fn login(
    raw: &str,
    user: &str,
    password: Zeroizing<String>,
    clear: bool,
    gbk: bool,
    progress: &Progress,
) -> Result<String> {
    let site = Site::new(raw, user, password, clear, gbk)?;
    site.request("", Request::List, progress)?;
    let key = site.base.to_string();
    let mut map = SESSIONS.lock().unwrap_or_else(|e| e.into_inner());
    ensure!(
        map.contains_key(&key) || map.len() < 32,
        "请先断开不再使用的服务器"
    );
    map.insert(key.clone(), Arc::new(site));
    Ok(key)
}
pub fn disconnect(key: &str) {
    SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(key);
}
pub fn active() -> Vec<String> {
    let mut v = SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    v.sort_unstable();
    v
}
fn site(key: &str) -> Result<Arc<Site>> {
    if key.starts_with("portable://") {
        return Ok(Arc::new(Site {
            base: Url::parse(key)?,
            user: String::new(),
            password: Zeroizing::default(),
            gbk: false,
        }));
    }
    SESSIONS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .cloned()
        .context("尚未连接，使用“连接服务器”重新登录")
}
pub fn child(sub: &str, name: &str) -> String {
    if sub.is_empty() {
        name.to_owned()
    } else {
        format!("{sub}/{name}")
    }
}
pub fn list(key: &str, sub: &str, progress: &Progress) -> Result<Vec<Entry>> {
    let mut entries = vec![];
    for n in site(key)?.request(sub, Request::List, progress)? {
        let member = child(sub, &n.name);
        // Synthetic paths must never be passed to the Windows shell.
        let mut e = Entry::virtual_entry(
            PathBuf::from(format!("remote:/{member}")),
            n.name,
            n.folder,
            n.bytes,
            n.time,
        );
        e.member = Some(member);
        entries.push(e)
    }
    Ok(entries)
}

#[derive(Clone, Debug)]
pub enum Transfer {
    Download {
        key: String,
        sub: String,
        targets: Vec<String>,
        dest: PathBuf,
    },
    Upload {
        key: String,
        sub: String,
        files: Vec<PathBuf>,
    },
    NewFolder {
        key: String,
        sub: String,
        name: String,
    },
}
impl Transfer {
    pub fn run(self, p: &Progress, mut created: impl FnMut(PathBuf) -> Result<()>) -> Result<()> {
        match self {
            Self::Download {
                key,
                sub,
                targets,
                dest,
            } => {
                let source = site(&key)?;
                ensure!(dest.is_dir(), "请选择可写文件夹");
                let here = source.request(&sub, Request::List, p)?;
                let mut count = 0;
                for name in targets {
                    names::validate(&name)?;
                    let node = here
                        .iter()
                        .find(|v| v.name == name)
                        .context("服务器上的项目已改变")?;
                    let target = dest.join(&name);
                    ensure!(!target.try_exists()?, "目标位置已有同名项目 {name}");
                    if node.folder {
                        let tmp = tempfile::Builder::new()
                            .prefix(".download-")
                            .tempdir_in(&dest)?;
                        let staged = tmp.path().join("content");
                        download(&source, node, &sub, &staged, p, &mut count, 0)?;
                        p.check()?;
                        crate::jobs::rename_only(&staged, &target)?;
                    } else {
                        download(&source, node, &sub, &target, p, &mut count, 0)?
                    }
                    created(target)?;
                }
            }
            Self::Upload { key, sub, files } => {
                let target = site(&key)?;
                let mut existing: std::collections::HashSet<_> = target
                    .request(&sub, Request::List, p)?
                    .into_iter()
                    .map(|n| n.name.to_lowercase())
                    .collect();
                let mut prepared = vec![];
                for f in files {
                    let md = f.symlink_metadata()?;
                    ensure!(md.is_file(), "目前上传支持普通文件，请先将文件夹压缩");
                    let name = f
                        .file_name()
                        .and_then(|v| v.to_str())
                        .context("无效文件名")?;
                    names::validate(name)?;
                    ensure!(
                        existing.insert(name.to_lowercase()),
                        "远端已有同名文件 {name}"
                    );
                    p.plan(1, md.len());
                    prepared.push((child(&sub, name), f))
                }
                for (to, from) in prepared {
                    p.current(&from);
                    target.request(&to, Request::Put(&from), p)?;
                    p.finish_one()
                }
            }
            Self::NewFolder { key, sub, name } => {
                names::validate(&name)?;
                p.plan(1, 0);
                site(&key)?.request(&child(&sub, &name), Request::Create, p)?;
                p.finish_one()
            }
        }
        Ok(())
    }
}
fn download(
    site: &Site,
    n: &Node,
    sub: &str,
    target: &Path,
    p: &Progress,
    count: &mut usize,
    depth: usize,
) -> Result<()> {
    p.check()?;
    *count += 1;
    ensure!(depth <= 36 && *count <= 100_000, "目录层级过深或项目过多");
    names::validate(&n.name)?;
    let name = child(sub, &n.name);
    if n.folder {
        std::fs::create_dir(target)?;
        for e in site.request(&name, Request::List, p)? {
            download(site, &e, &name, &target.join(&e.name), p, count, depth + 1)?
        }
    } else {
        p.plan(1, n.bytes);
        p.current(target);
        let mut temp = tempfile::NamedTempFile::new_in(target.parent().context("未指定下载位置")?)?;
        site.request(&name, Request::Get(temp.as_file_mut()), p)?;
        p.check()?;
        let length = temp.as_file().metadata()?.len();
        ensure!(
            n.bytes == 0 || n.bytes == length,
            "传输长度不符，未保存文件"
        );
        temp.as_file().sync_all()?;
        if site.base.scheme() != "portable" {
            crate::origin::attach(temp.path(), crate::origin::INTERNET)?;
        }
        temp.persist_noclobber(target)?;
        p.finish_one();
    }
    Ok(())
}
fn copy(mut src: impl Read, mut dst: impl Write, p: &Progress) -> Result<()> {
    let mut buffer = vec![0; 128 * 1024];
    loop {
        p.check()?;
        let len = src.read(&mut buffer)?;
        if len == 0 {
            break;
        }
        dst.write_all(&buffer[..len])?;
        p.advance(len as u64);
    }
    dst.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests;
