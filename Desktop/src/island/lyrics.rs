use super::{Desktop, Song};
use gpui::{AppContext, Context};
use std::{fs, path::PathBuf, sync::Arc, time::Instant};
mod netease;
mod providers;
use providers::player;

#[derive(Clone, Debug, Default)]
pub(super) struct Clock {
    pub position: Option<i64>,
    pub length: i64,
    pub sampled: Option<Instant>,
    pub rate: f64,
    netease: Option<netease::Sample>,
}
impl Clock {
    pub(super) fn read_player(&mut self, source: &str, raw: Option<i64>, lag: Option<i64>) {
        if player(source) == Some(providers::Player::NetEase) {
            self.netease = Some(netease::Sample {
                raw,
                lag,
                bar: netease::visible_position(self.length),
            });
        }
    }
    pub fn at(&self, now: Instant) -> Option<i64> {
        let delta = now.saturating_duration_since(self.sampled?).as_millis() as f64;
        let position = self.position?.saturating_add((delta * self.rate) as i64);
        (self.length <= 0 || position <= self.length.saturating_add(1000)).then_some(position)
    }

    pub(super) fn follow(&mut self, previous: &Self, before: Option<&Song>, now: Option<&Song>) {
        if let Some(sample) = self.netease {
            let same = before.zip(now).is_some_and(|(a, b)| {
                a.name == b.name && a.artist == b.artist && a.source == b.source
            });
            netease::align(self, same.then_some(previous), sample);
        }
        let (Some(before), Some(now), Some(sample)) = (before, now, self.sampled) else {
            return;
        };
        if self.position.is_some() || before.source != now.source || player(&now.source).is_none() {
            return;
        }
        if before.name == now.name && before.artist == now.artist {
            self.position = previous.at(sample);
            if self.length <= 0 {
                self.length = previous.length;
            }
        } else if before.name != now.name
            && !before.name.trim().is_empty()
            && !now.name.trim().is_empty()
        {
            // A track change provides a time origin even when the player omits its timeline.
            self.position = Some(0);
        }
    }
}
#[derive(Default)]
pub(super) struct Lyrics {
    pub clock: Clock,
    lines: Vec<(i64, String)>,
    request: Arc<()>,
    current: Option<usize>,
}
impl Lyrics {
    pub fn tick(&mut self) -> bool {
        let next = self.clock.at(Instant::now()).and_then(|time| {
            self.lines
                .partition_point(|(at, _)| *at <= time)
                .checked_sub(1)
        });
        let changed = next != self.current;
        self.current = next;
        changed
    }
    pub(super) fn loaded(&self) -> bool {
        !self.lines.is_empty()
    }

