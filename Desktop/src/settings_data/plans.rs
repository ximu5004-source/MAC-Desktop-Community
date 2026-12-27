//! Enumerate the local plans and the actions Windows actually exposes. No
//! power operation is performed by editing an action for a hardware button.
use super::*;
use crate::system;
use windows::{
    Win32::{
        Foundation::{ERROR_NO_MORE_ITEMS, WIN32_ERROR},
        System::{Power::*, SystemServices::*},
    },
    core::GUID,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Button {
    Power,
    Sleep,
    Lid,
}
impl Button {
    fn key(self) -> GUID {
        match self {
            Self::Power => GUID_POWERBUTTON_ACTION,
            Self::Sleep => GUID_SLEEPBUTTON_ACTION,
            Self::Lid => GUID_LIDCLOSE_ACTION,
        }
    }
    fn label(self) -> &'static str {
        match self {
            Self::Power => "按下电源按钮",
            Self::Sleep => "按下睡眠按钮",
            Self::Lid => "合上盖子",
        }
    }
    fn available(self, caps: &SYSTEM_POWER_CAPABILITIES) -> bool {
        match self {
            Self::Power => caps.PowerButtonPresent,
            Self::Sleep => caps.SleepButtonPresent,
            Self::Lid => caps.LidPresent,
        }
    }
    fn allowed(self, n: u32, sleep: bool, hibernate: bool) -> bool {
        match n {
            0 | 3 => true,
            1 => sleep,
            2 => hibernate,
            4 => self != Self::Lid,
            _ => false,
        }
    }
    fn choices(self) -> Vec<(u32, String)> {
        let can_sleep = unsafe { IsPwrSuspendAllowed() };
        let can_hibernate = unsafe { IsPwrHibernateAllowed() };
        (0..=4)
            .filter(|&i| self.allowed(i, can_sleep, can_hibernate))
            .filter_map(|i| {
                let mut buf = [0u16; 512];
                let mut len = size_of_val(&buf) as u32;
                unsafe {
                    PowerReadPossibleFriendlyName(
                        None,
                        Some(&GUID_SYSTEM_BUTTON_SUBGROUP),
                        Some(&self.key()),
                        i,
                        Some(buf.as_mut_ptr().cast()),
                        &mut len,
                    )
                }
                .ok()
                .ok()?;
                let title = wide(&buf);
                (!title.trim().is_empty()).then_some((i, title))
            })
            .collect()
    }
}
#[derive(Clone, Copy)]
struct Binding {
    scheme: GUID,
    button: Button,
    battery: bool,
}
#[derive(Clone)]
pub struct Change {
    binding: Binding,
    from: u32,
    to: u32,
    label: String,
}
impl Binding {
    fn value(self) -> R<u32> {
        let mut n = 0;
        let key = self.button.key();
        let (s, g, k) = (
            Some(&self.scheme as *const GUID),
            Some(&GUID_SYSTEM_BUTTON_SUBGROUP as *const GUID),
            Some(&key as *const GUID),
        );
        unsafe {
            if self.battery {
                WIN32_ERROR(PowerReadDCValueIndex(None, s, g, k, &mut n))
            } else {
                PowerReadACValueIndex(None, s, g, k, &mut n)
            }
        }
        .ok()
        .map_err(err)?;
        Ok(n)
    }
    fn supported(self) -> R<()> {
        let caps = capabilities()?;
        if !self.button.available(&caps) || (self.battery && !caps.SystemBatteriesPresent) {
            return Err("当前设备没有此按钮或供电方式".into());
        }
        let access = if self.battery {
            ACCESS_DC_POWER_SETTING_INDEX
        } else {
            ACCESS_AC_POWER_SETTING_INDEX
        };
        unsafe { PowerSettingAccessCheck(access, Some(&self.button.key())) }
            .ok()
            .map_err(err)
    }
    fn write(self, n: u32) -> R<()> {
        let key = self.button.key();
        unsafe {
            if self.battery {
                WIN32_ERROR(PowerWriteDCValueIndex(
                    None,
                    &self.scheme,
                    Some(&GUID_SYSTEM_BUTTON_SUBGROUP),
                    Some(&key),
                    n,
                ))
            } else {
                PowerWriteACValueIndex(
                    None,
                    &self.scheme,
                    Some(&GUID_SYSTEM_BUTTON_SUBGROUP),
                    Some(&key),
                    n,
                )
            }
        }
        .ok()
        .map_err(err)
    }
    fn label(self) -> String {
        let source = if self.battery {
            "使用电池"
        } else {
            "接通电源"
        };
        format!("{} · {source}", self.button.label())
    }
    fn entry(self) -> Entry {
        let Ok(from) = self.value() else {
            return line(self.label(), "无法读取当前电源策略");
        };
        let choices = self.button.choices();
        let current = choices
            .iter()
            .find(|opt| opt.0 == from)
            .map(|opt| opt.1.as_str())
            .unwrap_or("系统自定义");
        if self.supported().is_err() {
            return line(self.label(), format!("{current} · 由系统管理"));
        }
        choices
            .iter()
            .fold(line(self.label(), current), |item, (n, label)| {
                item.option(
                    label.clone(),
                    (*n != from).then(|| {
                        Op::ButtonAction(Change {
                            binding: self,
                            from,
                            to: *n,
                            label: label.clone(),
                        })
                    }),
                )
            })
    }
}
fn active() -> R<GUID> {
    system::active_scheme().map_err(err)
}
fn capabilities() -> R<SYSTEM_POWER_CAPABILITIES> {
    let mut caps = SYSTEM_POWER_CAPABILITIES::default();
    unsafe { GetPwrCapabilities(&mut caps) }
        .then_some(caps)
        .ok_or_else(|| "无法读取电源按钮状态".into())
}
fn name(id: GUID) -> String {
    let mut buf = [0u16; 512];
    let mut len = size_of_val(&buf) as u32;
    if unsafe {
        PowerReadFriendlyName(
            None,
            Some(&id),
            None,
            None,
            Some(buf.as_mut_ptr().cast()),
            &mut len,
        )
    }
    .ok()
    .is_ok()
    {
        let result = wide(&buf);
        if !result.trim().is_empty() {
            return result;
        }
    }
    format!("{id:?}")
}
fn plans() -> R<Vec<GUID>> {
    let mut plans = Vec::new();
    for index in 0..256 {
        let mut id = GUID::zeroed();
        let mut len = size_of::<GUID>() as u32;
        let status = unsafe {
            PowerEnumerate(
                None,
                None,
                None,
                ACCESS_SCHEME,
                index,
                Some((&raw mut id).cast()),
                &mut len,
            )
        };
        if status == ERROR_NO_MORE_ITEMS {
            break;
        }
        status.ok().map_err(err)?;
        if len == size_of::<GUID>() as u32 && id != GUID::zeroed() && !plans.contains(&id) {
            plans.push(id);
        }
    }
    Ok(plans)
}
fn select(id: GUID) -> R<()> {
    unsafe { PowerSetActiveScheme(None, Some(&id)) }
        .ok()
        .map_err(err)?;
    if active()? != id {
        return Err("系统切换了电源计划，请刷新".into());
    }
    Ok(())
}
pub(super) fn change_scheme(prev: GUID, new: GUID) -> R<()> {
    if !plans()?.contains(&new) || active()? != prev {
        return Err("电源计划已发生变化，请刷新后重试".into());
    }
    unsafe { PowerSettingAccessCheck(ACCESS_ACTIVE_SCHEME, Some(&new)) }
        .ok()
        .map_err(err)?;
    if !cfg!(test) {
        select(new)?;
    }
    Ok(())
}
impl Change {
    pub(super) fn note(&self) -> String {
        format!(
            "将“{}”设为“{}”。仅更新当前计划，下次操作时生效。",
            self.binding.label(),
            self.label
        )
    }
    pub(super) fn apply(&self) -> R<()> {
        let b = self.binding;
        b.supported()?;
        if !b
            .button
            .choices()
            .iter()
            .any(|(n, title)| *n == self.to && title == &self.label)
            || b.scheme != active()?
            || b.value()? != self.from
        {
            return Err("电源计划或可用操作已更改，请刷新".into());
        }
        if cfg!(test) {
            return Ok(());
        }
        b.write(self.to)?;
        let result = active().and_then(|now| {
            if now != b.scheme {
                return Err("电源计划已切换".into());
            }
            select(now)?;
            if b.value()? != self.to {
                return Err("系统未采用新操作".into());
            }
            Ok(())
        });
        if let Err(reason) = result {
            if b.value() == Ok(self.to) {
                b.write(self.from)
                    .map_err(|e| format!("{reason}，恢复原设置失败 · {e}"))?;
            }
            return Err(reason);
        }
        Ok(())
    }
}
fn battery(s: &mut Sheet) {
    let mut state = SYSTEM_BATTERY_STATE::default();
    if unsafe {
        CallNtPowerInformation(
            SystemBatteryState,
            None,
            0,
            Some((&raw mut state).cast()),
            size_of::<SYSTEM_BATTERY_STATE>() as _,
        )
    }
    .is_err()
        || !state.BatteryPresent
        || state.MaxCapacity == 0
        || state.MaxCapacity == u32::MAX
        || state.RemainingCapacity == u32::MAX
    {
        return;
    }
    let mut text = format!(
        "{} / {} · 设备报告值",
        state.RemainingCapacity, state.MaxCapacity
    );
    if state.Discharging && (1..u32::MAX).contains(&state.EstimatedTime) {
        let min = state.EstimatedTime / 60;
        text.push_str(&format!(" · 约 {} 小时 {} 分钟", min / 60, min % 60));
    }
    s.head(line("电池剩余容量", text).marked(Indicator::Fraction(
        (state.RemainingCapacity as f32 / state.MaxCapacity as f32).min(1.),
    )));
}
pub(super) fn read(s: &mut Sheet) -> R<()> {
    let scheme = active()?;
    let choices = plans()?;
    let mut current = line("当前电源计划", name(scheme));
    let can_switch = choices.len() > 1;
    if can_switch {
        for option in choices {
            let title = name(option);
            current = current.option(
                title.clone(),
                (option != scheme).then_some(Op::Plan(scheme, option, title)),
            );
        }
    }
    s.head(current);
    battery(s);
    s.head(line("显示器、睡眠和休眠", "调整空闲时间").button("设置", Op::Page(Page::Power)));
    match capabilities() {
        Ok(caps) => {
            for button in [Button::Power, Button::Sleep, Button::Lid] {
                if button.available(&caps) {
                    s.add(
                        Binding {
                            scheme,
                            button,
                            battery: false,
                        }
                        .entry(),
                    );
                    if caps.SystemBatteriesPresent {
                        s.add(
                            Binding {
                                scheme,
                                button,
                                battery: true,
                            }
                            .entry(),
                        );
                    }
                }
            }
            s.empty = "没有可配置的电源按钮或笔记本盖子";
        }
        Err(e) => s.add(line("无法获取按钮信息", e)),
    }
    s.note = if can_switch {
        "更换计划会同时使用该计划的屏幕和睡眠时间。"
    } else {
        "系统当前只提供一个电源计划。"
    }
    .into();
    s.system(Pane::Plans, "创建、自定义和删除电源计划");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn button_choices_follow_available_states_and_hardware() {
        let caps = SYSTEM_POWER_CAPABILITIES {
            PowerButtonPresent: true,
            ..Default::default()
        };
        assert!(Button::Power.available(&caps));
        assert!(!Button::Lid.available(&caps));
        assert!(!Button::Sleep.available(&caps));
        for b in [Button::Lid, Button::Sleep, Button::Power] {
            for sleep in [true, false] {
                for hib in [true, false] {
                    assert_eq!(b.allowed(1, sleep, hib), sleep);
                    assert_eq!(b.allowed(2, sleep, hib), hib);
                    assert_eq!(b.allowed(4, sleep, hib), b != Button::Lid);
                    assert!(!b.allowed(u32::MAX, sleep, hib));
                }
            }
        }
    }
}
