//! The CLI uses a same-logon, same-executable pipe. Other applications can
//! optionally query the UI with WM_COPYDATA. Neither accepts shell strings.
mod open;
mod snapshot;
use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use commands::Act;
use desktop_kit::instance;
use serde_json::{Value, json};
pub(super) use snapshot::observe;
pub(super) const ENDPOINT: &str = "files-v1";

#[derive(Debug)]
struct Issue(&'static str, String);
impl std::fmt::Display for Issue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.1)
    }
}
impl std::error::Error for Issue {}
fn issue(code: &'static str, message: impl Into<String>) -> anyhow::Error {
    Issue(code, message.into()).into()
}
fn failure(e: anyhow::Error) -> Value {
    let code = e.downcast_ref::<Issue>().map_or("bad_request", |v| v.0);
    json!({"ok":false,"v":1,"error":{"code":code,"message":e.to_string()}})
}
fn bytes(v: &Value) -> Vec<u8> {
    let data = serde_json::to_vec(v).unwrap_or_default();
    if data.len() <= 4 * 1024 * 1024 {
        data
    } else {
        br#"{"ok":false,"v":1,"error":{"code":"unavailable","message":"Response too large. Try selection=false."}}"#.to_vec()
    }
}
fn command(v: &Value) -> Result<&str> {
    ensure!(v.is_object(), "请求应为 JSON 对象");
    if v["v"].as_u64() != Some(1) {
        return Err(issue("unsupported_version", "需要第 1 版请求"));
    }
    let cmd = v["cmd"].as_str().context("缺少命令")?;
    match cmd {
        "state" => ensure!(
            v.get("selection").is_none_or(Value::is_boolean),
            "selection 应为布尔值"
        ),
        "open" => open::validate(v)?,
        "run" => {
            action(v)?;
        }
        "search" => {
            ensure!(
                v["query"].as_str().is_some_and(|q| !q.trim().is_empty()),
                "请输入搜索内容"
            );
            ensure!(
                v.get("limit")
                    .is_none_or(|n| n.as_u64().is_some_and(|n| n > 0)),
                "limit 应为正整数"
            );
            ensure!(
                v.get("scope").is_none_or(|scope| scope == "computer"),
                "无效的搜索范围"
            );
        }
        "commands" | "launch" => {}
        _ => return Err(issue("unknown_command", "未知命令")),
    }
    Ok(cmd)
}
fn missing(err: &anyhow::Error) -> bool {
    err.downcast_ref::<std::io::Error>()
        .is_some_and(|e| e.kind() == std::io::ErrorKind::NotFound)
}
fn request(v: &Value) -> Result<Value> {
    let cmd = command(v)?;
    if cmd == "commands" {
        return Ok(commands());
    }
    if cmd == "launch" {
        return Err(issue("not_allowed", "内部命令"));
    }
    if cmd == "search" {
        return listing::reply(serde_json::from_value(v.clone())?);
    }
    let data = serde_json::to_vec(v)?;
    let focus = cmd == "open" || cmd == "run" && focus_command(action(v)?);
    let call = || instance::request(ENDPOINT, &data, focus);
    let result = match call() {
        Ok(reply) => reply,
        Err(e) if missing(&e) && cmd == "state" => {
            return Ok(json!({"v":1,"ok":true,"windows":[]}));
        }
        Err(e) if missing(&e) => {
            // Only spawn our own executable, never any part of the request.
            // Retrying is safe only before a pipe has accepted the call.
            let mut child = std::process::Command::new(std::env::current_exe()?)
                .args(["--home"])
                .stdin(std::process::Stdio::null())
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .spawn()?;
            let start = Instant::now();
            loop {
                match call() {
                    Ok(data) => break data,
                    Err(e)
                        if missing(&e)
                            && start.elapsed() < Duration::from_secs(6)
                            && child.try_wait()?.is_none() =>
                    {
                        std::thread::sleep(Duration::from_millis(60))
                    }
                    _ => return Err(issue("unavailable", "窗口启动后未及时响应")),
                }
            }
        }
        Err(_) => return Err(issue("unavailable", "未能连接文件窗口")),
    };
    Ok(serde_json::from_slice(&result)?)
}
pub(super) fn api(arg: Option<&OsString>) -> Result<()> {
    let reply = (|| -> Result<Value> {
        let mut data = vec![];
        if let Some(s) = arg.filter(|s| *s != "-") {
            data = s.to_string_lossy().as_bytes().to_vec()
        } else {
            std::io::stdin()
                .take(128 * 1024 + 1)
                .read_to_end(&mut data)?;
        }
        ensure!(data.len() <= 128 * 1024, "请求过长");
        let mut v: Value =
            serde_json::from_slice(data.strip_prefix(&[0xef, 0xbb, 0xbf]).unwrap_or(&data))?;
        if v["cmd"] == "open"
            && let Some(path) = v["path"].as_str()
            && !path.trim().is_empty()
            && !path.contains("://")
            && !Path::new(path).is_absolute()
        {
            v["path"] = json!(std::path::absolute(path)?);
        }
        request(&v)
    })()
    .unwrap_or_else(failure);
    let mut out = std::io::stdout().lock();
    out.write_all(&bytes(&reply))?;
    out.write_all(b"\n")?;
    out.flush()?;
    ensure!(reply["ok"] != false, "请求未完成");
    Ok(())
}
pub(super) fn forward(start: &Start) -> bool {
    let Ok(data) = serde_json::to_vec(start) else {
        return false;
    };
    let mut req = br#"{"cmd":"launch","v":1,"start":"#.to_vec();
    req.extend(data);
    req.push(b'}');
    instance::request(ENDPOINT, &req, true)
        .is_ok_and(|v| serde_json::from_slice::<Value>(&v).is_ok_and(|r| r["ok"] == true))
}
pub(super) fn serve(rx: instance::Inbox, cx: &mut App) {
    snapshot::install(cx);
    cx.spawn(async move |cx| {
        while let Ok(call) = rx.recv().await {
            if call.expired() {
                continue;
            }
            let request = serde_json::from_slice::<Value>(&call.data);
            let result = async {
                let v = request?;
                let target = resolve(&v, cx).await?;
                ensure!(!call.expired(), "请求已超时");
                cx.update(|cx| handle(&v, target, None, cx))
            }
            .await
            .unwrap_or_else(failure);
            call.answer(bytes(&result));
        }
    })
    .detach()
}

