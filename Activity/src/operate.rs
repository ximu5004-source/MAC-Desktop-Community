//! Only actions requested by the local UI are accepted. Even an end-tree
//! action uses the sealed list displayed before confirmation.
use crate::{native::*, *};
use anyhow::{Context as _, Result, bail, ensure};
use serde::{Deserialize, Serialize};
use std::{collections::HashSet, path::PathBuf};
use windows::{
    Win32::{Foundation::HANDLE, System::Threading::*},
    core::BOOL,
};

fn editable(id: Identity, access: PROCESS_ACCESS_RIGHTS) -> Result<Owned> {
    ensure!(id.pid != std::process::id(), "请从窗口关闭活动监视器");
    let p = checked(id, access)?;
    let home = session(std::process::id()).context("无法确认登录会话")?;
    ensure!(
        home > 0 && session(id.pid) == Some(home),
        "无法更改其他会话或系统进程"
    );
    let mut critical = BOOL::default();
    unsafe { IsProcessCritical(p.0, &mut critical)? };
    ensure!(!critical.as_bool(), "此进程为系统关键进程");
    let name = path(p.0).context("无法确认应用位置")?;
    let leaf = name
        .file_name()
        .context("缺少可执行文件名")?
        .to_string_lossy()
        .to_ascii_lowercase();
    ensure!(
        !matches!(
            leaf.as_str(),
            "wininit.exe"
                | "winlogon.exe"
                | "lsass.exe"
                | "csrss.exe"
                | "dwm.exe"
                | "smss.exe"
                | "services.exe"
                | "fontdrvhost.exe"
                | "secure system"
                | "registry"
        ),
        "无法更改 Windows 核心进程"
    );
    Ok(p)
}

