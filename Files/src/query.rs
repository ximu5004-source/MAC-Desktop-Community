//! Parse once per search. All name and metadata checks run before attempting
//! to read file contents. Text entered by the user is not a regular expression.
use super::{Item, Kind};
use anyhow::{Context, Result, bail};
use chrono::{DateTime, Datelike, Days, Local, Months, NaiveDate, TimeZone};
use regex::{Regex, RegexBuilder};
use std::ops::RangeInclusive;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Hit {
    Exact,
    Prefix,
    Contains,
    Similar,
}
#[derive(Debug, Clone)]
pub struct Query {
    names: Vec<String>,
    globs: Vec<Regex>,
    parent: Vec<String>,
    kinds: Vec<Kind>,
    extensions: Vec<String>,
    sizes: Vec<RangeInclusive<u64>>,
    modified: Vec<RangeInclusive<i64>>,
    folder: Option<bool>,
    exact: bool,
    pub content: Vec<String>,
}
fn tokens(s: &str) -> Vec<String> {
    let mut words = Vec::new();
    let mut token = String::new();
    let mut quote = false;
    for c in s.chars() {
        if c == '"' {
            quote = !quote;
        } else if c.is_whitespace() && !quote {
            if !token.is_empty() {
                words.push(std::mem::take(&mut token))
            }
        } else {
            token.push(c)
        }
    }
    if !token.is_empty() {
        words.push(token)
    }
    words
}
fn glob(s: &str) -> Result<Regex> {
    let mut pat = String::from(r"\A");
    for t in s.chars() {
        match t {
            '*' => {
                if !pat.ends_with(".*") {
                    pat.push_str(".*")
                }
            }
            '?' => pat.push('.'),
            _ => pat.push_str(&regex::escape(&t.to_string())),
        }
    }
    pat.push_str(r"\z");
    Ok(RegexBuilder::new(&pat).size_limit(256 * 1024).build()?)
}
fn bytes(input: &str) -> Result<u64> {
    let i = input
        .find(|c: char| !c.is_ascii_digit() && c != '.')
        .unwrap_or(input.len());
    let value = input[..i].parse::<f64>().context("大小应为数字，如 10MB")?;
    let exp = match &input[i..] {
        "" | "b" | "字节" => 0,
        "k" | "kb" | "kib" => 1,
        "m" | "mb" | "mib" => 2,
        "g" | "gb" | "gib" => 3,
        "t" | "tb" | "tib" => 4,
        "pb" => 5,
        _ => bail!("未知大小单位"),
    };
    let n = value * 1024_f64.powi(exp);
    if !n.is_finite() || n > u64::MAX as f64 {
        bail!("文件大小超出范围")
    }
    Ok(n.round() as u64)
}
fn comparison(text: &str) -> (&str, &str) {
    for op in [">=", "<=", "<", ">", "="] {
        if let Some(arg) = text.strip_prefix(op) {
            return (op, arg);
        }
    }
    ("=", text)
}
fn size_filter(text: &str) -> Result<RangeInclusive<u64>> {
    const K: u64 = 1024;
    const M: u64 = K * K;
    const G: u64 = K * M;
    Ok(match text {
        "empty" | "空" => 0..=0,
        "tiny" | "微小" => 1..=16 * K,
        "small" | "小" => 16 * K + 1..=M,
        "medium" | "中" => M + 1..=128 * M,
        "large" | "大" => 128 * M + 1..=G,
        "huge" | "特大" => G + 1..=4 * G,
        "gigantic" | "巨大" => 4 * G + 1..=u64::MAX,
        _ => {
            if let Some((start, end)) = text.split_once("..") {
                let lo = if start.is_empty() { 0 } else { bytes(start)? };
                let hi = if end.is_empty() {
                    u64::MAX
                } else {
                    bytes(end)?
                };
                if hi < lo {
                    bail!("大小范围的上限应大于下限")
                }
                lo..=hi
            } else {
                let (op, n) = comparison(text);
                let n = bytes(n)?;
                match op {
                    ">" => n.checked_add(1).context("上限过大")?..=u64::MAX,
                    ">=" => n..=u64::MAX,
                    "<" => 0..=n.checked_sub(1).context("大小不能小于 0")?,
                    "<=" => 0..=n,
                    _ => n..=n,
                }
            }
        }
    })
}

