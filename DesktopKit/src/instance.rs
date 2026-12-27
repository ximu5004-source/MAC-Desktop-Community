//! A bounded, per-installation, per-logon Windows rendezvous. The client
//! forwards a typed request to its own running executable, never a command
//! line. The receiver decides what operations are allowed on its UI thread.
use anyhow::{Context as _, Result, ensure};
use std::{
    ffi::OsString,
    hash::{DefaultHasher, Hash, Hasher},
    os::windows::{ffi::OsStringExt, io::AsRawHandle},
    path::PathBuf,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::windows::named_pipe::{ClientOptions, NamedPipeServer, ServerOptions},
    runtime::{Builder, Runtime},
    sync::oneshot,
    time::{Duration, Instant, sleep, timeout},
};
use windows::{
    Win32::{
        Foundation::{ERROR_FILE_NOT_FOUND, ERROR_PIPE_BUSY, HANDLE, LUID},
        Security::{GetTokenInformation, TOKEN_QUERY, TOKEN_STATISTICS, TokenStatistics},
        Storage::FileSystem::SECURITY_IDENTIFICATION,
        System::{
            Pipes::{GetNamedPipeClientProcessId, GetNamedPipeServerProcessId},
            Threading::*,
        },
        UI::WindowsAndMessaging::AllowSetForegroundWindow,
    },
    core::{Owned, PWSTR},
};

const MAX_REQUEST: usize = 128 * 1024;
const MAX_RESPONSE: usize = 4 * 1024 * 1024;
const TIMEOUT: Duration = Duration::from_secs(4);

pub struct Call {
    pub data: Vec<u8>,
    reply: oneshot::Sender<Vec<u8>>,
}
impl Call {
    pub fn answer(self, data: Vec<u8>) {
        let _ = self.reply.send(data);
    }
    pub fn expired(&self) -> bool {
        self.reply.is_closed()
    }
}

pub type Inbox = async_channel::Receiver<Call>;

