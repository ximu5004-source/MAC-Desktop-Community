//! Windows zone data is an alternate stream. Preserve it before publishing
//! staged outputs. A server transfer never stores an address or a password
//! in this stream, even when the server provides a URL containing them.
use anyhow::{Context, Result, ensure};
use std::{
    fs::File,
    io::{Read, Write},
    path::{Path, PathBuf},
};
pub(crate) const INTERNET: &[u8] = b"[ZoneTransfer]\r\nZoneId=3\r\n";
fn stream(file: &Path) -> PathBuf {
    let mut name = file.as_os_str().to_owned();
    name.push(":Zone.Identifier");
    PathBuf::from(name)
}
pub(crate) fn read(file: &Path) -> Result<Vec<u8>> {
    let mut zone = Vec::new();
    match File::open(stream(file)) {
        Ok(data) => {
            data.take(65537).read_to_end(&mut zone)?;
            ensure!(zone.len() <= 65536, "Windows 来源标记异常，未写入目标文件");
        }
        Err(e)
            if e.kind() == std::io::ErrorKind::NotFound
                || matches!(e.raw_os_error(), Some(1 | 50 | 123)) => {}
        Err(e) => return Err(e).context("无法读取 Windows 来源标记"),
    }
    Ok(zone)
}
pub(crate) fn attach(file: &Path, zone: &[u8]) -> Result<()> {
    if zone.is_empty() {
        return Ok(());
    }
    ensure!(file.symlink_metadata()?.is_file(), "无法写入文件来源标记");
    let mut output = File::create(stream(file))
        .context("目标位置无法保存 Windows 来源标记，请改用支持文件流的磁盘")?;
    output.write_all(zone)?;
    output.flush()?;
    Ok(())
}
