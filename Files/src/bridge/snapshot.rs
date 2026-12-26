//! WM_COPYDATA can arrive while GPUI is mutably borrowed. Reply from an
//! immutable snapshot on this window thread. Queue actions for its next turn.
use super::*;
use std::cell::RefCell;

thread_local! {
    static WINDOWS: RefCell<Vec<(isize,Value)>> = const { RefCell::new(Vec::new()) };
}

fn remote_url(key: &str, sub: &str) -> Option<String> {
    let mut url = url::Url::parse(key).ok()?;
    if !url.username().is_empty()
        || url.password().is_some()
        || url.query().is_some()
        || url.fragment().is_some()
    {
        return None;
    }
    if !sub.is_empty() {
        url.path_segments_mut()
            .ok()?
            .pop_if_empty()
            .extend(sub.split('/'));
    }
    Some(url.into())
}
fn pane(p: &Pane, active: bool, selection: bool) -> Value {
    let place = p.place();
    let location = match place {
        Place::Search { root, query, scope } => {
            let mut v = json!({"kind":"search","query":query,"scope":scope});
            if *scope != Scope::Computer {
                v["path"] = json!(root.to_string_lossy());
            }
            v
        }
        Place::Folder(path) => json!({"kind":"folder","path":path.to_string_lossy()}),
        Place::Archive { file, sub } => {
            json!({"kind":"archive","path":file.to_string_lossy(),"inside":sub})
        }
        Place::Remote { key, sub } => json!({"kind":"remote","url":remote_url(key,sub)}),
        Place::Home => json!({"kind":"home"}),
        Place::Recycle => json!({"kind":"recycle_bin"}),
        p => json!({"kind":"other","name":p.label()}),
    };
    let mut info = location.clone();
    info["location"] = location;
    info["active"] = json!(active);
    info["loading"] = json!(p.loading);
    info["view"] = json!(p.layout.view);
    if selection {
        let mut chosen = vec![];
        match place {
            Place::Remote { key, .. } if !key.starts_with("portable://") => {
                chosen.extend(
                    p.table
                        .selected()
                        .take(4096)
                        .filter_map(|e| remote_url(key, e.member.as_deref()?)),
                );
            }
            Place::Search { .. } => {
                if let Some(entry) = p.table.focused() {
                    chosen.push(entry.item.path.to_string_lossy().into_owned());
                }
            }
            _ if !place.virtual_files() => {
                chosen.extend(
                    p.table
                        .selected()
                        .take(4096)
                        .map(|e| e.item.path.to_string_lossy().into_owned()),
                );
            }
            _ => {}
        }
        info["truncated"] = json!(chosen.len() >= 4096 && p.table.chosen.len() > chosen.len());
        info["selection"] = json!(chosen);
    }
    info
}
pub(super) fn window(s: &Browser, w: &Window, selection: bool) -> Value {
    let tabs: Vec<_> = s
        .tabs
        .iter()
        .enumerate()
        .map(|(i, t)| {
            json!({
                "name":t.label(),"active":i==s.current,"active_pane":t.side,
                "panes":t.panes.iter().enumerate().map(|(j,p)|{
                    if s.config.is_some() && i==s.current && j==t.side {
                        let mut v=json!({"active":true,"kind":"other","location":{"kind":"other"}});
                        if selection { v["selection"]=json!([]); }
                        v
                    } else {pane(p,j==t.side,selection)}
                }).collect::<Vec<_>>()
            })
        })
        .collect();
    let hwnd = ui::hwnd(w).map_or(0, |h| h.0 as usize);
    json!({"hwnd":format!("0x{hwnd:X}"),"window_id":hwnd,"active_tab":s.current,"tabs":tabs,"settings":s.config.map(Section::key)})
}

pub(super) fn state(mut list: Vec<Value>, selection: bool) -> Value {
    for (index, window) in list.iter_mut().enumerate() {
        window["active"] = json!(index == 0);
        if !selection {
            for tab in window["tabs"].as_array_mut().into_iter().flatten() {
                for pane in tab["panes"].as_array_mut().into_iter().flatten() {
                    if let Some(map) = pane.as_object_mut() {
                        map.remove("selection");
                        map.remove("truncated");
                    }
                }
            }
        }
    }
    json!({"v":1,"ok":true,"windows":list})
}

fn remember(hwnd: isize, value: Value, active: bool) {
    WINDOWS.with_borrow_mut(|windows| {
        let index = windows.iter().position(|(i, _)| *i == hwnd);
        if let Some(i) = index
            && !active
        {
            windows[i].1 = value;
            return;
        }
        if let Some(i) = index {
            windows.remove(i);
        }
        if active {
            windows.insert(0, (hwnd, value));
        } else {
            windows.push((hwnd, value));
        }
        windows.truncate(128);
    });
}

