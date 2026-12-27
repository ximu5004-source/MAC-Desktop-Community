//! Run spooler calls only on the settings worker. Treat displayed rows as
//! snapshots and recheck a job's identity before using its recyclable ID.
use super::*;
use crate::inventory;
use windows::{
    Win32::{Foundation::SYSTEMTIME, Graphics::Printing::*},
    core::PWSTR,
};

const LIMIT: u32 = 200;
const MAX_BYTES: usize = 8 * 1024 * 1024;
const STALE: &str = "打印任务已变化，请刷新队列";

struct Printer(PRINTER_HANDLE);
impl Drop for Printer {
    fn drop(&mut self) {
        let _ = unsafe { ClosePrinter(self.0) };
    }
}

fn open(name: &str) -> R<Printer> {
    if name.is_empty() || name.contains('\0') {
        return Err("未找到这台打印机".into());
    }
    let mut handle = PRINTER_HANDLE::default();
    unsafe { OpenPrinterW(&HSTRING::from(name), &mut handle, None) }.map_err(err)?;
    Ok(Printer(handle))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Command {
    Pause,
    Resume,
    Delete,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Job {
    printer: String,
    id: u32,
    owner: String,
    document: String,
    submitted: SYSTEMTIME,
    status: u32,
}

impl Job {
    fn active(&self) -> bool {
        self.status
            & (JOB_STATUS_DELETING | JOB_STATUS_DELETED | JOB_STATUS_PRINTED | JOB_STATUS_COMPLETE)
            == 0
    }
    fn toggle(&self) -> Command {
        if self.status & JOB_STATUS_PAUSED != 0 {
            Command::Resume
        } else {
            Command::Pause
        }
    }
    fn state(&self) -> &'static str {
        match self.status {
            v if v & (JOB_STATUS_DELETING | JOB_STATUS_DELETED) != 0 => "正在取消",
            v if v & (JOB_STATUS_PRINTED | JOB_STATUS_COMPLETE) != 0 => "已处理",
            v if v & JOB_STATUS_PAUSED != 0 => "已暂停",
            v if v & JOB_STATUS_PAPEROUT != 0 => "缺纸",
            v if v & JOB_STATUS_OFFLINE != 0 => "离线",
            v if v
                & (JOB_STATUS_ERROR | JOB_STATUS_BLOCKED_DEVQ | JOB_STATUS_USER_INTERVENTION)
                != 0 =>
            {
                "需要处理"
            }
            v if v & JOB_STATUS_PRINTING != 0 => "正在打印",
            v if v & JOB_STATUS_SPOOLING != 0 => "正在准备",
            _ => "等待打印",
        }
    }
    fn row(&self) -> Entry {
        let title = if self.document.is_empty() {
            format!("文档 #{}", self.id)
        } else {
            self.document.clone()
        };
        let mut row = line(
            title,
            format!("{}  ·  #{}  ·  {}", self.printer, self.id, self.state()),
        );
        if self.active() {
            let action = self.toggle();
            row = row
                .button(
                    if action == Command::Pause {
                        "暂停"
                    } else {
                        "继续"
                    },
                    Op::PrintJob(Box::new(self.clone()), action),
                )
                .button(
                    "取消打印…",
                    Op::PrintJob(Box::new(self.clone()), Command::Delete),
                );
        }
        row
    }
    pub fn cancel_note(&self) -> String {
        format!(
            "从「{}」移除任务 #{}「{}」。已经送至打印机的页面可能仍会打印。",
            self.printer, self.id, self.document
        )
    }
    fn checked(&self, now: &Self, action: Command) -> R<u32> {
        if self.printer != now.printer
            || self.id != now.id
            || self.owner != now.owner
            || self.document != now.document
            || self.submitted != now.submitted
            || !self.active()
            || !now.active()
            || (action != Command::Delete && (now.toggle() != action || self.toggle() != action))
        {
            return Err(STALE.into());
        }
        Ok(match action {
            Command::Pause => JOB_CONTROL_PAUSE,
            Command::Resume => JOB_CONTROL_RESUME,
            Command::Delete => JOB_CONTROL_DELETE,
        })
    }
    pub fn run(&self, action: Command) -> R<String> {
        installed(&self.printer)?;
        let printer = open(&self.printer)?;
        let now = jobs(&printer, &self.printer)?
            .into_iter()
            .find(|j| j.id == self.id)
            .ok_or(STALE)?;
        let command = self.checked(&now, action)?;
        unsafe { SetJobW(printer.0, now.id, 0, None, command) }
            .ok()
            .map_err(err)?;
        Ok("已提交打印任务操作".into())
    }
}

// String pointers in JOB_INFO_1W refer back into the same spooler allocation.
// Reject invalid offsets and missing terminators instead of following pointers.
fn text(data: &[u8], ptr: PWSTR) -> Option<String> {
    if ptr.is_null() {
        return Some(String::new());
    }
    let offset = (ptr.0 as usize).checked_sub(data.as_ptr() as usize)?;
    if !offset.is_multiple_of(2) {
        return None;
    }
    let bytes = data.get(offset..)?.as_chunks::<2>().0;
    let count = bytes.iter().position(|pair| *pair == [0, 0])?;
    if count > 32_767 {
        return None;
    }
    let words: Vec<_> = bytes[..count]
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();
    Some(String::from_utf16_lossy(&words))
}

fn jobs(printer: &Printer, name: &str) -> R<Vec<Job>> {
    let mut needed = 0;
    for _ in 0..3 {
        let len = needed as usize;
        if len > MAX_BYTES {
            return Err("打印队列过大".into());
        }
        let mut memory = vec![0usize; len.div_ceil(size_of::<usize>())];
        // The output buffer is aligned for JOB_INFO_1W. Its two string
        // fields are copied while the allocation is still alive.
        let data = unsafe { std::slice::from_raw_parts_mut(memory.as_mut_ptr().cast::<u8>(), len) };
        let mut n = 0;
        let result = unsafe {
            EnumJobsW(
                printer.0,
                0,
                LIMIT,
                1,
                if len == 0 { None } else { Some(data) },
                &mut needed,
                &mut n,
            )
        };
        if result.is_err() && needed as usize > len {
            continue;
        }
        result.map_err(err)?;
        if n == 0 {
            return Ok(Vec::new());
        }
        if n > LIMIT || n as usize > len / size_of::<JOB_INFO_1W>() {
            return Err("无法读取打印任务".into());
        }
        let raw =
            unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<JOB_INFO_1W>(), n as usize) };
        return raw
            .iter()
            .map(|r| {
                Ok(Job {
                    printer: name.into(),
                    id: r.JobId,
                    owner: text(data, r.pUserName).ok_or(STALE)?,
                    document: text(data, r.pDocument).ok_or(STALE)?,
                    status: r.Status,
                    submitted: r.Submitted,
                })
            })
            .collect();
    }
    Err(STALE.into())
}

