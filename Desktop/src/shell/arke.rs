//! Search runs only on a worker. Never block desktop input on an indexing
//! volume or keep stale searches running after the panel has been closed.
use super::*;
use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    os::windows::process::CommandExt,
    process::Stdio,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};

#[derive(Default, Clone)]
pub(crate) struct SearchControl(Arc<AtomicBool>);
impl SearchControl {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Release);
    }
    pub fn stopped(&self) -> bool {
        self.0.load(Ordering::Acquire)
    }
}

fn request(payload: &Value, stop: &SearchControl, timeout: Duration) -> Result<Value, String> {
    if stop.stopped() {
        return Err("操作已取消".into());
    }
    let exe = manager_exe().ok_or("找不到随附的文件管理器，请检查安装目录。")?;
    request_at(&exe, payload, stop, timeout)
}

pub(crate) fn request_at(
    exe: &Path,
    payload: &Value,
    stop: &SearchControl,
    timeout: Duration,
) -> Result<Value, String> {
    if stop.stopped() {
        return Err("操作已取消".into());
    }
    let mut cmd = manager_window(exe);
    if payload["cmd"] == "search" {
        cmd.env("MAC_DESKTOP_START_SEARCH", "1");
    }
    let start = Instant::now();
    let mut child = cmd
        .args(["--api", "-"])
        .creation_flags(0x08000000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .map_err(|e| e.to_string())?;
    let input = serde_json::to_vec(payload).map_err(|e| e.to_string())?;
    let reader = child.stdout.take().ok_or("无法读取文件管理器返回内容")?;
    let io = std::thread::Builder::new()
        .name("arke-reply".into())
        .spawn(move || {
            let mut out = Vec::new();
            // Arke emits a single JSON line. A cold start can leave a copy of
            // the writer with a background process long past CLI completion.
            BufReader::new(reader.take(1024 * 1024 + 1))
                .read_until(b'\n', &mut out)
                .map(|_| out)
        });
    let result = (|| {
        let mut input_pipe = child.stdin.take().ok_or("无法交给文件管理器")?;
        input_pipe.write_all(&input).map_err(|e| e.to_string())?;
        drop(input_pipe);
        loop {
            if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                return Ok(status.success());
            }
            if stop.stopped() || start.elapsed() > timeout {
                return Err("文件管理器尚未就绪".to_owned());
            }
            std::thread::sleep(Duration::from_millis(16));
        }
    })();
    if result.is_err() {
        // The only child we own here is this one CLI request, never the
        // resident file window or an external installation.
        let _ = child.kill();
        let _ = child.wait();
    }
    let success = result?;
    let io = io.map_err(|e| e.to_string())?;
    while !io.is_finished() {
        if stop.stopped() || start.elapsed() > timeout {
            return Err("文件管理器响应超时".into());
        }
        std::thread::sleep(Duration::from_millis(4));
    }
    let data = io
        .join()
        .map_err(|_| "读取文件管理器响应失败")?
        .map_err(|e| e.to_string())?;
    if !success || data.len() > 1024 * 1024 {
        return Err("文件管理器暂时不可用".into());
    }
    let value: Value = serde_json::from_slice(&data).map_err(|_| "文件管理器响应无效")?;
    if value["v"] != 1 || value.get("error").is_some() {
        return Err("文件管理器暂时不可用".into());
    }
    Ok(value)
}

fn hits(response: &Value) -> Result<(Vec<Entry>, bool), String> {
    let items = response["hits"]
        .as_array()
        .ok_or("文件管理器名称索引尚未就绪")?;
    let result = items
        .iter()
        .filter_map(|item| {
            let path = item["path"].as_str()?;
            if path.contains('\0') || !Path::new(path).is_absolute() {
                return None;
            }
            Some(Entry {
                name: label(path),
                path: path.into(),
            })
        })
        .take(6)
        .collect();
    Ok((
        result,
        items.len() > 6 || response["more"] == true || response["incomplete"] == true,
    ))
}
pub(crate) fn find(query: &str, stop: &SearchControl) -> Result<(Vec<Entry>, bool), String> {
    if windows_files() || query.trim().is_empty() || stop.stopped() {
        return Ok((Vec::new(), false));
    }
    if query.len() > 2048 {
        return Err("请缩短搜索词".into());
    }
    let payload = json!({"v":1,"cmd":"search","scope":"computer","query":query,"limit":7});
    let response = request(&payload, stop, Duration::from_secs(6))?;
    if stop.stopped() {
        return Ok((Vec::new(), false));
    }
    hits(&response)
}

pub(crate) fn file_preferences() -> Result<(), String> {
    if windows_files() {
        return Err("请先启用文件管理器".into());
    }
    request(
        &json!({"v":1,"cmd":"run","id":"open_settings"}),
        &SearchControl::default(),
        Duration::from_secs(12),
    )
    .map(|_| ())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_trusted_result_shapes_become_file_entries() {
        let mut rows = vec![
            json!({"path":"../bogus"}),
            json!({"path":"shell:RecycleBinFolder"}),
        ];
        for i in 0..9 {
            rows.push(json!({"path":format!(r"C:\active\测试 {i}.txt")}));
        }
        let (found, more) = hits(&json!({"v":1,"hits":rows})).unwrap();
        assert_eq!(found.len(), 6);
        assert_eq!(found[0].name, "测试 0.txt");
        assert!(more && hits(&json!({"v":1,"error":"unavailable"})).is_err());
        let (_, more) = hits(&json!({"v":1,"hits":[], "more":true})).unwrap();
        assert!(more);
    }
    #[test]
    fn cancelled_query_does_not_start_a_process() {
        let old = SearchControl::default();
        old.clone().cancel();
        assert!(old.stopped() && find("取消", &old).unwrap().0.is_empty());
    }
}