pub fn affinity(id: Identity) -> Result<(usize, usize)> {
    let p = checked(id, PROCESS_QUERY_INFORMATION)?;
    masks(p.0)
}
fn masks(h: HANDLE) -> Result<(usize, usize)> {
    let mut current = 0;
    let mut allowed = 0;
    unsafe { GetProcessAffinityMask(h, &mut current, &mut allowed)? };
    ensure!(
        current != 0 && allowed != 0 && unsafe { GetActiveProcessorGroupCount() } == 1,
        "此进程跨越多个处理器组"
    );
    Ok((current, allowed))
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq)]
pub enum Setting {
    Priority(Class),
    Efficiency(bool),
    Affinity(usize),
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Operation {
    End,
    Adjust(Setting),
}
impl Operation {
    pub fn describe(self) -> String {
        match self {
            Self::End => "结束进程".into(),
            Self::Adjust(Setting::Priority(c)) => format!("将优先级调整为「{}」", c.label()),
            Self::Adjust(Setting::Efficiency(v)) => {
                format!("{}效率模式", if v { "开启" } else { "关闭" })
            }
            Self::Adjust(Setting::Affinity(bits)) => {
                format!("允许使用 {} 个逻辑处理器", bits.count_ones())
            }
        }
    }
}
impl Setting {
    fn change(self, h: HANDLE) -> Result<()> {
        match self {
            Self::Priority(class) => {
                let flag = match class {
                    Class::Idle => IDLE_PRIORITY_CLASS,
                    Class::Below => BELOW_NORMAL_PRIORITY_CLASS,
                    Class::Normal => NORMAL_PRIORITY_CLASS,
                    Class::Above => ABOVE_NORMAL_PRIORITY_CLASS,
                    Class::High => HIGH_PRIORITY_CLASS,
                    _ => bail!("无法设置此优先级"),
                };
                unsafe { SetPriorityClass(h, flag)? }
                ensure!(priority(h) == class, "Windows 未接受新的优先级")
            }
            Self::Efficiency(enabled) => {
                let mut state = PROCESS_POWER_THROTTLING_STATE {
                    Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
                    ..Default::default()
                };
                unsafe {
                    GetProcessInformation(
                        h,
                        ProcessPowerThrottling,
                        (&raw mut state).cast(),
                        size_of_val(&state) as u32,
                    )
                }?;
                state.ControlMask |= PROCESS_POWER_THROTTLING_EXECUTION_SPEED;
                if enabled {
                    state.StateMask |= PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                } else {
                    state.StateMask &= !PROCESS_POWER_THROTTLING_EXECUTION_SPEED
                }
                unsafe {
                    SetProcessInformation(
                        h,
                        ProcessPowerThrottling,
                        (&raw const state).cast(),
                        size_of_val(&state) as u32,
                    )?
                }
                ensure!(eco(h) == Some(enabled), "Windows 未接受效率模式变更")
            }
            Self::Affinity(bits) => {
                let (_, allow) = masks(h)?;
                ensure!(bits != 0 && bits & !allow == 0, "请选择有效的处理器");
                unsafe { SetProcessAffinityMask(h, bits)? }
                ensure!(masks(h)?.0 == bits, "有效处理器列表发生变化")
            }
        }
        Ok(())
    }
}
pub fn apply(id: Identity, op: Operation) -> Result<()> {
    match op {
        Operation::Adjust(change) => {
            let p = editable(id, PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION)?;
            change.change(p.0)
        }
        Operation::End => {
            let p = editable(id, PROCESS_TERMINATE | PROCESS_SYNCHRONIZE)?;
            unsafe { TerminateProcess(p.0, 1)? }
            ensure!(
                unsafe { WaitForSingleObject(p.0, 800) }
                    == windows::Win32::Foundation::WAIT_OBJECT_0,
                "结束请求已发送，仍在等待退出"
            );
            Ok(())
        }
    }
}

pub fn batch(ids: &[Identity], op: Operation) -> Result<String> {
    ensure!(!ids.is_empty(), "没有符合条件的进程");
    let mut seen = HashSet::new();
    let mut errors = Vec::new();
    for id in ids {
        if seen.insert(*id)
            && let Err(e) = apply(*id, op)
        {
            errors.push(format!("PID {} · {e}", id.pid))
        }
    }
    let total = seen.len();
    let bad = errors.len();
    if bad > 0 {
        bail!(
            "已完成 {} 项，{} 项未完成 · {}",
            total - bad,
            bad,
            errors[0]
        )
    }
    Ok(format!("已完成 {} 项", total))
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
pub struct Rule {
    pub exe: PathBuf,
    pub setting: Setting,
    pub enabled: bool,
}
impl Rule {
    pub fn matches(&self, task: &Task) -> bool {
        self.enabled
            && !task.system()
            && task.id.can_address()
            && task.id.pid != std::process::id()
            && task.path.as_ref() == Some(&self.exe)
    }
    pub fn caption(&self) -> String {
        format!(
            "{} · {}",
            self.exe.file_name().unwrap_or_default().to_string_lossy(),
            Operation::Adjust(self.setting).describe()
        )
    }
}
#[derive(Default)]
pub struct Runner {
    started: HashSet<Identity>,
    source: Vec<Rule>,
}
impl Runner {
    pub fn update(&mut self, tasks: &[Task], rules: &[Rule]) -> Vec<String> {
        if self.source != rules {
            self.started.clear();
            self.source = rules.to_vec()
        }
        let mut active = HashSet::new();
        let mut notices = Vec::new();
        for t in tasks {
            if !rules.iter().any(|r| r.matches(t)) {
                continue;
            }
            active.insert(t.id);
            if self.started.contains(&t.id) {
                continue;
            }
            for r in rules.iter().filter(|r| r.matches(t)) {
                let once = || -> Result<()> {
                    let p = editable(t.id, PROCESS_SET_INFORMATION | PROCESS_QUERY_INFORMATION)?;
                    ensure!(path(p.0).as_ref() == Some(&r.exe), "应用位置已改变");
                    r.setting.change(p.0)
                };
                if let Err(e) = once() {
                    notices.push(format!("{} · {e}", t.app_name()))
                }
            }
        }
        self.started = active;
        notices
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn block_self_invalid_and_protected() {
        let me = identity(std::process::id()).unwrap();
        for id in [me, Identity::default(), Identity { pid: 4, created: 1 }] {
            assert!(editable(id, PROCESS_QUERY_LIMITED_INFORMATION).is_err())
        }
        assert!(batch(&[], Operation::End).is_err())
    }
    #[test]
    #[ignore = "changes only a dedicated child and verifies Windows state before exit"]
    fn live_controls() {
        use std::os::windows::process::CommandExt as _;
        struct Child(std::process::Child);
        impl Drop for Child {
            fn drop(&mut self) {
                let _ = self.0.kill();
                let _ = self.0.wait();
            }
        }
        let mut kid = Child(
            std::process::Command::new(
                std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap())
                    .join("System32")
                    .join("findstr.exe"),
            )
            .arg("local-test")
            .stdin(std::process::Stdio::piped())
            .creation_flags(CREATE_NO_WINDOW.0)
            .spawn()
            .unwrap(),
        );
        let id = identity(kid.0.id()).unwrap();
        let bad = Identity {
            created: id.created + 1,
            ..id
        };
        assert!(apply(bad, Operation::End).is_err());
        assert!(kid.0.try_wait().unwrap().is_none());
        for value in [Class::Below, Class::Idle, Class::Normal] {
            apply(id, Operation::Adjust(Setting::Priority(value))).unwrap();
        }
        let (current, _) = affinity(id).unwrap();
        for bits in [current & (current.wrapping_neg()), current] {
            apply(id, Operation::Adjust(Setting::Affinity(bits))).unwrap();
        }
        assert!(apply(id, Operation::Adjust(Setting::Affinity(0))).is_err());
        assert_eq!(affinity(id).unwrap().0, current);
        for enabled in [true, false] {
            apply(id, Operation::Adjust(Setting::Efficiency(enabled))).unwrap();
        }
        let task = tasks().unwrap().into_iter().find(|t| t.id == id).unwrap();
        let rule = Rule {
            exe: task.path.clone().unwrap(),
            setting: Setting::Priority(Class::Below),
            enabled: true,
        };
        let mut runner = Runner::default();
        let mut update = || runner.update(std::slice::from_ref(&task), std::slice::from_ref(&rule));
        assert!(update().is_empty());
        let p = checked(id, PROCESS_QUERY_LIMITED_INFORMATION).unwrap();
        assert_eq!(priority(p.0), Class::Below);
        apply(id, Operation::Adjust(Setting::Priority(Class::Normal))).unwrap();
        assert!(update().is_empty());
        assert_eq!(priority(p.0), Class::Normal);
        assert_eq!(batch(&[id, id], Operation::End).unwrap(), "已完成 1 项");
        assert_eq!(kid.0.wait().unwrap().code(), Some(1));
    }
}
