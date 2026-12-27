//! Per-endpoint and per-session controls. A PID or display name is never
//! sufficient to address an audio session. Resolve it again on the COM worker.
use super::*;
use crate::system;
use std::ptr;
use windows::{
    Win32::{
        Foundation::S_OK,
        Media::Audio::{Endpoints::IAudioEndpointVolume, *},
    },
    core::{Interface, PWSTR},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Target {
    device: String,
    instance: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Adjustment {
    Level { from: u32, to: u32 },
    Mute { from: bool },
}
enum Volume {
    Endpoint(IAudioEndpointVolume),
    Session(ISimpleAudioVolume),
}
impl Volume {
    fn level(&self) -> R<u32> {
        let value = unsafe {
            match self {
                Self::Endpoint(v) => v.GetMasterVolumeLevelScalar(),
                Self::Session(v) => v.GetMasterVolume(),
            }
        }
        .map_err(err)?;
        Ok((value * 100.).round().clamp(0., 100.) as u32)
    }
    fn muted(&self) -> R<bool> {
        unsafe {
            match self {
                Self::Endpoint(v) => v.GetMute(),
                Self::Session(v) => v.GetMute(),
            }
        }
        .map(|v| v.as_bool())
        .map_err(err)
    }
    fn row(&self, title: String, description: String, target: Target) -> R<Entry> {
        let muted = self.muted()?;
        let from = self.level()?;
        Ok(line(title, description)
            .button(
                "音量",
                Op::Audio(target.clone(), Adjustment::Level { from, to: from }),
            )
            .button(
                if muted { "取消静音" } else { "静音" },
                Op::Audio(target, Adjustment::Mute { from: muted }),
            ))
    }
    fn apply(&self, change: Adjustment) -> R<()> {
        let stale = "音量或静音状态已更改，请刷新后再试";
        match change {
            Adjustment::Level { from, to } => {
                if to > 100 || self.level()? != from {
                    return Err(stale.into());
                }
                if !cfg!(test) {
                    let v = to as f32 / 100.;
                    unsafe {
                        match self {
                            Self::Endpoint(ep) => ep.SetMasterVolumeLevelScalar(v, ptr::null()),
                            Self::Session(s) => s.SetMasterVolume(v, ptr::null()),
                        }
                    }
                    .map_err(err)?;
                    if self.level()?.abs_diff(to) > 1 {
                        return Err("设备未接受音量修改".into());
                    }
                }
            }
            Adjustment::Mute { from } => {
                if self.muted()? != from {
                    return Err(stale.into());
                }
                if !cfg!(test) {
                    unsafe {
                        match self {
                            Self::Endpoint(ep) => ep.SetMute(!from, ptr::null()),
                            Self::Session(s) => s.SetMute(!from, ptr::null()),
                        }
                    }
                    .map_err(err)?;
                    if self.muted()? == from {
                        return Err("设备未接受静音修改".into());
                    }
                }
            }
        }
        Ok(())
    }
}

// The returned strings belong to the caller, including on unsuccessful conversion.
fn owned(s: PWSTR) -> String {
    if s.is_null() {
        String::new()
    } else {
        system::take_string(s)
    }
}
fn endpoint(id: &str) -> R<IMMDevice> {
    let dev: IMMDeviceEnumerator =
        unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }.map_err(err)?;
    let device = unsafe { dev.GetDevice(&HSTRING::from(id)) }.map_err(err)?;
    if unsafe { device.GetState() }.map_err(err)? != DEVICE_STATE_ACTIVE {
        return Err("声音设备已断开".into());
    }
    Ok(device)
}
fn format(device: &IMMDevice) -> Option<String> {
    // Query only the shared format. Never start or capture an audio stream.
    let client: IAudioClient = unsafe { device.Activate(CLSCTX_ALL, None) }.ok()?;
    unsafe {
        let ptr = client.GetMixFormat().ok()?;
        let f = ptr.as_ref()?;
        let (channels, hz, bits) = (f.nChannels, f.nSamplesPerSec, f.wBitsPerSample);
        CoTaskMemFree(Some(ptr.cast()));
        Some(format!("{channels} 声道 · {hz} Hz · {bits} 位"))
    }
}
struct Session {
    id: String,
    active: bool,
    pid: u32,
    control: IAudioSessionControl2,
    volume: Volume,
}
impl Session {
    fn name(&self) -> String {
        if unsafe { self.control.IsSystemSoundsSession() } == S_OK {
            return "系统声音".into();
        }
        if let Ok(raw) = unsafe { self.control.GetDisplayName() } {
            let name = owned(raw);
            if !name.trim().is_empty() && !name.starts_with('@') {
                return name;
            }
        }
        if self.pid != 0 {
            let (exe, _) = shell::process_info(self.pid);
            if let Some(stem) = std::path::Path::new(&exe).file_stem() {
                return stem.to_string_lossy().into_owned();
            }
            return format!("进程 {}", self.pid);
        }
        "音频会话".into()
    }
}
fn sessions(device: &IMMDevice) -> R<Vec<Session>> {
    let mut result = vec![];
    unsafe {
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None).map_err(err)?;
        let all = manager.GetSessionEnumerator().map_err(err)?;
        for i in 0..all.GetCount().map_err(err)? {
            let Ok(item) = all.GetSession(i) else {
                continue;
            };
            let (Ok(control), Ok(level), Ok(state)) = (
                item.cast::<IAudioSessionControl2>(),
                item.cast::<ISimpleAudioVolume>(),
                item.GetState(),
            ) else {
                continue;
            };
            if state == AudioSessionStateExpired {
                continue;
            }
            let Ok(raw) = control.GetSessionInstanceIdentifier() else {
                continue;
            };
            let id = owned(raw);
            if !id.is_empty() {
                result.push(Session {
                    id,
                    active: state == AudioSessionStateActive,
                    pid: control.GetProcessId().unwrap_or_default(),
                    control,
                    volume: Volume::Session(level),
                });
            }
        }
    }
    Ok(result)
}
pub(super) fn apply(target: Target, change: Adjustment) -> R<()> {
    let device = endpoint(&target.device)?;
    let volume = if let Some(instance) = target.instance {
        sessions(&device)?
            .into_iter()
            .find(|s| s.id == instance)
            .ok_or("该声音会话已结束，请刷新")?
            .volume
    } else {
        Volume::Endpoint(unsafe { device.Activate(CLSCTX_ALL, None) }.map_err(err)?)
    };
    volume.apply(change)
}

