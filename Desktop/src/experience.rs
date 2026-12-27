//! Local presentation preferences. Missing fields use the old layout's
//! defaults. They never change the OS clock, notification policy or shortcuts.
use serde::{Deserialize, Serialize};
use windows::Win32::{Foundation::SYSTEMTIME, System::SystemInformation::GetLocalTime};

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct Experience {
    pub no_date: bool,
    pub no_weekday: bool,
    pub seconds: bool,
    pub twelve_hour: bool,
    pub no_active_title: bool,
    pub no_keyboard: bool,
    pub no_bluetooth: bool,
    pub no_network: bool,
    pub no_audio: bool,
    pub no_bell: bool,
    pub no_bounce: bool,
    pub no_running_dot: bool,
    pub no_wechat: bool,
    pub no_wecom: bool,
    pub no_feishu: bool,
    pub no_preview: bool,
    pub reduce_motion: bool,
    pub reduce_transparency: bool,
    pub hide_desktop_items: bool,
    pub hide_widgets: bool,
    pub widget_style: crate::widgets::Style,
}

impl Experience {
    pub fn clock(&self) -> String {
        self.format(unsafe { GetLocalTime() })
    }

    fn format(&self, t: SYSTEMTIME) -> String {
        use std::fmt::Write;
        let mut value = String::with_capacity(42);
        if !self.no_date {
            let _ = write!(value, "{}月{}日", t.wMonth, t.wDay);
        }
        if !self.no_weekday {
            value.push('周');
            value.push(['日', '一', '二', '三', '四', '五', '六'][usize::from(t.wDayOfWeek % 7)]);
        }
        if !value.is_empty() {
            value.push_str("  ");
        }
        if self.twelve_hour {
            let _ = write!(
                value,
                "{}{}:{:02}",
                if t.wHour < 12 { "上午" } else { "下午" },
                (t.wHour + 11) % 12 + 1,
                t.wMinute
            );
        } else {
            let _ = write!(value, "{:02}:{:02}", t.wHour, t.wMinute);
        }
        if self.seconds {
            let _ = write!(value, ":{:02}", t.wSecond);
        }
        value
    }

    pub fn island_clients(&self, [wechat, wecom, feishu]: [bool; 3]) -> [bool; 3] {
        [
            wechat && !self.no_wechat,
            wecom && !self.no_wecom,
            feishu && !self.no_feishu,
        ]
    }

    pub fn apply(&self) {
        desktop_kit::theme::set_reduce_motion(self.reduce_motion);
        crate::glass::local_solid(self.reduce_transparency);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn time(h: u16) -> SYSTEMTIME {
        SYSTEMTIME {
            wMonth: 12,
            wDay: 27,
            wDayOfWeek: 0,
            wHour: h,
            wMinute: 5,
            wSecond: 7,
            ..Default::default()
        }
    }
    #[test]
    fn default_profile_keeps_original_clock_and_messages() {
        let layout: crate::layout::Layout = serde_json::from_str("{}").unwrap();
        let x = layout.experience;
        assert_eq!(x.format(time(0)), "12月27日周日  00:05");
        assert_eq!(x.island_clients([true; 3]), [true; 3]);
        assert!(!x.hide_desktop_items);
    }
    #[test]
    fn clock_options_support_noon_midnight_and_compact_width() {
        let mut x = Experience {
            twelve_hour: true,
            seconds: true,
            no_date: true,
            ..Default::default()
        };
        assert_eq!(x.format(time(0)), "周日  上午12:05:07");
        assert_eq!(x.format(time(12)), "周日  下午12:05:07");
        x.no_weekday = true;
        assert_eq!(x.format(time(21)), "下午9:05:07");
        x.twelve_hour = false;
        assert_eq!(x.format(time(3)), "03:05:07");
    }
    #[test]
    fn per_client_opt_out_does_not_drop_other_notifications() {
        for mask in 0..8 {
            let x = Experience {
                no_wechat: mask & 1 != 0,
                no_wecom: mask & 2 != 0,
                no_feishu: mask & 4 != 0,
                ..Default::default()
            };
            let restored: Experience =
                serde_json::from_str(&serde_json::to_string(&x).unwrap()).unwrap();
            assert_eq!(x, restored);
            for event in 0..8 {
                let flags = |b: i32| std::array::from_fn(|n| b & (1 << n) != 0);
                assert_eq!(x.island_clients(flags(event)), flags(event & !mask));
            }
        }
    }
}
