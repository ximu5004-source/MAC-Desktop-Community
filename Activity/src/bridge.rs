use super::*;
use anyhow::{Result, ensure};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{BufRead, Read, Write};

#[derive(Default, Serialize, Deserialize, Debug)]
pub(super) enum Open {
    #[default]
    Focus,
    Page(u8),
    Pid(u32),
    Process(Identity),
    Files(Vec<PathBuf>),
}
impl Open {
    pub fn args(args: &[std::ffi::OsString]) -> Self {
        if let Some(cmd) = args.first() {
            let value = || args.get(1)?.to_str();
            if cmd == "--page"
                && let Some(page) = value().and_then(|s| s.parse().ok())
            {
                return Self::Page(page);
            }
            if cmd == "--process" {
                if let Some((pid, created)) = value().and_then(|v| v.split_once('@'))
                    && let (Ok(pid), Ok(created)) = (pid.parse::<u32>(), created.parse::<u64>())
                    && pid != 0
                    && created != 0
                {
                    return Self::Process(Identity { pid, created });
                }
                return Self::Focus;
            }
            if cmd == "--pid"
                && let Some(pid) = value().and_then(|s| s.parse().ok())
            {
                return Self::Pid(pid);
            }
            let paths = args
                .iter()
                .skip(usize::from(cmd == "--locks"))
                .take(64)
                .map(PathBuf::from)
                .filter(|p| p.is_absolute())
                .collect::<Vec<_>>();
            if !paths.is_empty() {
                return Self::Files(paths);
            }
        }
        Self::Focus
    }
}
pub(super) fn forward(start: &Open) -> bool {
    serde_json::to_vec(start)
        .ok()
        .and_then(|data| instance::request(ID, &data, true).ok())
        .is_some_and(|s| s == b"ok")
}
pub(super) fn serve(inbox: instance::Inbox, h: WindowHandle<Monitor>, cx: &mut App) {
    cx.spawn(async move |cx| {
        while let Ok(call) = inbox.recv().await {
            if call.expired() {
                continue;
            }
            if let Ok(req) = serde_json::from_slice::<queries::Query>(&call.data) {
                queries::serve(req, call, h, cx);
                continue;
            }
            let success = serde_json::from_slice::<Open>(&call.data).is_ok_and(|req| {
                h.update(cx, move |s, w, cx| {
                    s.show(w, cx);
                    s.route(req, w, cx)
                })
                .is_ok()
            });
            call.answer(if success {
                b"ok".to_vec()
            } else {
                b"closed".to_vec()
            })
        }
    })
    .detach()
}
impl Monitor {
    fn follow_process(&mut self, target: Identity, w: &mut Window, cx: &mut Cx) {
        self.go(Page::Tasks, w, cx);
        if let Some(t) = self
            .frame
            .pid(target.pid)
            .filter(|t| target.created == 0 || t.id == target)
        {
            self.jump(t.id, cx)
        } else {
            self.grid.selected.clear();
            self.grid.cursor = None;
            self.grid.anchor = None;
            self.grid.follow = Some(target);
            self.grid.direct = Some(target);
            self.search = format!("pid:{}", target.pid);
            self.find.update(cx, |t, cx| t.set_text(&self.search, cx));
            self.rebuild(cx);
            self.paused = false;
            self.ctrl_hold = false;
            self.refresh(cx)
        }
    }
    pub(super) fn route(&mut self, start: Open, w: &mut Window, cx: &mut Cx) {
        if self.working || self.panel.is_some() {
            return;
        }
        match start {
            Open::Focus => {}
            Open::Page(i) => {
                if let Some(&p) = Page::ALL.get(i.wrapping_sub(1) as usize) {
                    self.go(p, w, cx)
                }
            }
            Open::Pid(pid) => self.follow_process(Identity { pid, created: 0 }, w, cx),
            Open::Process(target) if target.created != 0 => self.follow_process(target, w, cx),
            Open::Files(paths) if paths.len() <= 64 && paths.iter().all(|p| p.is_absolute()) => {
                self.lock_files(paths, w, cx)
            }
            _ => (),
        }
    }
}

