//! Opt-in playback for local media. Resolve the optional Windows media
//! component lazily so editions without it can still run the file browser.
use anyhow::{Context, Result, ensure};
use std::{ffi::c_void, mem::MaybeUninit, path::Path, sync::OnceLock};
use windows::{
    Win32::{
        Foundation::HWND,
        Media::MediaFoundation::*,
        System::{
            Com::StructuredStorage::{PROPVARIANT, PropVariantToInt64},
            LibraryLoader::*,
        },
        UI::WindowsAndMessaging::*,
    },
    core::{BOOL, HRESULT, Interface, PCWSTR, s, w},
};
type Create = unsafe extern "system" fn(
    PCWSTR,
    BOOL,
    MFP_CREATION_OPTIONS,
    *mut c_void,
    HWND,
    *mut *mut c_void,
) -> HRESULT;
fn entry() -> Result<Create> {
    static API: OnceLock<Option<Create>> = OnceLock::new();
    // Keep the module in the process while the Media Foundation worker and
    // UI thread can hold interface references.
    API.get_or_init(|| unsafe {
        let lib = LoadLibraryExW(w!("mfplay.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32).ok()?;
        let ptr = GetProcAddress(lib, s!("MFPCreateMediaPlayer"))?;
        Some(std::mem::transmute::<
            unsafe extern "system" fn() -> isize,
            Create,
        >(ptr))
    })
    .context("此版本 Windows 未安装媒体功能")
}
struct Child(HWND);
impl Drop for Child {
    fn drop(&mut self) {
        unsafe {
            let _ = DestroyWindow(self.0);
        }
    }
}
pub struct Player {
    engine: IMFPMediaPlayer,
    child: Option<Child>,
    last: Option<(i32, i32, i32, i32)>,
}
impl Drop for Player {
    fn drop(&mut self) {
        unsafe {
            let _ = self.engine.Shutdown();
        }
    }
}
impl Player {
    pub fn start(parent: HWND, file: &Path, video: bool) -> Result<Self> {
        let local = super::Item::from_path(file)?;
        ensure!(
            file.is_absolute()
                && super::preview::local(&local)
                && matches!(local.kind, super::Kind::Video | super::Kind::Audio),
            "只能在本机预览本地媒体文件"
        );
        let create = entry()?;
        let name = desktop_kit::shell::parsing_name(file);
        let child = if video {
            Some(Child(unsafe {
                CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("STATIC"),
                    None,
                    WS_CHILD | WS_CLIPSIBLINGS,
                    0,
                    0,
                    1,
                    1,
                    Some(parent),
                    None,
                    None,
                    None,
                )?
            }))
        } else {
            None
        };
        let mut ptr = MaybeUninit::<*mut c_void>::zeroed();
        let engine = unsafe {
            create(
                PCWSTR(name.as_ptr()),
                BOOL(1),
                MFP_OPTION_NONE,
                std::ptr::null_mut(),
                child.as_ref().map(|c| c.0).unwrap_or_default(),
                ptr.as_mut_ptr(),
            )
            .ok()?;
            let raw = ptr.assume_init();
            ensure!(!raw.is_null(), "无法启动本地播放器");
            IMFPMediaPlayer::from_raw(raw)
        };
        Ok(Self {
            engine,
            child,
            last: None,
        })
    }
    pub fn place(&mut self, rect: Option<(i32, i32, i32, i32)>) {
        if self.last == rect {
            return;
        }
        self.last = rect;
        if let Some(child) = &self.child {
            unsafe {
                if let Some((x, y, w, h)) = rect {
                    let _ = SetWindowPos(
                        child.0,
                        Some(HWND_TOP),
                        x,
                        y,
                        w.max(1),
                        h.max(1),
                        SWP_NOACTIVATE | SWP_SHOWWINDOW,
                    );
                    let _ = self.engine.UpdateVideo();
                } else {
                    let _ = ShowWindow(child.0, SW_HIDE);
                }
            }
        }
    }
    pub fn playing(&self) -> bool {
        unsafe { self.engine.GetState().ok() == Some(MFP_MEDIAPLAYER_STATE_PLAYING) }
    }
    pub fn toggle(&self) -> Result<()> {
        unsafe {
            if self.playing() {
                self.engine.Pause()?
            } else {
                self.engine.Play()?
            }
        }
        Ok(())
    }
    pub fn muted(&self) -> bool {
        unsafe { self.engine.GetMute().unwrap_or_default().as_bool() }
    }
    pub fn mute(&self) -> Result<()> {
        unsafe { self.engine.SetMute(!self.muted())? }
        Ok(())
    }
    pub fn time(&self) -> (f64, f64) {
        let sec = |v: windows::core::Result<PROPVARIANT>| {
            v.ok()
                .and_then(|unit| unsafe { PropVariantToInt64(&unit).ok() })
                .unwrap_or(0)
                .max(0) as f64
                / 1e7
        };
        unsafe {
            (
                sec(self.engine.GetPosition(&MFP_POSITIONTYPE_100NS)),
                sec(self.engine.GetDuration(&MFP_POSITIONTYPE_100NS)),
            )
        }
    }
    pub fn seek(&self, fraction: f64) -> Result<()> {
        let ticks = (fraction.clamp(0., 1.) * self.time().1 * 1e7) as i64;
        unsafe {
            self.engine
                .SetPosition(&MFP_POSITIONTYPE_100NS, &PROPVARIANT::from(ticks))?
        }
        Ok(())
    }
}
