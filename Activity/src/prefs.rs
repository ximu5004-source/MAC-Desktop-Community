use crate::{
    Metric,
    operate::Rule,
    outline::{Outline, Sort},
};
use anyhow::{Result, ensure};
use desktop_kit::profile::{self, Look};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Preferences {
    pub version: u16,
    pub look: Look,
    pub reduce_motion: bool,
    pub top_nav: bool,
    pub first_page: usize,
    pub compact: bool,
    pub sticky: bool,
    pub interval_ms: u64,
    pub pause_ctrl: bool,
    pub outline: Outline,
    pub columns: Vec<Sort>,
    pub rules: Vec<Rule>,
    pub resident: bool,
    pub tray: bool,
    pub hotkey: bool,
    pub chord: Binding,
    pub floating: bool,
    pub hud: bool,
    pub meter: Metric,
    pub cpu_warn: u8,
    pub ram_warn: u8,
    pub background_slow: bool,
    pub persist: bool,
    pub history_days: u8,
    pub processes_in_history: bool,
    pub sensors: bool,
    pub stdio: bool,
    pub grouped_network: bool,
    pub owned_network: bool,
    pub service_active_only: bool,
    pub startup_active_only: bool,
    pub startup_location: crate::startup::Location,
}
impl Default for Preferences {
    fn default() -> Self {
        Self {
            version: 1,
            look: Look::default(),
            reduce_motion: false,
            top_nav: false,
            first_page: 0,
            compact: false,
            sticky: false,
            interval_ms: 1000,
            pause_ctrl: true,
            outline: Outline::default(),
            columns: vec![
                Sort::Pid,
                Sort::Cpu,
                Sort::Memory,
                Sort::Disk,
                Sort::Gpu,
                Sort::Threads,
            ],
            rules: vec![],
            resident: false,
            tray: false,
            hotkey: false,
            chord: Binding::default(),
            floating: false,
            hud: false,
            meter: Metric::Cpu,
            cpu_warn: 0,
            ram_warn: 0,
            background_slow: true,
            persist: false,
            history_days: 7,
            processes_in_history: true,
            sensors: false,
            stdio: false,
            grouped_network: false,
            owned_network: false,
            service_active_only: false,
            startup_active_only: false,
            startup_location: crate::startup::Location::All,
        }
    }
}
pub const RETENTION: [u8; 4] = [1, 3, 7, 30];
pub const INTERVALS: [u64; 6] = [500, 1000, 2000, 5000, 10000, 30000];
pub fn location() -> PathBuf {
    profile::directory().join("activity-v1.json")
}
impl Preferences {
    pub fn normalized(mut self) -> Result<Self> {
        ensure!(self.version == 1, "此文件来自其他版本");
        if !self.chord.supported() {
            self.hotkey = false;
            self.chord = Binding::default();
        }
        if self.first_page >= 6 {
            self.first_page = 0;
        }
        if !RETENTION.contains(&self.history_days) {
            self.history_days = 7;
        }
        if !INTERVALS.contains(&self.interval_ms) {
            self.interval_ms = 1000
        }
        for limit in [&mut self.cpu_warn, &mut self.ram_warn] {
            if ![0, 70, 80, 90, 95].contains(limit) {
                *limit = 0
            }
        }
        let mut unique = Vec::new();
        for c in self.columns {
            if c != Sort::Name && !unique.contains(&c) {
                unique.push(c)
            }
        }
        self.columns = if unique.is_empty() {
            Self::default().columns
        } else {
            unique
        };
        ensure!(self.rules.len() <= 256, "应用规则数量过多");
        ensure!(self.outline.watched.len() <= 1024, "关注的应用数量过多");
        self.rules.retain(|r| r.exe.is_absolute());
        if self.resident {
            self.tray = true
        }
        Ok(self)
    }
    pub fn read() -> Result<Self> {
        profile::read::<Self>(&location())?
            .unwrap_or_default()
            .normalized()
    }
    pub fn palette(&self) -> profile::Palette {
        let mut p = self.look.resolve();
        p.motion &= !self.reduce_motion;
        p
    }
    /// Only preferences affecting presentation cross machine boundaries.
    pub fn export(&self, path: &Path) -> Result<()> {
        let mut copy = self.clone();
        copy.outline.watched.clear();
        copy.rules.clear();
        copy.stdio = false;
        copy.hotkey = false;
        copy.tray = false;
        copy.floating = false;
        copy.resident = false;
        copy.persist = false;
        copy.sensors = false;
        copy.hud = false;
        copy.sticky = false;
        profile::save(path, &copy)
    }
    pub fn import(&self, path: &Path) -> Result<Self> {
        let Some(mut next) = profile::read::<Self>(path)? else {
            anyhow::bail!("找不到设置文件")
        };
        next.outline.watched = self.outline.watched.clone();
        next.rules = self.rules.clone();
        next.stdio = self.stdio;
        next.hotkey = self.hotkey;
        next.chord = self.chord;
        next.tray = self.tray;
        next.floating = self.floating;
        next.resident = self.resident;
        next.persist = self.persist;
        next.history_days = self.history_days;
        next.sensors = self.sensors;
        next.hud = self.hud;
        next.sticky = self.sticky;
        next.processes_in_history = self.processes_in_history;
        next.normalized()
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn imports_never_enable_integrations_or_set_process_rules() {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("settings.json");
        let mut foreign = Preferences {
            interval_ms: 1,
            compact: true,
            stdio: true,
            resident: true,
            hotkey: true,
            persist: true,
            history_days: 30,
            columns: vec![Sort::Name, Sort::Threads, Sort::Threads],
            ..Default::default()
        };
        foreign.outline.watched.insert("secret.exe".to_string());
        foreign.rules.push(Rule {
            enabled: true,
            exe: "C:/test.exe".into(),
            setting: crate::operate::Setting::Efficiency(true),
        });
        profile::save(&path, &foreign).unwrap();
        let safe = Preferences::default().import(&path).unwrap();
        assert!(
            safe.compact
                && !safe.stdio
                && !safe.hotkey
                && !safe.persist
                && !safe.resident
                && safe.rules.is_empty()
                && safe.outline.watched.is_empty()
        );
        assert_eq!(safe.interval_ms, 1000);
        assert_eq!(safe.history_days, 7);
        assert_eq!(
            Preferences {
                history_days: 255,
                ..Preferences::default()
            }
            .normalized()
            .unwrap()
            .history_days,
            7
        );
        assert_eq!(safe.columns, vec![Sort::Threads]);
        foreign.export(&path).unwrap();
        assert!(
            !std::fs::read_to_string(path)
                .unwrap()
                .contains("secret.exe")
        )
    }
}

#[derive(Deserialize, Serialize, Debug, Clone, Copy, PartialEq, Eq)]
pub struct Binding {
    pub code: u16,
    pub alt: bool,
    pub shift: bool,
}
impl Default for Binding {
    fn default() -> Self {
        Self {
            code: 0x1B,
            alt: true,
            shift: false,
        }
    }
}
impl Binding {
    pub fn supported(self) -> bool {
        if !self.alt && !self.shift {
            return false;
        }
        match self.code {
            0x1B => self.alt,
            0x30..=0x39 | 0x41..=0x5a | 0x70..=0x7a => true,
            _ => false,
        }
    }
    pub fn text(self) -> String {
        let mut words = String::from("Ctrl");
        if self.alt {
            words.push_str(" + Alt")
        }
        if self.shift {
            words.push_str(" + Shift")
        }
        let key = match self.code {
            0x1b => "Esc".into(),
            0x70..=0x7a => format!("F{}", self.code - 0x6f),
            0x30..=0x39 | 0x41..=0x5a => (self.code as u8 as char).to_string(),
            _ => return String::new(),
        };
        format!("{words} + {key}")
    }
}