async fn resolve(v: &Value, cx: &mut AsyncApp) -> Result<Option<open::Target>> {
    if command(v)? != "open" {
        return Ok(None);
    }
    let v = v.clone();
    cx.background_spawn(async move { open::resolve(&v) })
        .await
        .map(Some)
}
fn active(cx: &App) -> Vec<WindowHandle<Browser>> {
    let mut list = Vec::new();
    for item in cx
        .active_window()
        .into_iter()
        .chain(cx.window_stack().unwrap_or_default())
        .chain(cx.windows())
    {
        if let Some(h) = item.downcast::<Browser>()
            && !list.contains(&h)
        {
            list.push(h)
        }
    }
    list
}
pub(super) fn allowed() -> Vec<(&'static str, &'static str, Act)> {
    vec![
        ("tab.new", "新建标签页", Act::NewTab),
        ("tab.restore", "重新打开标签页", Act::Reopen),
        ("view.refresh", "刷新", Act::Refresh),
        ("view.icons", "图标", Act::View(View::Icons)),
        ("view.details", "详细信息", Act::View(View::Details)),
        ("view.photos", "照片", Act::View(View::Photos)),
        ("view.list", "列表", Act::View(View::List)),
        ("view.columns", "分栏", Act::View(View::Columns)),
        ("view.split", "拆分窗口", Act::Split),
        ("view.sidebar", "侧边栏", Act::Sidebar),
        ("view.preview", "预览栏", Act::Inspector),
        ("view.find", "搜索", Act::Search),
        ("view.filter", "筛选", Act::Filter),
        ("go.back", "返回", Act::Back),
        ("go.forward", "前进", Act::Forward),
        ("go.up", "上一级", Act::MoveUp),
        ("go.home", "个人主页", Act::Home),
        ("go.computer", "这台电脑", Act::Computer),
        ("go.recycle", "回收站", Act::Recycle),
        ("app.settings", "设置", Act::Settings),
        ("app.jobs", "文件操作", Act::Progress),
        ("address_bar", "输入路径", Act::Path),
        ("command_palette", "命令面板", Act::Commands),
        ("select_all", "全选", Act::SelectAll),
        ("invert_selection", "反选", Act::Invert),
        ("other_pane", "切换窗格", Act::FocusOther),
        ("downloads", "下载", Act::Downloads),
        ("desktop", "桌面", Act::Desktop),
        ("recent", "最近使用", Act::Recent),
        ("shortcuts", "快捷键", Act::ShortcutHelp),
    ]
}
fn commands() -> Value {
    json!({"v":1,"ok":true,"commands":allowed().iter().map(|(id,name,_)|json!({"id":id,"name":name})).collect::<Vec<_>>()})
}
fn action(v: &Value) -> Result<Act> {
    let id = v["id"].as_str().context("缺少命令 id")?;
    let alias = match id {
        "new_tab" => "tab.new",
        "restore_tab" => "tab.restore",
        "refresh" => "view.refresh",
        "details" => "view.details",
        "icons" => "view.icons",
        "list" => "view.list",
        "photos" => "view.photos",
        "columns" => "view.columns",
        "split" => "view.split",
        "toggle_sidebar" => "view.sidebar",
        "toggle_preview" => "view.preview",
        "search" => "view.find",
        "filter" => "view.filter",
        "back" => "go.back",
        "forward" => "go.forward",
        "up" => "go.up",
        "home" => "go.home",
        "this_pc" => "go.computer",
        "recycle_bin" => "go.recycle",
        "settings" => "app.settings",
        "delete" | "rename" | "paste" | "cut" | "new_folder" | "new_file" | "undo" | "redo"
        | "extract" | "compress" | "restore" | "move" | "duplicate" | "files.delete" => {
            return Err(issue("not_allowed", "不允许脚本修改文件"));
        }
        _ => id,
    };
    allowed()
        .into_iter()
        .find(|(code, _, _)| *code == alias)
        .map(|(_, _, cmd)| cmd)
        .ok_or_else(|| issue("unknown_command", "此操作不支持外部调用"))
}
fn focus_command(act: Act) -> bool {
    matches!(
        act,
        Act::Settings
            | Act::Search
            | Act::Filter
            | Act::Path
            | Act::Commands
            | Act::ShortcutHelp
            | Act::Progress
    )
}
fn handle(
    v: &Value,
    target: Option<open::Target>,
    hwnd: Option<isize>,
    cx: &mut App,
) -> Result<Value> {
    let cmd = command(v)?;
    let windows = active(cx);
    if cmd == "state" {
        let selection = v["selection"].as_bool().unwrap_or(true);
        let list: Vec<_> = windows
            .into_iter()
            .take(128)
            .filter_map(|h| {
                h.update(cx, |s, w, _| snapshot::window(s, w, selection))
                    .ok()
            })
            .collect();
        return Ok(snapshot::state(list, selection));
    }
    let current = if let Some(hwnd) = hwnd {
        windows.into_iter().find(|h| {
            h.update(cx, |s, w, _| {
                s.prefs.window_api && ui::hwnd(w).is_some_and(|h| h.0 as isize == hwnd)
            })
            .unwrap_or(false)
        })
    } else {
        windows.first().copied()
    }
    .ok_or_else(|| issue("unavailable", "没有可用的文件窗口"))?;
    match cmd {
        "launch" => {
            let start: Start = serde_json::from_value(v["start"].clone())?;
            ensure!(
                start.settings.is_none()
                    || (start.place.is_none() && start.select.is_none() && !start.properties),
                "请单独打开设置"
            );
            let reuse = !start.new_window
                && current.update(cx, |s, _, _| {
                    if start.settings.is_some() {
                        s.drag.is_none()
                            && (!s.modal() || (s.config.is_some() && s.prompt.is_none()))
                    } else {
                        s.prefs.single_window && !s.modal() && s.drag.is_none()
                    }
                })?;
            if !reuse {
                let next = open_window(start, cx).context("无法新建文件窗口")?;
                next.update(cx, |_, w, _| ui::raise(w))?;
            } else {
                current.update(cx, |s, w, cx| {
                    if let Some(tab) = start.settings {
                        s.show_config(tab, w, cx);
                    } else if let Some(place) = start.place {
                        let existing = s
                            .tabs
                            .iter()
                            .position(|t| t.panes[t.side].place() == &place);
                        if let Some(i) = existing {
                            // An explicit reveal is independent of the filter and
                            // folded groups in a tab that happens to be open.
                            if start.select.is_some() {
                                let tab = &mut s.tabs[i];
                                let p = &mut tab.panes[tab.side];
                                p.table.clear();
                                p.table.filter.clear();
                                p.table.collapsed.clear();
                                p.reveal_also.clear();
                            }
                            s.activate_tab(i, w, cx)
                        } else {
                            s.new_tab(place, true, w, cx)
                        }
                        s.pane_mut().reveal = start.select;
                        s.pane_mut().reveal_also.clear();
                        s.inspector.info = start.properties;
                    }
                    ui::raise(w);
                    cx.notify()
                })?;
            }
        }
        "open" => {
            let open::Target { place, show, tab } = target.context("未解析位置")?;
            current.update(cx, |s, w, cx| -> Result<()> {
                if s.modal() || s.drag.is_some() {
                    return Err(issue("unavailable", "窗口正在编辑，请先完成操作"));
                }
                if tab {
                    s.new_tab(place, true, w, cx)
                } else {
                    s.navigate(place, w, cx)
                }
                let mut sel = show.into_iter();
                s.pane_mut().reveal = sel.next();
                s.pane_mut().reveal_also = sel.map(|p| names::key(&p)).collect();
                ui::raise(w);
                cx.notify();
                Ok(())
            })??;
        }
        "run" => {
            let act = action(v)?;
            current.update(cx, |s, w, cx| -> Result<()> {
                if s.modal() || s.drag.is_some() {
                    return Err(issue("unavailable", "窗口正在编辑，请先完成操作"));
                }
                s.perform(act, w, cx);
                if focus_command(act) {
                    ui::raise(w);
                }
                Ok(())
            })??;
        }
        _ => bail!("未知命令"),
    }
    Ok(json!({"ok":true,"v":1}))
}