fn midnight(date: NaiveDate) -> Result<i64> {
    let day = date.and_hms_opt(0, 0, 0).context("无效时间")?;
    Local
        .from_local_datetime(&day)
        .earliest()
        .map(|t| t.timestamp())
        .context("本地日期不存在")
}
fn period(value: &str, now: DateTime<Local>) -> Result<(i64, i64)> {
    let today = now.date_naive();
    let week = today - Days::new(today.weekday().num_days_from_monday().into());
    let month = today.with_day(1).unwrap();
    let (first, next) = match value {
        "today" | "今天" | "今日" => (today, today + Days::new(1)),
        "yesterday" | "昨天" => (today - Days::new(1), today),
        "thisweek" | "week" | "本周" | "本週" => (week, week + Days::new(7)),
        "lastweek" | "上周" => (week - Days::new(7), week),
        "thismonth" | "month" | "本月" => (month, month + Months::new(1)),
        "lastmonth" | "上月" => (month - Months::new(1), month),
        "thisyear" | "今年" => {
            let y = month.with_month(1).unwrap();
            (y, y + Months::new(12))
        }
        _ => {
            for (unit, seconds) in [
                ("h", 3600),
                ("小时", 3600),
                ("d", 86400),
                ("天", 86400),
                ("w", 604800),
                ("周", 604800),
            ] {
                if let Some(n) = value.strip_suffix(unit) {
                    let n = n.parse::<u32>().context("时间长度示例 7d")?;
                    return Ok((now.timestamp() - i64::from(n) * seconds, now.timestamp()));
                }
            }
            let parts = value
                .split('-')
                .map(str::parse::<u32>)
                .collect::<std::result::Result<Vec<_>, _>>()
                .context("日期格式示例 2026-12-27")?;
            if parts.is_empty() || parts[0] > 9999 || parts[0] < 1 || parts.len() > 3 {
                bail!("无效日期")
            }
            let d = NaiveDate::from_ymd_opt(
                parts[0] as i32,
                *parts.get(1).unwrap_or(&1),
                *parts.get(2).unwrap_or(&1),
            )
            .context("日期不存在")?;
            (
                d,
                match parts.len() {
                    1 => d + Months::new(12),
                    2 => d + Months::new(1),
                    _ => d + Days::new(1),
                },
            )
        }
    };
    Ok((midnight(first)?, midnight(next)? - 1))
}
fn date_filter(s: &str, now: DateTime<Local>) -> Result<RangeInclusive<i64>> {
    if let Some((a, b)) = s.split_once("..") {
        let from = if a.is_empty() {
            i64::MIN + 1
        } else {
            period(a, now)?.0
        };
        let to = if b.is_empty() {
            i64::MAX
        } else {
            period(b, now)?.1
        };
        if to < from {
            bail!("结束日期早于开始日期")
        }
        return Ok(from..=to);
    }
    let (op, v) = comparison(s);
    let (from, to) = period(v, now)?;
    Ok(match op {
        ">" => to + 1..=i64::MAX,
        ">=" => from..=i64::MAX,
        "<" => i64::MIN + 1..=from - 1,
        "<=" => i64::MIN + 1..=to,
        _ => from..=to,
    })
}
fn subsequence(pattern: &str, name: &str) -> bool {
    let mut cursor = name.chars();
    pattern.chars().all(|part| cursor.any(|c| c == part))
}