pub(crate) fn observe(s: &Browser, w: &Window) {
    if !s.prefs.window_api {
        WINDOWS.with_borrow_mut(Vec::clear);
        return;
    }
    if let Some(handle) = ui::hwnd(w) {
        remember(handle.0 as isize, window(s, w, true), w.is_window_active());
    }
}

type Pending = (isize, Value);
fn answer(hwnd: isize, raw: &[u8], tx: &async_channel::Sender<Pending>) -> Option<Vec<u8>> {
    WINDOWS.with(|state_cache| {
        let windows = state_cache.try_borrow().ok()?;
        if !windows.iter().any(|(id, _)| *id == hwnd) {
            return None;
        }
        let result = (|| -> Result<Value> {
            ensure!(raw.len() <= 128 * 1024, "请求过长");
            let v: Value = serde_json::from_slice(raw.strip_suffix(&[0]).unwrap_or(raw))?;
            match command(&v)? {
                "state" => Ok(state(
                    windows.iter().map(|(_, v)| v.clone()).collect(),
                    v["selection"] != false,
                )),
                "commands" => Ok(commands()),
                "open" | "run" => {
                    if let Some(raw) = v["path"].as_str()
                        && scan::network_location(Path::new(raw))
                    {
                        return Err(issue("not_allowed", "请使用本机命令行访问网络共享"));
                    }
                    tx.try_send((hwnd, v))
                        .map_err(|_| issue("unavailable", "文件窗口正忙"))?;
                    Ok(json!({"v":1,"ok":true}))
                }
                "search" => Err(issue("unavailable", "请使用命令行搜索")),
                _ => Err(issue("not_allowed", "内部操作")),
            }
        })()
        .unwrap_or_else(failure);
        Some(bytes(&result))
    })
}
pub(super) fn install(cx: &mut App) {
    let (tx, rx) = async_channel::bounded::<Pending>(16);
    gpui_windows::set_copydata_handler(move |hwnd, bytes| answer(hwnd, bytes, &tx));
    gpui_windows::set_destroy_handler(|hwnd| {
        WINDOWS.with(|cell| {
            if let Ok(mut list) = cell.try_borrow_mut() {
                list.retain(|(id, _)| *id != hwnd)
            }
        });
    });
    cx.spawn(async move |cx| {
        while let Ok((hwnd, v)) = rx.recv().await {
            if let Ok(target) = resolve(&v, cx).await {
                let _ = cx.update(|cx| handle(&v, target, Some(hwnd), cx));
            }
        }
    })
    .detach();
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn directed_messages_are_opt_in_bounded_and_exclude_file_edits() {
        let (tx, rx) = async_channel::bounded(1);
        let get = |v: Value| {
            let mut data = bytes(&v);
            data.push(0);
            answer(45, &data, &tx).map(|v| serde_json::from_slice::<Value>(&v).unwrap())
        };
        let query = json!({"v":1,"cmd":"state","selection":false});
        assert!(get(query.clone()).is_none());
        remember(45, json!({"tabs":[{"panes":[{"selection":["x"]}]}]}), true);
        remember(47, json!({"tabs":[]}), true);
        let reply = get(query).unwrap();
        assert_eq!(reply["windows"][0]["active"], true);
        assert_eq!(reply["windows"][1]["active"], false);
        assert!(
            reply["windows"][1]["tabs"][0]["panes"][0]
                .get("selection")
                .is_none()
        );
        for (cmd, code) in [
            ("run", "not_allowed"),
            ("launch", "not_allowed"),
            ("search", "unavailable"),
            ("not-a-command", "unknown_command"),
        ] {
            let result = get(json!({"v":1,"cmd":cmd,"id":"delete","query":"test"})).unwrap();
            assert_eq!(result["error"]["code"], code);
        }
        assert!(rx.is_empty());
        let run = json!({"v":1,"cmd":"run","id":"refresh"});
        assert_eq!(get(run.clone()).unwrap()["ok"], true);
        assert_eq!(get(run.clone()).unwrap()["error"]["code"], "unavailable");
        assert_eq!(rx.try_recv().unwrap(), (45, run));
        WINDOWS.with_borrow_mut(Vec::clear);
    }
    #[::core::prelude::v1::test]
    fn server_paths_preserve_encoding_and_do_not_export_credentials() {
        assert_eq!(
            remote_url("sftp://host/test%20set/", "A #1/100%.zip").unwrap(),
            "sftp://host/test%20set/A%20%231/100%25.zip"
        );
        assert!(remote_url("sftp://user:pass@host/", "").is_none());
    }
}
