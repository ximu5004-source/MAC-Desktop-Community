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
mod assist;
mod audio;
mod computer;
mod options;
mod plans;
mod printing;
mod storage;
mod touchpad;
mod wallpaper;
pub(crate) use apps::login;
pub(crate) use wallpaper::static_backgrounds;
mod devices;
mod network;
mod privacy;
mod screens;

pub(crate) fn permission_name(route: &str) -> Option<&'static str> {
    privacy::focus(route)
}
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
    pub menu: Vec<(String, Option<Op>)>,
    pub history: Vec<(String, String)>,
}
impl Entry {
    // A missing action marks the current value. Other options carry the
    // snapshot they were built from so the worker can reject stale writes.
    fn option(mut self, label: impl Into<String>, op: Option<Op>) -> Self {
        self.menu.push((label.into(), op));
        self
    }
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
        menu: vec![],
        history: vec![],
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
    ClearCurrent,
    ClearHistory,
    ClearIsland,
    Flash(u32, u32),
    Contrast(bool),
    FontSample(String),
    SelectExe,
    ChoosePaper(Box<wallpaper::Target>),
    SetPaper(Box<wallpaper::Target>, String),
    PaperFit(
        windows::Win32::UI::Shell::DESKTOP_WALLPAPER_POSITION,
        windows::Win32::UI::Shell::DESKTOP_WALLPAPER_POSITION,
    ),
    Gpu(String, u8),
    Profile(Box<screens::profiles::Change>),
    Scale(display::Source, i32, u32),
    Proxy(String, String, bool),
    AutoDetect(bool),
    Script(Option<String>),
    Vpn(String, bool),
    VpnEdit(String),
    Startup(String, String, bool),
    Notify(String, bool),
    Program(String, String),
    Printer(String),
    PrintJob(Box<printing::Job>, printing::Command),
    PrintDialog(printing::Dialog),
    TimeZone(String),
    Locale(u32, String, String),
    Variable(String, String),
    Access(&'static str, bool),
    Toast(bool),
    Set(options::Change),
    Touch(touchpad::Change),
    Audio(audio::Target, audio::Adjustment),
    Plan(windows::core::GUID, windows::core::GUID, String),
    ButtonAction(plans::Change),
    Explorer(usize, bool),
    Label(storage::Volume),
    InputSource(crate::input::Key),
    LanguageDefault(crate::input::Key, crate::input::Key, String),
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
    pub fn level(&self) -> Option<u32> {
        match self {
            Self::Audio(_, audio::Adjustment::Level { to, .. }) => Some(*to),
            _ => None,
        }
    }
    // Retain the released thumb while the audio worker writes and verifies
    // the level. Rows can move during filtering; match the full session id.
    pub fn display_level(&self, pending: Option<&Self>) -> Option<u32> {
        let level = self.level()?;
        if let (Self::Audio(target, _), Some(next @ Self::Audio(active, _))) = (self, pending)
            && target == active
        {
            return next.level().or(Some(level));
        }
        Some(level)
    }
    pub fn with_level(&self, to: u32) -> Option<Self> {
        if to > 100 {
            return None;
        }
        match self {
            Self::Audio(target, audio::Adjustment::Level { from, .. }) if *from != to => Some(
                Self::Audio(target.clone(), audio::Adjustment::Level { from: *from, to }),
            ),
            _ => None,
        }
    }
    pub fn toggle(&self) -> Option<bool> {
        match self {
            Self::Access(_, next)
            | Self::Startup(_, _, next)
            | Self::Notify(_, next)
            | Self::AutoDetect(next)
            | Self::Explorer(_, next)
            | Self::Toast(next) => Some(*next),
            Self::Touch(edit) => edit.toggle(),
            _ => None,
        }
    }
    pub fn form(&self) -> Option<Form> {
        use Op::*;
        let mut fields = vec![];
        let (title, note, submit) = match self {
            ClearCurrent => (
                "清空当前剪贴板？".into(),
                "复制的内容将无法直接粘贴。Windows 历史记录和灵动岛记录会保留。".into(),
                "清空",
            ),
            ClearHistory => (
                "清除 Windows 剪贴板历史？".into(),
                "将移除未固定的历史项目，无法撤销。灵动岛记录会保留。".into(),
                "清除",
            ),
            ClearIsland => (
                "清除灵动岛剪贴板记录？".into(),
                "仅清除灵动岛中未固定的项目。Windows 剪贴板不受影响。".into(),
                "清除",
            ),
            Contrast(on) => (
                if *on {
                    "打开系统高对比度？".into()
                } else {
                    "关闭系统高对比度？".into()
                },
                "Windows 会切换整个系统和应用的显示主题。".into(),
                "切换",
            ),
            Flash(_, 3) => (
                "使用全屏闪烁提醒？".into(),
                "系统播放提示音时，整个屏幕会短暂闪烁。也可以选择只闪烁标题栏。".into(),
                "使用全屏闪烁",
            ),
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
            Profile(request) => request.confirmation(),
            SetPaper(screen, image) => return Some(screen.form(image)),
            PaperFit(_, mode) => return wallpaper::fit_form(*mode),
            Script(url) => {
                if let Some(current) = url {
                    fields.push(("自动配置脚本地址", current.clone()));
                    (
                        "设置自动代理脚本".into(),
                        "Windows 将使用此脚本选择网络代理。请仅使用可信来源的地址。".into(),
                        "保存并开启",
                    )
                } else {
                    (
                        "关闭自动代理脚本？".into(),
                        "保留自动检测和手动代理的当前设置。".into(),
                        "关闭",
                    )
                }
            }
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
            PrintJob(job, printing::Command::Delete) => {
                ("取消打印任务？".into(), job.cancel_note(), "取消打印")
            }
            Printer(name) => (
                "更改默认打印机".into(),
                format!("将 {name} 设为当前账户的默认打印机。"),
                "设为默认",
            ),
            Locale(key, _, value) => (
                "更改区域格式".into(),
                format!(
                    "将当前账户的显示格式改为“{}”（{value}）。",
                    devices::format_label(*key, value)
                ),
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
            Plan(_, _, name) => (
                "切换电源计划".into(),
                format!("将使用“{name}”的屏幕、休眠及电源选项。"),
                "切换",
            ),
            ButtonAction(change) => ("更改电源按键操作".into(), change.note(), "应用"),
            LanguageDefault(_, _, name) => (
                "更改默认输入法".into(),
                format!("将“{name}”设为该语言的默认输入法。其他语言的设置保持不变。"),
                "设为默认",
            ),
            Label(v) => {
                fields.push(("新卷标", v.label.clone()));
                (
                    format!("更改 {} 的卷标", v.root),
                    format!(
                        "最多 {} 个字符。已存储的文件和驱动器号保持不变。",
                        v.limit()
                    ),
                    "更名",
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
            Pointer | Typing | Effects => options::read(p, &mut s),
            Touchpad => touchpad::read(&mut s),
            Mixer | AudioDevices => audio::read(p, &mut s),
            Plans => plans::read(&mut s)?,
            Hardware => computer::hardware(&mut s),
            Pasteboard => computer::pasteboard(&mut s),
            Assist => assist::read(&mut s),
            SystemPaper => wallpaper::read(&mut s)?,
            Explorer | Volumes => storage::read(p, &mut s),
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
            Profile(request) => return request.apply(),
            SetPaper(screen, image) => return screen.apply(&image),
            PaperFit(expected, new) => wallpaper::set_fit(expected, new)?,
            Scale(src, relative, _) => screens::set_scale(src, relative)?,
            Proxy(_, _, enable) => network::set_proxy(enable, values)?,
            Script(url) => network::configure_script(url.is_some(), &values[0])?,
            AutoDetect(on) => network::auto_detect(on)?,
            Vpn(name, on) => return network::vpn(&name, on, false),
            VpnEdit(name) => return network::vpn(&name, false, true),
            Startup(key, name, on) => apps::startup(&key, &name, on)?,
            Notify(id, on) => apps::notify(&id, on)?,
            Toast(on) => apps::toast(on)?,
            ClearHistory => return computer::clear_history(),
            Flash(old, new) => assist::set_flash(old, new)?,
            Contrast(on) => assist::set_contrast(on)?,
            Set(change) => change.apply()?,
            Touch(change) => change.apply()?,
            Audio(target, change) => audio::apply(target, change)?,
            Plan(prev, new, _) => plans::change_scheme(prev, new)?,
            ButtonAction(change) => change.apply()?,
            Explorer(idx, on) => storage::set_explorer(idx, on)?,
            Label(v) => v.rename(&values[0])?,
            LanguageDefault(old, key, _) => crate::input::default_for_language(old, key)?,
            Program(_, command) => return apps::maintenance(&command),
            PrintJob(job, command) => return job.run(command),
            PrintDialog(dialog) => return dialog.show(),
            Printer(name) => devices::printer(&name)?,
            TimeZone(name) => devices::time_zone(&name)?,
            Locale(key, old, value) => devices::locale(key, &old, &value)?,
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
    choose_file(w, "应用程序 (*.exe)\0*.exe\0\0")
}
pub fn choose_wallpaper(w: &gpui::Window) -> Option<String> {
    choose_file(
        w,
        "图片 (*.png, *.jpg, *.jpeg, *.bmp)\0*.png;*.jpg;*.jpeg;*.bmp\0\0",
    )
}
fn choose_file(w: &gpui::Window, filter: &str) -> Option<String> {
    use windows::Win32::UI::Controls::Dialogs::*;
    let mut buf = [0u16; 32768];
    let filter = filter.encode_utf16().collect::<Vec<_>>();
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