pub(super) fn read(p: Pane, s: &mut Sheet) {
    let mixer = p == Pane::Mixer;
    let mut pending = vec![];
    let mut unavailable = 0;
    for input in [false, true] {
        if input && mixer {
            break;
        }
        let Ok(devices) = system::devices(input) else {
            unavailable += 1;
            continue;
        };
        for (name, id, current) in devices {
            let Ok(device) = endpoint(&id) else {
                unavailable += 1;
                continue;
            };
            if !mixer {
                let kind = match (input, current) {
                    (false, true) => "默认输出",
                    (true, true) => "默认输入",
                    (false, false) => "输出",
                    (true, false) => "输入",
                };
                let mut info = kind.to_owned();
                if let Some(fmt) = format(&device) {
                    info.push_str(&format!(" · {fmt}"));
                }
                let target = Target {
                    device: id,
                    instance: None,
                };
                let row = unsafe { device.Activate(CLSCTX_ALL, None) }
                    .map_err(err)
                    .and_then(|v| Volume::Endpoint(v).row(name.clone(), info.clone(), target));
                let row = row.unwrap_or_else(|_| line(name, format!("{info} · 不支持调整音量")));
                if input {
                    s.add(row);
                } else {
                    s.head(row);
                }
                continue;
            }
            let Ok(list) = sessions(&device) else {
                unavailable += 1;
                continue;
            };
            for session in list {
                let title = session.name();
                let desc = if session.active {
                    "播放中"
                } else {
                    "空闲"
                };
                let info = if session.pid > 0 {
                    format!("{desc} · {} · {name}", session.pid)
                } else {
                    format!("{desc} · {name}")
                };
                let target = Target {
                    device: id.clone(),
                    instance: Some(session.id),
                };
                if let Ok(row) = session.volume.row(title, info, target) {
                    pending.push((!session.active, row));
                }
            }
        }
    }
    pending.sort_by(|a, b| (&a.0, &a.1.name, &a.1.value).cmp(&(&b.0, &b.1.name, &b.1.value)));
    s.rows.extend(pending.into_iter().map(|(_, row)| row));
    s.note = if mixer {
        "各应用的音量相对于其输出设备独立调整。开始播放后点按刷新可显示新会话。"
    } else {
        "分别调整已连接的输出和输入设备。下方显示共享模式的混音格式。"
    }
    .into();
    if unavailable > 0 {
        s.note.push_str(" 部分设备没有返回信息。");
    }
    if s.top.is_empty() {
        s.empty = if mixer {
            "当前没有可调整的声音会话"
        } else {
            "未找到可用的声音设备"
        };
    }
    s.system(
        p,
        if mixer {
            "为单个应用选择输出设备"
        } else {
            "独占模式、音效和驱动选项"
        },
    );
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn volume_and_mute_have_separate_targets_per_endpoint_and_session() {
        let target = Target {
            device: "out1".into(),
            instance: Some("session".into()),
        };
        assert_ne!(
            target,
            Target {
                instance: None,
                ..target.clone()
            }
        );
        assert_ne!(
            target,
            Target {
                device: "out2".into(),
                ..target.clone()
            }
        );
        assert_ne!(
            target,
            Target {
                instance: Some("another".into()),
                ..target.clone()
            }
        );
        let another = Op::Audio(
            Target {
                instance: None,
                ..target.clone()
            },
            Adjustment::Level { from: 17, to: 17 },
        );
        let op = Op::Audio(target, Adjustment::Level { from: 36, to: 36 });
        assert_eq!(op.level(), Some(36));
        assert!(op.with_level(36).is_none());
        assert!(op.with_level(101).is_none());
        let changed = op.with_level(77).unwrap();
        assert_eq!(op.display_level(Some(&changed)), Some(77));
        assert_eq!(op.display_level(None), Some(36));
        assert_eq!(another.display_level(Some(&changed)), Some(17));
        assert!(matches!(
            changed,
            Op::Audio(_, Adjustment::Level { from: 36, to: 77 })
        ));
    }
}
