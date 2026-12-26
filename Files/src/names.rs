//! File name planning. A preview and its commit use the same validated path pairs.
use anyhow::{Context, Result, bail, ensure};
use regex::Regex;
use std::{
    collections::HashSet,
    ffi::OsStr,
    path::{Path, PathBuf},
};

pub fn validate(name: &str) -> Result<()> {
    ensure!(!name.trim().is_empty(), "请输入名称");
    ensure!(name.encode_utf16().count() <= 255, "文件名超过 255 个字符");
    ensure!(!name.ends_with([' ', '.']), "名称不能以空格或句点结尾");
    ensure!(
        !name.chars().any(|c| c < ' ' || r#"<>:"/\|?*"#.contains(c)),
        "名称中包含 Windows 不支持的符号"
    );
    let base = name
        .split('.')
        .next()
        .unwrap_or("")
        .trim_end()
        .to_uppercase();
    let port = base
        .strip_prefix("COM")
        .or_else(|| base.strip_prefix("LPT"));
    ensure!(
        !matches!(
            base.as_str(),
            "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
        ) && !port.is_some_and(|v| matches!(
            v,
            "1" | "2" | "3" | "4" | "5" | "6" | "7" | "8" | "9" | "¹" | "²" | "³"
        )),
        "“{name}”是 Windows 保留名称"
    );
    Ok(())
}
pub fn key(path: &Path) -> String {
    path.to_string_lossy()
        .to_lowercase()
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_string()
}
pub fn exists(path: &Path) -> Result<bool> {
    match std::fs::symlink_metadata(path) {
        Ok(_) => Ok(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        Err(e) => Err(e).with_context(|| format!("无法检查 {}", path.display())),
    }
}
pub fn vacant(dest: &Path, file: &OsStr, dir: bool, used: &mut HashSet<String>) -> Result<PathBuf> {
    let p = Path::new(file);
    ensure!(p.file_name() == Some(file), "目标名称无效");
    let mut proposed = dest.join(file);
    let mut i = 1usize;
    while used.contains(&key(&proposed)) || exists(&proposed)? {
        i += 1;
        if i > 10_000 {
            bail!("同名文件太多，请更换名称")
        }
        let mut base = if dir {
            file
        } else {
            p.file_stem().unwrap_or(file)
        }
        .to_owned();
        base.push(format!(" ({i})"));
        if !dir && let Some(ext) = p.extension() {
            base.push(".");
            base.push(ext)
        }
        proposed = dest.join(base);
    }
    used.insert(key(&proposed));
    Ok(proposed)
}
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Format {
    #[default]
    Keep,
    Upper,
    Lower,
    Title,
}
#[derive(Debug, Clone)]
pub struct Naming {
    pub template: String,
    pub first: usize,
    pub replace: String,
    pub with: String,
    pub regex: bool,
    pub format: Format,
    pub include_extension: bool,
}
impl Default for Naming {
    fn default() -> Self {
        Self {
            template: "{name} {n:02}".into(),
            first: 1,
            replace: String::new(),
            with: String::new(),
            regex: false,
            format: Default::default(),
            include_extension: false,
        }
    }
}
fn tokens(
    template: &str,
    base: &str,
    ext: &str,
    index: usize,
    folder: &str,
    date: Option<i64>,
) -> Result<String> {
    let mut result = String::new();
    let mut rest = template;
    while let Some((before, after)) = rest.split_once('{') {
        result.push_str(before);
        if let Some(tail) = after.strip_prefix('{') {
            result.push('{');
            rest = tail;
            continue;
        }
        let (code, tail) = after.split_once('}').context("格式中缺少 }")?;
        match code {
            "n" | "序号" => result.push_str(&index.to_string()),
            "name" | "原名" => result.push_str(base),
            "ext" | "扩展名" => result.push_str(ext),
            "parent" | "文件夹" => result.push_str(folder),
            "date" | "日期" => result.push_str(&crate::item::at(
                date.context("读不到修改日期")?,
                "%Y-%m-%d",
            )),
            s if s.starts_with("n:") => {
                let width = s[2..].parse::<usize>().context("序号位数应为 1 到 12")?;
                ensure!((1..=12).contains(&width), "序号位数应为 1 到 12");
                result.push_str(&format!("{index:0width$}"))
            }
            _ => bail!("未知格式 {{{code}}}"),
        }
        rest = tail;
    }
    result.push_str(rest);
    Ok(result)
}
impl Naming {
    pub fn preview(&self, paths: &[PathBuf]) -> Result<Vec<(PathBuf, PathBuf)>> {
        let pattern = if self.regex && !self.replace.is_empty() {
            Some(Regex::new(&self.replace)?)
        } else {
            None
        };
        ensure!(
            self.template.len() < 4096 && self.replace.len() < 4096 && self.with.len() < 4096,
            "名称格式过长"
        );
        let mut result = Vec::new();
        let mut used = HashSet::new();
        for (i, p) in paths.iter().enumerate() {
            let parent = p.parent().context("不能重命名根目录")?;
            let file = p
                .file_name()
                .and_then(OsStr::to_str)
                .context("无法识别原始文件名")?;
            let item = crate::Item::from_path(p)?;
            let ext = p.extension().and_then(OsStr::to_str).unwrap_or_default();
            let keep_ext = !self.include_extension && !item.is_folder() && !ext.is_empty();
            let name = if keep_ext {
                p.file_stem().and_then(OsStr::to_str).unwrap_or(file)
            } else {
                file
            };
            let edited = if let Some(r) = &pattern {
                r.replace_all(name, &self.with).into_owned()
            } else if self.replace.is_empty() {
                name.to_owned()
            } else {
                name.replace(&self.replace, &self.with)
            };
            let formatted = match self.format {
                Format::Upper => edited.to_uppercase(),
                Format::Lower => edited.to_lowercase(),
                Format::Title => edited
                    .split_inclusive([' ', '_', '-'])
                    .map(|word| {
                        let mut c = word.chars();
                        c.next()
                            .map(|v| v.to_uppercase().to_string() + &c.as_str().to_lowercase())
                            .unwrap_or_default()
                    })
                    .collect(),
                Format::Keep => edited,
            };
            let mut next = tokens(
                &self.template,
                &formatted,
                ext,
                self.first.checked_add(i).context("序号超出范围")?,
                parent
                    .file_name()
                    .and_then(OsStr::to_str)
                    .unwrap_or_default(),
                Some(item.modified),
            )?;
            if keep_ext {
                next.push('.');
                next.push_str(ext)
            }
            validate(&next)?;
            let path = parent.join(next);
            ensure!(
                used.insert(key(&path)),
                "多个项目将重命名为 {}",
                path.display()
            );
            result.push((p.clone(), path));
        }
        Ok(result)
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn dos_names_and_path_injection() {
        for n in [
            " ",
            ".",
            "..",
            r"..\other",
            r"\\?\c:\x",
            "../file",
            "C:foo",
            "f:b",
            "a\0b",
            "con .txt",
            "aux.zip",
            "lpt².log",
            "ab.",
            "x ",
        ] {
            assert!(validate(n).is_err(), "{n}")
        }
        for n in ["金华", "AUX1", "file (2).7z", "🍃", "COM10", ".foo"] {
            validate(n).unwrap()
        }
    }
    #[test]
    fn template_is_not_recursively_applied_to_filenames() {
        let d = tempfile::tempdir().unwrap();
        let p = d.path().join("IMG_{n}_120.JPEG");
        std::fs::write(&p, "x").unwrap();
        let n = Naming {
            template: "{n:03}-{name}".into(),
            replace: r"_(\d+)$".into(),
            with: "-$1".into(),
            regex: true,
            format: Format::Lower,
            ..Default::default()
        };
        let out = n.preview(&[p]).unwrap();
        assert!(out[0].1.ends_with("001-img_{n}-120.JPEG"));
    }
}
