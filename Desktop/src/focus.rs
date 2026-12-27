//! Persist manual, timed and scheduled Focus independently. The schedule follows
//! local wall time, whereas a duration is measured in absolute seconds.
use crate::layout::Layout;
use chrono::{Datelike, Local, NaiveDate, Timelike};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Focus {
    pub enabled: bool,
    pub days: u8,
    pub start: u16,
    pub end: u16,
    pub until: Option<i64>,
    // The starting date, not today's date after midnight.
    skip: Option<NaiveDate>,
    #[serde(skip)]
    scheduled: bool,
}
impl Default for Focus {
    fn default() -> Self {
        Self {
            enabled: false,
            days: 0x7f,
            start: 22 * 60,
            end: 7 * 60,
            until: None,
            skip: None,
            scheduled: false,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Sample {
    date: NaiveDate,
    minute: u16,
    epoch: i64,
}
impl Sample {
    pub fn now() -> Self {
        let now = Local::now();
        Self {
            date: now.date_naive(),
            minute: (now.hour() * 60 + now.minute()) as u16,
            epoch: now.timestamp(),
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub enum Edit {
    Manual(bool),
    Hour,
    Schedule(bool),
    Week(u8),
    Day(usize),
    Step { end: bool, hours: bool, up: bool },
}

pub fn clock(minute: u16) -> String {
    format!("{:02}:{:02}", minute % 1440 / 60, minute % 60)
}
impl Focus {
    fn normalise(&mut self) {
        self.start %= 1440;
        self.end %= 1440;
        self.days &= 0x7f;
        if self.days == 0 {
            self.days = 0x7f;
            self.enabled = false;
        }
    }
    fn covers(&self, now: Sample) -> Option<NaiveDate> {
        if !self.enabled {
            return None;
        }
        let anchor = if self.start < self.end {
            if !(self.start..self.end).contains(&now.minute) {
                return None;
            }
            now.date
        } else if now.minute >= self.start {
            now.date
        } else if now.minute < self.end {
            now.date.pred_opt()?
        } else {
            return None;
        };
        (self.days & (1 << anchor.weekday().num_days_from_monday()) != 0).then_some(anchor)
    }
    fn resample(&mut self, now: Sample) {
        self.normalise();
        // A stale or malformed timestamp must never silence the desktop indefinitely.
        self.until = self
            .until
            .filter(|&end| end > now.epoch && end <= now.epoch.saturating_add(3600));
        let current = self.covers(now);
        if self.skip != current {
            self.skip = None;
        }
        self.scheduled = current.is_some() && self.skip.is_none();
    }
    pub fn status(&self, manual: bool) -> String {
        if manual {
            return "已开启，手动关闭".into();
        }
        if let Some(until) = self.until
            && let Some(utc) = chrono::DateTime::from_timestamp(until, 0)
        {
            return format!("定时至 {}", utc.with_timezone(&Local).format("%H:%M"));
        }
        if self.scheduled {
            return format!("按计划开启，至 {}", clock(self.end));
        }
        if self.skip.is_some() {
            return "已跳过本次定时".into();
        }
        if self.enabled {
            return "已关闭，将按计划开启".into();
        }
        "已关闭".into()
    }
}
impl Layout {
    #[inline]
    pub fn paused(&self) -> bool {
        self.quiet_badges || self.focus.scheduled || self.focus.until.is_some()
    }
    pub fn focus_tick(&mut self, now: Sample) -> bool {
        let f = &mut self.focus;
        if !f.enabled && f.until.is_none() && f.skip.is_none() && !f.scheduled {
            return false;
        }
        let before = (f.scheduled, f.until, f.skip);
        f.resample(now);
        before != (f.scheduled, f.until, f.skip)
    }
    pub fn focus_edit(&mut self, edit: Edit, now: Sample) {
        let f = &mut self.focus;
        f.normalise();
        f.skip = None;
        match edit {
            Edit::Manual(on) => {
                self.quiet_badges = on;
                f.until = None;
                if !on {
                    f.skip = f.covers(now)
                }
            }
            Edit::Hour => {
                self.quiet_badges = false;
                f.until = Some(now.epoch.saturating_add(3600));
            }
            Edit::Schedule(on) => f.enabled = on,
            Edit::Day(index) if index < 7 => {
                let toggled = f.days ^ (1 << index);
                if toggled != 0 {
                    f.days = toggled;
                }
            }
            Edit::Week(days) if days & 0x7f != 0 => f.days = days & 0x7f,
            Edit::Step { end, hours, up } => {
                let value = if end { &mut f.end } else { &mut f.start };
                let (hour, minute) = (*value / 60, *value % 60);
                *value = if hours {
                    ((hour + if up { 1 } else { 23 }) % 24) * 60 + minute
                } else {
                    hour * 60 + (minute + if up { 1 } else { 59 }) % 60
                };
            }
            _ => {}
        }
        f.resample(now);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn at(day: u32, hour: u16, minute: u16) -> Sample {
        let date = NaiveDate::from_ymd_opt(2026, 12, day).unwrap();
        let m = hour * 60 + minute;
        Sample {
            date,
            minute: m,
            epoch: date
                .and_hms_opt(hour.into(), minute.into(), 0)
                .unwrap()
                .and_utc()
                .timestamp(),
        }
    }
    fn weekend() -> Layout {
        let mut x = Layout::default();
        x.focus_edit(Edit::Week(0b1100000), at(25, 1, 0));
        x.focus_edit(Edit::Schedule(true), at(25, 1, 0));
        x
    }
    #[test]
    fn after_midnight_belongs_to_start_day_and_end_is_exclusive() {
        let mut l = weekend();
        for (day, h, m, expected) in [
            (25, 23, 58, false),
            (26, 2, 12, false),
            (26, 21, 59, false),
            (26, 22, 0, true),
            (27, 6, 59, true),
            (27, 7, 0, false),
            (28, 0, 2, true),
            (28, 22, 59, false),
        ] {
            l.focus_tick(at(day, h, m));
            assert_eq!(l.paused(), expected);
        }
    }
    #[test]
    fn dismiss_skips_current_interval_through_restarts_only() {
        let mut l = weekend();
        l.focus_tick(at(26, 23, 5));
        assert!(l.paused());
        l.focus_edit(Edit::Manual(false), at(26, 23, 6));
        let mut copy: Layout = serde_json::from_str(&serde_json::to_string(&l).unwrap()).unwrap();
        copy.focus_tick(at(27, 0, 6));
        assert!(!copy.paused());
        copy.focus_tick(at(27, 22, 6));
        assert!(copy.paused());
    }
    #[test]
    fn hour_ignores_dst_and_restores_after_resuming() {
        let mut l = Layout::default();
        let start = at(26, 23, 5);
        l.focus_edit(Edit::Hour, start);
        assert!(l.paused());
        l.focus_tick(Sample {
            epoch: start.epoch + 3599,
            ..at(27, 1, 4)
        });
        assert!(l.paused());
        assert!(l.focus_tick(Sample {
            epoch: start.epoch + 3600,
            ..at(27, 1, 5)
        }));
        assert!(!l.paused());
        l.focus_edit(Edit::Hour, start);
        l.focus_tick(at(27, 8, 0));
        assert!(!l.paused());
    }
    #[test]
    fn schedule_and_manual_do_not_overwrite_each_other() {
        let mut l = weekend();
        l.focus_edit(Edit::Manual(true), at(26, 16, 0));
        l.focus_tick(at(27, 8, 0));
        assert!(l.paused());
        l.focus_edit(Edit::Manual(false), at(27, 9, 0));
        assert!(!l.paused());
        l.focus_edit(Edit::Hour, at(27, 21, 32));
        l.focus_tick(at(27, 22, 39));
        assert!(l.paused());
        l.focus_edit(Edit::Schedule(false), at(27, 22, 40));
        assert!(!l.paused());
    }
    #[test]
    fn equal_endpoints_is_a_full_day_and_bad_values_are_repaired() {
        let mut l = weekend();
        l.focus.end = l.focus.start;
        for (day, h, m, expected) in [
            (26, 21, 59, false),
            (26, 22, 0, true),
            (27, 12, 0, true),
            (28, 22, 0, false),
        ] {
            l.focus_tick(at(day, h, m));
            assert_eq!(l.paused(), expected);
        }
        l.focus.days = 128;
        l.focus.start = u16::MAX;
        l.focus.until = Some(i64::MAX);
        l.focus_tick(at(26, 23, 0));
        assert!(!l.paused());
        assert_eq!(l.focus.days, 0x7f);
        assert!(l.focus.start < 1440);
    }
}
