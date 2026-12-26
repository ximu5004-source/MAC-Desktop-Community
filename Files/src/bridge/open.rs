//! Parse and stat paths off the window thread. A file argument selects its
//! name in the parent, while a trailing separator enters an archive.
use super::*;
use desktop_files::remote;
use std::path::{Component, Prefix};

#[derive(Debug)]
pub(super) struct Target {
    pub place: Place,
    pub show: Vec<PathBuf>,
    pub tab: bool,
}

fn server(raw: &str) -> Result<Place> {
    let url = remote::address(raw)?;
    let key = remote::active()
        .into_iter()
        .filter(|key| url.as_str().starts_with(key))
        .max_by_key(String::len)
        .ok_or_else(|| issue("unavailable", "请先在文件窗口连接此服务器"))?;
    let tail = &url.as_str()[key.len()..];
    let sub = percent_encoding::percent_decode_str(tail.trim_end_matches('/'))
        .decode_utf8()?
        .into_owned();
    ensure!(
        !sub.split('/').any(|s| matches!(s, "." | "..")),
        "无效服务器路径"
    );
    Ok(Place::Remote { key, sub })
}

pub(super) fn validate(v: &Value) -> Result<()> {
    let raw = v["path"].as_str().context("缺少目标路径")?;
    ensure!(
        !raw.trim().is_empty() && raw.len() <= 32_767 && !raw.contains('\0'),
        "无效路径"
    );
    ensure!(
        v.get("new_tab").is_none_or(Value::is_boolean),
        "new_tab 应为布尔值"
    );
    if raw.contains("://") && raw.as_bytes().get(1) != Some(&b':') {
        remote::address(raw)?;
    } else {
        let path = Path::new(raw);
        ensure!(
            path.is_absolute()
                && matches!(path.components().next(),
                    Some(Component::Prefix(p)) if matches!(p.kind(), Prefix::Disk(_) | Prefix::UNC(_,_) | Prefix::VerbatimDisk(_) | Prefix::VerbatimUNC(_,_))
                ),
            "需要完整的文件系统路径"
        );
    }
    if let Some(select) = v.get("select") {
        let names = select.as_array().context("应传入文件名数组")?;
        ensure!(names.len() <= 4096, "一次最多选中 4096 项");
        for item in names {
            selected_name(item)?;
        }
    }
    Ok(())
}

fn selected_name(value: &Value) -> Result<&str> {
    let raw = value.as_str().context("文件名无效")?;
    let path = Path::new(raw);
    // Treat a full path as its basename only. Never join an arbitrary
    // relative path with the requested directory.
    let name = if path.is_absolute() {
        path.file_name()
            .and_then(|v| v.to_str())
            .context("请选择一个文件名")?
    } else {
        raw
    };
    desktop_files::names::validate(name)?;
    Ok(name)
}

fn local(raw: &str, show: &mut Vec<PathBuf>) -> Result<Place> {
    let path = Path::new(raw);
    let separator = raw.ends_with(['/', '\\']);
    let path = if separator && path.file_name().is_some() {
        Path::new(raw.trim_end_matches(['/', '\\']))
    } else {
        path
    };
    if scan::network_location(path) {
        return Ok(Place::Folder(path.into()));
    }
    for part in path.ancestors() {
        if part != path && !archives::supported(part) {
            continue;
        }
        match std::fs::metadata(part) {
            Ok(m) if m.is_dir() && part == path => return Ok(Place::Folder(path.into())),
            Ok(m) if m.is_file() && (part != path || separator) && archives::supported(part) => {
                let tail = path.strip_prefix(part)?;
                ensure!(
                    tail.components().all(|c| matches!(c, Component::Normal(_))),
                    "压缩包内路径无效"
                );
                return Ok(Place::Archive {
                    file: part.to_owned(),
                    sub: tail
                        .to_string_lossy()
                        .replace('\\', "/")
                        .trim_matches('/')
                        .to_owned(),
                });
            }
            Ok(m) if m.is_file() && part == path && !separator => {
                show.push(path.to_owned());
                return Ok(Place::Folder(path.parent().context("没有上级路径")?.into()));
            }
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && part == path => {
                return Err(issue("unavailable", "没有权限读取该位置"));
            }
            _ => {}
        }
    }
    Err(issue("not_found", "未找到文件或文件夹"))
}
pub(super) fn resolve(v: &Value) -> Result<Target> {
    validate(v)?;
    let raw = v["path"].as_str().unwrap();
    let mut show = vec![];
    let place = if Path::new(raw).is_absolute() {
        local(raw, &mut show)?
    } else {
        server(raw)?
    };
    if let Some(names) = v["select"].as_array() {
        for entry in names {
            let name = selected_name(entry)?;
            show.push(match &place {
                Place::Folder(path) => path.join(name),
                Place::Archive { file, sub } => file.join(remote::child(sub, name)),
                Place::Remote { sub, .. } => {
                    PathBuf::from(format!("remote:/{}", remote::child(sub, name)))
                }
                _ => unreachable!(),
            });
        }
    }
    Ok(Target {
        place,
        show,
        tab: v["new_tab"] == true,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn classify_and_reject_escapes() {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("试验.zip");
        std::fs::write(&file, b"metadata only").unwrap();
        let plain = resolve(&json!({"path":file})).unwrap();
        assert_eq!(plain.place, Place::Folder(root.path().into()));
        assert_eq!(plain.show.as_slice(), std::slice::from_ref(&file));
        let archived = resolve(&json!({"path":format!("{}\\照片\\五月",file.display())})).unwrap();
        assert_eq!(
            archived.place,
            Place::Archive {
                file: file.clone(),
                sub: "照片/五月".into()
            }
        );
        let at_root = resolve(&json!({"path":format!("{}/",file.display())})).unwrap();
        assert!(matches!(at_root.place,Place::Archive{sub,..} if sub.is_empty()));
        let folder =
            resolve(&json!({"path":root.path(),"new_tab":true,"select":[r"C:\other\项目.txt"]}))
                .unwrap();
        assert_eq!(folder.show, [root.path().join("项目.txt")]);
        assert!(folder.tab);
        for v in [
            json!({"path":root.path(),"select":["../x"]}),
            json!({"path":root.path(),"select":["other\\x"]}),
            json!({"path":r"\\.\PhysicalDrive1"}),
            json!({"path":"relative"}),
            json!({"path":root.path(),"new_tab":4}),
            json!({"path":"sftp://user:password@host/"}),
        ] {
            assert!(validate(&v).is_err());
        }
        let err = resolve(&json!({"path":root.path().join("absent")})).unwrap_err();
        assert_eq!(failure(err)["error"]["code"], "not_found");
    }
}
