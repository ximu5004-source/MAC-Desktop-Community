//! Per-monitor hot corners. A latch belongs to one screen, so moving through
//! the seam of two monitors never transfers a pending action to the other.
use crate::{Panel, display::Screen};
use serde::{Deserialize, Serialize};
use std::time::{Duration, Instant};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Target {
    Launch,
    Search,
    Control,
    Notifications,
    Island,
    Settings,
    #[default]
    #[serde(other)]
    Off,
}
impl Target {
    pub const ALL: [Self; 7] = [
        Self::Off,
        Self::Launch,
        Self::Search,
        Self::Control,
        Self::Notifications,
        Self::Island,
        Self::Settings,
    ];
    pub fn name(self) -> &'static str {
        match self {
            Self::Off => "关闭",
            Self::Launch => "启动台",
            Self::Search => "搜索",
            Self::Control => "控制中心",
            Self::Notifications => "通知中心",
            Self::Island => "灵动岛",
            Self::Settings => "设置",
        }
    }
    pub fn panel(self) -> Option<Panel> {
        Some(match self {
            Self::Off => return None,
            Self::Launch => Panel::Launch,
            Self::Search => Panel::Search,
            Self::Control => Panel::Quick,
            Self::Notifications => Panel::Notices,
            Self::Island => Panel::Island,
            Self::Settings => Panel::Settings,
        })
    }
}
pub const KEYS: [(u8, &str); 3] = [(1, "Ctrl"), (2, "Alt"), (4, "Shift")];

#[derive(Clone, Copy, Default, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Binding {
    pub target: Target,
    pub keys: u8,
}
impl Binding {
    pub fn label(self) -> String {
        if self.target == Target::Off {
            return "关闭".into();
        }
        KEYS.iter()
            .filter(|(bit, _)| self.keys & bit != 0)
            .map(|(_, s)| *s)
            .chain([self.target.name()])
            .collect::<Vec<_>>()
            .join(" + ")
    }
}
pub fn disabled(corners: &[Binding; 4]) -> bool {
    corners.iter().all(|b| b.target == Target::Off)
}
pub fn which(s: Screen, x: i32, y: i32, slop: i32) -> Option<usize> {
    if !s.contains(x, y) {
        return None;
    }
    let px = (s.scale() * slop as f32).ceil().max(1.) as i32;
    let edge = |p, len| {
        if p < px {
            Some(0)
        } else if p >= len - px {
            Some(1)
        } else {
            None
        }
    };
    Some(edge(x - s.left, s.width)? + 2 * edge(y - s.top, s.height)?)
}

#[derive(Default)]
pub struct Dwell {
    pending: Option<(usize, Binding, Instant, Instant)>,
    // An occupied corner must be left before a second trigger. This includes
    // exiting a game, closing a popup or completing a drag at the corner.
    latched: Option<usize>,
}
impl Dwell {
    pub fn moved(&mut self, near: Option<usize>) {
        self.pending = None;
        if self.latched != near {
            self.latched = None;
        }
    }
    pub fn tick(
        &mut self,
        index: usize,
        binding: Binding,
        blocked: bool,
        keys: u8,
        now: Instant,
    ) -> Option<Target> {
        if blocked || self.latched == Some(index) {
            self.latched = Some(index);
            self.pending = None;
            return None;
        }
        self.latched = None;
        if binding.target == Target::Off || binding.keys != keys {
            self.pending = None;
            return None;
        }
        let enter = match self.pending {
            Some((i, b, start, last))
                if i == index
                    && b == binding
                    && now.saturating_duration_since(last) <= Duration::from_millis(225) =>
            {
                start
            }
            _ => now,
        };
        if now.saturating_duration_since(enter) < Duration::from_millis(350) {
            self.pending = Some((index, binding, enter, now));
            return None;
        }
        self.latched = Some(index);
        self.pending = None;
        Some(binding.target)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn each_corner_is_local_to_the_monitor_in_physical_pixels() {
        let s = Screen {
            handle: 7,
            device: [0; 32],
            primary: false,
            dpi: 144,
            left: -1920,
            top: -78,
            width: 1920,
            height: 1080,
        };
        for (x, y, expected) in [
            (-1920, -78, Some(0)),
            (-3, -76, Some(1)),
            (-1920, 1001, Some(2)),
            (-1, 1001, Some(3)),
            (-1, 1002, None),
            (0, 1001, None),
            (-1000, -78, None),
            (-4, -75, None),
            (-1916, 990, None),
        ] {
            assert_eq!(which(s, x, y, 2), expected)
        }
    }
    #[test]
    fn holding_does_not_repeat_and_drags_and_games_disarm_until_exit() {
        let mut gate = Dwell::default();
        let start = Instant::now();
        let binding = Binding {
            target: Target::Launch,
            keys: 5,
        };
        let at = |ms| start + Duration::from_millis(ms);
        for t in 0..60 {
            assert_eq!(gate.tick(3, binding, false, 1, at(t * 30)), None)
        }
        let mut fired = Vec::new();
        for t in 60..200 {
            if let Some(v) = gate.tick(3, binding, false, 5, at(t * 30)) {
                fired.push((t, v));
            }
        }
        assert_eq!(fired, [(72, Target::Launch)]);
        gate.moved(Some(3));
        for t in 200..230 {
            assert_eq!(gate.tick(3, binding, false, 5, at(t * 30)), None);
        }
        gate.moved(None);
        for t in 230..265 {
            assert_eq!(gate.tick(3, binding, t == 233, 5, at(t * 30)), None);
        }
        gate.moved(None);
        assert_eq!(gate.tick(3, binding, false, 5, at(8000)), None);
        assert_eq!(gate.tick(3, binding, false, 5, at(9900)), None);
        assert_eq!(gate.tick(3, binding, false, 5, at(10080)), None);
        assert_eq!(
            gate.tick(3, binding, false, 5, at(10260)),
            Some(Target::Launch)
        );
        assert_eq!(binding.label(), "Ctrl + Shift + 启动台");
    }
    #[test]
    fn unknown_actions_are_disabled_and_old_profiles_need_no_migration() {
        let old = serde_json::from_str::<crate::Layout>("{}").unwrap();
        assert!(disabled(&old.corners));
        assert!(serde_json::to_value(old).unwrap().get("corners").is_none());
        assert_eq!(
            serde_json::from_str::<Binding>(r#"{"target":"later"}"#).unwrap(),
            Binding::default()
        );
    }
}
