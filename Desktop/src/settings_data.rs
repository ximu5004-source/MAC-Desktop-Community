use crate::{
    controls::{Page, detail::Pane},
    display, shell,
};
use windows::{
    Win32::System::Com::*,
    core::{HSTRING, PCWSTR},
};
use winreg::{RegKey, enums::*};
mod apps;
pub(crate) use apps::login;
mod devices;
mod network;
mod privacy;
mod screens;

type R<T> = Result<T, String>;
#[derive(Default)]
pub struct Sheet {
    pub note: String,
    pub empty: &'static str,
    pub top: Vec<Entry>,
    pub footer: Option<Entry>,
    pub rows: Vec<Entry>,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Indicator {
    Active,
    Inactive,
    Attention,
    Fraction(f32),
}
pub struct Entry {
    pub indicator: Option<Indicator>,
    pub name: String,
    pub value: String,
    pub actions: Vec<(&'static str, Op)>,
}
impl Entry {
    fn marked(mut self, indicator: Indicator) -> Self {
        self.indicator = Some(indicator);
        self
    }
    fn button(mut self, label: &'static str, op: Op) -> Self {
        self.actions.push((label, op));
        self
    }
}
fn line(name: impl Into<String>, value: impl Into<String>) -> Entry {
    Entry {
        indicator: None,
        name: name.into(),
        value: value.into(),
        actions: vec![],
    }
}
impl Sheet {
    fn head(&mut self, item: Entry) {
        self.top.push(item)
    }
    fn add(&mut self, item: Entry) {
        self.rows.push(item)
    }
    fn system(&mut self, p: Pane, note: &str) {
        self.footer = Some(
            line("更多选项", note).button("在 Windows 中打开 ↗", Op::External(p.route().into())),
        )
    }
}
#[derive(Clone)]
pub enum Op {
    Page(Page),
    Pane(Pane),
    Monitor(display::Mode),
    External(String),
    Activity(shell::ActivityView),
    Clipboard(String),
    FontSample(String),
    SelectExe,
    Gpu(String, u8),
    Profile(display::Source, String),
    Scale(display::Source, i32, u32),
    Proxy(String, String, bool),
    Vpn(String, bool),
    VpnEdit(String),
    Default(String, bool),
    Startup(String, String, bool),
    Notify(String, bool),
    Program(String, String),
    Printer(String),
    TimeZone(String),
    Locale(u32, String),
    Variable(String, String),
    Access(&'static str, bool),
    Toast(bool),
    UpdateScan,
    CloseWindow(isize, u32, String),
}
pub struct Form {
    pub title: String,
    pub note: String,
    pub submit: &'static str,
    pub fields: Vec<(&'static str, String)>,
}
impl Op {
    pub fn form(&self) -> Option<Form> {
        use Op::*;
        let mut fields = vec![];
        let (title, note, submit) = match self {
            Gpu(path, _) => (
                "设置图形首选项".into(),
                format!("{path}\n关闭并重新打开应用后生效。"),
                "让 Windows 决定",
            ),
            Scale(_, _, value) => (
                "更改显示缩放".into(),
                format!("将所选屏幕缩放调整为 {value}%。此项会立即影响这个屏幕上的全部应用。"),
                "应用缩放",
            ),
            Profile(_, p) => (
                "更改默认色彩配置".into(),
                format!("将 {p} 设为所选显示器的个人色彩配置。"),
                "设为默认",
            ),
            Proxy(server, exceptions, enabled) => {
                if *enabled {
                    fields.push((
                        "代理服务器",
                        if server.contains('@') {
                            String::new()
                        } else {
                            server.clone()
                        },
                    ));
                    fields.push(("不使用代理的地址，用分号分隔", exceptions.clone()));
                }
                (
                    "手动代理".into(),
                    if *enabled {
                        "输入服务器地址和端口，例如 127.0.0.1:8080。可填写本机已有的分协议设置。"
                    } else {
                        "关闭当前账户的手动代理，保留服务器地址。自动配置保持原状。"
                    }
                    .into(),
                    if *enabled {
                        "保存并启用"
                    } else {
                        "关闭代理"
                    },
                )
            }
            Vpn(name, true) => (
                "断开 VPN".into(),
                format!("断开 {name} 后，使用此连接的应用会失去内网访问。"),
                "断开",
            ),
            CloseWindow(_, _, title) => (
                "关闭窗口".into(),
                format!("请求关闭「{title}」。应用可能提示保存未完成的工作。"),
                "关闭窗口",
            ),
            Program(name, _) => (
                "管理应用".into(),
                format!("即将启动 {name} 的维护或卸载程序。请在程序的窗口中确认后续操作。"),
                "继续",
            ),
            Printer(name) => (
                "更改默认打印机".into(),
                format!("将 {name} 设为当前账户的默认打印机。"),
                "设为默认",
            ),
            Locale(_, value) => (
                "更改区域格式".into(),
                format!("将当前账户的显示格式改为 {value}。"),
                "使用此格式",
            ),
            TimeZone(name) => (
                "更改时区".into(),
                format!("将 Windows 时区设为 {name}。"),
                "确认更改",
            ),
            Variable(key, value) => {
                if key.is_empty() {
                    fields.push(("变量名", String::new()));
                }
                fields.push(("变量值", value.clone()));
                (
                    if key.is_empty() {
                        "新建用户变量".into()
                    } else {
                        format!("编辑 {key}")
                    },
                    "仅修改当前账户。新启动的应用会读取更新后的环境变量。".into(),
                    "保存",
                )
            }
            _ => return None,
        };
        Some(Form {
            title,
            note,
            submit,
            fields,
        })
    }
}

fn system_tool(name: &str) -> R<std::path::PathBuf> {
    let mut buf = [0u16; 1024];
    let len =
        unsafe { windows::Win32::System::SystemInformation::GetSystemDirectoryW(Some(&mut buf)) }
            as usize;
    if len == 0 || len >= buf.len() {
        return Err("无法定位 Windows 系统目录".into());
    }
    let path = std::path::Path::new(&wide(&buf)).join(name);
    if !path.is_file() {
        return Err(format!("系统工具不可用 · {name}"));
    }
    Ok(path)
}
pub fn local_time() -> String {
    chrono::Local::now()
        .format("%Y-%m-%d   %H:%M:%S   %:z")
        .to_string()
}
fn cu() -> RegKey {
    RegKey::predef(HKEY_CURRENT_USER)
}
fn lm() -> RegKey {
    RegKey::predef(HKEY_LOCAL_MACHINE)
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn wide(s: &[u16]) -> String {
    String::from_utf16_lossy(&s[..s.iter().position(|&x| x == 0).unwrap_or(s.len())])
}
fn yn(on: bool) -> &'static str {
    if on { "已开启" } else { "已关闭" }
}
fn action(on: bool) -> &'static str {
    if on { "关闭" } else { "开启" }
}
pub(crate) fn com<T>(f: impl FnOnce() -> R<T>) -> R<T> {
    // WinRT caches agile factories for the process. Keep their MTA alive between worker jobs.
    static MTA: std::sync::OnceLock<R<()>> = std::sync::OnceLock::new();
    MTA.get_or_init(|| {
        unsafe { CoIncrementMTAUsage() }
            .map(|_| ())
            .map_err(|e| e.to_string())
    })
    .clone()?;
    let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
    let result = f();
    if initialized {
        unsafe { CoUninitialize() }
    }
    result
}
pub fn read(p: Pane, device: Option<[u16; 32]>) -> R<Sheet> {
    use Pane::*;
    com(|| {
        let mut s = Sheet::default();
        match p {
            Scale | Refresh | Graphics | Color => screens::read(p, device, &mut s)?,
            Wireless | Pair | Adapters | Proxy | Vpn => network::read(p, &mut s)?,
            Installed | Programs | Defaults | Startup | Notifications => apps::read(p, &mut s)?,
            Account | SignIn | Privacy | Health | Firewall | Update => privacy::read(p, &mut s)?,
            _ => devices::read(p, &mut s)?,
        }
        Ok(s)
    })
}

pub fn run(op: Op, values: [String; 2]) -> R<String> {
    use Op::*;
    com(|| {
        match op {
            Gpu(path, mode) => screens::gpu(&path, mode)?,
            Profile(src, name) => screens::profile(src, &name)?,
            Scale(src, relative, _) => screens::set_scale(src, relative)?,
            Proxy(_, _, enable) => network::set_proxy(enable, values)?,
            Vpn(name, on) => return network::vpn(&name, on, false),
            VpnEdit(name) => return network::vpn(&name, false, true),
            Default(ext, protocol) => return apps::choose(&ext, protocol),
            Startup(key, name, on) => apps::startup(&key, &name, on)?,
            Notify(id, on) => apps::notify(&id, on)?,
            Toast(on) => apps::toast(on)?,
            Program(_, command) => return apps::maintenance(&command),
            Printer(name) => devices::printer(&name)?,
            TimeZone(name) => devices::time_zone(&name)?,
            Locale(key, value) => devices::locale(key, &value)?,
            Variable(key, old) => {
                devices::variable(&key, &old, values)?;
                return Ok("已保存用户变量。重新打开应用后生效。".into());
            }
            Access(flag, on) => devices::access(flag, on)?,
            UpdateScan => return privacy::scan(),
            CloseWindow(hwnd, pid, _) => {
                let task = shell::tasks()
                    .into_iter()
                    .find(|t| t.pid == pid && t.handle == hwnd)
                    .ok_or("窗口已关闭")?;
                shell::close_window(&task)?;
                return Ok("已发送关闭请求".into());
            }
            _ => return Err("请选择有效操作".into()),
        }
        Ok("已更新设置".into())
    })
}
pub fn choose_exe(w: &gpui::Window) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = [0u16; 32768];
    let filter = "应用程序 (*.exe)\0*.exe\0\0"
        .encode_utf16()
        .collect::<Vec<_>>();
    let mut ofn = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as _,
        hwndOwner: shell::hwnd(w).unwrap_or_default(),
        lpstrFilter: PCWSTR(filter.as_ptr()),
        lpstrFile: windows::core::PWSTR(buf.as_mut_ptr()),
        nMaxFile: buf.len() as _,
        Flags: OFN_FILEMUSTEXIST | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_EXPLORER,
        ..Default::default()
    };
    unsafe { GetOpenFileNameW(&mut ofn) }
        .as_bool()
        .then(|| wide(&buf))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn system_time_zone_can_be_queried_without_writes() {
        use std::os::windows::process::CommandExt;
        let output = std::process::Command::new(system_tool("tzutil.exe").unwrap())
            .creation_flags(0x08000000)
            .arg("/g")
            .output()
            .unwrap();
        assert!(output.status.success() && !output.stdout.is_empty());
    }
    #[test]
    #[ignore = "Requires an interactive Windows desktop"]
    fn read_local_settings() {
        let mut failures = vec![];
        for &(pane, _, _) in crate::controls::detail::ENTRIES {
            let started = std::time::Instant::now();
            match read(pane, None) {
                Ok(s) => {
                    eprintln!(
                        "{pane:?} {} + {} rows in {:?} (unavailable: {})",
                        s.top.len(),
                        s.rows.len(),
                        started.elapsed(),
                        s.note.contains("无法读取")
                    );
                    assert!(
                        !s.rows.is_empty()
                            || !s.top.is_empty()
                            || !s.empty.is_empty()
                            || !s.note.is_empty()
                    );
                    if s.note.contains("无法读取") {
                        failures.push(format!("{pane:?} {}", s.note));
                    }
                }
                Err(e) => failures.push(format!("{pane:?} {e}")),
            }
        }
        assert!(failures.is_empty(), "{failures:?}");
    }
}