/// Local stdio only. Permission is checked again before *every* request so
/// an already running helper cannot outlive a revoked preference.
const LIMIT: u64 = 64 * 1024;
fn error(id: Value, code: i32, reason: &str) -> Value {
    json!({"jsonrpc":"2.0","id":id,"error":{"code":code,"message":reason}})
}
fn handle(
    v: Value,
    ready: &mut u8,
    allowed: bool,
    read: impl FnOnce(queries::Query) -> Value,
) -> Option<Value> {
    let id = v["id"].clone();
    if v["jsonrpc"] != "2.0" || !v["method"].is_string() {
        return Some(error(id, -32600, "Invalid request"));
    }
    let method = v["method"].as_str()?;
    if v.get("id").is_none() {
        if method == "notifications/initialized" && *ready == 1 && allowed {
            *ready = 2
        }
        return None;
    }
    if !allowed {
        *ready = 0;
        return Some(error(id, -32001, "Activity data access is turned off"));
    }
    let answer = match method {
        "initialize" => {
            let version = v["params"]["protocolVersion"]
                .as_str()
                .filter(|&s| matches!(s, "2025-11-25" | "2025-06-18" | "2025-03-26" | "2024-11-05"))
                .unwrap_or("2025-11-25");
            *ready = 1;
            json!({"protocolVersion":version,"capabilities":{"tools":{}},"serverInfo":{"name":"desktop-activity","version":env!("CARGO_PKG_VERSION")}})
        }
        "ping" => json!({}),
        _ if *ready != 2 => return Some(error(id, -32002, "Initialize the session first")),
        "tools/list" => queries::tools(),
        "tools/call" => {
            let params = &v["params"];
            let req = queries::Query {
                tool: params["name"].as_str().unwrap_or("").to_owned(),
                arguments: params
                    .get("arguments")
                    .cloned()
                    .unwrap_or_else(|| json!({})),
            };
            if !req.validate() {
                return Some(error(
                    id,
                    -32602,
                    "Unknown read-only tool or invalid arguments",
                ));
            }
            let mut data = read(req);
            if let Some(msg) = data["error"].as_str() {
                json!({"isError":true,"content":[{"type":"text","text":msg}]})
            } else {
                json!({"content":[{"type":"text","text":data["value"].take().to_string()}]})
            }
        }
        _ => return Some(error(id, -32601, "Method not found")),
    };
    Some(json!({"jsonrpc":"2.0","id":id,"result":answer}))
}
fn permission() -> bool {
    Preferences::read().is_ok_and(|p| p.stdio)
}
pub fn stdio() -> Result<()> {
    ensure!(permission(), "请先在活动监视器中开启只读助手访问");
    let mut stream = std::io::stdin().lock();
    let mut out = std::io::stdout().lock();
    let mut ready = 0;
    loop {
        let mut data = Vec::new();
        if stream
            .by_ref()
            .take(LIMIT + 1)
            .read_until(b'\n', &mut data)?
            == 0
        {
            break;
        }
        ensure!((data.len() as u64) <= LIMIT, "请求过长");
        let reply = match serde_json::from_slice(&data) {
            Err(_) => Some(error(Value::Null, -32700, "Invalid JSON")),
            Ok(v) => handle(v, &mut ready, permission(), |request| {
                let result = queries::request(request);
                if !permission() {
                    return json!({"error":"Permission revoked"});
                }
                result
            }),
        };
        if let Some(reply) = reply {
            serde_json::to_writer(&mut out, &reply)?;
            out.write_all(b"\n")?;
            out.flush()?
        }
    }
    Ok(())
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn approval_is_checked_after_the_handshake_too() {
        let mut ready = 0;
        let request = |method: &str, name: &str| json!({"jsonrpc":"2.0","method":method,"id":9,"params":{"name":name}});
        let read = |_: queries::Query| panic!("unexpected read");
        let busy = request("tools/call", "busy_apps");
        assert!(
            handle(busy.clone(), &mut ready, true, read)
                .unwrap()
                .get("error")
                .is_some()
        );
        handle(request("initialize", ""), &mut ready, true, read);
        handle(
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            &mut ready,
            true,
            read,
        );
        assert_eq!(ready, 2);
        assert!(
            handle(request("tools/call", "terminate"), &mut ready, true, read).unwrap()["error"]
                .is_object()
        );
        assert!(
            handle(busy.clone(), &mut ready, true, |_| json!({"value":42})).unwrap()["result"]["content"]
                .is_array()
        );
        assert!(handle(busy, &mut ready, false, read).unwrap()["error"].is_object());
        assert_eq!(ready, 0)
    }
}
