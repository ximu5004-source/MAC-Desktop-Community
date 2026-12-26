//! The Windows Portable Devices storage provider handles MTP/PTP. Device
//! identifiers live in this process, never in bookmarks, logs or tab titles.
use super::*;
use crate::native::apartment;
use desktop_kit::shell::parsing_name;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::{
    Devices::{Enumeration::DeviceInformation, Portable::StorageDevice},
    Storage::{
        CreationCollisionOption, NameCollisionOption, StorageFile, StorageFolder, StorageItemTypes,
        Streams::DataReader,
    },
    core::HSTRING,
};
static DEVICES: LazyLock<Mutex<HashMap<String, (String, HSTRING)>>> =
    LazyLock::new(Default::default);
pub fn title(key: &str) -> String {
    DEVICES
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(key)
        .map(|p| p.0.clone())
        .unwrap_or_else(|| "便携设备".into())
}
pub fn discover() -> Result<Vec<Entry>> {
    apartment(|| {
        let selector = StorageDevice::GetDeviceSelector()?;
        let devices = DeviceInformation::FindAllAsyncAqsFilter(&selector)?.join()?;
        let mut result = HashMap::new();
        let mut entries = vec![];
        for i in 0..devices.Size()?.min(128) {
            let device = devices.GetAt(i)?;
            if !device.IsEnabled().unwrap_or_default() {
                continue;
            }
            let id = device.Id()?;
            let label = device.Name()?.to_string_lossy();
            if label.is_empty() {
                continue;
            }
            let mut hasher = DefaultHasher::new();
            id.hash(&mut hasher);
            let key = format!("portable://d{:016x}/", hasher.finish());
            let mut item = Entry::virtual_entry(PathBuf::from(&key), label.clone(), true, 0, 0);
            item.member = Some(key.clone());
            item.family = Some((3, "便携设备".into()));
            entries.push(item);
            result.insert(key, (label, id));
        }
        *DEVICES.lock().unwrap_or_else(|e| e.into_inner()) = result;
        Ok(entries)
    })
}
pub(super) fn call(site: &Site, sub: &str, op: Request<'_>, p: &Progress) -> Result<Vec<Node>> {
    let get = || {
        DEVICES
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .get(site.base.as_str())
            .cloned()
    };
    if get().is_none() {
        let _ = discover()?;
    }
    let (_, id) = get().context("未连接设备，请连接 USB 并在设备上允许文件传输")?;
    apartment(|| {
        let folder =
            StorageDevice::FromId(&id).context("设备存储不可用，请解锁设备或允许文件传输")?;
        run(folder, sub, op, p)
    })
}
fn run(mut dir: StorageFolder, sub: &str, op: Request<'_>, p: &Progress) -> Result<Vec<Node>> {
    valid_relative(sub)?;
    let (parent, name) = if matches!(op, Request::List) {
        (sub, "")
    } else {
        sub.rsplit_once('/').unwrap_or(("", sub))
    };
    for part in parent.split('/').filter(|s| !s.is_empty()) {
        p.check()?;
        dir = dir.GetFolderAsync(&HSTRING::from(part))?.join()?;
    }
    let mut items = Vec::new();
    let name = HSTRING::from(name);
    match op {
        Request::List => {
            let mut start = 0;
            loop {
                p.check()?;
                let block = dir.GetItemsAsync(start, 128)?.join()?;
                let size = block.Size()?;
                if size == 0 {
                    break;
                }
                for i in 0..size {
                    p.check()?;
                    let item = block.GetAt(i)?;
                    let name = item.Name()?.to_string_lossy();
                    let folder = item.IsOfType(StorageItemTypes::Folder)?;
                    let mut bytes = 0;
                    let mut time = 0;
                    if !folder
                        && start < 256
                        && let Ok(props) = item.GetBasicPropertiesAsync()?.join()
                    {
                        bytes = props.Size().unwrap_or_default();
                        if let Ok(date) = props.DateModified() {
                            time = date.UniversalTime / 10_000_000 - 11_644_473_600
                        }
                    }
                    if let Some(n) = Node::new(name, folder, bytes, time) {
                        items.push(n)
                    }
                }
                start += size;
                ensure!((start as usize) <= MAX_LIST, "目录项目过多");
                if size < 128 {
                    break;
                }
            }
        }
        Request::Get(f) => {
            let src = dir.GetFileAsync(&name)?.join()?;
            let stream = src.OpenReadAsync()?.join()?;
            let input = DataReader::CreateDataReader(&stream.GetInputStreamAt(0)?)?;
            let mut data = vec![0u8; 131072];
            loop {
                p.check()?;
                let n = input.LoadAsync(data.len() as u32)?.join()? as usize;
                if n == 0 {
                    break;
                }
                input.ReadBytes(&mut data[..n])?;
                f.write_all(&data[..n])?;
                p.advance(n as u64)
            }
            let _ = input.Close();
            let _ = stream.Close();
        }
        Request::Put(path) => {
            let local = StorageFile::GetFileFromPathAsync(&parsing_name(path))?.join()?;
            local
                .CopyOverload(&dir, &name, NameCollisionOption::FailIfExists)?
                .join()?;
            p.advance(path.metadata()?.len());
        }
        Request::Create => {
            dir.CreateFolderAsync(&name, CreationCollisionOption::FailIfExists)?
                .join()?;
        }
    }
    Ok(items)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn storage_provider_staged_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let p = Progress::default();
        std::fs::write(root.join("asset.bin"), [1, 99, 8, 0]).unwrap();
        apartment(|| {
            let folder = StorageFolder::GetFolderFromPathAsync(&parsing_name(root))
                .unwrap()
                .join()
                .unwrap();
            run(folder.clone(), "相册", Request::Create, &p).unwrap();
            let file = root.join("asset.bin");
            run(folder.clone(), "相册/复制.bin", Request::Put(&file), &p).unwrap();
            assert!(run(folder.clone(), "相册/复制.bin", Request::Put(&file), &p).is_err());
            let list = run(folder.clone(), "相册", Request::List, &p).unwrap();
            assert_eq!((list[0].name.as_str(), list[0].bytes), ("复制.bin", 4));
            let to = root.join("result.bin");
            run(
                folder,
                "相册/复制.bin",
                Request::Get(&mut File::create_new(&to).unwrap()),
                &p,
            )
            .unwrap();
            assert_eq!(std::fs::read(to).unwrap(), [1, 99, 8, 0]);
        });
    }
    #[test]
    #[ignore = "queries the local WPD device selector without reading any device content"]
    fn count_portable_devices() {
        eprintln!("WPD count {}", discover().unwrap().len());
    }
}
