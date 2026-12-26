//! Publish a synthetic SMTC session for manual UI testing without playing audio.
//!
//! Usage: `music_session.exe <control-file> [thumbnail-image]`
//! Write `play`, `pause`, `next`, or `stop` to the control file while the
//! example is running. The optional thumbnail path points to a local image.

use std::{
    fs,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use windows::{
    Foundation::TimeSpan,
    Media::{
        MediaPlaybackStatus, MediaPlaybackType, SystemMediaTransportControls,
        SystemMediaTransportControlsTimelineProperties,
    },
    Storage::{StorageFile, Streams::RandomAccessStreamReference},
    Win32::{
        System::{
            Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize},
            WinRT::ISystemMediaTransportControlsInterop,
        },
        UI::WindowsAndMessaging::{
            CreateWindowExW, DestroyWindow, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_POPUP,
        },
    },
    core::{HSTRING, Result, factory, w},
};

const MAX_RUNTIME: Duration = Duration::from_secs(10 * 60);
const POLL_INTERVAL: Duration = Duration::from_millis(250);
const TRACK_LENGTH: Duration = Duration::from_secs(180);

fn main() {
    if let Err(error) = run() {
        eprintln!("music_session: {error}");
        std::process::exit(1);
    }
}

fn run() -> Result<()> {
    let mut args = std::env::args_os().skip(1);
    let Some(control_path) = args.next().map(PathBuf::from) else {
        eprintln!("Usage: music_session.exe <control-file> [thumbnail-image]");
        return Ok(());
    };
    let thumbnail_path = args.next().map(PathBuf::from);
    if args.next().is_some() {
        eprintln!("Usage: music_session.exe <control-file> [thumbnail-image]");
        return Ok(());
    }

    let _apartment = ComApartment::initialize()?;
    let window = create_private_window()?;
    let interop: ISystemMediaTransportControlsInterop =
        factory::<SystemMediaTransportControls, ISystemMediaTransportControlsInterop>()?;
    let controls = unsafe { interop.GetForWindow::<SystemMediaTransportControls>(window.0)? };
    let session = SessionGuard::new(controls, window);

    session.controls.SetIsEnabled(true)?;
    session.controls.SetIsPlayEnabled(true)?;
    session.controls.SetIsPauseEnabled(true)?;
    session.controls.SetIsNextEnabled(true)?;
    session.controls.SetIsStopEnabled(true)?;

    set_track(&session.controls, "Test Track", thumbnail_path.as_deref())?;
    session
        .controls
        .SetPlaybackStatus(MediaPlaybackStatus::Playing)?;

    println!(
        "Publishing synthetic SMTC session for up to 10 minutes. Control file: {}",
        control_path.display()
    );
    if let Some(path) = &thumbnail_path {
        println!("Thumbnail: {}", path.display());
    }
    println!("Commands: play, pause, next, stop");

    let started = Instant::now();
    let mut last_command = None;
    while started.elapsed() < MAX_RUNTIME {
        let command = read_command(&control_path);
        if command != last_command {
            last_command.clone_from(&command);
            match command.as_deref() {
                Some("play") => {
                    session
                        .controls
                        .SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
                    println!("Playback status: playing");
                }
                Some("pause") => {
                    session
                        .controls
                        .SetPlaybackStatus(MediaPlaybackStatus::Paused)?;
                    println!("Playback status: paused");
                }
                Some("next") => {
                    set_track(&session.controls, "Second Track", thumbnail_path.as_deref())?;
                    session
                        .controls
                        .SetPlaybackStatus(MediaPlaybackStatus::Playing)?;
                    println!("Track: Second Track");
                }
                Some("stop") => {
                    println!("Stopping synthetic SMTC session");
                    break;
                }
                Some(other) => eprintln!(
                    "Ignoring unsupported command {other:?}; use play, pause, next, or stop"
                ),
                None => {}
            }
        }
        thread::sleep(POLL_INTERVAL);
    }

    Ok(())
}

fn create_private_window() -> Result<WindowGuard> {
    let hwnd = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            w!("STATIC"),
            w!("SMTC UI test session"),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )?
    };
    Ok(WindowGuard(hwnd))
}

fn set_track(
    controls: &SystemMediaTransportControls,
    title: &str,
    thumbnail_path: Option<&Path>,
) -> Result<()> {
    let updater = controls.DisplayUpdater()?;
    updater.SetType(MediaPlaybackType::Music)?;

    let properties = updater.MusicProperties()?;
    properties.SetTitle(&HSTRING::from(title))?;
    properties.SetArtist(&HSTRING::from("Demo Artist"))?;

    if let Some(path) = thumbnail_path {
        let file_path = HSTRING::from(path.to_string_lossy().as_ref());
        let file = StorageFile::GetFileFromPathAsync(&file_path)?.join()?;
        let thumbnail = RandomAccessStreamReference::CreateFromFile(&file)?;
        updater.SetThumbnail(&thumbnail)?;
    }

    updater.Update()?;

    let timeline = SystemMediaTransportControlsTimelineProperties::new()?;
    timeline.SetStartTime(TimeSpan { Duration: 0 })?;
    timeline.SetEndTime(TimeSpan {
        Duration: TRACK_LENGTH.as_micros() as i64 * 10,
    })?;
    timeline.SetPosition(TimeSpan { Duration: 0 })?;
    controls.UpdateTimelineProperties(&timeline)?;

    Ok(())
}

fn read_command(path: &Path) -> Option<String> {
    match fs::read_to_string(path) {
        Ok(contents) => {
            let command = contents.trim().to_ascii_lowercase();
            (!command.is_empty()).then_some(command)
        }
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => {
            eprintln!("Could not read control file {}: {error}", path.display());
            None
        }
    }
}

struct ComApartment;

impl ComApartment {
    fn initialize() -> Result<Self> {
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).ok()? };
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        unsafe { CoUninitialize() };
    }
}

struct WindowGuard(windows::Win32::Foundation::HWND);

impl Drop for WindowGuard {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

struct SessionGuard {
    controls: SystemMediaTransportControls,
    _window: WindowGuard,
}

impl SessionGuard {
    fn new(controls: SystemMediaTransportControls, window: WindowGuard) -> Self {
        Self {
            controls,
            _window: window,
        }
    }
}

impl Drop for SessionGuard {
    fn drop(&mut self) {
        let _ = self
            .controls
            .SetPlaybackStatus(MediaPlaybackStatus::Stopped);
        let _ = self.controls.SetIsEnabled(false);
        if let Ok(updater) = self.controls.DisplayUpdater() {
            let _ = updater.ClearAll();
            let _ = updater.Update();
        }
    }
}
