//! Document thumbnails can wait on a shell extension or network storage.
//! Keep them out of the application and tray artwork queue.
use super::{Picture, icon_target, load_icon};
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    sync::{
        Arc,
        mpsc::{self, Receiver, Sender},
    },
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};

pub(crate) type ResultQueue = Receiver<(String, Option<Picture>, Option<String>)>;

pub(crate) struct Queue {
    apps: Sender<String>,
    documents: Sender<String>,
}

impl Queue {
    pub(crate) fn start(paths: HashMap<String, String>) -> (Self, ResultQueue) {
        let sources = Arc::new(paths);
        let (done, images) = mpsc::channel();
        let start = |name: &'static str, workers: usize| {
            let (tx, rx) = mpsc::channel::<String>();
            let waiting = Arc::new(Mutex::new(rx));
            for i in 0..workers {
                let waiting = waiting.clone();
                let paths = sources.clone();
                let done = done.clone();
                let result = std::thread::Builder::new()
                    .name(format!("{name}-{i}"))
                    .spawn(move || {
                        let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                        if name == "app-icons" && i == 0 {
                            // Rasterize the shared vectors before the first Dock paint.
                            let _ = super::SystemIcon::Finder.image();
                            let _ = super::SystemIcon::Settings.image();
                        }
                        loop {
                            let request = waiting.lock().recv();
                            let Ok(path) = request else { break };
                            let (target, icon) = if let Some(data) =
                                path.strip_prefix(crate::tray::snapshot::PREFIX)
                            {
                                (None, crate::tray::snapshot::shared(data))
                            } else {
                                let target = icon_target(&path);
                                let icon =
                                    load_icon(&path, target.as_deref(), &paths).or_else(|| {
                                        let file = path.strip_prefix("plain:")?;
                                        crate::tray::snapshot::load(&[file])
                                    });
                                (target, icon)
                            };
                            if done.send((path, icon, target)).is_err() {
                                break;
                            }
                        }
                        if com {
                            unsafe { CoUninitialize() }
                        }
                    });
                if let Err(e) = result {
                    crate::diagnostics::io_error("art.worker", &e);
                }
            }
            tx
        };
        let count = std::thread::available_parallelism().map_or(1, |n| (n.get() / 3).clamp(1, 3));
        let queue = Self {
            apps: start("app-icons", count),
            documents: start("document-icons", 1),
        };
        (queue, images)
    }

    pub(crate) fn send(&self, path: String) -> Result<(), mpsc::SendError<String>> {
        let (first, fallback) = if path.starts_with(crate::tray::snapshot::PREFIX)
            || desktop_kit::application::is_app(path.strip_prefix("plain:").unwrap_or(&path))
        {
            (&self.apps, &self.documents)
        } else {
            (&self.documents, &self.apps)
        };
        first.send(path).or_else(|err| fallback.send(err.0))
    }

    #[cfg(test)]
    pub(super) fn recording() -> (Self, Receiver<String>) {
        let (apps, rx) = mpsc::channel();
        (
            Self {
                documents: apps.clone(),
                apps,
            },
            rx,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Queue, mpsc};
    #[test]
    fn document_backlog_cannot_hold_up_tray_or_launchpad_images() {
        let (apps, icons) = mpsc::channel();
        let (documents, files) = mpsc::channel();
        let q = Queue { apps, documents };
        for i in 0..10_000 {
            q.send(format!("{i}.pdf")).unwrap();
        }
        for path in [r"shell:AppsFolder\Example", r"plain:C:\App.exe", "test.lnk"] {
            q.send(path.into()).unwrap();
            assert_eq!(icons.try_recv().unwrap(), path);
        }
        assert_eq!(files.try_iter().count(), 10_000);
        drop(files);
        q.send("preview.jpg".into()).unwrap();
        assert_eq!(icons.try_recv().unwrap(), "preview.jpg");
    }
}
