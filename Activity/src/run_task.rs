//! Local, user-initiated task launch. Keep the executable and its arguments
//! separate and resolve bare system names without searching the current folder.
use super::*;
use anyhow::{Context as _, Result, ensure};
use windows::{
    Win32::{
        Foundation::HWND,
        System::{
            Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize},
            SystemInformation::GetSystemDirectoryW,
        },
        UI::{
            Shell::{SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SHELLEXECUTEINFOW, ShellExecuteExW},
            WindowsAndMessaging::SW_SHOWNORMAL,
        },
    },
    core::{HSTRING, PCWSTR, w},
};
pub(super) struct Draft {
    pub fields: [Entity<TextInput>; 3],
    elevated: bool,
    ticket: u64,
    pub error: Option<String>,
    busy: bool,
}
impl Draft {
    pub fn new(w: &mut Window, cx: &mut Cx) -> Self {
        let fields = [
            "程序路径或系统工具名称，例如 notepad",
            "可选 · 保留引号和空格",
            "可选 · 默认为程序所在文件夹",
        ]
        .map(|hint| {
            let weak = cx.weak_entity();
            let field = cx.new(|cx| TextInput::new(hint, cx));
            w.subscribe(&field, cx, move |_, e: &InputEvent, w, cx| {
                let _ = weak.update(cx, |s: &mut Monitor, cx| {
                    if !matches!(s.panel, Some(Panel::Run)) {
                        return;
                    }
                    match e {
                        InputEvent::Cancel => s.escape(w, cx),
                        InputEvent::Confirm => s.run_task(w, cx),
                        InputEvent::Changed => {
                            s.draft.error = None;
                            cx.notify();
                        }
                    }
                });
            })
            .detach();
            field
        });
        Self {
            fields,
            elevated: false,
            error: None,
            busy: false,
            ticket: 0,
        }
    }
    pub fn reset(&mut self, cx: &mut Cx) {
        self.elevated = false;
        self.error = None;
        self.ticket = self.ticket.wrapping_add(1);
        self.busy = false;
        for input in &self.fields {
            if !input.read(cx).text().is_empty() {
                input.update(cx, |t, cx| t.set_text("", cx))
            }
        }
    }
    pub fn focus_next(&self, reverse: bool, w: &mut Window, cx: &mut Cx) {
        let index = self
            .fields
            .iter()
            .position(|f| f.focus_handle(cx).is_focused(w));
        let target = match (index, reverse) {
            (Some(i), true) => (i + 2) % 3,
            (Some(i), false) => (i + 1) % 3,
            (None, true) => 2,
            (None, false) => 0,
        };
        self.fields[target].focus_handle(cx).focus(w, cx);
    }
}
fn unquote(text: &str) -> Result<&str> {
    let p = text.trim();
    let p = p
        .strip_prefix('"')
        .and_then(|v| v.strip_suffix('"'))
        .unwrap_or(p);
    ensure!(
        !p.contains(['\0', '"', '\r', '\n']),
        "请将程序路径和参数分别填写"
    );
    Ok(p)
}
fn system_directory() -> Result<PathBuf> {
    use std::{ffi::OsString, os::windows::ffi::OsStringExt};
    let mut buf = [0u16; 32768];
    let n = unsafe { GetSystemDirectoryW(Some(&mut buf)) } as usize;
    ensure!(n > 0 && n < buf.len(), "无法获取系统工具目录");
    Ok(OsString::from_wide(&buf[..n]).into())
}
fn local(p: &Path) -> bool {
    use std::path::{Component, Prefix};
    p.is_absolute()
        && matches!(p.components().next(),Some(Component::Prefix(val))if matches!(val.kind(),Prefix::Disk(_)))
        && !p
            .as_os_str()
            .as_encoded_bytes()
            .iter()
            .skip(2)
            .any(|b| *b == b':')
}
struct Task {
    file: PathBuf,
    args: String,
    cwd: Option<PathBuf>,
    elevated: bool,
}
impl Task {
    fn prepare([path, args, dir]: [String; 3], elevated: bool) -> Result<Self> {
        let text = unquote(&path)?;
        ensure!(!text.is_empty(), "请填写程序名称或选择文件");
        ensure!(!args.contains(['\0', '\r', '\n']), "请将参数写在同一行");
        let mut file = PathBuf::from(text);
        if !file.is_absolute() {
            ensure!(
                !text.contains(['\\', '/', ':']) && text != "." && text != "..",
                "请使用完整路径或系统工具名称"
            );
            if file.extension().is_none() {
                file.set_extension("exe");
            }
            file = system_directory()?.join(file);
        }
        ensure!(local(&file), "请选择本地驱动器中的文件");
        let ext = file.extension().unwrap_or_default().to_ascii_lowercase();
        let ext = ext.to_str().unwrap_or_default();
        ensure!(
            matches!(ext, "exe" | "lnk" | "msi" | "msc" | "com"),
            "请选择应用、管理控制台、安装包或快捷方式"
        );
        ensure!(
            (!elevated && args.trim().is_empty()) || matches!(ext, "exe" | "com"),
            "附加参数和管理员模式只适用于可执行程序"
        );
        ensure!(file.is_file(), "未找到程序。非系统工具请填写完整路径");
        let dir = unquote(&dir)?;
        let cwd = if !dir.is_empty() {
            let cwd = PathBuf::from(dir);
            ensure!(local(&cwd) && cwd.is_dir(), "工作目录不可用，请检查并重试");
            Some(cwd)
        } else if ext == "lnk" {
            None
        } else {
            file.parent().map(PathBuf::from)
        };
        ensure!(
            args.encode_utf16().count() + file.as_os_str().len() + 6 < 32767,
            "参数过长"
        );
        Ok(Self {
            file,
            args,
            cwd,
            elevated,
        })
    }
    fn launch(self, owner: isize) -> Result<()> {
        let file = HSTRING::from(self.file.as_os_str());
        let params = HSTRING::from(self.args);
        let dir = self.cwd.as_deref().map(|v| HSTRING::from(v.as_os_str()));
        let mut launch = SHELLEXECUTEINFOW {
            cbSize: std::mem::size_of::<SHELLEXECUTEINFOW>() as u32,
            hwnd: HWND(owner as _),
            fMask: SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
            lpVerb: if self.elevated {
                w!("runas")
            } else {
                w!("open")
            },
            lpFile: PCWSTR(file.as_ptr()),
            lpParameters: if params.is_empty() {
                PCWSTR::null()
            } else {
                PCWSTR(params.as_ptr())
            },
            lpDirectory: dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
            nShow: SW_SHOWNORMAL.0,
            ..Default::default()
        };
        let result = unsafe {
            let joined = CoInitializeEx(None, COINIT_APARTMENTTHREADED).is_ok();
            let result = ShellExecuteExW(&mut launch);
            if joined {
                CoUninitialize()
            }
            result
        };
        result.context("Windows 未能打开程序，操作可能已取消")
    }
}
impl Monitor {
    pub(super) fn run_task(&mut self, w: &mut Window, cx: &mut Cx) {
        if self.draft.busy || self.working || !matches!(&self.panel, Some(Panel::Run)) {
            return;
        }
        if self.draft.fields.iter().any(|f| f.read(cx).is_composing()) {
            return;
        }
        let input = std::array::from_fn(|i| self.draft.fields[i].read(cx).text().to_owned());
        let ticket = self.draft.ticket;
        self.draft.busy = true;
        self.draft.error = None;
        let admin = self.draft.elevated;
        let owner = ui::hwnd(w).map_or(0, |h| h.0 as isize);
        cx.notify();
        cx.spawn_in(w, async move |weak, cx| {
            let result = cx
                .background_spawn(async move { Task::prepare(input, admin)?.launch(owner) })
                .await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if ticket != s.draft.ticket || !matches!(s.panel, Some(Panel::Run)) {
                    return;
                }
                s.draft.busy = false;
                match result {
                    Ok(()) => {
                        s.escape(w, cx);
                        s.toast("已交给 Windows 启动", false, cx);
                        s.refresh(cx)
                    }
                    Err(e) => {
                        s.draft.error = Some(format!("{e:#}"));
                        cx.notify()
                    }
                }
            });
        })
        .detach();
    }
    pub(super) fn browse_program(&mut self, i: usize, w: &mut Window, cx: &mut Cx) {
        let ticket = self.draft.ticket;
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: i == 0,
            directories: i == 2,
            multiple: false,
            prompt: Some(
                if i == 0 {
                    "选择程序"
                } else {
                    "选择工作目录"
                }
                .into(),
            ),
        });
        cx.spawn_in(w, async move |weak, cx| {
            let paths = picker.await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if ticket != s.draft.ticket || !matches!(&s.panel, Some(Panel::Run)) {
                    return;
                }
                if let Ok(Ok(Some(p))) = paths
                    && let Some(text) = p.first().and_then(|p| p.to_str())
                {
                    let field = &s.draft.fields[i];
                    field.update(cx, |t, cx| t.set_text(text, cx));
                    field.focus_handle(cx).focus(w, cx);
                }
            });
        })
        .detach()
    }
    pub(super) fn run_card(&self, w: &Window, cx: &mut Cx) -> Div {
        let d = &self.draft;
        let weak = cx.weak_entity();
        let confirm = Switch::new("run-as", d.elevated)
            .label("请求管理员权限")
            .on_toggle(move |v, _, cx| {
                let _ = weak.update(cx, |s, cx| {
                    s.draft.elevated = v;
                    s.draft.error = None;
                    cx.notify();
                });
            });
        let caption = if d.elevated {
            "Windows 将根据系统策略确认权限。"
        } else {
            "使用当前权限打开，不保存命令历史。"
        };
        column()
            .gap(px(12.))
            .children(
                ["程序", "参数", "工作目录"]
                    .into_iter()
                    .enumerate()
                    .map(|(i, title)| {
                        row()
                            .w_full()
                            .gap(px(10.))
                            .child(label(title).w(px(62.)))
                            .child(field(("run-field", i), &d.fields[i], None, w, cx).flex_1())
                            .when(i != 1, |r| {
                                r.child(
                                    Button::new(("browse-program", i), "浏览…")
                                        .disabled(d.busy)
                                        .on_click(cx.listener(move |s, _, w, cx| {
                                            s.browse_program(i, w, cx)
                                        })),
                                )
                            })
                    }),
            )
            .child(
                row()
                    .gap(px(10.))
                    .child(confirm)
                    .child(label("请求管理员权限")),
            )
            .child(
                div()
                    .text_size(px(12.))
                    .text_color(if d.error.is_some() {
                        t::danger()
                    } else {
                        t::text_muted()
                    })
                    .child(d.error.clone().unwrap_or_else(|| caption.into())),
            )
            .child(
                row()
                    .justify_end()
                    .gap(px(8.))
                    .child(
                        Button::new("cancel-run", "关闭")
                            .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                    )
                    .child(
                        Button::new("start-task", if d.busy { "正在请求…" } else { "运行" })
                            .variant(ButtonVariant::Primary)
                            .disabled(d.busy)
                            .on_click(cx.listener(|s, _, w, cx| s.run_task(w, cx))),
                    ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn resolves_system_tool_without_executing_it() {
        let t = Task::prepare(
            ["notepad".into(), "\"D:\\一 二.txt\"".into(), String::new()],
            false,
        )
        .unwrap();
        assert_eq!(t.file, system_directory().unwrap().join("notepad.exe"));
        assert_eq!(t.args, "\"D:\\一 二.txt\"");
        assert!(!t.elevated);
        let q = Task::prepare(
            [
                format!("\"{}\"", t.file.display()),
                String::new(),
                String::new(),
            ],
            true,
        )
        .unwrap();
        assert!(q.elevated);
        assert_eq!(t.file, q.file);
    }
    #[::core::prelude::v1::test]
    fn refuses_ambiguous_paths_and_keeps_launch_fields_separate() {
        for path in [
            r"bin\app.exe",
            r"C:\example.exe:extra.exe",
            r"\\server\share\app.exe",
            r#""C:\app.exe" -q"#,
            r"C:\a\text.md",
            r"dir/../file.exe",
            "https://127.0.0.1/",
            "",
        ] {
            assert!(Task::prepare([path.into(), String::new(), String::new()], false).is_err())
        }
        assert!(Task::prepare(["notepad".into(), String::new(), "bogus".into()], false).is_err());
        assert!(Task::prepare(["notepad".into(), "a\0b".into(), String::new()], false).is_err());
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
#[ignore = "compiles a local GUI-free receiver for Windows Shell"]
fn launch_fixture_keeps_directory_and_arguments() {
    use std::{fs, os::windows::process::CommandExt};
    let dir = tempfile::tempdir().unwrap();
    let receiver = dir.path().join("收件 程序.exe");
    let src = dir.path().join("receiver.rs");
    let wd = dir.path().join("工作 文件夹");
    fs::create_dir(&wd).unwrap();
    fs::write(
        &src,
        r##"#![windows_subsystem="windows"]
        fn main(){
            let args=std::env::args().skip(1).collect::<Vec<_>>();
            std::fs::write("arguments.txt",args.join("\n")).unwrap()
        }"##,
    )
    .unwrap();
    assert!(
        std::process::Command::new("rustc")
            .arg(&src)
            .arg("-o")
            .arg(&receiver)
            .creation_flags(0x08000000)
            .status()
            .unwrap()
            .success()
    );
    let request = Task::prepare(
        [
            receiver.to_string_lossy().into_owned(),
            r#""第一份 文档" "A&B" B"#.into(),
            wd.to_string_lossy().into_owned(),
        ],
        false,
    )
    .unwrap();
    request.launch(0).unwrap();
    let file = wd.join("arguments.txt");
    for _ in 0..150 {
        if let Ok(s) = fs::read_to_string(&file)
            && !s.is_empty()
        {
            assert_eq!(s, "第一份 文档\nA&B\nB");
            std::thread::sleep(std::time::Duration::from_millis(100));
            dir.close().unwrap();
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(50))
    }
    panic!("application did not receive fields");
}
