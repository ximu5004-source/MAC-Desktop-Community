//! The Shell is authoritative. UserChoice is a hint, not a database we can edit.
//! SHOpenWithDialog no longer sets defaults on Windows 10+. Only open the app's
//! confirmation page after an explicit click in the list of registered handlers.
use super::*;
use std::collections::BTreeMap;
use windows::Win32::UI::Shell::{
    AL_EFFECTIVE, ASSOCF_INIT_IGNOREUNKNOWN, ASSOCF_IS_PROTOCOL, ASSOCSTR_FRIENDLYAPPNAME,
    AT_FILEEXTENSION, ApplicationAssociationRegistration, AssocQueryStringW,
    IApplicationAssociationRegistration,
};

#[derive(Default)]
struct Association {
    fallback: String,
    candidates: BTreeMap<String, String>,
}
type Index = BTreeMap<String, Association>;

fn identifier(raw: &str, protocol: bool) -> Option<String> {
    let s = raw.trim();
    if s.len() > 255 || s.chars().any(char::is_control) {
        return None;
    }
    if protocol {
        if !s.starts_with(|c: char| c.is_ascii_alphabetic())
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || matches!(c, b'+' | b'-' | b'.'))
        {
            return None;
        }
    } else {
        let name = s.strip_prefix('.')?;
        if name.is_empty()
            || name.starts_with('.')
            || name.contains(['\\', '/', ':', '<', '>', '"', '|', '?', '*'])
        {
            return None;
        }
    }
    Some(s.to_lowercase())
}

// Hundreds of extensions can have the same handler. Query the effective
// ProgID (including machine defaults) first and resolve its display name once
// per refresh. Protocols can return command lines, so never cache or show them.
fn file_class(shell: &IApplicationAssociationRegistration, id: &str) -> Option<String> {
    if !id.starts_with('.') {
        return None;
    }
    unsafe {
        let key = shell
            .QueryCurrentDefault(&HSTRING::from(id), AT_FILEEXTENSION, AL_EFFECTIVE)
            .ok()?;
        if key.is_null() {
            return None;
        }
        let text = key.to_string().ok();
        CoTaskMemFree(Some(key.0.cast()));
        text.filter(|s| !s.trim().is_empty())
    }
}

fn current(id: &str) -> Option<String> {
    let key = HSTRING::from(id);
    let mut buf = [0u16; 512];
    let mut size = buf.len() as u32;
    let mut flags = ASSOCF_INIT_IGNOREUNKNOWN;
    if !id.starts_with('.') {
        flags |= ASSOCF_IS_PROTOCOL;
    }
    // No file or URL is opened. S_FALSE can also mean the buffer is too small.
    let status = unsafe {
        AssocQueryStringW(
            flags,
            ASSOCSTR_FRIENDLYAPPNAME,
            &key,
            PCWSTR::null(),
            Some(windows::core::PWSTR(buf.as_mut_ptr())),
            &mut size,
        )
    };
    (status.0 == 0 && (2..=buf.len() as u32).contains(&size)).then(|| wide(&buf))
}

fn link(name: &str, user: bool) -> String {
    let param = if user {
        "registeredAppUser"
    } else {
        "registeredAppMachine"
    };
    format!(
        "ms-settings:defaultapps?{param}={}",
        crate::widget_data::percent_encode(name)
    )
}

fn registered(index: &mut Index, hive: &RegKey, user: bool) {
    let Ok(apps) = hive.open_subkey(r"Software\RegisteredApplications") else {
        return;
    };
    for (name, raw) in apps.enum_values().flatten() {
        if name.trim().is_empty()
            || name.chars().any(char::is_control)
            || name.len() > 512
            || raw.vtype != REG_SZ
        {
            continue;
        }
        let Ok(path) = apps.get_value::<String, _>(&name) else {
            continue;
        };
        if !path.to_ascii_lowercase().starts_with("software\\") {
            continue;
        }
        let Ok(caps) = hive.open_subkey(path) else {
            continue;
        };
        let label = caps
            .get_value::<String, _>("ApplicationName")
            .ok()
            .filter(|s| {
                !s.trim().is_empty()
                    && !s.starts_with('@')
                    && s.len() < 128
                    && !s.chars().any(char::is_control)
            })
            .unwrap_or_else(|| name.clone());
        let route = link(&name, user);
        for (subkey, protocol) in [("FileAssociations", false), ("URLAssociations", true)] {
            let Ok(handlers) = caps.open_subkey(subkey) else {
                continue;
            };
            for (id, value) in handlers.enum_values().flatten() {
                if value.vtype != REG_SZ {
                    continue;
                }
                if let Some(ext) = identifier(&id, protocol) {
                    // A per-user registration takes priority over the same machine app.
                    index
                        .entry(ext)
                        .or_default()
                        .candidates
                        .entry(label.clone())
                        .or_insert_with(|| route.clone());
                }
            }
        }
    }
}

