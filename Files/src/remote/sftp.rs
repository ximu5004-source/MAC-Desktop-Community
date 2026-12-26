use super::*;
use russh::{client, keys::PublicKeyOrCertificate};
use russh_sftp::{client::SftpSession, protocol::OpenFlags};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

struct KnownHost {
    host: String,
    port: u16,
}
impl client::Handler for KnownHost {
    type Error = anyhow::Error;
    async fn check_server_key(&mut self, key: &PublicKeyOrCertificate) -> Result<bool> {
        let PublicKeyOrCertificate::PublicKey { key, .. } = key else {
            bail!("暂不支持使用主机证书的 SFTP 站点")
        };
        let trusted = russh::keys::check_known_hosts(&self.host, self.port, key)
            .context("主机密钥记录无效或发生变化，请先在 OpenSSH 中核对该服务器的身份")?;
        ensure!(trusted, "请先在 OpenSSH 中核对并信任该服务器的主机密钥");
        Ok(true)
    }
}
async fn execute(site: &Site, sub: &str, op: Request<'_>, p: &Progress) -> Result<Vec<Node>> {
    let addr = site.host();
    let port = site.base.port().unwrap_or(22);
    let options = client::Config {
        inactivity_timeout: Some(Duration::from_secs(35)),
        ..Default::default()
    };
    let mut client = tokio::time::timeout(
        TIME,
        client::connect(
            Arc::new(options),
            (addr.as_str(), port),
            KnownHost {
                host: addr.clone(),
                port,
            },
        ),
    )
    .await
    .context("SFTP 连接超时")??;
    let auth = client
        .authenticate_password(site.user.clone(), site.password.as_str())
        .await?;
    ensure!(auth.success(), "SFTP 登录失败，请核对帐户及密码");
    let channel = client.channel_open_session().await?;
    channel.request_subsystem(true, "sftp").await?;
    let sftp = SftpSession::new(channel.into_stream()).await?;
    let path = site.path(sub)?;
    let mut result = Vec::new();
    match op {
        Request::List => {
            for child in sftp.read_dir(path).await? {
                p.check()?;
                let props = child.metadata();
                if !props.is_regular() && !props.is_dir() {
                    continue;
                }
                if let Some(entry) = Node::new(
                    child.file_name(),
                    props.is_dir(),
                    props.len(),
                    props.mtime.unwrap_or_default() as i64,
                ) {
                    ensure!(result.len() < MAX_LIST, "目录过大");
                    result.push(entry)
                }
            }
        }
        Request::Get(f) => {
            let mut src = sftp.open(path).await?;
            let mut buffer = vec![0; 65536];
            loop {
                p.check()?;
                let len = src.read(&mut buffer).await?;
                if len == 0 {
                    break;
                }
                f.write_all(&buffer[..len])?;
                p.advance(len as u64);
            }
            src.close().await?;
        }
        Request::Put(path_local) => {
            let mut source = File::open(path_local)?;
            let mut target = sftp
                .open_with_flags(
                    path,
                    OpenFlags::CREATE | OpenFlags::WRITE | OpenFlags::EXCLUDE,
                )
                .await?;
            let mut buffer = vec![0; 65536];
            loop {
                p.check()?;
                let len = source.read(&mut buffer)?;
                if len == 0 {
                    break;
                }
                target.write_all(&buffer[..len]).await?;
                p.advance(len as u64)
            }
            target.shutdown().await?;
        }
        Request::Create => sftp.create_dir(path).await?,
    }
    let _ = sftp.close().await;
    let _ = client
        .disconnect(russh::Disconnect::ByApplication, "", "")
        .await;
    let _ = tokio::time::timeout(Duration::from_secs(2), client).await;
    Ok(result)
}
pub(super) fn call(site: &Site, sub: &str, op: Request<'_>, p: &Progress) -> Result<Vec<Node>> {
    let max = if matches!(op, Request::Get(_) | Request::Put(_)) {
        900
    } else {
        30
    };
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?;
    rt.block_on(async {
        tokio::time::timeout(Duration::from_secs(max), execute(site, sub, op, p))
            .await
            .context("SFTP 请求超时")?
    })
}