#[derive(Debug, PartialEq)]
struct Identity {
    image: PathBuf,
    logon: LUID,
}
fn identify(pid: u32) -> Result<Identity> {
    unsafe {
        let process = Owned::new(OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid)?);
        let mut token = HANDLE::default();
        OpenProcessToken(*process, TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut statistics = TOKEN_STATISTICS::default();
        let mut used = 0;
        GetTokenInformation(
            *token,
            TokenStatistics,
            Some(std::ptr::addr_of_mut!(statistics).cast()),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut used,
        )?;
        let mut path = vec![0u16; 32768];
        let mut length = path.len() as u32;
        QueryFullProcessImageNameW(
            *process,
            PROCESS_NAME_WIN32,
            PWSTR(path.as_mut_ptr()),
            &mut length,
        )?;
        Ok(Identity {
            image: OsString::from_wide(&path[..length as usize]).into(),
            logon: statistics.AuthenticationId,
        })
    }
}
fn verify(pipe: &impl AsRawHandle, client: bool) -> Result<u32> {
    let mut pid = 0;
    let handle = HANDLE(pipe.as_raw_handle());
    unsafe {
        if client {
            GetNamedPipeClientProcessId(handle, &mut pid)?
        } else {
            GetNamedPipeServerProcessId(handle, &mut pid)?
        }
    }
    ensure!(
        identify(pid)? == identify(std::process::id())?,
        "拒绝来自其他安装或会话的请求"
    );
    Ok(pid)
}
fn endpoint(key: &str) -> Result<String> {
    let Identity { image, logon } = identify(std::process::id())?;
    let mut h = DefaultHasher::new();
    (
        key,
        image,
        crate::profile::directory(),
        logon.LowPart,
        logon.HighPart,
    )
        .hash(&mut h);
    Ok(format!(r"\\.\pipe\MacDesktop.Local.{:016x}", h.finish()))
}
fn runtime() -> Result<Runtime> {
    Ok(Builder::new_current_thread()
        .enable_io()
        .enable_time()
        .build()?)
}
async fn receive(stream: &mut (impl AsyncRead + Unpin), limit: usize) -> Result<Vec<u8>> {
    let length = stream.read_u32_le().await? as usize;
    ensure!(length > 0 && length <= limit, "请求长度无效");
    let mut buffer = vec![0u8; length];
    stream.read_exact(&mut buffer).await?;
    Ok(buffer)
}
async fn send(stream: &mut (impl AsyncWrite + Unpin), data: &[u8], limit: usize) -> Result<()> {
    ensure!(!data.is_empty() && data.len() <= limit, "数据长度超过限制");
    stream.write_u32_le(data.len() as u32).await?;
    stream.write_all(data).await?;
    stream.flush().await?;
    Ok(())
}
async fn exchange(mut pipe: NamedPipeServer, tx: async_channel::Sender<Call>) -> Result<()> {
    verify(&pipe, true)?;
    let data = receive(&mut pipe, MAX_REQUEST).await?;
    let (reply, rx) = oneshot::channel();
    tx.try_send(Call { data, reply })
        .map_err(|_| anyhow::anyhow!("打开请求过多"))?;
    let response = rx.await?;
    send(&mut pipe, &response, MAX_RESPONSE).await?;
    // Hold the pipe until the client has consumed all bytes. A Win32
    // DisconnectNamedPipe can otherwise discard the unread response.
    let _ = pipe.read_u8().await;
    Ok(())
}
fn create(name: &str, first: bool) -> Result<NamedPipeServer> {
    Ok(ServerOptions::new()
        .reject_remote_clients(true)
        .first_pipe_instance(first)
        .create(name)?)
}
/// Start listening before any window is created, so simultaneous launches
/// cannot both decide they are the only instance. Drop the inbox to stop.
pub fn listen(key: &str) -> Result<Inbox> {
    let name = endpoint(key)?;
    let rt = runtime()?;
    let mut server = {
        let _guard = rt.enter();
        create(&name, true)?
    };
    let (tx, rx) = async_channel::bounded(12);
    std::thread::Builder::new()
        .name("local-window".into())
        .spawn(move || {
            rt.block_on(async move {
                let limit = std::sync::Arc::new(tokio::sync::Semaphore::new(12));
                loop {
                    let permit = tokio::select! {
                        _=tx.closed()=>break,
                        v=limit.clone().acquire_owned()=>v.unwrap(),
                    };
                    let accepted = tokio::select! {
                        _=tx.closed()=>break,
                        v=server.connect()=>v,
                    };
                    let Ok(next) = create(&name, false) else {
                        break;
                    };
                    let active = std::mem::replace(&mut server, next);
                    if accepted.is_err() {
                        continue;
                    }
                    let tx = tx.clone();
                    tokio::spawn(async move {
                        let _permit = permit;
                        let _ = timeout(TIMEOUT, exchange(active, tx)).await;
                    });
                }
                drop(server);
                let _drained = limit.acquire_many_owned(12).await;
            })
        })?;
    Ok(rx)
}
/// Call from startup code or a worker, never while servicing GUI messages.
pub fn request(key: &str, data: &[u8], foreground: bool) -> Result<Vec<u8>> {
    let name = endpoint(key)?;
    runtime()?.block_on(async {
        timeout(TIMEOUT, async {
            let start = Instant::now();
            let mut pipe = loop {
                match ClientOptions::new()
                    .security_qos_flags(SECURITY_IDENTIFICATION.0)
                    .open(&name)
                {
                    Ok(p) => break p,
                    Err(e)
                        if e.raw_os_error() == Some(ERROR_PIPE_BUSY.0 as i32)
                            || (e.raw_os_error() == Some(ERROR_FILE_NOT_FOUND.0 as i32)
                                && start.elapsed() < Duration::from_millis(70)) =>
                    {
                        sleep(Duration::from_millis(15)).await
                    }
                    Err(e) => return Err(e.into()),
                }
            };
            let pid = verify(&pipe, false)?;
            if foreground {
                unsafe {
                    let _ = AllowSetForegroundWindow(pid);
                }
            }
            send(&mut pipe, data, MAX_REQUEST).await?;
            let bytes = receive(&mut pipe, MAX_RESPONSE).await?;
            let _ = pipe.write_u8(1).await;
            Ok(bytes)
        })
        .await
        .context("窗口无响应")?
    })
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn separate_launches_share_only_the_requested_slot() {
        let key = format!("integration/{}", std::process::id());
        let inbox = listen(&key).unwrap();
        assert!(listen(&key).is_err());
        let server = std::thread::spawn(move || {
            for _ in 0..24 {
                let call = inbox.recv_blocking().unwrap();
                let mut data = call.data.clone();
                data.reverse();
                call.answer(data)
            }
            let call = inbox.recv_blocking().unwrap();
            call.answer(vec![9; MAX_RESPONSE]);
        });
        std::thread::scope(|s| {
            for i in 0..24 {
                let k = &key;
                s.spawn(move || {
                    let mut sent = vec![i; 65000];
                    sent[0] = 0xff;
                    let back = request(k, &sent, false).unwrap();
                    sent.reverse();
                    assert_eq!(sent, back);
                });
            }
        });
        assert_eq!(request(&key, b"large", false).unwrap().len(), MAX_RESPONSE);
        server.join().unwrap();
        assert!(request(&key, b"stopped", false).is_err());
    }
    #[test]
    fn refuses_bad_lengths_before_allocating() {
        runtime().unwrap().block_on(async {
            for n in [0u32, MAX_REQUEST as u32 + 1, u32::MAX] {
                let bytes = n.to_le_bytes();
                let mut input = &bytes[..];
                assert!(receive(&mut input, MAX_REQUEST).await.is_err());
            }
        })
    }
}
