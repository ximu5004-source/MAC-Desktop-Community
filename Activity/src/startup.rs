//! Login items are identified by scope and stable key. Store a revision
//! fingerprint, not the arguments of commands in Run or scheduled tasks.
use crate::native;
use anyhow::{Context as _, Result, bail, ensure};
use desktop_kit::startup::{self as approved, RUN};
use std::{
    collections::VecDeque,
    hash::{DefaultHasher, Hash, Hasher},
    path::{Path, PathBuf},
};
use windows::{
    Management::Deployment::PackageManager,
    Win32::{
        Foundation::{VARIANT_FALSE, VARIANT_TRUE},
        System::{
            Com::*,
            TaskScheduler::*,
            Variant::VARIANT,
            WinRT::{RO_INIT_MULTITHREADED, RoInitialize, RoUninitialize},
        },
        UI::Shell::{
            FOLDERID_CommonStartup, FOLDERID_Startup, KF_FLAG_DEFAULT, SHGetKnownFolderPath,
        },
    },
    core::{BSTR, HSTRING, Interface},
};
use winreg::{RegKey, enums::*};
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Source {
    Classic {
        user: bool,
        kind: &'static str,
        revision: u64,
    },
    Task {
        path: String,
        revision: u64,
    },
    Package {
        family: String,
        task: String,
    },
}
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Location {
    #[default]
    All,
    Registry,
    Folder,
    Scheduler,
    Package,
}
impl Location {
    pub const ALL: [(Self, &'static str); 5] = [
        (Self::All, "全部来源"),
        (Self::Registry, "注册表"),
        (Self::Folder, "启动文件夹"),
        (Self::Scheduler, "计划任务"),
        (Self::Package, "应用包"),
    ];
}
/// A revision verifies the content, but two login items can launch the same
/// command. Also compare the registered name before highlighting a row.
#[derive(Clone, Debug)]
pub struct Selection {
    key: String,
    source: Source,
}
impl Selection {
    pub fn matches(&self, item: &Entry) -> bool {
        self.key == item.key && self.source == item.source
    }
}
#[derive(Clone, Debug)]
pub struct Entry {
    pub title: String,
    pub key: String,
    pub source: Source,
    pub enabled: Option<bool>,
    pub target: Option<PathBuf>,
}
impl Entry {
    pub fn selection(&self) -> Selection {
        Selection {
            key: self.key.clone(),
            source: self.source.clone(),
        }
    }
    pub fn location(&self) -> Location {
        match self.source {
            Source::Task { .. } => Location::Scheduler,
            Source::Package { .. } => Location::Package,
            Source::Classic {
                kind: "StartupFolder",
                ..
            } => Location::Folder,
            Source::Classic { .. } => Location::Registry,
        }
    }
    pub fn visible(&self, location: Location, enabled_only: bool, query: &str) -> bool {
        (location == Location::All || self.location() == location)
            && (!enabled_only || self.enabled == Some(true))
            && self.search(query)
    }
    pub fn kind(&self) -> &'static str {
        match &self.source {
            Source::Task { .. } => "计划任务",
            Source::Package { .. } => "应用包",
            Source::Classic {
                kind: "StartupFolder",
                ..
            } => "启动文件夹",
            Source::Classic { kind: "Run32", .. } => "注册表 · 32 位",
            Source::Classic { .. } => "注册表",
        }
    }
    pub fn scope(&self) -> &'static str {
        match self.source {
            Source::Classic { user: false, .. } => "所有用户",
            Source::Task { .. } => "任务计划程序",
            _ => "当前账户",
        }
    }
    pub fn can_remove(&self) -> bool {
        self.enabled.is_some()
            && !self.key.is_empty()
            && !self.key.contains('\0')
            && matches!(
                self.source,
                Source::Classic {
                    user: true,
                    kind: "Run",
                    ..
                }
            )
    }
    pub fn can_edit(&self, elevated: bool) -> bool {
        self.enabled.is_some()
            && match self.source {
                Source::Classic { user, .. } => user || elevated,
                Source::Task { .. } => true,
                Source::Package { .. } => false,
            }
    }
    pub fn search(&self, q: &str) -> bool {
        q.is_empty()
            || self.title.to_lowercase().contains(q)
            || self.key.to_lowercase().contains(q)
            || self.kind().contains(q)
            || self.scope().contains(q)
            || self
                .target
                .as_ref()
                .is_some_and(|p| p.to_string_lossy().to_lowercase().contains(q))
    }
}
#[derive(Clone, Default, Debug)]
pub struct Catalog {
    pub items: Vec<Entry>,
    pub warnings: Vec<String>,
}
fn fingerprint(v: impl Hash) -> u64 {
    let mut h = DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}
