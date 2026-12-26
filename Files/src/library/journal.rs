//! Optional read-only NTFS name enumeration. Only a whole local volume
//! explicitly added in search settings is eligible. No privilege adjustment,
//! creation, deletion, resizing or acknowledgement of the system journal.
use super::*;
use std::os::windows::{fs::OpenOptionsExt, io::AsRawHandle};
use windows::Win32::{
    Foundation::{ERROR_HANDLE_EOF, HANDLE},
    Storage::FileSystem::*,
    System::{IO::DeviceIoControl, Ioctl::*},
};

const CHANGE_MASK: u32 = USN_REASON_FILE_CREATE
    | USN_REASON_FILE_DELETE
    | USN_REASON_RENAME_OLD_NAME
    | USN_REASON_RENAME_NEW_NAME
    | USN_REASON_HARD_LINK_CHANGE
    | USN_REASON_BASIC_INFO_CHANGE
    | USN_REASON_REPARSE_POINT_CHANGE
    | USN_REASON_SECURITY_CHANGE;
const SKIP: u32 = FILE_ATTRIBUTE_REPARSE_POINT.0
    | FILE_ATTRIBUTE_HIDDEN.0
    | FILE_ATTRIBUTE_SYSTEM.0
    | FILE_ATTRIBUTE_RECALL_ON_DATA_ACCESS.0
    | FILE_ATTRIBUTE_RECALL_ON_OPEN.0
    | FILE_ATTRIBUTE_OFFLINE.0;
const BLOCK: usize = 512 * 1024;
const MAX_CHANGED: usize = 8_192;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub(super) struct Cursor {
    pub root: PathBuf,
    pub serial: u64,
    journal: u64,
    next: i64,
}
impl Cursor {
    fn valid(&self, now: &Cursor, floor: i64) -> bool {
        self.root == now.root
            && self.serial == now.serial
            && self.journal == now.journal
            && self.next >= floor
            && self.next <= now.next
    }
}

pub(super) fn directory_id(dir: &Path) -> Option<(u64, u64)> {
    // Opening a directory for listing is deliberate: access to the volume
    // does not imply permission to show a particular directory's contents.
    let f = fs::File::options()
        .access_mode(FILE_LIST_DIRECTORY.0 | FILE_READ_ATTRIBUTES.0)
        .custom_flags((FILE_FLAG_BACKUP_SEMANTICS | FILE_FLAG_OPEN_REPARSE_POINT).0)
        .open(dir)
        .ok()?;
    use std::os::windows::fs::MetadataExt;
    let m = f.metadata().ok()?;
    if !m.is_dir() || (dir.parent().is_some() && m.file_attributes() & SKIP != 0) {
        return None;
    }
    let (serial, id) = crate::jobs::handle_id(&f)?;
    if id[8..] != [0u8; 8] {
        return None;
    }
    Some((serial, u64::from_le_bytes(id[..8].try_into().ok()?)))
}