fn entry(id: String, app: Association, default: Option<String>) -> Entry {
    let kind = if id.starts_with('.') {
        "文件类型"
    } else {
        "链接协议"
    };
    let label = default
        .filter(|s| !s.trim().is_empty())
        .unwrap_or(app.fallback);
    let label = if label.is_empty() {
        "未找到默认应用"
    } else {
        &label
    };
    let mut row = line(&id, format!("{kind}  ·  {label}")).button("复制", Op::Clipboard(id));
    for (name, path) in app.candidates {
        row = row.option(format!("{name} ↗"), Some(Op::External(path)));
    }
    row.option(
        "所有应用 ↗",
        Some(Op::External(Pane::Defaults.route().into())),
    )
}

fn ordered(mut index: Index) -> impl Iterator<Item = (String, Association)> {
    // BTreeMap order alone puts hundreds of split archive fragments first.
    let common = [
        ".pdf", ".jpg", ".png", ".txt", "https", "http", "mailto", ".mp4", ".mp3", ".zip", ".docx",
        ".xlsx", ".pptx", ".html", ".heic",
    ];
    let first: Vec<_> = common
        .into_iter()
        .map(|key| (key.to_owned(), index.remove(key).unwrap_or_default()))
        .collect();
    first.into_iter().chain(index)
}

pub(super) fn read(s: &mut Sheet) {
    let mut index = Index::new();
    for (key, value) in app_inventory::associations() {
        if let Some((kind, ext)) = key.split_once(':')
            && let Some(id) = identifier(ext, kind == "protocol")
        {
            index.entry(id).or_default().fallback = value;
        }
    }
    registered(&mut index, &cu(), true);
    registered(&mut index, &lm(), false);
    s.note = "按扩展名、协议或应用筛选。点“更改”查看可选应用，带 ↗ 的选项由 Windows 确认。确认后点“刷新”查看结果。".into();
    s.system(Pane::Defaults, "其他文件类型、应用与重置选项");
    let shell: Option<IApplicationAssociationRegistration> = unsafe {
        CoCreateInstance(
            &ApplicationAssociationRegistration,
            None,
            CLSCTX_INPROC_SERVER,
        )
    }
    .ok();
    let mut names = BTreeMap::new();
    for (id, app) in ordered(index) {
        let effective = match &shell {
            Some(reg) if id.starts_with('.') => file_class(reg, &id)
                .and_then(|class| names.entry(class).or_insert_with(|| current(&id)).clone()),
            _ => current(&id),
        };
        s.add(entry(id, app, effective))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn common_associations_lead_without_duplicating_or_dropping_any_extension() {
        let mut seen = Index::new();
        seen.entry(".027".into()).or_default();
        seen.entry(".pdf".into()).or_default().fallback = "reader".into();
        let list: Vec<_> = ordered(seen).collect();
        assert_eq!(list[0].0, ".pdf");
        assert_eq!(list[0].1.fallback, "reader");
        assert_eq!(list.iter().filter(|(key, _)| key == ".pdf").count(), 1);
        assert_eq!(list.last().unwrap().0, ".027");
    }

    #[test]
    fn associations_do_not_accept_paths_or_whole_urls() {
        for id in [".", "..", ".exe:bad", r".t\file", "C:/x", ".*", ".doc\0xx"] {
            assert_eq!(identifier(id, false), None);
        }
        for id in ["", "7zip", ".txt", "https://x", "mail to", "a?x"] {
            assert_eq!(identifier(id, true), None);
        }
        assert_eq!(identifier(" .PDF ", false).as_deref(), Some(".pdf"));
        assert_eq!(identifier("web+Album", true).as_deref(), Some("web+album"));
    }
    #[test]
    fn registered_app_scope_and_escaped_name_are_preserved() {
        let link1 = link("A + 狐狸&F", true);
        assert_eq!(
            link1,
            "ms-settings:defaultapps?registeredAppUser=A%20%2B%20%E7%8B%90%E7%8B%B8%26F"
        );
        assert_eq!(
            link("A=B#x", false),
            "ms-settings:defaultapps?registeredAppMachine=A%3DB%23x"
        );
        let row = entry(
            ".png".into(),
            Association {
                fallback: "stale".into(),
                candidates: BTreeMap::from([("Viewer".into(), link1.clone())]),
            },
            Some("Photos".into()),
        );
        assert!(row.value.contains("Photos") && !row.value.contains("stale"));
        assert!(matches!(&row.menu[0].1, Some(Op::External(href)) if href == &link1));
        assert!(
            matches!(&row.menu[1].1, Some(Op::External(href)) if href == "ms-settings:defaultapps")
        );
        assert!(matches!(&row.actions[0].1, Op::Clipboard(ext) if ext == ".png"));
    }
}