fn root(user: bool) -> RegKey {
    RegKey::predef(if user {
        HKEY_CURRENT_USER
    } else {
        HKEY_LOCAL_MACHINE
    })
}
fn startup_folder(user: bool) -> Result<PathBuf> {
    let id = if user {
        FOLDERID_Startup
    } else {
        FOLDERID_CommonStartup
    };
    let raw = unsafe { SHGetKnownFolderPath(&id, KF_FLAG_DEFAULT, None)? };
    let path = unsafe { raw.to_string() };
    unsafe { CoTaskMemFree(Some(raw.0.cast())) };
    Ok(PathBuf::from(path?))
}
fn revision(path: &Path) -> Result<u64> {
    let m = path.symlink_metadata()?;
    Ok(fingerprint((m.len(), m.modified().ok(), m.created().ok())))
}
fn view(kind: &str) -> u32 {
    if kind == "Run32" {
        KEY_WOW64_32KEY
    } else {
        KEY_WOW64_64KEY
    }
}
fn command_revision(value: &winreg::RegValue<'_>) -> u64 {
    fingerprint((value.vtype.clone() as isize, value.bytes.as_ref()))
}
fn executable(value: &winreg::RegValue<'_>) -> Option<PathBuf> {
    use winreg::types::FromRegValue;
    let raw = String::from_reg_value(value).ok()?;
    let text = raw.trim();
    let prefix = if let Some(quoted) = text.strip_prefix('"') {
        quoted.split_once('"')?.0
    } else {
        let at = text.to_ascii_lowercase().find(".exe")?;
        &text[..at + 4]
    };
    let target = PathBuf::from(prefix);
    (target.is_absolute() && !prefix.contains('"') && !prefix.starts_with(r"\\")).then_some(target)
}
fn classic(catalog: &mut Catalog, user: bool, kind: &'static str) -> Result<()> {
    let hive = root(user);
    let mut add = |key: String, rev: u64, target: Option<PathBuf>| {
        let title = if kind == "StartupFolder" {
            Path::new(&key)
                .file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        } else {
            key.clone()
        };
        catalog.items.push(Entry {
            title,
            enabled: approved::state(&hive, kind, &key),
            key,
            source: Source::Classic {
                user,
                kind,
                revision: rev,
            },
            target,
        })
    };
    if kind == "StartupFolder" {
        let dir = startup_folder(user)?;
        for it in std::fs::read_dir(dir)?.flatten() {
            let path = it.path();
            let key = it.file_name().to_string_lossy().into_owned();
            if !key.eq_ignore_ascii_case("desktop.ini")
                && path.is_file()
                && let Ok(stamp) = revision(&path)
            {
                add(key, stamp, Some(path))
            }
        }
    } else {
        let run = hive.open_subkey_with_flags(RUN, KEY_READ | view(kind))?;
        for (name, v) in run.enum_values().flatten() {
            if !name.is_empty() && matches!(v.vtype, REG_SZ | REG_EXPAND_SZ) {
                add(name, command_revision(&v), executable(&v))
            }
        }
    }
    Ok(())
}
fn toggle_classic(root: &RegKey, item: &Entry, next: bool) -> Result<()> {
    let Source::Classic {
        user,
        kind,
        revision: stamp,
    } = item.source
    else {
        bail!("启动项类型无效")
    };
    ensure!(
        !item.key.contains(['\0', '/', '\\']) && !item.key.is_empty(),
        "启动项标识无效"
    );
    let current = if kind == "StartupFolder" {
        revision(&startup_folder(user)?.join(&item.key))?
    } else {
        let current = root
            .open_subkey_with_flags(RUN, KEY_QUERY_VALUE | view(kind))?
            .get_raw_value(&item.key)?;
        command_revision(&current)
    };
    ensure!(
        current == stamp && approved::state(root, kind, &item.key) == item.enabled,
        "此启动项已更改，请刷新"
    );
    approved::set(root, kind, &item.key, next).map_err(anyhow::Error::msg)
}