impl Query {
    pub fn parse(s: &str) -> Result<Self> {
        Self::at(s, Local::now())
    }
    fn at(raw: &str, now: DateTime<Local>) -> Result<Self> {
        if raw.len() > 4096 {
            bail!("搜索条件太长")
        }
        let raw = raw.trim().to_lowercase();
        let mut q = Self {
            names: vec![],
            globs: vec![],
            parent: vec![],
            kinds: vec![],
            extensions: vec![],
            sizes: vec![],
            modified: vec![],
            folder: None,
            exact: raw.starts_with('\''),
            content: vec![],
        };
        let term = raw.strip_prefix('\'').unwrap_or(&raw);
        for token in tokens(term) {
            let (key, value) = token.split_once([':', '：']).unwrap_or(("", &token));
            let list = || {
                value
                    .split([';', ',', '；', '，'])
                    .filter(|s| !s.is_empty())
            };
            match key {
                "type" | "kind" | "类型" | "种类" => {
                    for word in list() {
                        q.kinds.push(
                            Kind::parse(word).with_context(|| format!("未知文件类型 {word}"))?,
                        )
                    }
                }
                "ext" | "后缀" | "扩展名" => q
                    .extensions
                    .extend(list().map(|s| s.trim_start_matches('.').to_owned())),
                "size" | "大小" => q.sizes.push(size_filter(value)?),
                "dm" | "modified" | "date" | "修改日期" | "日期" => {
                    q.modified.push(date_filter(value, now)?)
                }
                "folder" | "dir" | "file" | "文件夹" | "文件" => {
                    q.folder = Some(!matches!(key, "file" | "文件"));
                    if !value.is_empty() {
                        q.add_name(value)?;
                    }
                }
                "content" | "内容" => {
                    if !value.is_empty() {
                        q.content.push(value.to_owned());
                    }
                }
                _ => q.add_name(&token)?,
            }
        }
        Ok(q)
    }
    fn add_name(&mut self, name: &str) -> Result<()> {
        let part = if let Some((parent, file)) = name.rsplit_once(['/', '\\']) {
            self.parent.push(parent.replace('/', "\\"));
            file
        } else {
            name
        };
        if matches!(part, "*.*" | "*" | "") {
            return Ok(());
        }
        if part.contains(['*', '?']) {
            self.globs.push(glob(part)?);
        } else {
            self.names.push(part.to_string());
        }
        Ok(())
    }
    pub(crate) fn index_literal(&self) -> &str {
        self.names
            .iter()
            .max_by_key(|s| s.len())
            .map_or("", String::as_str)
    }
    pub fn filtered_only(&self) -> bool {
        self.names.is_empty() && self.globs.is_empty()
    }
    pub fn needs_content(&self) -> bool {
        !self.content.is_empty()
    }
    pub fn metadata_hit(&self, item: &Item) -> Option<Hit> {
        if self.folder.is_some_and(|v| v != item.is_folder())
            || (!self.kinds.is_empty() && !self.kinds.contains(&item.kind))
            || (!self.extensions.is_empty() && !self.extensions.contains(&item.extension))
            || (!self.sizes.is_empty()
                && (item.is_folder() || !self.sizes.iter().all(|r| r.contains(&item.size))))
            || !self.modified.iter().all(|r| r.contains(&item.modified))
        {
            return None;
        }
        if !self.parent.is_empty() {
            let parent = item
                .path
                .parent()?
                .to_string_lossy()
                .replace('/', "\\")
                .to_lowercase();
            if !self.parent.iter().all(|p| parent.contains(p)) {
                return None;
            }
        }
        self.name_hit(&item.folded)
    }
    pub(crate) fn name_hit(&self, folded: &str) -> Option<Hit> {
        if !self.globs.iter().all(|re| re.is_match(folded)) {
            return None;
        }
        let mut score = Hit::Exact;
        for word in &self.names {
            let kind = if word == folded {
                Hit::Exact
            } else if folded.starts_with(word) {
                Hit::Prefix
            } else if folded.contains(word) {
                Hit::Contains
            } else if !self.exact && subsequence(word, folded) {
                Hit::Similar
            } else {
                return None;
            };
            score = score.max(kind);
        }
        Some(score)
    }
    pub fn hit(&self, item: &Item) -> Option<Hit> {
        let score = self.metadata_hit(item)?;
        if self.needs_content() {
            if item.online_only() || item.is_folder() || item.link() {
                return None;
            }
            let text = crate::content::extract(item, 4 * 1024 * 1024)
                .ok()?
                .to_lowercase();
            if !self.content.iter().all(|term| text.contains(term)) {
                return None;
            }
        }
        Some(score)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    fn fixture() -> Item {
        Item {
            path: Path::new(r"C:\Docs\发布\Annual Report 12.PDF").to_owned(),
            name: "Annual Report 12.PDF".into(),
            folded: "annual report 12.pdf".into(),
            kind: Kind::Document,
            extension: "pdf".into(),
            size: 3 * 1024 * 1024,
            modified: midnight(NaiveDate::from_ymd_opt(2026, 12, 27).unwrap()).unwrap(),
            created: 1,
            attributes: 0,
            details: None,
        }
    }
    #[test]
    fn independent_filters_intersect() {
        for t in [
            r#"docs\发布\report type:document;image size:1MB..10MB dm:2026-12"#,
            "*.p?f 文件: dm:2026",
            "*.PDF",
            "*.*",
            "ext:docx;pdf size:>=3MB",
            r#""annual report" dm:2026-12-26..2026-12-27"#,
            "类型:文档 大小:>2.5mb 日期:<2027",
        ] {
            assert!(Query::parse(t).unwrap().hit(&fixture()).is_some(), "{t}");
        }
        for t in [
            "report*",
            "folder: report",
            "*.jpg",
            "type:folder",
            "size:>3mb",
            "dm:2026-11",
            "'rprt",
            "ext:rar",
        ] {
            assert!(Query::parse(t).unwrap().hit(&fixture()).is_none(), "{t}");
        }
        assert_eq!(
            Query::parse("rprt").unwrap().hit(&fixture()),
            Some(Hit::Similar)
        );
    }
    #[test]
    fn invalid_filters_are_explained_not_broadened() {
        for input in [
            "size:<0",
            "size:3xxx",
            "size:2mb..1mb",
            "dm:2026-13",
            "dm:2026-02-29",
            "type:unknown",
            "dm:0-0-0",
        ] {
            assert!(Query::parse(input).is_err(), "{input}");
        }
    }
    #[test]
    fn dates_use_local_time_including_period_end() {
        let now = Local.with_ymd_and_hms(2026, 12, 27, 22, 35, 0).unwrap();
        for filter in [
            "今天",
            "thisweek",
            "本月",
            "2026-12-27",
            "24h",
            "7d",
            "1w",
            "2026-12-01..",
        ] {
            assert!(
                date_filter(filter, now)
                    .unwrap()
                    .contains(&fixture().modified)
            );
        }
        assert!(
            !date_filter("yesterday", now)
                .unwrap()
                .contains(&fixture().modified)
        );
    }
}
