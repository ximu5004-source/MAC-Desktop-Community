use super::*;
use desktop_kit::transfer::TransferState;
use std::sync::mpsc;
use windows::Win32::{
    Foundation::HWND,
    System::Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
    UI::{Shell::*, WindowsAndMessaging::GetWindowThreadProcessId},
};

fn state(ops: &Operations) -> Option<TransferState> {
    let (mut count, mut total, mut completed, mut bytes) = (0u64, 0u64, 0u64, 0u64);
    let mut active = false;
    let mut paused = true;
    for job in ops.history.iter().filter(|j| !j.done) {
        let s = job.control.snapshot();
        if s.cancelled {
            continue;
        }
        active = true;
        paused &= s.paused;
        count = count.saturating_add(s.count);
        total = total.saturating_add(s.total);
        completed = completed.saturating_add(s.completed);
        bytes = bytes.saturating_add(s.done)
    }
    active.then(|| {
        if total > 0 {
            TransferState::from_totals(bytes, total, paused)
        } else {
            TransferState::from_totals(completed, count, paused)
        }
    })
}
pub(super) struct Feedback {
    window: isize,
    current: Option<TransferState>,
    worker: Option<mpsc::Sender<Option<TransferState>>>,
}
impl Feedback {
    pub fn for_window(w: &Window) -> Self {
        Self {
            window: ui::hwnd(w).map_or(0, |h| h.0 as isize),
            current: None,
            worker: None,
        }
    }
    pub fn sync(&mut self, ops: &Operations) {
        let next = state(ops);
        if self.window == 0 || self.current == next {
            return;
        }
        if self.current.is_none()
            && ops
                .history
                .iter()
                .filter(|w| !w.done)
                .all(|w| w.started.elapsed() < Duration::from_millis(380))
        {
            return;
        }
        self.publish(next)
    }
    fn publish(&mut self, next: Option<TransferState>) {
        let window = self.window;
        self.current = next;
        let _ = TransferState::set(HWND(window as *mut _), next);
        if self.worker.is_none() && next.is_some() {
            let (tx, rx) = mpsc::channel();
            if std::thread::Builder::new()
                .name("file-progress".into())
                .spawn(move || {
                    native::apartment(|| {
                        let h = HWND(window as *mut _);
                        let Ok(shell): windows::core::Result<ITaskbarList3> =
                            (unsafe { CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER) })
                        else {
                            return;
                        };
                        if unsafe { shell.HrInit() }.is_err() {
                            return;
                        }
                        while let Ok(mut expected) = rx.recv() {
                            for recent in rx.try_iter() {
                                expected = recent
                            }
                            let mut owner = 0;
                            unsafe { GetWindowThreadProcessId(h, Some(&mut owner)) };
                            if owner != std::process::id() {
                                return;
                            }
                            if TransferState::read(h) != expected {
                                continue;
                            }
                            let flag = match expected {
                                None => TBPF_NOPROGRESS,
                                Some(s) if s.paused => TBPF_PAUSED,
                                Some(s) if s.fraction.is_none() => TBPF_INDETERMINATE,
                                Some(_) => TBPF_NORMAL,
                            };
                            unsafe {
                                if let Some(value) = expected.and_then(|p| p.fraction) {
                                    let _ = shell.SetProgressValue(h, value as u64, 1000);
                                }
                                let _ = shell.SetProgressState(h, flag);
                            }
                        }
                    })
                })
                .is_ok()
            {
                self.worker = Some(tx)
            }
        }
        if let Some(tx) = &self.worker {
            let _ = tx.send(next);
        }
        if next.is_none() {
            self.worker = None
        }
    }
}
impl Drop for Feedback {
    fn drop(&mut self) {
        if self.current.is_some() {
            self.publish(None)
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn aggregate_ignores_finished_or_cancelled_work() {
        let mut ops = Operations::default();
        assert_eq!(state(&ops), None);
        ops.history.push_back(Work {
            inspectable: vec![],
            id: 1,
            title: String::new(),
            control: Default::default(),
            done: false,
            err: None,
            outputs: vec![],
            started: Instant::now(),
        });
        assert_eq!(state(&ops), Some(TransferState::default()));
        ops.history[0].control.pause(true);
        assert!(state(&ops).unwrap().paused);
        ops.history[0].control.cancel();
        assert_eq!(state(&ops), None)
    }
}