#[derive(Clone)]
pub enum Dialog {
    Add,
    Properties(String),
    Preferences(String),
    Queue(String),
}

fn installed(name: &str) -> R<()> {
    if name.trim().is_empty()
        || name.starts_with(['/', '-'])
        || name.contains(['\0', '"', '\r', '\n'])
        || !inventory::printers()?.iter().any(|(n, _)| n == name)
    {
        return Err("未找到这台打印机".into());
    }
    Ok(())
}

impl Dialog {
    pub fn show(self) -> R<String> {
        // PrintUI owns driver property pages and the add-printer wizard.
        // Keep third-party print driver dialogs out of the desktop process.
        let mut cmd = std::process::Command::new(system_tool("PrintUI.exe")?);
        match &self {
            Self::Add => {
                cmd.arg("/il");
            }
            Self::Properties(name) | Self::Preferences(name) | Self::Queue(name) => {
                installed(name)?;
                let flag = match &self {
                    Self::Properties(_) => "/p",
                    Self::Preferences(_) => "/e",
                    _ => "/o",
                };
                cmd.args([flag, "/n", name]);
            }
        }
        cmd.spawn().map_err(err)?;
        Ok("已请求打开打印机窗口，完成后点“刷新”".into())
    }
}

pub(super) fn add_printers(s: &mut Sheet) -> R<()> {
    s.head(
        line("添加打印机", "使用系统的添加向导").button("添加… ↗", Op::PrintDialog(Dialog::Add)),
    );
    for (name, default) in inventory::printers()? {
        let mut status = if default {
            "默认打印机".to_string()
        } else {
            "打印机".to_string()
        };
        let mut queued = Vec::new();
        match open(&name) {
            Ok(printer) => {
                let summary = queue_status(&printer);
                if let Some((info, count)) = summary {
                    status.push_str(&format!("   ·   {info}"));
                    if count > LIMIT {
                        s.note = "每台打印机最多显示前 200 项任务。点“刷新”更新队列。".into()
                    }
                    if count != 0 {
                        match jobs(&printer, &name) {
                            Ok(list) => queued = list,
                            Err(_) => status.push_str("   ·   无法读取任务"),
                        }
                    }
                } else {
                    status.push_str("   ·   无法读取队列")
                }
            }
            Err(_) => status.push_str("   ·   暂时无法连接"),
        }
        let mut item = line(&name, status);
        if !default {
            item = item.button("设为默认", Op::Printer(name.clone()))
        }
        s.add(
            item.option(
                "打印偏好 ↗",
                Some(Op::PrintDialog(Dialog::Preferences(name.clone()))),
            )
            .option(
                "设备属性 ↗",
                Some(Op::PrintDialog(Dialog::Properties(name.clone()))),
            )
            .option("系统队列 ↗", Some(Op::PrintDialog(Dialog::Queue(name)))),
        );
        for j in queued {
            s.add(j.row())
        }
    }
    Ok(())
}

