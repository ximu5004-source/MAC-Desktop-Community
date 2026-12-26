use super::*;
use anyhow::{Context as _, Result, ensure};
use std::process::Command as Program;
fn reveal(path: &Path) -> Result<String> {
    ensure!(path.is_absolute() && path.try_exists()?, "文件位置已改变");
    let app = std::env::current_exe()?.with_file_name("desktop-files.exe");
    if !desktop_kit::profile::windows_file_manager() && app.is_file() {
        Program::new(app).arg("--select").arg(path).spawn()?;
    } else {
        let root = std::env::var_os("SystemRoot").context("无法定位资源管理器")?;
        Program::new(PathBuf::from(root).join("explorer.exe"))
            .arg("/select,")
            .arg(path)
            .spawn()?;
    }
    Ok("已打开文件所在位置".into())
}
fn launch(path: PathBuf) -> Result<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows::{
        Win32::UI::{Shell::ShellExecuteW, WindowsAndMessaging::SW_SHOWNORMAL},
        core::{PCWSTR, w},
    };
    ensure!(
        path.is_absolute() && path.is_file(),
        "请选择可执行文件或快捷方式"
    );
    ensure!(
        matches!(
            path.extension()
                .unwrap_or_default()
                .to_ascii_lowercase()
                .to_str(),
            Some("exe" | "lnk" | "msi" | "msc" | "com")
        ),
        "请选择程序、管理控制台或快捷方式"
    );
    let encoded = path
        .as_os_str()
        .encode_wide()
        .chain([0])
        .collect::<Vec<_>>();
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(encoded.as_ptr()),
            None,
            None,
            SW_SHOWNORMAL,
        )
    };
    ensure!(result.0 as usize > 32, "Windows 未能启动所选程序");
    Ok("已请求启动应用".into())
}
impl Monitor {
    pub(super) fn popup(&mut self, target: Menu, at: Point<Pixels>, w: &mut Window, cx: &mut Cx) {
        if self.working || self.panel.is_some() {
            return;
        }
        self.focus.focus(w, cx);
        self.grid.pressed = false;
        self.menu = Some(Popup { target, at });
        cx.notify()
    }
    pub(super) fn present(&mut self, panel: Panel, w: &mut Window, cx: &mut Cx) {
        if self.working {
            return;
        }
        self.focus.focus(w, cx);
        self.grid.pressed = false;
        self.menu = None;
        self.alert = None;
        self.panel = Some(panel);
        cx.notify()
    }
    pub(super) fn ask(&mut self, change: Confirm, w: &mut Window, cx: &mut Cx) {
        self.present(Panel::Confirm(change), w, cx)
    }
    pub(super) fn background(
        &mut self,
        op: impl FnOnce() -> Result<String> + Send + 'static,
        cx: &mut Cx,
    ) {
        if self.working {
            return;
        }
        self.menu = None;
        self.panel = None;
        self.working = true;
        self.unfreeze(cx);
        cx.spawn(async move |weak, cx| {
            let result = cx.background_spawn(async move { op() }).await;
            let _ = weak.update(cx, |s, cx| {
                s.working = false;
                match result {
                    Ok(msg) => s.toast(msg, false, cx),
                    Err(e) => s.error(e, cx),
                }
                s.refresh(cx)
            });
        })
        .detach()
    }
    pub(super) fn apply_change(&mut self, change: Confirm, w: &mut Window, cx: &mut Cx) {
        if self.working || !matches!(self.panel, Some(Panel::Confirm(_))) {
            return;
        }
        self.panel = None;
        self.focus.focus(w, cx);
        match change {
            Confirm::CloseWindow(target) => self.background(
                move || {
                    target.apply(WindowCommand::Close)?;
                    Ok("已发送关闭窗口请求".into())
                },
                cx,
            ),
            Confirm::Tasks(ids, op) => self.background(move || operate::batch(&ids, op), cx),
            Confirm::Startup(item) => self.background(move || startup::toggle(&item), cx),
            Confirm::Service(s, act) => self.background(move || services::change(&s, act), cx),
            Confirm::Disconnect(e) => self.background(
                move || connections::disconnect(e.socket, e.owner.context("应用已退出")?),
                cx,
            ),
            Confirm::Clear => {
                self.signal(Command::ClearHistory);
                self.data.held = None;
                self.data.at = None;
                self.unfreeze(cx)
            }
            Confirm::Rule(rule) => {
                self.prefs.rules.retain(|r| {
                    r.exe != rule.exe
                        || std::mem::discriminant(&r.setting)
                            != std::mem::discriminant(&rule.setting)
                });
                self.prefs.rules.push(rule);
                self.changed(cx);
                self.toast("规则已保存，监视期间生效", false, cx)
            }
            Confirm::Defaults => {
                self.prefs = Preferences::default();
                self.settings_refresh(w, cx);
                self.toast("已恢复活动监视器的默认偏好", false, cx)
            }
            Confirm::Stdio => {
                self.prefs.stdio = true;
                self.changed(cx)
            }
        }
    }
    pub(super) fn inspect(&mut self, id: Identity, w: &mut Window, cx: &mut Cx) {
        if self.working {
            return;
        }
        let same = matches!(self.panel,Some(Panel::Inspect(previous)) if previous==id);
        self.present(Panel::Inspect(id), w, cx);
        self.details.read_id += 1;
        let token = self.details.read_id;
        if !same {
            self.details.tab = 0;
        }
        self.details.pending = true;
        self.details.info = None;
        self.details.warnings.clear();
        cx.spawn(async move |weak, cx| {
            let result = cx.background_spawn(async move { inspect::read(id) }).await;
            let _ = weak.update(cx, |s, cx| {
                if s.details.read_id != token {
                    return;
                }
                s.details.pending = false;
                match result {
                    Ok(info) => {
                        s.details.warnings = info.warnings.join("  ·  ");
                        s.details.info = Some(info)
                    }
                    Err(e) => s.details.warnings = format!("{e:#}"),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn locks_or_close(&mut self, files: Vec<PathBuf>, w: &mut Window, cx: &mut Cx) {
        if files.is_empty() {
            self.escape(w, cx)
        } else {
            self.lock_files(files, w, cx)
        }
    }
    pub(super) fn lock_files(&mut self, files: Vec<PathBuf>, w: &mut Window, cx: &mut Cx) {
        if self.working || files.is_empty() {
            return;
        }
        self.present(Panel::Locks(locks::caption(&files)), w, cx);
        self.details.read_id += 1;
        let job = self.details.read_id;
        self.details.locks = None;
        self.details.pending = true;
        self.details.warnings.clear();
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move { locks::inspect(&files) })
                .await;
            let _ = weak.update(cx, |s, cx| {
                if s.details.read_id != job {
                    return;
                }
                s.details.pending = false;
                match result {
                    Ok(info) => s.details.locks = Some(info),
                    Err(e) => s.details.warnings = format!("{e:#}"),
                }
                cx.notify()
            });
        })
        .detach()
    }
    pub(super) fn pick_locks(&mut self, w: &mut Window, cx: &mut Cx) {
        self.menu = None;
        self.panel = None;
        self.unfreeze(cx);
        let files = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("检查占用".into()),
        });
        cx.spawn_in(w, async move |weak, cx| {
            let result = files.await;
            let _ = weak.update_in(cx, |s, w, cx| match result {
                Ok(Ok(Some(items))) => s.locks_or_close(items, w, cx),
                Ok(Err(e)) => s.error(e, cx),
                _ => (),
            });
        })
        .detach()
    }
    pub(super) fn choose_program(&mut self, w: &mut Window, cx: &mut Cx) {
        self.escape(w, cx);
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("打开程序".into()),
        });
        cx.spawn(async move |weak, cx| {
            let items = picker.await;
            let _ = weak.update(cx, |s, cx| match items {
                Ok(Ok(Some(mut paths))) if !paths.is_empty() => {
                    let path = paths.remove(0);
                    s.background(move || launch(path), cx)
                }
                Ok(Err(e)) => s.error(e, cx),
                _ => (),
            });
        })
        .detach()
    }
    pub(super) fn reveal(&mut self, path: PathBuf, cx: &mut Cx) {
        self.background(move || reveal(&path), cx)
    }
    pub(super) fn set_cores(&mut self, ids: Ids, w: &mut Window, cx: &mut Cx) {
        if ids.is_empty() {
            return;
        }
        if ids.len() == 1
            && let Ok((current, allowed)) = operate::affinity(ids[0])
        {
            self.present(Panel::Affinity(ids, current, allowed), w, cx);
            return;
        }
        // Avoid a partially applied batch where different jobs restrict the
        // available processors. Check the complete intersection first.
        self.panel = None;
        self.working = true;
        cx.notify();
        cx.spawn_in(w, async move |weak, cx| {
            let (ids, result) = cx
                .background_spawn(async move {
                    let common = || -> Result<(usize, usize)> {
                        let (mut current, mut allowed) = (usize::MAX, usize::MAX);
                        for &id in &ids {
                            let (c, a) = operate::affinity(id)?;
                            current &= c;
                            allowed &= a
                        }
                        ensure!(allowed != 0, "没有共同可用的处理器");
                        Ok((current, allowed))
                    };
                    let result = common();
                    (ids, result)
                })
                .await;
            let _ = weak.update_in(cx, |s, w, cx| {
                s.working = false;
                match result {
                    Ok((cur, all)) => s.present(Panel::Affinity(ids, cur, all), w, cx),
                    Err(e) => s.error(e, cx),
                }
            });
        })
        .detach()
    }
}
