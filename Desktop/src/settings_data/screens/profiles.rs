//! Manage an installed profile's association with one display for one user.
//! The system store, HDR calibration and other users are never edited here.
use super::*;
use windows::Win32::Foundation::{HLOCAL, LocalFree};

const USER: WCS_PROFILE_MANAGEMENT_SCOPE = WCS_PROFILE_MANAGEMENT_SCOPE_CURRENT_USER;

// ColorProfileGetDisplayList returns a single LocalAlloc buffer containing the
// table and the profile strings. GetDisplayDefault returns a single string.
struct LocalBuffer(HLOCAL);
impl Drop for LocalBuffer {
    fn drop(&mut self) {
        if !self.0.0.is_null() {
            unsafe {
                let _ = LocalFree(Some(self.0));
            }
        }
    }
}

fn base_name(name: PWSTR) -> Option<String> {
    if name.is_null() {
        return None;
    }
    let text = unsafe { name.to_string().ok()? };
    Path::new(&text).file_name()?.to_str().map(str::to_owned)
}
fn list(src: Source) -> R<Vec<String>> {
    let mut data = std::ptr::null_mut();
    let mut count = 0;
    unsafe { ColorProfileGetDisplayList(USER, src.adapter, src.id, &mut data, &mut count) }
        .map_err(err)?;
    let _allocation = LocalBuffer(HLOCAL(data.cast()));
    if count == 0 {
        return Ok(Vec::new());
    }
    if data.is_null() || count > 65536 {
        return Err("显示器返回了无法识别的色彩配置列表".into());
    }
    unsafe { std::slice::from_raw_parts(data, count as usize) }
        .iter()
        .copied()
        .map(|p| base_name(p).ok_or_else(|| "色彩配置名称不可用".into()))
        .collect()
}

fn personal_default(src: Source, kind: COLORPROFILESUBTYPE) -> Option<String> {
    let name =
        unsafe { ColorProfileGetDisplayDefault(USER, src.adapter, src.id, CPT_ICC, kind).ok()? };
    let _allocation = LocalBuffer(HLOCAL(name.0.cast()));
    base_name(name)
}

struct Profiles {
    active: Option<String>,
    personal: Option<String>,
    advanced: Option<String>,
    names: R<Vec<String>>,
}
impl Profiles {
    fn read(src: Source) -> Self {
        Self {
            active: current_profile(src),
            personal: personal_default(src, CPST_STANDARD_DISPLAY_COLOR_MODE),
            advanced: personal_default(src, CPST_EXTENDED_DISPLAY_COLOR_MODE),
            names: list(src),
        }
    }