fn queue_status(printer: &Printer) -> Option<(String, u32)> {
    let mut size = 0;
    let _ = unsafe { GetPrinterW(printer.0, 2, None, &mut size) };
    let len = size as usize;
    if !(size_of::<PRINTER_INFO_2W>()..=16 * 1024 * 1024).contains(&len) {
        return None;
    }
    let mut data = vec![0usize; len.div_ceil(size_of::<usize>())];
    let buf = unsafe { std::slice::from_raw_parts_mut(data.as_mut_ptr().cast::<u8>(), len) };
    unsafe { GetPrinterW(printer.0, 2, Some(buf), &mut size) }.ok()?;
    let info = unsafe { &*data.as_ptr().cast::<PRINTER_INFO_2W>() };
    let state = match info.Status {
        flags if flags & PRINTER_STATUS_OFFLINE != 0 => "离线",
        flags if flags & PRINTER_STATUS_PAUSED != 0 => "暂停",
        flags if flags & PRINTER_STATUS_PAPER_OUT != 0 => "缺纸",
        flags if flags & PRINTER_STATUS_PAPER_JAM != 0 => "卡纸",
        flags if flags & PRINTER_STATUS_ERROR != 0 => "需要处理",
        flags if flags & PRINTER_STATUS_PRINTING != 0 => "正在打印",
        0 => "就绪",
        _ => "忙碌",
    };
    Some((format!("{state}   ·   {} 个任务", info.cJobs), info.cJobs))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Job {
        Job {
            printer: "Test Print".into(),
            id: 8,
            owner: "local".into(),
            document: "Pages.pdf".into(),
            submitted: SYSTEMTIME {
                wYear: 2026,
                wMonth: 12,
                wDay: 22,
                ..Default::default()
            },
            status: JOB_STATUS_SPOOLING,
        }
    }
    #[test]
    fn spooler_strings_are_bounded_and_owned() {
        let mut text_buf = [0x42, 0, 0x43, 0, 0, 0, 0x21, 0x21];
        let start = PWSTR(text_buf.as_mut_ptr().cast());
        assert_eq!(text(&text_buf, start).as_deref(), Some("BC"));
        assert_eq!(text(&text_buf[..4], start), None);
        assert_eq!(text(&text_buf, PWSTR(start.0.wrapping_add(4))), None);
        assert_eq!(text(&text_buf, PWSTR(start.0.wrapping_byte_add(1))), None);
    }
    #[test]
    fn never_control_a_recycled_or_finished_print_job() {
        let job = sample();
        for i in 0..6 {
            let mut late = job.clone();
            match i {
                0 => late.submitted.wSecond += 1,
                1 => late.printer.push('2'),
                2 => late.owner.push('2'),
                3 => late.document.push('2'),
                4 => late.status = JOB_STATUS_DELETING,
                _ => late.status = JOB_STATUS_COMPLETE,
            }
            assert!(job.checked(&late, Command::Delete).is_err());
            assert!(job.checked(&late, Command::Pause).is_err());
        }
        assert!(
            Job {
                status: JOB_STATUS_PRINTED,
                ..job
            }
            .row()
            .actions
            .is_empty()
        );
    }
    #[test]
    fn a_delete_requires_confirmation_and_controls_follow_pause_state() {
        let job = sample();
        let paused = Job {
            status: JOB_STATUS_PAUSED,
            ..job.clone()
        };
        assert!(job.checked(&paused, Command::Pause).is_err());
        assert_eq!(job.checked(&job, Command::Pause), Ok(JOB_CONTROL_PAUSE));
        assert_eq!(
            paused.checked(&paused, paused.toggle()),
            Ok(JOB_CONTROL_RESUME)
        );
        let row = paused.row();
        assert_eq!(row.actions[0].0, "继续");
        assert!(row.actions[0].1.form().is_none());
        assert!(row.actions[1].1.form().unwrap().note.contains("Pages.pdf"));
        assert_eq!(job.checked(&job, Command::Delete), Ok(JOB_CONTROL_DELETE));
    }
}
