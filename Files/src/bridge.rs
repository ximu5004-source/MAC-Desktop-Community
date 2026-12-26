//! Local integration API. The primary process accepts typed requests
//! through a same-user, same-executable channel, never shell strings.
use super::*;
use anyhow::{Context as _, Result, bail, ensure};
use commands::Act;
use desktop_kit::instance;
use serde_json::{Value, json};
pub(super) const ENDPOINT: &str = "files-v1";

fn failure(e: anyhow::Error) -> Value {
    json!({"ok":false,"v":1,"error":e.to_string()})
}
fn bytes(v: &Value) -> Vec<u8> {
    let data = serde_json::to_vec(v).unwrap_or_default();
    if data.len() <= 4 * 1024 * 1024 {
        data
    } else {
        br#"{"ok":false,"v":1,"error":"Response too large"}"#.to_vec()
    }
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
        let v: Value = serde_json::from_slice(&data)?;
        let command = command(&v)?;
        match command {
            "search" => listing::reply(serde_json::from_value(v)?),
            "commands" => Ok(commands()),
            "open" | "state" | "run" => Ok(serde_json::from_slice(
                &instance::request(ENDPOINT, &data, command != "state")
                    .context("请先打开文件窗口")?,
            )?),
            _ => bail!("未知命令"),
        }
    })()
    .unwrap_or_else(failure);
    let mut out = std::io::stdout().lock();
    out.write_all(&bytes(&reply))?;
    out.write_all(b"\n")?;
    out.flush()?;
    Ok(())
}
fn command(v: &Value) -> Result<&str> {
    ensure!(v["v"].as_u64() == Some(1), "需要第 1 版请求");
    v["cmd"].as_str().context("缺少命令")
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
    cx.spawn(async move |cx| {
        while let Ok(call) = rx.recv().await {
            if call.expired() {
                continue;
            }
            let result = serde_json::from_slice::<Value>(&call.data)
                .map_err(anyhow::Error::from)
                .and_then(|v| cx.update(|cx| handle(&v, cx)))
                .unwrap_or_else(failure);
            call.answer(bytes(&result));
        }
    })
    .detach()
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
    ]
}
fn commands() -> Value {
    json!({"v":1,"ok":true,"commands":allowed().iter().map(|(id,name,_)|json!({"id":id,"name":name})).collect::<Vec<_>>()})
}
fn state(p: &Pane, selection: bool) -> Value {
    let mut info = match p.place() {
        Place::Search { root, query, scope } => {
            json!({"kind":"search","path":root,"query":query,"scope":scope})
        }
        Place::Folder(path) => json!({"kind":"folder","path":path}),
        Place::Archive { file, sub } => json!({"kind":"archive","path":file,"inside":sub}),
        Place::Tag(s) => json!({"kind":"tag","name":s}),
        Place::Remote { key, sub } => json!({"kind":"remote","url":format!("{key}{sub}")}),
        p => json!({"kind":format!("{p:?}").to_lowercase()}),
    };
    info["loading"] = json!(p.loading);
    info["view"] = json!(p.layout.view);
    if selection {
        let mut chosen = vec![];
        if !p.place().virtual_files() {
            chosen.extend(p.table.chosen.iter().take(4096));
        }
        info["truncated"] = json!(chosen.len() < p.table.chosen.len());
        chosen.sort_unstable();
        info["selection"] = json!(chosen);
    }
    info
}
fn handle(v: &Value, cx: &mut App) -> Result<Value> {
    let cmd = command(v)?;
    let windows = active(cx);
    let current = windows.first().copied().context("没有文件窗口")?;
    match cmd {
        "state" => {
            let selection = v["selection"].as_bool().unwrap_or(true);
            let list: Vec<_> = windows
                .into_iter()
                .take(128)
                .filter_map(|h| {
                    h.update(cx,|s,w,_|{
                let tabs:Vec<_>=s.tabs.iter().map(|t|json!({
                    "name":t.label(),"active_pane":t.side,
                    "panes":t.panes.iter().map(|p|state(p,selection)).collect::<Vec<_>>()
                })).collect();
                json!({"hwnd":ui::hwnd(w).map(|v|v.0 as usize),"active_tab":s.current,"tabs":tabs,"settings":s.config.map(Section::key)})
            }).ok()
                })
                .collect();
            return Ok(json!({"v":1,"ok":true,"windows":list}));
        }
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
            let path = PathBuf::from(v["path"].as_str().context("缺少文件夹路径")?);
            ensure!(path.is_absolute(), "需要绝对路径");
            let mut show = vec![];
            if let Some(names) = v.get("select") {
                for name in names.as_array().context("应传入文件名数组")? {
                    let name = name.as_str().context("文件名无效")?;
                    desktop_files::names::validate(name)?;
                    show.push(path.join(name))
                }
            }
            current.update(cx, |s, w, cx| -> Result<()> {
                ensure!(!s.modal(), "窗口正在编辑，请先完成操作");
                if v["new_tab"] == true {
                    s.new_tab(Place::Folder(path), true, w, cx)
                } else {
                    s.navigate(Place::Folder(path), w, cx)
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
            let action = allowed()
                .into_iter()
                .find(|(id, _, _)| Some(*id) == v["id"].as_str())
                .context("此操作不支持外部调用")?
                .2;
            current.update(cx, |s, w, cx| -> Result<()> {
                ensure!(!s.modal(), "窗口正在编辑，请先完成操作");
                s.perform(action, w, cx);
                ui::raise(w);
                Ok(())
            })??;
        }
        _ => bail!("未知命令"),
    }
    Ok(json!({"ok":true,"v":1}))
}