    fn state(&self, name: &str) -> State {
        let same = |s: &String| s.eq_ignore_ascii_case(name);
        State {
            active: self.active.as_ref().is_some_and(same),
            personal: self.personal.as_ref().is_some_and(same),
            advanced: self.advanced.as_ref().is_some_and(same),
            linked: self.names.as_ref().ok().map(|v| v.iter().any(same)),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct State {
    active: bool,
    personal: bool,
    advanced: bool,
    linked: Option<bool>,
}
#[derive(Clone, Copy, PartialEq)]
enum Action {
    Link,
    Unlink,
    Default,
}
impl State {
    fn allows(self, action: Action) -> bool {
        if self.advanced {
            return false;
        }
        match action {
            Action::Default => !self.personal && !self.active,
            Action::Link => self.linked == Some(false) && !self.personal,
            Action::Unlink => self.linked == Some(true) && !self.active && !self.personal,
        }
    }
}

#[derive(Clone)]
pub struct Change {
    src: Source,
    name: String,
    action: Action,
    expected: State,
}
impl Change {
    pub fn confirmation(&self) -> (String, String, &'static str) {
        let name = &self.name;
        match self.action {
            Action::Link => (
                "添加色彩配置".into(),
                format!("将 {name} 关联到所选显示器，保留当前默认配置。"),
                "添加关联",
            ),
            Action::Unlink => (
                "移除此显示器的关联？".into(),
                format!(
                    "仅移除你在这块显示器上的 {name} 关联。文件、其他显示器和其他用户的设置都会保留。"
                ),
                "移除关联",
            ),
            Action::Default => (
                "更改默认色彩配置".into(),
                format!("将 {name} 设为所选显示器的个人标准色彩配置。"),
                "设为默认",
            ),
        }
    }
    pub fn apply(&self) -> R<String> {
        let src = self.src;
        check(src)?;
        let file = Path::new(&self.name);
        if file.file_name() != Some(file.as_os_str()) || !monitor_profile(&color_dir()?.join(file))
        {
            return Err("色彩配置文件已更改，请刷新".into());
        }
        let before = Profiles::read(src).state(&self.name);
        if before != self.expected || !before.allows(self.action) {
            return Err("显示器色彩配置已变化，请刷新".into());
        }
        let p = HSTRING::from(self.name.as_str());
        unsafe {
            match self.action {
                Action::Link => {
                    ColorProfileAddDisplayAssociation(USER, &p, src.adapter, src.id, false, false)
                }
                Action::Unlink => {
                    ColorProfileRemoveDisplayAssociation(USER, &p, src.adapter, src.id, false)
                }
                Action::Default => ColorProfileSetDisplayDefaultAssociation(
                    USER,
                    &p,
                    CPT_ICC,
                    CPST_STANDARD_DISPLAY_COLOR_MODE,
                    src.adapter,
                    src.id,
                )
                .or_else(|e| {
                    if before.linked == Some(true) {
                        Err(e)
                    } else {
                        ColorProfileAddDisplayAssociation(
                            USER,
                            &p,
                            src.adapter,
                            src.id,
                            true,
                            false,
                        )
                    }
                }),
            }
        }
        .map_err(err)?;
        let after = Profiles::read(src).state(&self.name);
        match self.action {
            Action::Link if after.linked == Some(true) => Ok("已添加关联".into()),
            Action::Unlink if after.linked == Some(false) => Ok("已移除关联，原文件保留".into()),
            Action::Default if after.active => Ok("已更改当前色彩配置".into()),
            Action::Default if after.personal => {
                Ok("已设为个人默认，当前输出仍由显示驱动管理".into())
            }
            _ => Err("系统未确认色彩配置变化，请刷新后核对".into()),
        }
    }
}

pub(super) fn read(src: Source, s: &mut Sheet) -> R<()> {
    let profiles = Profiles::read(src);
    s.head(line(
        "当前 ICC 配置",
        profiles.active.as_deref().unwrap_or("由显示驱动管理"),
    ));
    if let Some(name) = profiles.personal.as_deref()
        && profiles.active.as_deref() != Some(name)
    {
        s.head(line("个人默认配置", name));
    }
    s.note = if profiles.names.is_err() {
        "当前驱动未返回个人关联列表。可以查看已安装的 RGB 显示器配置，HDR 校准由 Windows 管理。"
    } else {
        "仅更改当前用户在所选显示器上的关联。要移除正在使用的配置，请先选择另一个默认配置。HDR 校准由 Windows 管理。"
    }.into();
    let mut installed = std::fs::read_dir(color_dir()?)
        .map_err(err)?
        .flatten()
        .filter(|entry| monitor_profile(&entry.path()))
        .filter_map(|e| e.file_name().into_string().ok())
        .map(|name| (profiles.state(&name), name))
        .collect::<Vec<_>>();
    installed.sort_by_cached_key(|(state, name)| {
        (
            !state.active,
            !state.personal,
            state.linked != Some(true),
            name.to_lowercase(),
        )
    });
    for (expected, name) in installed {
        let text = if expected.active {
            "正在使用"
        } else if expected.personal {
            "个人默认配置"
        } else if expected.advanced {
            "高级颜色默认配置"
        } else if expected.linked == Some(true) {
            "已关联到此显示器"
        } else {
            "已安装的 RGB 配置"
        };
        let mut row = line(&name, text);
        if expected.active {
            row = row.marked(Indicator::Active);
        }
        for (action, label) in [
            (Action::Link, "添加关联"),
            (Action::Default, "设为默认"),
            (Action::Unlink, "移除关联"),
        ] {
            if expected.allows(action) {
                row = row.button(
                    label,
                    Op::Profile(Box::new(Change {
                        src,
                        name: name.clone(),
                        action,
                        expected,
                    })),
                );
            }
        }
        s.add(row);
    }
    s.empty = "没有找到可用的显示器色彩配置";
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn explicit_personal_link_needed_for_removal_and_defaults_protected() {
        let linked = State {
            active: false,
            personal: false,
            advanced: false,
            linked: Some(true),
        };
        assert!(linked.allows(Action::Unlink));
        assert!(linked.allows(Action::Default));
        assert!(!linked.allows(Action::Link));
        for state in [
            State {
                active: true,
                ..linked
            },
            State {
                personal: true,
                ..linked
            },
            State {
                advanced: true,
                ..linked
            },
            State {
                linked: None,
                ..linked
            },
            State {
                linked: Some(false),
                ..linked
            },
        ] {
            assert!(!state.allows(Action::Unlink));
        }
        let other = State {
            advanced: true,
            ..linked
        };
        assert!(!other.allows(Action::Default));
        assert!(!other.allows(Action::Link));
        assert!(
            State {
                linked: Some(false),
                ..linked
            }
            .allows(Action::Link)
        );
    }

    #[test]
    #[ignore = "read-only checks against the connected displays"]
    fn connected_displays_list_personal_profiles() {
        let sources = display::sources().unwrap();
        assert!(!sources.is_empty());
        for (src, _) in sources {
            let profiles = Profiles::read(src);
            let count = profiles.names.as_ref().map(Vec::len);
            let mut sheet = Sheet::default();
            read(src, &mut sheet).unwrap();
            eprintln!(
                "ICC profiles={count:?} active={} installed={}",
                profiles.active.is_some(),
                sheet.rows.len()
            );
            assert!(
                sheet
                    .rows
                    .iter()
                    .all(|r| r.actions.iter().all(|(_, op)| op.form().is_some()))
            );
        }
    }
}