struct Apartment;
impl Apartment {
    fn begin() -> Result<Self> {
        unsafe { RoInitialize(RO_INIT_MULTITHREADED) }?;
        Ok(Self)
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        unsafe { RoUninitialize() }
    }
}
fn scheduler() -> Result<ITaskService> {
    let service: ITaskService =
        unsafe { CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER) }?;
    let none = VARIANT::default();
    unsafe { service.Connect(&none, &none, &none, &none)? }
    Ok(service)
}
fn user_path(path: &str) -> bool {
    let path = path.trim_matches('\\');
    !path.is_empty()
        && !path
            .split('\\')
            .next()
            .unwrap_or_default()
            .eq_ignore_ascii_case("Microsoft")
        && !path.contains('\0')
        && !path.split('\\').any(|part| matches!(part, "." | ".."))
}
fn scheduled(item: &IRegisteredTask) -> Result<Option<Entry>> {
    unsafe {
        let path = item.Path()?.to_string();
        if !user_path(&path) {
            return Ok(None);
        }
        let def = item.Definition()?;
        let triggers = def.Triggers()?;
        let mut n = 0;
        triggers.Count(&mut n)?;
        let mut startup = false;
        for i in 1..=n {
            let mut kind = TASK_TRIGGER_TYPE2::default();
            triggers.get_Item(i)?.Type(&mut kind)?;
            if kind == TASK_TRIGGER_BOOT || kind == TASK_TRIGGER_LOGON {
                startup = true;
                break;
            }
        }
        if !startup {
            return Ok(None);
        }
        let target = (|| -> Option<PathBuf> {
            let action: IExecAction = def.Actions().ok()?.get_Item(1).ok()?.cast().ok()?;
            let mut p = BSTR::default();
            action.Path(&mut p).ok()?;
            let p = PathBuf::from(p.to_string().trim_matches('"'));
            p.is_absolute().then_some(p)
        })();
        let key = path.clone();
        let title = item.Name()?.to_string();
        let source = Source::Task {
            path,
            revision: fingerprint(&item.Xml()?[..]),
        };
        Ok(Some(Entry {
            title,
            key,
            source,
            enabled: Some(item.Enabled()?.as_bool()),
            target,
        }))
    }
}
fn tasks(out: &mut Catalog) -> Result<()> {
    unsafe {
        let service = scheduler()?;
        let root = service.GetFolder(&BSTR::from("\\"))?;
        let mut queue = VecDeque::from([root]);
        let mut unreadable = 0;
        let mut visited = 0;
        while let Some(folder) = queue.pop_front() {
            visited += 1;
            ensure!(visited < 4096, "任务文件夹数量过多");
            if let Ok(tasks) = folder.GetTasks(TASK_ENUM_HIDDEN.0) {
                for i in 1..=tasks.Count()? {
                    let Ok(task) = tasks.get_Item(&VARIANT::from(i)) else {
                        unreadable += 1;
                        continue;
                    };
                    match scheduled(&task) {
                        Ok(Some(entry)) => out.items.push(entry),
                        Err(_) => unreadable += 1,
                        _ => (),
                    }
                }
            } else {
                unreadable += 1
            }
            if let Ok(sub) = folder.GetFolders(0) {
                for i in 1..=sub.Count()? {
                    if let Ok(folder) = sub.get_Item(&VARIANT::from(i))
                        && user_path(&folder.Path()?.to_string())
                    {
                        queue.push_back(folder)
                    }
                }
            }
        }
        if unreadable > 0 {
            out.warnings
                .push(format!("未能读取 {unreadable} 个任务或文件夹"))
        }
        Ok(())
    }
}
fn toggle_task(entry: &Entry, next: bool) -> Result<()> {
    let Source::Task { path, .. } = &entry.source else {
        bail!("类型无效")
    };
    ensure!(user_path(path), "此任务由 Windows 管理");
    let _apt = Apartment::begin()?;
    unsafe {
        let service = scheduler()?;
        let folder = service.GetFolder(&BSTR::from("\\"))?;
        let task = folder.GetTask(&BSTR::from(path.as_str()))?;
        let current = scheduled(&task)?.context("登录触发器已改变")?;
        ensure!(
            current.source == entry.source && current.enabled == entry.enabled,
            "任务已更改，请刷新"
        );
        task.SetEnabled(if next { VARIANT_TRUE } else { VARIANT_FALSE })
            .context("不能修改此任务，请检查权限")?;
        ensure!(task.Enabled()?.as_bool() == next, "未能确认任务状态")
    }
    Ok(())
}