    pub fn line(&self) -> Option<&str> {
        self.current
            .and_then(|i| self.lines.get(i))
            .map(|(_, t)| t.as_str())
            .filter(|s| !s.is_empty())
    }
}
fn time(value: &str) -> Option<i64> {
    let (minutes, seconds) = value.split_once(':')?;
    let (seconds, part) = seconds.split_once('.').unwrap_or((seconds, ""));
    if !minutes.bytes().all(|b| b.is_ascii_digit())
        || !seconds.bytes().all(|b| b.is_ascii_digit())
        || !part.bytes().all(|b| b.is_ascii_digit())
    {
        return None;
    }
    let m = minutes.parse::<u32>().ok()?;
    let s = seconds.parse::<u32>().ok()?;
    if s >= 60 || m > 1440 {
        return None;
    }
    let ms = part
        .bytes()
        .take(3)
        .zip([100, 10, 1])
        .map(|(b, p)| (b - b'0') as i64 * p)
        .sum::<i64>();
    Some((m * 60 + s) as i64 * 1000 + ms)
}
fn parse(raw: &str) -> Vec<(i64, String)> {
    let mut lines = Vec::new();
    let mut offset = 0;
    for line in raw.trim_start_matches('\u{feff}').lines().take(6000) {
        let mut tail = line.trim();
        let mut tags = Vec::new();
        while let Some((tag, rest)) = tail.strip_prefix('[').and_then(|s| s.split_once(']')) {
            if let Some(v) = tag.strip_prefix("offset:") {
                offset = v.trim().parse::<i64>().unwrap_or(0).clamp(-60000, 60000);
            } else if let Some(t) = time(tag) {
                tags.push(t);
            } else {
                break;
            }
            tail = rest;
            if tags.len() >= 16 {
                break;
            }
        }
        if !tags.is_empty() {
            let text = tail.trim().chars().take(200).collect::<String>();
            for t in tags {
                lines.push((t, text.clone()));
            }
        }
    }
    lines.sort_by_key(|v| v.0);
    lines.dedup_by_key(|v| v.0);
    for (at, _) in &mut lines {
        *at = (*at - offset).max(0);
    }
    lines
}
fn file_component(s: &str) -> String {
    s.chars()
        .filter(|c| !c.is_control() && !r#"\/:*?"<>|"#.contains(*c))
        .take(110)
        .collect::<String>()
        .trim_matches([' ', '.'])
        .to_owned()
}
fn local(dirs: &[PathBuf], title: &str, artist: &str) -> Option<Vec<(i64, String)>> {
    let title = file_component(title);
    let artist = file_component(artist);
    if title.is_empty() {
        return None;
    }
    let names = [
        format!("{artist} - {title}"),
        format!("{title} - {artist}"),
        title,
    ];
    for dir in dirs {
        for name in &names {
            for suffix in [".lrc", "_qm.lrc"] {
                let path = dir.join(format!("{name}{suffix}"));
                let Ok(info) = path.symlink_metadata() else {
                    continue;
                };
                if !info.is_file() || info.len() > 512 * 1024 {
                    continue;
                }
                let Ok(raw) = fs::read_to_string(path) else {
                    continue;
                };
                let lines = parse(&raw);
                if !lines.is_empty() {
                    return Some(lines);
                }
            }
        }
    }
    None
}
#[derive(Clone, Copy)]
struct Sources {
    player: bool,
    lrclib: bool,
}
fn match_result(
    value: &serde_json::Value,
    title: &str,
    artist: &str,
    duration: i64,
) -> Option<Vec<(i64, String)>> {
    value.as_array()?.iter().find_map(|v| {
        if !v["trackName"]
            .as_str()?
            .trim()
            .eq_ignore_ascii_case(title.trim())
            || !providers::same_artists(v["artistName"].as_str()?, artist)
        {
            return None;
        }
        if duration > 0 && (v["duration"].as_f64()? * 1000. - duration as f64).abs() > 3000. {
            return None;
        }
        let lines = parse(v["syncedLyrics"].as_str()?);
        (!lines.is_empty()).then_some(lines)
    })
}
fn load(
    track: &Song,
    length: i64,
    sources: Sources,
    current: impl Fn() -> bool,
) -> Vec<(i64, String)> {
    let mut dirs = vec![crate::config().with_file_name("Lyrics")];
    if let Some(music) = crate::shell::known(&windows::Win32::UI::Shell::FOLDERID_Music) {
        dirs.extend([
            music.join("Lyrics"),
            music.join("QQMusic"),
            music.join("CloudMusic"),
            music,
        ]);
    }
    if let Some(dir) = std::env::var_os("USERPROFILE").map(PathBuf::from) {
        dirs.extend([
            dir.join(r"Music\QQMusic\Lyric"),
            dir.join(r"Music\CloudMusic\Lyric"),
            dir.join(r"Documents\Tencent\QQMusic\Lyric"),
        ]);
    }
    if let Some(lines) = local(&dirs, &track.name, &track.artist) {
        return lines;
    }
    online(track, length, sources, current).unwrap_or_default()
}

fn online(
    track: &Song,
    length: i64,
    sources: Sources,
    current: impl Fn() -> bool,
) -> Option<Vec<(i64, String)>> {
    let provider = player(&track.source)?;
    if track.name.trim().is_empty()
        || track.artist.trim().is_empty()
        || track.name.len() > 512
        || track.artist.len() > 512
        || !current()
    {
        return None;
    }
    if sources.player
        && let Some(lines) = provider.lookup(track, length, &current)
    {
        return Some(lines);
    }
    if !sources.lrclib || !current() {
        return None;
    }
    crate::widget_data::lyric_search(&track.name, &track.artist)
        .and_then(|v| match_result(&v, &track.name, &track.artist, length))
}
impl Desktop {
    pub(crate) fn load_lyrics(&mut self, cx: &mut Context<Self>) {
        let lyrics = &mut self.island.lyrics;
        lyrics.request = Arc::new(());
        lyrics.lines.clear();
        lyrics.current = None;
        let Some(track) = self.island.song.clone().filter(|song| song.playing) else {
            return;
        };
        let request = Arc::downgrade(&lyrics.request);
        let length = lyrics.clock.length;
        let sources = Sources {
            player: self.layout.player_lyrics,
            lrclib: self.layout.online_lyrics,
        };
        cx.spawn(async move |weak, cx| {
            let (request, lines) = cx
                .background_spawn(async move {
                    let lines = load(&track, length, sources, || request.strong_count() > 0);
                    (request, lines)
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if request.upgrade().is_some() {
                    d.island.lyrics.lines = lines;
                    d.island.lyrics.tick();
                    d.refresh_media(cx);
                }
            });
        })
        .detach();
    }
    pub(crate) fn tick_lyrics(&mut self) -> bool {
        self.island.lyrics.tick()
    }
}
#[cfg(test)]
mod tests {
    use super::{Clock, file_component, match_result, parse, player};
    use std::time::{Duration, Instant};
    #[test]
    fn timestamps_are_sorted_offset_and_repeatable() {
        let lines = parse(
            "\u{feff}[ar:Test]\n[00:03.50][00:01.2]A\n[00:02.015]B\n[00:04.5]\n[01:60.3]C\n[offset:+100]",
        );
        assert_eq!(
            lines,
            vec![
                (1100, "A".into()),
                (1915, "B".into()),
                (3400, "A".into()),
                (4400, "".into())
            ]
        );
        assert_eq!(file_component("../..\\A:B<>"), "AB");
    }
    #[test]
    fn clock_respects_speed_and_seeks() {
        let now = Instant::now();
        let mut c = Clock {
            position: Some(1000),
            length: 10000,
            sampled: Some(now),
            rate: 1.5,
            ..Default::default()
        };
        assert_eq!(c.at(now + Duration::from_secs(2)), Some(4000));
        c.rate = 0.;
        c.position = Some(85);
        assert_eq!(c.at(now + Duration::from_secs(2)), Some(85));
        c.position = None;
        assert_eq!(c.at(now), None);
    }
    #[test]
    fn missing_timeline_follows_track_changes_pause_resume_and_seeks() {
        let t = Instant::now();
        let song = |name: &str, playing| super::Song {
            name: name.into(),
            artist: "Artist".into(),
            source: "QQMusic.exe".into(),
            playing,
        };
        let first = song("First", true);
        let next = song("Next", true);
        let paused = song("Next", false);
        let mut clock = Clock::default();
        let mut update = |seconds, before, now: &super::Song, position| {
            let mut fresh = Clock {
                sampled: Some(t + Duration::from_secs(seconds)),
                position,
                rate: if now.playing { 1. } else { 0. },
                length: 0,
                ..Default::default()
            };
            fresh.follow(&clock, before, Some(now));
            clock = fresh;
            clock.position
        };
        assert_eq!(update(0, None, &first, None), None);
        assert_eq!(update(1, Some(&first), &next, None), Some(0));
        assert_eq!(update(6, Some(&next), &next, None), Some(5000));
        assert_eq!(update(7, Some(&next), &paused, None), Some(6000));
        assert_eq!(update(10, Some(&paused), &next, None), Some(6000));
        assert_eq!(update(11, Some(&next), &next, None), Some(7000));
        assert_eq!(update(12, Some(&next), &next, Some(43000)), Some(43000));
        assert_eq!(update(13, Some(&next), &next, None), Some(44000));
    }
    #[test]
    #[ignore = "requires LRCLIB connectivity"]
    fn live_synced_lyrics() {
        if std::env::var_os("MAC_DESKTOP_TEST_LYRICS").is_none() {
            return;
        }
        let json = crate::widget_data::lyric_search("Yellow", "Coldplay").expect("Lyrics service");
        let lines = match_result(&json, "Yellow", "Coldplay", 0).expect("Timed result");
        assert!(lines.len() > 1);
        println!("Decoded {} timed entries", lines.len());
    }
    #[test]
    fn online_search_matches_artist_title_duration_and_player() {
        assert!(
            player("QQMusic.exe").is_some()
                && player("Netease.CloudMusic_123!CloudMusic").is_some()
        );
        assert!(player("browser.exe").is_none());
        let v = serde_json::json!([{"trackName":"A","artistName":"B","duration":100,"syncedLyrics":"[00:02]C"}]);
        assert!(match_result(&v, "A", "B", 100000).is_some());
        assert!(match_result(&v, "A", "X", 100000).is_none());
        assert!(match_result(&v, "A", "B", 130000).is_none());
    }
}
