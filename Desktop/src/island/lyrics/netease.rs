//! Some NetEase sessions keep the old timeline after a seek. Prefer new
//! positions to the old time origin and cross-check the active playback bar.
use super::Clock;
use crate::{diagnostics, shell};
use windows::Win32::{
    Foundation::HWND,
    System::{
        Com::{CLSCTX_INPROC_SERVER, CoCreateInstance},
        Variant::VARIANT,
    },
    UI::{Accessibility::*, WindowsAndMessaging::*},
};

#[derive(Default, Debug, Clone, Copy)]
pub(super) struct Sample {
    pub raw: Option<i64>,
    pub lag: Option<i64>,
    pub bar: Option<(i64, i64)>,
}

pub(super) fn align(clock: &mut Clock, old: Option<&Clock>, sample: Sample) {
    let previous = old.and_then(|c| c.netease);
    let predicted = old.and_then(|c| c.at(clock.sampled?));
    let advanced = sample.raw.is_some() && previous.is_none_or(|p| sample.raw != p.raw);
    if clock.length <= 0 {
        clock.length = sample
            .bar
            .map(|b| b.1)
            .or_else(|| old.map(|c| c.length))
            .unwrap_or(0);
    }
    // A repeated position is an anchor, not a new seek. A stale LastUpdatedTime
    // must not add the elapsed time from BEFORE the seek to the new position.
    let reported = sample
        .raw
        .filter(|ms| *ms >= 0 && (clock.length <= 0 || *ms <= clock.length))
        .map(|ms| {
            let lag = sample
                .lag
                .filter(|&age| old.is_none() || age <= 1500)
                .unwrap_or(0);
            ms.saturating_add((lag as f64 * clock.rate) as i64)
        })
        .filter(|ms| clock.length <= 0 || *ms <= clock.length.saturating_add(1000));
    let mut source = "estimate";
    let mut position = if advanced || predicted.is_none() {
        if reported.is_some() {
            source = "system";
        }
        reported.or(predicted)
    } else {
        predicted
    };
    if let Some((elapsed, _)) = sample.bar
        && previous.is_none_or(|p| p.bar != sample.bar)
        && position.is_none_or(|ms| ms.abs_diff(elapsed) > 1500)
    {
        source = "player_bar";
        position = Some(elapsed);
    }
    if let (Some(before), Some(after)) = (predicted, position)
        && before.abs_diff(after) > 1500
    {
        diagnostics::info(
            "lyrics.seek",
            format_args!("source={source} forward={}", after > before),
        );
    }
    diagnostics::state(
        "lyrics.clock",
        format_args!(
            "timeline={} player_bar={} synchronized={}",
            sample.raw.is_some(),
            sample.bar.is_some(),
            position.is_some()
        ),
        position.is_none(),
    );
    clock.position = position;
}

fn millis(text: &str) -> Option<i64> {
    let (m, s) = text.trim().split_once(':')?;
    if m.is_empty()
        || m.len() > 3
        || s.len() != 2
        || !m.bytes().chain(s.bytes()).all(|c| c.is_ascii_digit())
    {
        return None;
    }
    let seconds = s.parse::<i64>().ok()?;
    (seconds < 60).then_some((m.parse::<i64>().ok()? * 60 + seconds) * 1000)
}
fn pair(elapsed: i64, total: i64, duration: i64) -> Option<(i64, i64)> {
    (elapsed >= 0
        && total > 0
        && elapsed <= total
        && (duration <= 0 || total.abs_diff(duration) <= 2000))
        .then_some((elapsed, total))
}
fn time_pair(text: &str, duration: i64) -> Option<(i64, i64)> {
    let (elapsed, total) = text.split_once(['/', '／'])?;
    pair(millis(elapsed)?, millis(total)?, duration)
}

pub(super) fn visible_position(duration: i64) -> Option<(i64, i64)> {
    // Only inspect the foreground player in the existing media worker. No global
    // mouse tracking, polling of other windows, screenshots or player file access.
    let h = unsafe { GetForegroundWindow() };
    let path = shell::window_executable(h)?;
    let exe = path.file_name()?.to_str()?;
    if !["cloudmusic.exe", "neteasemusic.exe"]
        .iter()
        .any(|n| exe.eq_ignore_ascii_case(n))
    {
        return None;
    }
    crate::settings_data::com(|| Ok(read_bar(h, duration).ok().flatten()))
        .ok()
        .flatten()
}