fn tasks_in_manifest(xml: &[u8]) -> Vec<(String, String)> {
    use quick_xml::{Reader, events::Event};
    let mut reader = Reader::from_reader(xml);
    let mut result = Vec::new();
    while let Ok(event) = reader.read_event() {
        match event {
            Event::Eof => break,
            Event::Start(element) | Event::Empty(element)
                if element.local_name().as_ref() == "StartupTask" =>
            {
                let mut id = String::new();
                let mut name = String::new();
                for attr in element.attributes().flatten() {
                    let text: &str = attr.value.as_ref();
                    let value = quick_xml::escape::unescape(text)
                        .map(|s| s.into_owned())
                        .unwrap_or_default();
                    match attr.key.local_name().as_ref() {
                        "TaskId" => id = value,
                        "DisplayName" => name = value,
                        _ => (),
                    }
                }
                if !id.is_empty() && !id.contains(['\\', '/', '\0']) {
                    result.push((id, name))
                }
            }
            _ => (),
        }
    }
    result
}
fn packages(out: &mut Catalog) -> Result<()> {
    let mgr = PackageManager::new()?;
    for p in mgr.FindPackagesByUserSecurityId(&HSTRING::new())? {
        if p.IsFramework().unwrap_or(true) || p.IsResourcePackage().unwrap_or(true) {
            continue;
        }
        let (Ok(dir), Ok(family)) = (p.InstalledPath(), p.Id().and_then(|id| id.FamilyName()))
        else {
            continue;
        };
        let manifest = PathBuf::from(dir.to_os_string()).join("AppxManifest.xml");
        if manifest
            .metadata()
            .map_or(true, |m| m.len() > 4 * 1024 * 1024)
        {
            continue;
        }
        let Ok(xml) = std::fs::read(&manifest) else {
            continue;
        };
        for (task, mut title) in tasks_in_manifest(&xml) {
            if title.is_empty() || title.starts_with("ms-resource:") {
                title = p.DisplayName().map(|s| s.to_string()).unwrap_or_default();
                if title.is_empty() {
                    title = task.clone()
                }
            }
            let family = family.to_string();
            let path = format!(
                r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\SystemAppData\{family}\{task}"
            );
            let enabled = match root(true)
                .open_subkey(&path)
                .and_then(|k| k.get_value::<u32, _>("State"))
            {
                Ok(0 | 1 | 3) => Some(false),
                Ok(2 | 4) => Some(true),
                _ => None,
            };
            out.items.push(Entry {
                title,
                key: task.clone(),
                source: Source::Package { family, task },
                enabled,
                target: None,
            })
        }
    }
    Ok(())
}
pub fn load() -> Catalog {
    let mut catalog = Catalog::default();
    for (user, kind) in [
        (true, "Run"),
        (false, "Run"),
        (false, "Run32"),
        (true, "StartupFolder"),
        (false, "StartupFolder"),
    ] {
        if let Err(e) = classic(&mut catalog, user, kind)
            && !e
                .downcast_ref::<std::io::Error>()
                .is_some_and(|io| io.kind() == std::io::ErrorKind::NotFound)
        {
            catalog.warnings.push(format!(
                "{} · {e}",
                if user {
                    "账户启动项"
                } else {
                    "所有用户的启动项"
                }
            ))
        }
    }
    match Apartment::begin() {
        Ok(_apt) => {
            if let Err(e) = tasks(&mut catalog) {
                catalog.warnings.push(format!("登录任务 · {e}"))
            }
            if let Err(e) = packages(&mut catalog) {
                catalog.warnings.push(format!("应用包 · {e}"))
            }
        }
        Err(e) => catalog.warnings.push(format!("计划任务与应用包 · {e}")),
    }
    catalog.items.sort_by_cached_key(|a| a.title.to_lowercase());
    catalog
}
pub fn toggle(item: &Entry) -> Result<String> {
    ensure!(
        item.can_edit(native::elevated()),
        "此启动项需通过系统设置或管理员账户更改"
    );
    let next = !item.enabled.context("无法确认启动项状态")?;
    match &item.source {
        Source::Classic { user, .. } => toggle_classic(&root(*user), item, next)?,
        Source::Task { .. } => toggle_task(item, next)?,
        Source::Package { .. } => bail!("由 Windows 管理此启动项"),
    }
    Ok(format!(
        "已{} {}",
        if next { "启用" } else { "停用" },
        item.title
    ))
}
// Avoid serialising, displaying, or logging command arguments. The restore
// record lives only in the current monitor instance.
pub struct Removed {
    key: String,
    command: winreg::RegValue<'static>,
    approval: Option<winreg::RegValue<'static>>,
}
impl Removed {
    pub fn name(&self) -> &str {
        &self.key
    }
    pub fn enabled(&self) -> bool {
        approved::decode(self.approval.as_ref()) == Some(true)
    }
    pub fn restore(&self) -> Result<()> {
        let tx = winreg::transaction::Transaction::new()?;
        restore_record(&root(true), &tx, self)?;
        tx.commit()?;
        Ok(())
    }
}
fn absent<T>(v: std::io::Result<T>) -> Result<Option<T>> {
    match v {
        Ok(v) => Ok(Some(v)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e.into()),
    }
}
fn startup_approval(
    hive: &RegKey,
    tx: &winreg::transaction::Transaction,
    name: &str,
) -> Result<Option<winreg::RegValue<'static>>> {
    let Some(k) = absent(hive.open_subkey_transacted_with_flags(
        format!(r"{}\Run", approved::APPROVED),
        tx,
        KEY_QUERY_VALUE | KEY_WOW64_64KEY,
    ))?
    else {
        return Ok(None);
    };
    absent(k.get_raw_value(name))
}
fn take_record(
    hive: &RegKey,
    tx: &winreg::transaction::Transaction,
    item: &Entry,
) -> Result<Removed> {
    ensure!(item.can_remove(), "只支持移除当前用户的注册表启动项");
    let Source::Classic { revision, .. } = item.source else {
        bail!("不支持此类型")
    };
    let run = hive.open_subkey_transacted_with_flags(
        RUN,
        tx,
        KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
    )?;
    let command = run
        .get_raw_value(&item.key)
        .context("找不到启动项，请刷新")?;
    let approval = startup_approval(hive, tx, &item.key)?;
    ensure!(
        matches!(command.vtype, REG_SZ | REG_EXPAND_SZ)
            && command_revision(&command) == revision
            && approved::decode(approval.as_ref()) == item.enabled,
        "启动项或启用状态已更改，请刷新"
    );
    ensure!(command.bytes.len() <= 64 * 1024, "启动命令过长，无法暂存");
    run.delete_value(&item.key)?;
    ensure!(
        absent(run.get_raw_value(&item.key))?.is_none(),
        "无法确认移除结果"
    );
    Ok(Removed {
        key: item.key.clone(),
        command,
        approval,
    })
}
fn restore_record(
    hive: &RegKey,
    tx: &winreg::transaction::Transaction,
    item: &Removed,
) -> Result<()> {
    let run = hive.open_subkey_transacted_with_flags(
        RUN,
        tx,
        KEY_QUERY_VALUE | KEY_SET_VALUE | KEY_WOW64_64KEY,
    )?;
    ensure!(
        absent(run.get_raw_value(&item.key))?.is_none(),
        "已有同名启动项，未覆盖"
    );
    ensure!(
        startup_approval(hive, tx, &item.key)? == item.approval,
        "Windows 启动状态已更改，未恢复"
    );
    run.set_raw_value(&item.key, &item.command)?;
    ensure!(
        run.get_raw_value(&item.key)? == item.command,
        "无法确认恢复结果"
    );
    Ok(())
}
pub fn remove(item: &Entry) -> Result<Removed> {
    let tx = winreg::transaction::Transaction::new()?;
    let record = take_record(&root(true), &tx, item)?;
    tx.commit()?;
    Ok(record)
}

