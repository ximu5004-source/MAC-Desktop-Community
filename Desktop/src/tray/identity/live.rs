//! Two identical programs, two independent tray buttons and two hidden windows.
use crate::{shell, tray};
use std::{
    fs,
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    thread::sleep,
    time::{Duration, Instant},
};
use windows::Win32::System::Threading::CREATE_NO_WINDOW;

struct Fixture(Child);
impl Fixture {
    fn start(bin: &Path) -> Self {
        Self(
            Command::new(bin)
                .arg("--probe")
                .creation_flags(CREATE_NO_WINDOW.0)
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .spawn()
                .unwrap(),
        )
    }

    fn pid(&self) -> u32 {
        self.0.id()
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        drop(self.0.stdin.take());
        let _ = self.0.wait();
    }
}

struct Copy(PathBuf);
impl Drop for Copy {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.0);
        let _ = fs::remove_dir(self.0.parent().unwrap());
    }
}

fn samples(prev: &[tray::Item], count: usize) -> Vec<tray::Item> {
    let start = Instant::now();
    loop {
        let items: Vec<_> = tray::scan_icons(prev)
            .items
            .into_iter()
            .filter(|i| i.name == "dock_presence_check")
            .collect();
        if items.len() == count {
            return items;
        }
        assert!(
            start.elapsed() < Duration::from_secs(5),
            "expected {count} buttons, got {}",
            items.len()
        );
        sleep(Duration::from_millis(40));
    }
}

#[test]
#[ignore = "requires the dist dock_presence_check example and the real Windows notification area"]
fn live_same_label_restores_only_the_selected_process() {
    let dist = Path::new(env!("CARGO_MANIFEST_DIR")).join(r"target\dist");
    let first = dist.join(r"examples\dock_presence_check.exe");
    let dir = dist.join("tray-pair-check");
    let second = dir.join("dock_presence_check.exe");
    assert!(first.is_file());
    samples(&[], 0);
    fs::create_dir(&dir).expect("isolated folder must not already exist");
    let copy = Copy(second.clone());
    fs::copy(&first, &second).unwrap();
    let a = Fixture::start(&first);
    let one = samples(&[], 1);
    assert!(one[0].path.eq_ignore_ascii_case(first.to_str().unwrap()));
    let b = Fixture::start(&second);
    let mut both = samples(&one, 2);
    let cold = samples(&[], 2);
    assert!(
        cold.iter().all(|i| !i.possible.is_empty())
            || cold.iter().all(|i| both
                .iter()
                .any(|known| known.same_icon(i) && known.path == i.path))
    );
    let shown = || {
        shell::tasks_in_worker()
            .into_iter()
            .find(|t| t.pid == a.pid() || t.pid == b.pid())
    };
    let mut times = Vec::new();
    for _ in 0..12 {
        both = samples(&both, 2);
        for (path, expected) in [(&second, b.pid()), (&first, a.pid())] {
            let start = Instant::now();
            while shown().is_some() {
                assert!(start.elapsed() < Duration::from_secs(2));
                sleep(Duration::from_millis(10));
            }
            let icon = both
                .iter()
                .find(|i| i.path.eq_ignore_ascii_case(path.to_str().unwrap()))
                .expect("each running copy should own a separate button");
            let start = Instant::now();
            tray::restore(icon.clone()).unwrap();
            loop {
                if let Some(task) = shown() {
                    assert_eq!(expected, task.pid, "wrong process restored");
                    assert!(!shell::in_front(&task));
                    times.push(start.elapsed().as_micros());
                    break;
                }
                assert!(start.elapsed() < Duration::from_secs(3));
                sleep(Duration::from_millis(8));
            }
        }
    }
    drop(a);
    let remaining = samples(&both, 1);
    assert!(
        remaining[0]
            .path
            .eq_ignore_ascii_case(second.to_str().unwrap())
    );
    drop(b);
    samples(&remaining, 0);
    drop(copy);
    crate::native::stress::stats("same_label_correct_pid", times);
}
