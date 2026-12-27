//! Read only existing per-user consent records when the privacy pane opens.
//! Never persist the application list or start tracing new activity.
use super::*;
use chrono::{DateTime, Local, Utc};

const WINDOWS_EPOCH: u64 = 116_444_736_000_000_000;
const WEEK: i64 = 7 * 24 * 3600;

fn last_access(start: u64, stop: u64, now: i64) -> Option<i64> {
    // Windows has also written 0/sentinel end times for open sessions.
    // Use only real timestamps; do not infer the app is still recording.
    [start, stop]
        .into_iter()
        .filter_map(|v| v.checked_sub(WINDOWS_EPOCH))
        .map(|ticks| (ticks / 10_000_000) as i64)
        .filter(|s| (now.saturating_sub(WEEK)..=now).contains(s))
        .max()
}

fn application_name(id: &str, desktop: bool) -> Option<String> {
    let app = if desktop {
        id.rsplit(['#', '\\', '/']).next()?
    } else {
        // The last component of a package family name is the publisher ID.
        id.rsplit_once('_').map_or(id, |(base, _)| base)
    };
    let app = app.trim();
    (!app.is_empty() && !app.chars().any(char::is_control)).then(|| app.to_string())
}

fn collect(key: &RegKey, desktop: bool, now: i64, items: &mut Vec<(i64, String)>) {
    for id in key.enum_keys().flatten() {
        let Ok(sub) = key.open_subkey(&id) else {
            continue;
        };
        if !desktop && id.eq_ignore_ascii_case("NonPackaged") {
            collect(&sub, true, now, items);
            continue;
        }
        let time = last_access(
            sub.get_value("LastUsedTimeStart").unwrap_or_default(),
            sub.get_value("LastUsedTimeStop").unwrap_or_default(),
            now,
        );
        if let Some(t) = time
            && let Some(title) = application_name(&id, desktop)
        {
            items.push((t, title));
        }
    }
}

pub(super) fn read(key: &RegKey, now: i64) -> Vec<(String, String)> {
    let mut items = Vec::new();
    collect(key, false, now, &mut items);
    items.sort_by(|(a, n), (b, m)| b.cmp(a).then(n.cmp(m)));
    items
        .into_iter()
        .filter_map(|(seconds, title)| {
            let dt = DateTime::<Utc>::from_timestamp(seconds, 0)?.with_timezone(&Local);
            Some((title, dt.format("%m月%d日 %H:%M").to_string()))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn recent_uses_last_real_sample_and_skips_stale_invalid_or_future_dates() {
        let now = 1_810_000_000;
        let t = |v: i64| WINDOWS_EPOCH + (v as u64) * 10_000_000;
        assert_eq!(last_access(t(now - WEEK), 0, now), Some(now - WEEK));
        assert_eq!(
            last_access(t(now - WEEK - 1), t(now - 4), now),
            Some(now - 4)
        );
        assert_eq!(last_access(t(now - 10), u64::MAX, now), Some(now - 10));
        assert_eq!(last_access(t(now - WEEK - 1), t(now + 1), now), None);
        assert_eq!(last_access(0, 0, now), None);
    }
    #[test]
    fn display_does_not_include_user_paths_or_publisher_ids() {
        assert_eq!(
            application_name("C:#Users#User#Tool.exe", true).as_deref(),
            Some("Tool.exe")
        );
        assert_eq!(
            application_name("Photo.App_ab123", false).as_deref(),
            Some("Photo.App")
        );
        assert_eq!(application_name("tool\ntest", true), None);
        assert!(application_name("path#", true).is_none());
    }
}