#[test]
#[ignore = "a synthetic user root rolled back without registering a login program"]
fn live_remove_undo() {
    use winreg::transaction::Transaction;
    let t = Transaction::new().unwrap();
    let hive = root(true);
    let name = format!(r"Software\ActivityRemoveTest-{}", std::process::id());
    assert!(hive.open_subkey(&name).is_err());
    {
        let (base, _) = hive.create_subkey_transacted(&name, &t).unwrap();
        let (run, _) = base.create_subkey_transacted(RUN, &t).unwrap();
        let key = "办公 · 测试";
        run.set_value(key, &r#""%TEMP%\业务 程序.exe" --test"#)
            .unwrap();
        let mut raw = run.get_raw_value(key).unwrap();
        raw.vtype = REG_EXPAND_SZ;
        run.set_raw_value(key, &raw).unwrap();
        let mut entry = Entry {
            title: key.into(),
            key: key.into(),
            enabled: Some(true),
            target: None,
            source: Source::Classic {
                user: true,
                kind: "Run",
                revision: command_revision(&raw),
            },
        };
        assert!(entry.can_remove());
        approved::set(&base, "Run", key, false).unwrap();
        assert!(take_record(&base, &t, &entry).is_err());
        entry.enabled = Some(false);
        let undo = take_record(&base, &t, &entry).unwrap();
        assert!(!undo.enabled());
        assert!(run.get_raw_value(key).is_err());
        run.set_value(key, &"other").unwrap();
        assert!(restore_record(&base, &t, &undo).is_err());
        assert_eq!(run.get_value::<String, _>(key).unwrap(), "other");
        run.delete_value(key).unwrap();
        restore_record(&base, &t, &undo).unwrap();
        assert!(run.get_raw_value(key).unwrap() == raw);
        assert_eq!(approved::state(&base, "Run", key), Some(false));
        let undo = take_record(&base, &t, &entry).unwrap();
        approved::set(&base, "Run", key, true).unwrap();
        assert!(restore_record(&base, &t, &undo).is_err());
        assert!(run.get_raw_value(key).is_err());
        entry.source = Source::Classic {
            user: false,
            kind: "Run",
            revision: 0,
        };
        assert!(!entry.can_remove());
        assert!(take_record(&base, &t, &entry).is_err());
    }
    t.rollback().unwrap();
    assert!(hive.open_subkey(&name).is_err());
    eprintln!(
        "Remove and undo preserved type and approval, refused stale, occupied, changed and machine cases"
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn identical_commands_keep_distinct_names_and_composable_location_filters() {
        let mut a = Entry {
            title: "One".into(),
            key: "1".into(),
            enabled: Some(true),
            target: None,
            source: Source::Classic {
                user: true,
                kind: "Run32",
                revision: 42,
            },
        };
        let chosen = a.selection();
        assert!(chosen.matches(&a));
        a.key = "2".into();
        assert!(!chosen.matches(&a));
        assert!(a.visible(Location::Registry, true, "one"));
        assert!(a.visible(Location::All, false, "当前账户"));
        assert!(!a.visible(Location::Scheduler, true, ""));
        a.source = Source::Classic {
            user: false,
            kind: "StartupFolder",
            revision: 42,
        };
        assert!(a.visible(Location::Folder, false, "所有用户"));
        a.source = Source::Task {
            path: "test".into(),
            revision: 42,
        };
        assert!(a.visible(Location::Scheduler, true, ""));
        a.source = Source::Package {
            family: "F".into(),
            task: "T".into(),
        };
        a.enabled = None;
        assert!(a.visible(Location::Package, false, ""));
        assert!(!a.visible(Location::All, true, ""));
        assert!(!a.visible(Location::Package, false, "unmatched"));
    }
    #[test]
    fn package_tasks_and_windows_entries_are_not_writable() {
        let xml=br#"<app><u:StartupTask TaskId="open" DisplayName="A &amp; B"/><u:StartupTask TaskId="invalid\key"/><u:StartupTask TaskId="cursor"></u:StartupTask></app>"#;
        assert_eq!(
            tasks_in_manifest(xml),
            vec![
                ("open".into(), "A & B".into()),
                ("cursor".into(), String::new())
            ]
        );
        assert!(!user_path(r"\Microsoft\Windows\Health"));
        assert!(!user_path(r"\misc\..\app"));
        assert!(user_path(r"\Test"));
        let item = Entry {
            title: "Test".into(),
            key: "start".into(),
            source: Source::Package {
                family: "Example".into(),
                task: "test".into(),
            },
            target: None,
            enabled: Some(false),
        };
        assert!(!item.can_edit(true));
        assert!(toggle(&item).is_err())
    }
    #[test]
    #[ignore = "uses an isolated transaction, never registers a real startup command"]
    fn live_startup_change() {
        use winreg::transaction::Transaction;
        let t = Transaction::new().unwrap();
        let name = format!(r"Software\ActivityLoginTest-{}", std::process::id());
        let hive = root(true);
        assert!(hive.open_subkey(&name).is_err());
        let (base, _) = hive.create_subkey_transacted(&name, &t).unwrap();
        let (run, _) = base.create_subkey_transacted(RUN, &t).unwrap();
        let key = "测试程序";
        run.set_value(key, &"fake.exe").unwrap();
        let stamp = command_revision(&run.get_raw_value(key).unwrap());
        let mut entry = Entry {
            title: key.into(),
            key: key.into(),
            enabled: Some(true),
            target: None,
            source: Source::Classic {
                user: true,
                kind: "Run",
                revision: stamp,
            },
        };
        toggle_classic(&base, &entry, false).unwrap();
        assert_eq!(approved::state(&base, "Run", key), Some(false));
        assert!(toggle_classic(&base, &entry, false).is_err());
        entry.enabled = Some(false);
        toggle_classic(&base, &entry, true).unwrap();
        run.set_value(key, &"changed.exe").unwrap();
        entry.enabled = Some(true);
        assert!(toggle_classic(&base, &entry, false).is_err());
        assert_eq!(approved::state(&base, "Run", key), Some(true));
        drop(run);
        drop(base);
        t.rollback().unwrap();
        assert!(hive.open_subkey(&name).is_err())
    }
    #[test]
    #[ignore = "read only startup entries for this PC, counts only"]
    fn live_startup_read() {
        let start = std::time::Instant::now();
        let list = load();
        let mut kinds = std::collections::BTreeMap::new();
        for item in &list.items {
            *kinds.entry(item.kind()).or_insert(0usize) += 1
        }
        eprintln!(
            "counts={kinds:?} warnings={} elapsed={:?}",
            list.warnings.len(),
            start.elapsed()
        );
        assert!(!list.items.is_empty())
    }
}
