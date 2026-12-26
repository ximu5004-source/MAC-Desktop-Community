use super::*;
use crate::jobs::Job;
use std::{
    fs,
    io::{BufRead, BufReader},
    net::{SocketAddr, TcpListener, TcpStream},
    sync::atomic::{AtomicBool, Ordering},
    thread,
};
struct Local {
    address: SocketAddr,
    worker: Option<thread::JoinHandle<()>>,
    stop: Arc<AtomicBool>,
}
impl Drop for Local {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        let _ = TcpStream::connect(self.address);
        if !thread::panicking() {
            self.worker.take().unwrap().join().unwrap()
        }
    }
}
fn server(f: impl Fn(TcpStream) + Send + 'static) -> Local {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap();
    let stop = Arc::new(AtomicBool::new(false));
    let done = stop.clone();
    let worker = Some(thread::spawn(move || {
        while let Ok((stream, _)) = listener.accept() {
            if done.load(Ordering::Acquire) {
                return;
            }
            stream
                .set_read_timeout(Some(Duration::from_secs(5)))
                .unwrap();
            f(stream)
        }
    }));
    Local {
        address,
        stop,
        worker,
    }
}
const DATA: &[u8] = b"\0rust\ndesktop\0";
#[test]
fn session_addresses_do_not_transport_secrets_or_consent() {
    for addr in [
        "ftp://me:secret@host/",
        "https://user@host/",
        "sftp://host/root?token=secret",
        "ftp://host/%0APORT",
        "file:///tmp",
        "dav://host/%0A",
    ] {
        assert!(address(addr).is_err(), "{addr}")
    }
    assert_eq!(
        address("davs://host/team/").unwrap().as_str(),
        "https://host/team/"
    );
    assert!(Site::new("ftp://localhost", "a", Zeroizing::default(), false, false).is_err());
    assert!(
        Site::new(
            "https://localhost",
            "a\nb",
            Zeroizing::default(),
            true,
            false
        )
        .is_err()
    );
    assert!(
        Site::new(
            "sftp://localhost",
            "name",
            Zeroizing::default(),
            false,
            false
        )
        .is_ok()
    );
}
fn download_twice(root: &str, name: &str) {
    let p = Progress::default();
    let key = login(root, "guest", Zeroizing::default(), true, false, &p).unwrap();
    let items = list(&key, "", &p).unwrap();
    assert_eq!(items.len(), 1);
    assert_eq!(items[0].item.name, name);
    let temp = tempfile::tempdir().unwrap();
    let t = Transfer::Download {
        key: key.clone(),
        sub: String::new(),
        targets: vec![name.to_owned()],
        dest: temp.path().into(),
    };
    Job::Remote(t.clone()).run(&p);
    let saved = temp.path().join(name);
    assert_eq!(fs::read(&saved).unwrap(), DATA);
    assert_eq!(
        crate::origin::read(&saved).unwrap(),
        crate::origin::INTERNET
    );
    let p = Progress::default();
    fs::write(&saved, b"local").unwrap();
    assert!(t.run(&p, |_| Ok(())).is_err());
    assert_eq!(fs::read(&saved).unwrap(), b"local");
    p.cancel();
    assert!(list(&key, "", &p).is_err());
    assert!(list(&key, "../other", &Progress::default()).is_err());
    disconnect(&key);
    assert!(list(&key, "", &Progress::default()).is_err());
}
#[test]
fn local_webdav_directory_bytes_upload_and_no_replace() {
    let uploaded = Arc::new(Mutex::new(vec![]));
    let receipt = uploaded.clone();
    let listener = server(move |socket| {
        let mut stream = BufReader::new(socket);
        let mut first = String::new();
        stream.read_line(&mut first).unwrap();
        let mut size = 0;
        let mut noreplace = false;
        loop {
            let mut line = String::new();
            stream.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            let l = line.trim().to_lowercase();
            if l == "if-none-match: *" {
                noreplace = true
            }
            if let Some(length) = l.strip_prefix("content-length: ") {
                size = length.parse().unwrap()
            }
        }
        let mut body = vec![0; size];
        stream.read_exact(&mut body).unwrap();
        let xml = format!(
            r#"<m:multistatus xmlns:m="DAV:"><m:response><m:href>/docs/</m:href></m:response><m:response><m:href>/docs/%E7%8C%AB%20a.md</m:href><m:propstat><m:prop><m:getcontentlength>{}</m:getcontentlength></m:prop></m:propstat></m:response></m:multistatus>"#,
            DATA.len()
        );
        let (status, response) = match first.split_whitespace().next().unwrap() {
            "PROPFIND" => ("207 Multi-Status", xml.as_bytes()),
            "GET" => {
                assert!(first.contains("/docs/%E7%8C%AB%20a.md"));
                ("200 OK", DATA)
            }
            "PUT" => {
                assert!(noreplace);
                *receipt.lock().unwrap() = body;
                ("201 Created", b"".as_slice())
            }
            "MKCOL" => {
                assert!(noreplace);
                ("201 Created", b"".as_slice())
            }
            _ => panic!("unexpected HTTP method"),
        };
        let w = stream.get_mut();
        write!(
            w,
            "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
            response.len()
        )
        .unwrap();
        w.write_all(response).unwrap()
    });
    let root = format!("http://{}/docs/", listener.address);
    download_twice(&root, "猫 a.md");
    let p = Progress::default();
    let key = login(&root, "", Zeroizing::default(), true, false, &p).unwrap();
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("sample.txt");
    fs::write(&path, DATA).unwrap();
    Transfer::Upload {
        key: key.clone(),
        sub: "".into(),
        files: vec![path],
    }
    .run(&p, |_| Ok(()))
    .unwrap();
    assert_eq!(*uploaded.lock().unwrap(), DATA);
    Transfer::NewFolder {
        key: key.clone(),
        sub: "".into(),
        name: "计划".into(),
    }
    .run(&p, |_| Ok(()))
    .unwrap();
    disconnect(&key)
}
#[test]
fn local_passive_ftp_transfers_and_preserves_name() {
    let listener = server(move |stream| {
        let mut s = BufReader::new(stream);
        let mut data = None;
        s.get_mut()
            .write_all(b"220-Ready\r\n220 Welcome\r\n")
            .unwrap();
        loop {
            let mut line = String::new();
            if s.read_line(&mut line).unwrap() == 0 {
                return;
            }
            let writer = s.get_mut();
            let answer = match line.trim_end().split(' ').next().unwrap() {
                "QUIT" => return,
                "USER" => "331 Password".to_string(),
                "PASS" => "230 OK".into(),
                "TYPE" | "OPTS" => "200 OK".into(),
                "CWD" => "250 OK".into(),
                "EPSV" => {
                    let l = TcpListener::bind("127.0.0.1:0").unwrap();
                    let port = l.local_addr().unwrap().port();
                    data = Some(l);
                    format!("229 Data (|||{port}|)")
                }
                cmd @ ("MLSD" | "RETR") => {
                    let (mut data, _) = data.take().unwrap().accept().unwrap();
                    writer.write_all(b"150 Opening\r\n").unwrap();
                    if cmd == "MLSD" {
                        write!(data, "type=file;size={}; design 01.txt\r\n", DATA.len()).unwrap()
                    } else {
                        assert!(line.contains("/art/design 01.txt"));
                        data.write_all(DATA).unwrap()
                    }
                    drop(data);
                    "226 Completed".into()
                }
                _ => panic!("unexpected FTP command"),
            };
            write!(writer, "{answer}\r\n").unwrap()
        }
    });
    download_twice(&format!("ftp://{}/art/", listener.address), "design 01.txt")
}

