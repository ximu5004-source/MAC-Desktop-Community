//! Start the two long reads while Windows creates the renderer. Neither
//! worker owns GPUI objects or needs the interactive desktop.
use super::*;
use futures_channel::oneshot::{self, Receiver};

pub(crate) struct Startup {
    pub original: legacy::Original,
    pub layout: Layout,
    pub profile: profile::State,
    pub wallpaper: Receiver<Background>,
    pub apps: AppScan,
}

pub(crate) struct Background {
    pub image: Picture,
    pub custom: bool,
}

impl Background {
    fn read(path: Option<&str>) -> Self {
        if let Some(image) = path.and_then(art::read_wallpaper) {
            return Self {
                image,
                custom: true,
            };
        }
        if path.is_some() {
            diagnostics::info("wallpaper.fallback", "custom_unavailable");
        }
        Self {
            image: art::system_wallpaper(),
            custom: false,
        }
    }
}

pub(crate) struct Catalog {
    pub items: Vec<Entry>,
    pub names: HashMap<String, String>,
    pub games: Vec<String>,
    pub links: HashMap<String, String>,
}

pub(crate) struct AppScan {
    pub start: Instant,
    pub result: Receiver<Catalog>,
}

impl AppScan {
    pub fn start(layout: &Layout, executor: &gpui::BackgroundExecutor) -> Self {
        let start = Instant::now();
        let ids = launch::favorite_ids(layout);
        let (send, result) = oneshot::channel();
        executor
            .spawn(async move {
                let value = diagnostics::Timing::startup("applications", || {
                    let com = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
                    let sources = shell::applications();
                    let (items, links) = launch::installed(sources.entries);
                    let games = launch::store_games(&items);
                    let names =
                        launch::app_names(&items, sources.aliases, &ids, shell::special_name);
                    if com {
                        unsafe { CoUninitialize() }
                    }
                    Catalog {
                        items,
                        names,
                        games,
                        links,
                    }
                });
                let _ = send.send(value);
            })
            .detach();
        Self { start, result }
    }
}

fn read_on_worker<T: Send + 'static>(
    name: &'static str,
    read: impl FnOnce() -> T + Send + 'static,
) -> Receiver<T> {
    let (send, receive) = oneshot::channel();
    if let Err(error) = std::thread::Builder::new()
        .name(name.into())
        .spawn(move || {
            let _ = send.send(diagnostics::Timing::startup(name, read));
        })
    {
        diagnostics::io_error("startup.worker", &error);
    }
    receive
}

impl Startup {
    pub(crate) fn initialize() -> (gpui::Application, Self) {
        #[cfg(test)]
        std::thread::spawn(native::stress::assert_worker_desktop)
            .join()
            .unwrap();
        // WindowsPlatform calls OleInitialize on the UI thread. It must
        // own the process's first STA before the short-lived Shell worker
        // creates its apartment, or COM teardown can block on thread exit.
        let app = diagnostics::Timing::startup("platform", gpui_platform::application);
        let boot = Self::prepare(&app.background_executor());
        (app, boot)
    }

    fn prepare(executor: &gpui::BackgroundExecutor) -> Self {
        use diagnostics::Timing;
        let original = Timing::startup("legacy", legacy::read);
        let (mut layout, profile) = Timing::startup("profile", || load_layout(&original));
        layout.restore_folders(&original.folders);
        shell::configure_tools(&layout);
        let apps = AppScan::start(&layout, executor);
        let path = layout.wallpaper.clone();
        let wallpaper = read_on_worker("wallpaper", move || Background::read(path.as_deref()));
        Self {
            original,
            layout,
            profile,
            wallpaper,
            apps,
        }
    }
}