fn read_bar(h: HWND, duration: i64) -> windows::core::Result<Option<(i64, i64)>> {
    unsafe {
        let api: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
        api.SetConnectionTimeout(180)?;
        api.SetTransactionTimeout(220)?;
        let root = api.ElementFromHandle(h)?;
        let bounds = root.CurrentBoundingRectangle()?;
        let height = bounds.bottom - bounds.top;
        let width = bounds.right - bounds.left;
        if height < 120 || width < 250 {
            return Ok(None);
        }
        let cache = api.CreateCacheRequest()?;
        for id in [
            UIA_NamePropertyId,
            UIA_BoundingRectanglePropertyId,
            UIA_ControlTypePropertyId,
        ] {
            cache.AddProperty(id)?;
        }
        let kind = |id: UIA_CONTROLTYPE_ID| {
            api.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(id.0))
        };
        let controls = api.CreateOrCondition(
            &kind(UIA_TextControlTypeId)?,
            &kind(UIA_SliderControlTypeId)?,
        )?;
        let items = root.FindAllBuildCache(TreeScope_Descendants, &controls, &cache)?;
        let mut stamps = Vec::new();
        let mut slider = None;
        for i in (0..items.Length()?).rev().take(128) {
            let Ok(item) = items.GetElement(i) else {
                continue;
            };
            let Ok(r) = item.CachedBoundingRectangle() else {
                continue;
            };
            if r.bottom <= r.top
                || r.right <= r.left
                || r.top < bounds.bottom - (height / 4).clamp(85, 190)
                || r.bottom > bounds.bottom
                || r.left < bounds.left
                || r.right > bounds.right
            {
                continue;
            }
            let text = item.CachedName().unwrap_or_default().to_string();
            if let Some(times) = time_pair(&text, duration) {
                return Ok(Some(times));
            }
            if let Some(ms) = millis(&text) {
                stamps.push((r.left, r.top, ms));
            }
            if duration > 0
                && item.CachedControlType().ok() == Some(UIA_SliderControlTypeId)
                && r.right - r.left > width / 4
                && let Ok(range) = item
                    .GetCurrentPatternAs::<IUIAutomationRangeValuePattern>(UIA_RangeValuePatternId)
                && let (Ok(min), Ok(max), Ok(value)) = (
                    range.CurrentMinimum(),
                    range.CurrentMaximum(),
                    range.CurrentValue(),
                )
                && max > min
                && (min..=max).contains(&value)
            {
                slider = pair(
                    ((value - min) / (max - min) * duration as f64) as i64,
                    duration,
                    duration,
                );
            }
        }
        stamps.sort_unstable();
        if let [a, b] = stamps.as_slice()
            && a.1.abs_diff(b.1) <= 8
            && a.0 < b.0
        {
            return Ok(pair(a.2, b.2, duration).or(slider));
        }
        Ok(slider)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};
    #[test]
    fn player_time_requires_a_valid_pair_and_matching_duration() {
        assert_eq!(time_pair("01:12 / 03:25", 205400), Some((72000, 205000)));
        assert_eq!(time_pair("00:00／03:25", 0), Some((0, 205000)));
        for text in ["00:72/03:25", "05:12 / 03:25", "12:32", "00:34 / 04:30"] {
            assert_eq!(time_pair(text, 205000), None);
        }
    }
    #[test]
    fn repeated_system_position_does_not_undo_forward_or_backward_seek() {
        let start = Instant::now();
        let mut prev = None;
        let mut update = |second, raw, lag, bar: Option<i64>| {
            let sample = Sample {
                raw,
                lag,
                bar: bar.map(|v| (v, 210000)),
            };
            let mut clock = Clock {
                sampled: Some(start + Duration::from_secs(second)),
                rate: 1.,
                length: 210000,
                netease: Some(sample),
                ..Default::default()
            };
            align(&mut clock, prev.as_ref(), sample);
            let result = clock.position;
            prev = Some(clock);
            result
        };
        assert_eq!(update(0, Some(15000), Some(0), None), Some(15000));
        assert_eq!(update(1, Some(15000), Some(1000), Some(91000)), Some(91000));
        assert_eq!(update(2, Some(15000), Some(2000), None), Some(92000));
        assert_eq!(update(3, Some(5000), Some(90000), None), Some(5000));
        assert_eq!(update(4, None, None, Some(0)), Some(0));
        assert_eq!(update(5, None, None, None), Some(1000));
    }
}