pub(super) struct Volume {
    file: fs::File,
    cursor: Cursor,
    minimum: i64,
}
pub(super) struct Name {
    pub name: String,
    pub directory: Option<u64>,
}
pub(super) struct Tree {
    pub cursor: Cursor,
    pub children: HashMap<u64, Vec<Name>>,
}
#[derive(Debug)]
struct Record<'a> {
    id: u64,
    parent: u64,
    attr: u32,
    name: &'a [u8],
}
impl Record<'_> {
    fn decode(&self) -> Option<String> {
        let text = char::decode_utf16(
            self.name
                .as_chunks::<2>()
                .0
                .iter()
                .map(|b| u16::from_le_bytes([b[0], b[1]])),
        )
        .collect::<Result<String, _>>()
        .ok()?;
        if text.is_empty()
            || text.contains(['/', '\\', '\t', '\n', '\r', '\0', ':'])
            || text == "."
            || text == ".."
        {
            None
        } else {
            Some(text)
        }
    }
}
fn fixed<const N: usize>(data: &[u8], i: usize) -> [u8; N] {
    // Callers verify the size of the fixed header before decoding its fields.
    data[i..i + N].try_into().unwrap()
}
// Variable-length records; FileName is not a NUL-terminated field. Refuse
// unfamiliar record versions and rebuild by directory traversal instead.
fn parse(data: &[u8], mut visit: impl FnMut(Record<'_>) -> Result<()>) -> Result<u64> {
    ensure!(data.len() >= 8, "日志返回不完整");
    let next = u64::from_le_bytes(fixed(data, 0));
    let mut buf = &data[8..];
    while !buf.is_empty() {
        ensure!(buf.len() >= 60, "日志记录截断");
        let len = u32::from_le_bytes(fixed(buf, 0)) as usize;
        ensure!(
            (60..=buf.len()).contains(&len) && len.is_multiple_of(8),
            "日志长度无效"
        );
        ensure!(
            u16::from_le_bytes(fixed(buf, 4)) == 2,
            "仅处理 NTFS V2 记录"
        );
        let bytes = u16::from_le_bytes(fixed(buf, 56)) as usize;
        let offset = u16::from_le_bytes(fixed(buf, 58)) as usize;
        ensure!(
            bytes.is_multiple_of(2)
                && offset.is_multiple_of(2)
                && offset >= 60
                && offset + bytes <= len,
            "日志名称无效"
        );
        visit(Record {
            id: u64::from_le_bytes(fixed(buf, 8)),
            parent: u64::from_le_bytes(fixed(buf, 16)),
            attr: u32::from_le_bytes(fixed(buf, 52)),
            name: &buf[offset..offset + bytes],
        })?;
        buf = &buf[len..];
    }
    Ok(next)
}

impl Volume {
    pub fn open(root: &Path) -> Result<Self> {
        ensure!(
            root.parent().is_none() && local(root) && catalog::supported(root),
            "请选择本机磁盘根目录"
        );
        let (serial, _) = directory_id(root).context("无法访问卷根目录")?;
        let drive = root.as_os_str().as_encoded_bytes()[0] as char;
        ensure!(drive.is_ascii_alphabetic(), "盘符无效");
        let file = fs::File::options()
            .read(true)
            .share_mode((FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE).0)
            .open(format!(r"\\.\{drive}:"))?;
        let mut info = USN_JOURNAL_DATA_V0::default();
        let mut size = 0;
        unsafe {
            DeviceIoControl(
                HANDLE(file.as_raw_handle()),
                FSCTL_QUERY_USN_JOURNAL,
                None,
                0,
                Some((&raw mut info).cast()),
                size_of_val(&info) as u32,
                Some(&mut size),
                None,
            )?;
        }
        ensure!(
            size as usize >= size_of_val(&info)
                && info.NextUsn >= info.FirstUsn
                && info.FirstUsn >= 0,
            "卷日志不可用"
        );
        Ok(Self {
            file,
            cursor: Cursor {
                root: root.to_owned(),
                serial,
                journal: info.UsnJournalID,
                next: info.NextUsn,
            },
            minimum: info.FirstUsn.max(info.LowestValidUsn),
        })
    }
    fn read<T>(&self, op: u32, request: &T, data: &mut [u8]) -> windows::core::Result<usize> {
        let mut returned = 0u32;
        unsafe {
            DeviceIoControl(
                HANDLE(self.file.as_raw_handle()),
                op,
                Some((request as *const T).cast()),
                size_of_val(request) as u32,
                Some(data.as_mut_ptr().cast()),
                data.len() as u32,
                Some(&mut returned),
                None,
            )?;
        }
        Ok(returned as usize)
    }
    pub fn enumerate(self, stop: &ScanControl, tick: &mut impl FnMut(usize)) -> Result<Tree> {
        let mut req = MFT_ENUM_DATA_V0 {
            StartFileReferenceNumber: 0,
            LowUsn: 0,
            HighUsn: i64::MAX,
        };
        let mut buf = vec![0u8; BLOCK];
        let mut children = HashMap::<u64, Vec<Name>>::new();
        let mut count = 0;
        let mut bytes = 0;
        let mut at = Instant::now();
        loop {
            ensure!(!stop.stopped(), "已取消");
            let len = match self.read(FSCTL_ENUM_USN_DATA, &req, &mut buf) {
                Ok(n) => n,
                Err(e) if e.code() == ERROR_HANDLE_EOF.to_hresult() => break,
                Err(e) => return Err(e.into()),
            };
            let next = parse(buf.get(..len).context("MFT 缓冲区无效")?, |record| {
                if record.id == record.parent || record.attr & SKIP != 0 {
                    return Ok(());
                }
                if let Some(name) = record.decode() {
                    count += 1;
                    bytes += size_of::<Name>() + name.len();
                    ensure!(
                        count <= LIMIT && bytes <= 320 * 1024 * 1024,
                        "卷目录过大，按目录扫描"
                    );
                    let directory =
                        (record.attr & FILE_ATTRIBUTE_DIRECTORY.0 != 0).then_some(record.id);
                    children
                        .entry(record.parent)
                        .or_default()
                        .push(Name { name, directory });
                }
                Ok(())
            })?;
            ensure!(next > req.StartFileReferenceNumber, "卷游标未前移");
            req.StartFileReferenceNumber = next;
            if at.elapsed() >= Duration::from_millis(200) {
                tick(count);
                at = Instant::now();
            }
        }
        Ok(Tree {
            cursor: self.cursor,
            children,
        })
    }
    pub fn changes(self, old: &Cursor, stop: &ScanControl) -> Result<(Cursor, HashMap<u64, bool>)> {
        ensure!(old.valid(&self.cursor, self.minimum), "更新日志已轮换");
        let mut req = READ_USN_JOURNAL_DATA_V0 {
            StartUsn: old.next,
            ReasonMask: CHANGE_MASK,
            ReturnOnlyOnClose: 0,
            Timeout: 0,
            BytesToWaitFor: 0,
            UsnJournalID: old.journal,
        };
        let mut dirty = HashMap::new();
        let mut buf = vec![0; BLOCK];
        while req.StartUsn < self.cursor.next {
            ensure!(!stop.stopped(), "已取消");
            let n = self.read(FSCTL_READ_USN_JOURNAL, &req, &mut buf)?;
            let next = parse(buf.get(..n).context("日志缓冲区无效")?, |r| {
                let all = dirty.entry(r.parent).or_insert(false);
                *all |= r.attr & FILE_ATTRIBUTE_DIRECTORY.0 != 0;
                ensure!(dirty.len() <= MAX_CHANGED, "变更范围过大，重建索引");
                Ok(())
            })? as i64;
            ensure!(next > req.StartUsn, "日志游标未前移");
            req.StartUsn = next;
        }
        // The final read may contain newer changes. Checkpoint only through
        // the initial query, making race-window events safe to reapply.
        Ok((self.cursor, dirty))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn block(name: &str) -> Vec<u8> {
        let text = name
            .encode_utf16()
            .flat_map(u16::to_le_bytes)
            .collect::<Vec<_>>();
        let len = (64 + text.len()).next_multiple_of(8);
        let mut raw = vec![0; 8 + len];
        raw[..8].copy_from_slice(&35u64.to_le_bytes());
        let r = &mut raw[8..];
        r[..4].copy_from_slice(&(len as u32).to_le_bytes());
        r[4..6].copy_from_slice(&2u16.to_le_bytes());
        r[8..16].copy_from_slice(&422u64.to_le_bytes());
        r[16..24].copy_from_slice(&37u64.to_le_bytes());
        r[52..56].copy_from_slice(&FILE_ATTRIBUTE_DIRECTORY.0.to_le_bytes());
        r[56..58].copy_from_slice(&(text.len() as u16).to_le_bytes());
        r[58..60].copy_from_slice(&64u16.to_le_bytes());
        r[64..64 + text.len()].copy_from_slice(&text);
        raw
    }
    #[test]
    fn records_follow_offsets_and_reject_invalid_ranges() {
        let mut raw = block("测试😀.txt");
        raw.extend_from_slice(&block("乙")[8..]);
        let mut found = Vec::new();
        assert_eq!(
            parse(&raw, |v| {
                assert_eq!((v.parent, v.id), (37, 422));
                found.push(v.decode().unwrap());
                Ok(())
            })
            .unwrap(),
            35
        );
        assert_eq!(found, ["测试😀.txt", "乙"]);
        for cut in (0..raw.len()).filter(|c| *c != 8 && *c != block("测试😀.txt").len()) {
            assert!(parse(&raw[..cut], |_| Ok(())).is_err());
        }
        for (p, b) in [(8, 0), (12, 3), (64, 255), (66, 0), (66, 254)] {
            let mut invalid = raw.clone();
            invalid[p] = b;
            assert!(parse(&invalid, |_| Ok(())).is_err());
        }
        assert!(
            parse(&block("../test"), |r| {
                assert!(r.decode().is_none());
                Ok(())
            })
            .is_ok()
        );
    }
    #[test]
    fn cursor_must_match_volume_generation_and_retained_range() {
        let at = Cursor {
            root: PathBuf::from("C:\\"),
            serial: 1,
            journal: 32,
            next: 100,
        };
        let next = Cursor {
            next: 200,
            ..at.clone()
        };
        assert!(at.valid(&next, 100));
        assert!(!at.valid(&next, 101));
        assert!(!next.valid(&at, 0));
        assert!(
            !Cursor {
                serial: 2,
                ..at.clone()
            }
            .valid(&next, 0)
        );
        assert!(!Cursor { journal: 100, ..at }.valid(&next, 0));
    }
    #[test]
    #[ignore = "read-only availability check, never enumerates entries or changes a journal"]
    fn capability() {
        let root = PathBuf::from(format!("{}\\", std::env::var("SystemDrive").unwrap()));
        assert!(directory_id(&root).is_some());
        match Volume::open(&root) {
            Ok(v) => {
                let cursor = v.cursor.clone();
                assert!(
                    v.changes(&cursor, &ScanControl::default())
                        .unwrap()
                        .1
                        .is_empty()
                );
                eprintln!("OS volume change journal available");
            }
            Err(e) => eprintln!("OS volume change journal unavailable; folder fallback: {e}"),
        }
    }
}