#[test]
#[ignore = "requires a private loopback SFTP server, its temporary known_hosts and two fixture files"]
fn loopback_sftp() {
    let port = std::env::var("DESKTOP_FILES_LOCAL_SFTP")
        .unwrap()
        .parse::<u16>()
        .unwrap();
    let profile = PathBuf::from(std::env::var_os("DESKTOP_FILES_SFTP_PROFILE").unwrap());
    assert_eq!(std::env::home_dir().as_ref(), Some(&profile));
    assert!(profile.join("local-fixture").is_file());
    let root = format!("sftp://127.0.0.1:{port}/");
    let p = Progress::default();
    let secret = || Zeroizing::new("isolated".to_owned());
    let refused = login(&root, "reader", secret(), false, false, &p);
    assert!(refused.is_err(), "missing host key should prevent login");
    let trusted = profile.join(".ssh/known_hosts");
    assert!(!trusted.exists());
    File::create_new(&trusted)
        .unwrap()
        .write_all(&std::fs::read(profile.join("local-fixture")).unwrap())
        .unwrap();
    let key = login(&root, "reader", secret(), false, false, &p).unwrap();
    let entries = list(&key, "", &p).unwrap();
    assert_eq!(entries.len(), 2);
    let dir = tempfile::tempdir().unwrap();
    Transfer::Download {
        key: key.clone(),
        sub: "".into(),
        targets: vec!["文稿".into(), "main.txt".into()],
        dest: dir.path().into(),
    }
    .run(&p, |_| Ok(()))
    .unwrap();
    assert_eq!(
        fs::read(dir.path().join("文稿/说明.md")).unwrap(),
        b"read me"
    );
    assert_eq!(fs::read(dir.path().join("main.txt")).unwrap(), b"fixture");
    Transfer::NewFolder {
        key: key.clone(),
        sub: "".into(),
        name: "out".into(),
    }
    .run(&p, |_| Ok(()))
    .unwrap();
    Transfer::Upload {
        key: key.clone(),
        sub: "out".into(),
        files: vec![dir.path().join("main.txt")],
    }
    .run(&p, |_| Ok(()))
    .unwrap();
    let done = list(&key, "out", &p).unwrap();
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].item.size, 7);
    disconnect(&key)
}
