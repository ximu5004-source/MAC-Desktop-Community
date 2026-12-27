mod placement;
pub use placement::projection::Projection;
mod screens;
pub use placement::{Align, Arrangement, Side};
pub use screens::*;
use std::time::{Duration, Instant};
use windows::{
    Win32::{Devices::Display::*, Foundation::LUID, Graphics::Gdi::*},
    core::PCWSTR,
};
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub adapter: LUID,
    pub id: u32,
    pub device: [u16; 32],
}
pub fn sources() -> Result<Vec<(Source, String)>, String> {
    Ok(paths()?.into_iter().map(|(s, name, _)| (s, name)).collect())
}
fn paths() -> Result<Vec<(Source, String, String)>, String> {
    unsafe {
        let (mut count, mut size) = (0, 0);
        GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut count, &mut size)
            .ok()
            .map_err(|e| e.to_string())?;
        let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); count as usize];
        let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); size as usize];
        QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut count,
            paths.as_mut_ptr(),
            &mut size,
            modes.as_mut_ptr(),
            None,
        )
        .ok()
        .map_err(|e| e.to_string())?;
        let mut result = vec![];
        for path in paths.into_iter().take(count as usize) {
            let src = path.sourceInfo;
            let mut adapter = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            adapter.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of_val(&adapter) as _,
                adapterId: src.adapterId,
                id: src.id,
            };
            if DisplayConfigGetDeviceInfo(&mut adapter.header) != 0 {
                continue;
            }
            let t = path.targetInfo;
            let mut target = DISPLAYCONFIG_TARGET_DEVICE_NAME::default();
            target.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
                size: size_of_val(&target) as _,
                adapterId: t.adapterId,
                id: t.id,
            };
            let mut label = String::new();
            if DisplayConfigGetDeviceInfo(&mut target.header) == 0 {
                label = String::from_utf16_lossy(&target.monitorFriendlyDeviceName)
                    .trim_end_matches(char::from(0))
                    .to_string();
            }
            if label.is_empty() {
                label = format!("显示器 {}", result.len() + 1);
            }
            result.push((
                Source {
                    adapter: src.adapterId,
                    id: src.id,
                    device: adapter.viewGdiDeviceName,
                },
                label,
                String::from_utf16_lossy(&target.monitorDevicePath)
                    .trim_end_matches('\0')
                    .to_owned(),
            ));
        }
        Ok(result)
    }
}
fn primary() -> [u16; 32] {
    for i in 0..64 {
        let mut d = DISPLAY_DEVICEW {
            cb: size_of::<DISPLAY_DEVICEW>() as _,
            ..Default::default()
        };
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), i, &mut d, 0) }.as_bool() {
            break;
        }
        if d.StateFlags.contains(DISPLAY_DEVICE_PRIMARY_DEVICE) {
            return d.DeviceName;
        }
    }
    [0; 32]
}
fn monitor_ptr(name: &[u16; 32]) -> PCWSTR {
    if name[0] == 0 {
        PCWSTR::null()
    } else {
        PCWSTR(name.as_ptr())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Mode {
    pub width: u32,
    pub height: u32,
    pub hz: u32,
    pub orientation: u32,
    pub device: [u16; 32],
}
impl Mode {
    pub fn label(self) -> String {
        format!("{} × {}   ·   {} Hz", self.width, self.height, self.hz)
    }
    pub fn rotated(mut self, orientation: u32) -> Self {
        if self.orientation % 2 != orientation % 2 {
            std::mem::swap(&mut self.width, &mut self.height);
        }
        self.orientation = orientation;
        self
    }
    pub fn active(device: [u16; 32]) -> Option<Self> {
        Self::read(device, ENUM_CURRENT_SETTINGS)
    }
    fn read(device: [u16; 32], index: ENUM_DISPLAY_SETTINGS_MODE) -> Option<Self> {
        let mut spec = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as _,
            ..Default::default()
        };
        if !unsafe { EnumDisplaySettingsW(monitor_ptr(&device), index, &mut spec) }.as_bool() {
            return None;
        }
        Some(Self {
            width: spec.dmPelsWidth,
            height: spec.dmPelsHeight,
            hz: spec.dmDisplayFrequency,
            orientation: unsafe { spec.Anonymous1.Anonymous2.dmDisplayOrientation.0 },
            device,
        })
    }
    pub fn current() -> Option<Self> {
        Self::active(primary())
    }
    #[cfg(test)]
    pub fn modes() -> Vec<Self> {
        Self::current().map(Self::options).unwrap_or_default()
    }
    pub fn options(self) -> Vec<Self> {
        let mut out: Vec<_> = (0..8192)
            .map_while(|idx| {
                Self::read(self.device, ENUM_DISPLAY_SETTINGS_MODE(idx))
                    .map(|m| m.rotated(self.orientation))
            })
            .filter(|m| m.width.max(m.height) >= 800 && m.width.min(m.height) >= 600 && m.hz > 1)
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }
    fn apply(self, flags: CDS_TYPE) -> Result<(), String> {
        let mut spec = DEVMODEW {
            dmSize: size_of::<DEVMODEW>() as _,
            dmFields: DM_PELSWIDTH | DM_PELSHEIGHT | DM_DISPLAYFREQUENCY | DM_DISPLAYORIENTATION,
            dmPelsWidth: self.width,
            dmPelsHeight: self.height,
            dmDisplayFrequency: self.hz,
            ..Default::default()
        };
        spec.Anonymous1.Anonymous2.dmDisplayOrientation =
            DEVMODE_DISPLAY_ORIENTATION(self.orientation);
        let result = unsafe {
            ChangeDisplaySettingsExW(monitor_ptr(&self.device), Some(&spec), None, flags, None)
        };
        if result == DISP_CHANGE_SUCCESSFUL {
            Ok(())
        } else {
            Err(format!("显示器无法使用所选模式（{}）", result.0))
        }
    }
}
enum TrialChange {
    Mode { old: Mode, proposed: Mode },
    Layout(Box<placement::Preview>),
    Projection(Box<placement::projection::Projected>),
}

pub struct Trial {
    change: TrialChange,
    expires: Instant,
    finished: bool,
}
impl Trial {
    pub fn start(proposed: Mode) -> Result<Self, String> {
        let old = Mode::active(proposed.device).ok_or("无法读取当前显示设置")?;
        if proposed.orientation > 3 || !proposed.options().contains(&proposed) {
            return Err("显示器已更改，请刷新设置。".into());
        }
        proposed.apply(CDS_TEST)?;
        proposed.apply(CDS_TYPE(0))?;
        Ok(Self::new(TrialChange::Mode { old, proposed }))
    }
    pub fn arrange(plan: Arrangement) -> Result<Self, String> {
        let preview = placement::Preview::begin(plan)?;
        Ok(Self::new(TrialChange::Layout(Box::new(preview))))
    }
    pub fn project(from: Projection, to: Projection) -> Result<Self, String> {
        let preview = placement::projection::Projected::start(from, to)?;
        Ok(Self::new(TrialChange::Projection(Box::new(preview))))
    }
    fn new(change: TrialChange) -> Self {
        Self {
            change,
            expires: Instant::now() + Duration::from_secs(15),
            finished: false,
        }
    }
    pub fn label(&self) -> String {
        match &self.change {
            TrialChange::Mode { proposed, .. } => proposed.label(),
            TrialChange::Projection(preview) => preview.label(),
            TrialChange::Layout(_) => "显示器的排列与主屏位置已临时更改".into(),
        }
    }
    fn apply(&self, keep: bool) -> Result<(), String> {
        match &self.change {
            TrialChange::Mode { old, proposed } => {
                if keep {
                    proposed.apply(CDS_UPDATEREGISTRY)
                } else {
                    old.apply(CDS_TYPE(0))
                }
            }
            TrialChange::Layout(preview) => preview.end(keep),
            TrialChange::Projection(preview) => preview.finish(keep),
        }
    }
    pub fn remaining(&self) -> u64 {
        self.expires
            .saturating_duration_since(Instant::now())
            .as_secs_f64()
            .ceil() as u64
    }
    pub fn finish(&mut self, keep: bool) -> Result<(), String> {
        self.apply(keep && Instant::now() < self.expires)?;
        self.finished = true;
        Ok(())
    }
}
impl Drop for Trial {
    fn drop(&mut self) {
        if !self.finished {
            let _ = self.apply(false);
        }
    }
}
#[test]
fn driver_validates_current_mode_without_applying_changes() {
    if let Some(mode) = Mode::current()
        && mode.hz > 1
    {
        assert!(Mode::modes().windows(2).all(|v| v[0] < v[1]));
        mode.apply(CDS_TEST).unwrap();
    }
}
#[test]
fn rotation_swaps_axes_only_when_orientation_changes() {
    let mode = Mode {
        width: 1920,
        height: 1080,
        hz: 60,
        orientation: 0,
        device: [0; 32],
    };
    let portrait = mode.rotated(1);
    assert_eq!((portrait.width, portrait.height), (1080, 1920));
    assert_eq!(portrait.rotated(3).width, 1080);
    assert_eq!(portrait.rotated(0), mode);
}
