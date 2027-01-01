use super::*;
use chrono::{Datelike, Local, NaiveDate, Timelike};
#[cfg(test)]
pub(crate) mod behavior_tests;
mod lyrics;
mod record;
mod stats;
mod tasks;
#[cfg(test)]
thread_local! {
    pub(crate) static CHAT_LABELS: Cell<[Option<Point<Pixels>>;3]> = const {Cell::new([None;3])};
    pub(crate) static TASK_TAB: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
    pub(crate) static FIRST_TASK: Cell<Option<Point<Pixels>>> = const {Cell::new(None)};
}
mod transfer;
mod views;
use windows::{
    Media::Control::*,
    Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes},
};

#[derive(Clone, PartialEq)]
struct Song {
    name: String,
    artist: String,
    playing: bool,
    source: String,
}
fn media(action: Option<usize>) -> windows::core::Result<(Song, lyrics::Clock)> {
    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()?.join()?;
    let player = manager.GetCurrentSession()?;
    if let Some(i) = action {
        match i {
            0 => player.TrySkipPreviousAsync()?,
            1 => player.TryTogglePlayPauseAsync()?,
            _ => player.TrySkipNextAsync()?,
        }
        .join()?;
    }
    let info = player.TryGetMediaPropertiesAsync()?.join()?;
    let playback = player.GetPlaybackInfo()?;
    let playing = playback.PlaybackStatus()?
        == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing;
    let rate = if playing {
        playback
            .PlaybackRate()
            .and_then(|r| r.Value())
            .ok()
            .filter(|r| r.is_finite() && *r > 0. && *r <= 8.)
            .unwrap_or(1.)
    } else {
        0.
    };
    let mut clock = lyrics::Clock::default();
    clock.sampled = Some(Instant::now());
    clock.rate = rate;
    let source = player
        .SourceAppUserModelId()
        .map(|n| n.to_string_lossy())
        .unwrap_or_default();
    let (mut raw, mut lag) = (None, None);
    if let Ok(t) = player.GetTimelineProperties() {
        let now = chrono::Utc::now().timestamp_millis();
        clock.length = t.EndTime().map_or(0, |v| v.Duration / 10000);
        if clock.length <= 0 {
            clock.length = t.MaxSeekTime().map_or(0, |v| v.Duration / 10000);
        }
        lag = t
            .LastUpdatedTime()
            .ok()
            .map(|v| now.saturating_sub(v.UniversalTime / 10000 - 11644473600000))
            .filter(|d| *d >= 0 && *d < 86400000);
        raw = t
            .Position()
            .ok()
            .filter(|p| p.Duration >= 0 && (p.Duration > 0 || lag.is_some() || clock.length > 0))
            .map(|p| p.Duration / 10000);
        clock.position = raw.map(|p| p.saturating_add((lag.unwrap_or(0) as f64 * rate) as i64));
    }
    clock.read_player(&source, raw, lag);
    Ok((
        Song {
            name: info.Title()?.to_string(),
            artist: info.Artist()?.to_string(),
            playing,
            source,
        },
        clock,
    ))
}
fn cpu_sample() -> Option<[u64; 2]> {
    let mut t = [FILETIME::default(); 3];
    unsafe {
        GetSystemTimes(Some(&mut t[0]), Some(&mut t[1]), Some(&mut t[2])).ok()?;
    }
    let [idle, kernel, user] =
        t.map(|a| ((a.dwHighDateTime as u64) << 32) | a.dwLowDateTime as u64);
    Some([idle, kernel + user])
}
#[derive(Default)]
pub struct State {
    tab: usize,
    song: Option<Song>,
    pending: bool,
    queued_action: Option<usize>,
    refresh: u8,
    preset: usize,
    paused: Option<Duration>,
    deadline: Option<Instant>,
    completed: bool,
    sample: Option<[u64; 2]>,
    cpu: Option<u64>,
    history: transfer::History,
    confirm_clear: bool,
    files: Vec<PathBuf>,
    hover: Option<Instant>,
    suppress_hover: bool,
    selection: Option<usize>,
    opening: Option<Instant>,
    closing: Option<(Instant, f32)>,
    passive: bool,
    outside: Option<Instant>,
    no_motion: bool,
    picking: bool,
    chosen: Option<NaiveDate>,
    minutes: [Option<u64>; 3],
    choosing: bool,
    charts: stats::Charts,
    cap_width: Rc<Cell<f32>>,
    cover: Option<Picture>,
    record: Option<Picture>,
    spin: Option<Instant>,
    meter: Rc<std::cell::RefCell<record::Meter>>,
    lyrics: lyrics::Lyrics,
    media_error: bool,
}
const PRESETS: [(&str, u64); 3] = [("专注", 25), ("短休息", 5), ("长休息", 15)];
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SavedTimer {
    phase: usize,
    minutes: u64,
    end: Option<i64>,
    remaining: Option<u64>,
}
impl State {
    fn snapshot(&self, now: i64) -> Option<SavedTimer> {
        self.has_timer().then(|| SavedTimer {
            phase: self.preset,
            minutes: self.duration(),
            end: self
                .paused
                .is_none()
                .then(|| now.saturating_add(self.remaining().as_millis() as i64)),
            remaining: self.paused.map(|d| d.as_millis() as u64),
        })
    }
    pub fn restore_timer(&mut self, timer: Option<&SavedTimer>, now: i64) {
        let Some(t) = timer else { return };
        if t.phase >= PRESETS.len() || !(1..=180).contains(&t.minutes) {
            return;
        }
        let limit = t.minutes * 60_000;
        let (paused, ms) = match (t.end, t.remaining) {
            (Some(end), None) => (false, end.saturating_sub(now).max(0) as u64),
            (None, Some(ms)) => (true, ms),
            _ => return,
        };
        self.preset = t.phase;
        self.minutes[t.phase] = Some(t.minutes);
        self.reset();
        let duration = Duration::from_millis(ms.min(limit));
        if duration.is_zero() {
            self.completed = true
        } else if paused {
            self.paused = Some(duration)
        } else {
            self.deadline = Some(Instant::now() + duration)
        }
    }
    pub fn set_speed(&mut self, ms: u32) {
        self.no_motion = ms == 0;
    }
    pub fn open(&mut self) {
        self.hover = None;
        self.tab = self.selection.unwrap_or_else(|| {
            if self.has_timer() {
                2
            } else if self.song.is_some() {
                0
            } else {
                1
            }
        });
        self.opening = Some(Instant::now());

        self.closing = None;
        self.sample = cpu_sample();
    }
    pub fn dismiss(&mut self) {
        self.history.confirm = false;
        self.history.visible = false;
        self.history.generation = self.history.generation.wrapping_add(1);
        self.confirm_clear = false;
        self.opening = None;
        self.outside = None;
        self.closing = None;
        self.choosing = false;
        self.hover = None;
    }
    fn remaining(&self) -> Duration {
        if self.completed {
            return Duration::ZERO;
        }
        self.deadline
            .map(|end| end.saturating_duration_since(Instant::now()))
            .or(self.paused)
            .unwrap_or_else(|| Duration::from_secs(self.duration() * 60))
    }
    fn time(&self) -> String {
        let secs = self.remaining().as_millis().div_ceil(1000);
        format!("{}:{:02}", secs / 60, secs % 60)
    }
    fn toggle(&mut self) {
        let left = self.remaining();
        self.completed = false;
        if self.deadline.take().is_some() {
            self.paused = Some(left);
        } else {
            self.paused = None;
            self.deadline = Some(Instant::now() + left);
        }
    }
    fn reset(&mut self) {
        self.paused = None;
        self.deadline = None;
        self.completed = false;
    }

    fn duration(&self) -> u64 {
        self.minutes[self.preset].unwrap_or(PRESETS[self.preset].1)
    }
    fn has_timer(&self) -> bool {
        self.deadline.is_some() || self.paused.is_some() || self.completed
    }
    fn select(&mut self, index: usize) {
        self.tab = index;
        self.selection = Some(index);
        self.choosing = false;
        self.history.confirm = false;
        self.history.visible = false;
        self.history.generation = self.history.generation.wrapping_add(1);
        self.confirm_clear = false;
        if index == 3 {
            self.sample = cpu_sample();
        }
    }
    pub fn reset_open_mode(&mut self) {
        self.passive = false;
    }
    pub fn passive(&self) -> bool {
        self.passive
    }
    pub fn picking(&self) -> bool {
        self.picking
    }
    fn progress(&self, original: &legacy::Original) -> (f32, f32, bool) {
        if self.no_motion || !theme::motion_enabled() {
            return (1., 1., false);
        }
        if let Some((start, from)) = self.closing {
            let elapsed = start.elapsed().as_secs_f32() * 1000.;
            let t = (elapsed / close_ms(original) as f32).min(1.);
            return (
                (1. - motion::curve(t, 0.42, 0., 1., 1.)) * from,
                (1. - elapsed / 70.).max(0.).min(from),
                t < 1.,
            );
        }
        let t = self.opening.map_or(1., |at| {
            at.elapsed().as_secs_f32() * 1000. / original.island_duration.max(1) as f32
        });
        let k = if original.spring {
            motion::curve(t, 0.2, 0.9, 0.25, 1.08)
        } else {
            motion::curve(t, 0.2, 0.75, 0.22, 1.)
        };
        (k.min(1.), motion::curve(t, 0., 0., 0.58, 1.), t < 1.)
    }
    fn add(&mut self, paths: impl IntoIterator<Item = PathBuf>) {
        let key = |p: &std::path::Path| {
            p.to_string_lossy()
                .replace('/', "\\")
                .trim_end_matches('\\')
                .to_lowercase()
        };
        let mut seen = self.files.iter().map(|p| key(p)).collect::<HashSet<_>>();
        for path in paths {
            if path.is_absolute()
                && !path.as_os_str().as_encoded_bytes().contains(&0)
                && seen.insert(key(&path))
            {
                self.files.push(path)
            }
        }
    }
}

fn close_ms(original: &legacy::Original) -> u32 {
    (original.island_duration / 2).clamp(1, 185)
}
const COLORS: [u32; 3] = [0xff997c, 0x86ddbd, 0xa9baff];

#[derive(Clone, Copy)]
struct Resize {
    from: f32,
    to: f32,
    start: Instant,
}

impl Resize {
    fn sample(self, now: Instant) -> f32 {
        let k = (now.saturating_duration_since(self.start).as_secs_f32() / 0.19).min(1.);
        self.to + (self.from - self.to) * (1. - k).powi(3)
    }

    fn retarget(&mut self, height: f32, now: Instant) {
        if self.to != height {
            self.from = self.sample(now);
            self.start = now;
            self.to = height;
        }
    }
}

// Keep panel resizing local to the overlay. A rapid second selection
// redirects the current curve without restarting from the previous tab.
fn displayed_height(target: f32, w: &mut Window, animate: bool) -> f32 {
    let now = Instant::now();
    w.with_global_id("island-height".into(), |id, w| {
        w.with_element_state(id, |last, w| {
            let mut tween: Resize = last.unwrap_or(Resize {
                from: target,
                to: target,
                start: now,
            });
            if animate {
                tween.retarget(target, now);
            } else {
                tween.from = target;
                tween.to = target;
            }
            let value = tween.sample(now);
            if (value - target).abs() > 0.1 {
                w.on_next_frame(|w, _| w.refresh());
                (value, tween)
            } else {
                (target, tween)
            }
        })
    })
}

impl Desktop {
    fn store_timer(&mut self) {
        self.layout.island_timer = self.island.snapshot(Local::now().timestamp_millis());
        self.save();
    }
    pub fn close_island(&mut self, window: &Window, cx: &mut Context<Self>) -> bool {
        let pos = window.mouse_position();
        self.island.suppress_hover = f32::from(pos.y) <= 30.
            && (f32::from(pos.x) - self.screen[0] * 0.5).abs()
                <= self.island.cap_width.get().max(126.) * 0.5;
        if self.island.no_motion || !theme::motion_enabled() {
            return false;
        }
        if self.island.closing.is_some() {
            return true;
        }
        let at = Instant::now();
        let from = self.island.progress(&self.original).0;
        self.island.closing = Some((at, from));
        self.island.hover = None;
        self.island.outside = None;
        let ms = close_ms(&self.original);
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(ms as u64))
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.panel == Panel::Island && d.island.closing.is_some_and(|(t, _)| t == at) {
                    let clipped = d.island.passive && !d.preview;
                    d.island.dismiss();
                    d.island.passive = false;
                    d.panel = Panel::Home;
                    d.sync_layer();
                    if clipped {
                        native::release_hover_clip(d.main_handle);
                    }
                    cx.notify();
                }
            });
        })
        .detach();
        cx.notify();
        true
    }
    pub fn pin_island(&mut self) {
        self.island.outside = None;
        if self.island.passive {
            self.island.passive = false;
            if !self.preview {
                native::release_hover_clip(self.main_handle);
                native::popup(self.main_handle, true);
            }
        }
    }
    pub fn check_island_hover(&mut self, cx: &mut Context<Self>) {
        if self.panel != Panel::Island || !self.island.passive || self.island.closing.is_some() {
            return;
        }
        if let Some(inside) = native::inside_island(self.main_handle, self.island_height())
            && inside == self.island.outside.is_some()
        {
            self.pointer_inside(inside, cx);
        }
    }
    fn pointer_inside(&mut self, inside: bool, cx: &mut Context<Self>) {
        self.island.outside = None;
        if inside || !self.island.passive || self.island.closing.is_some() {
            return;
        }
        let at = Instant::now();
        self.island.outside = Some(at);
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(1200))
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.panel == Panel::Island
                    && d.island.passive
                    && d.island.outside == Some(at)
                    && native::inside_island(d.main_handle, d.island_height()) != Some(true)
                {
                    native::forward(Action::Panel(Panel::Home), cx);
                }
            });
        })
        .detach();
    }
    pub fn island_press(&mut self) {
        self.island.hover = None;
    }
    pub(crate) fn island_screen(&self) -> Option<isize> {
        native::cursor_screen(&self.monitors)
            .or_else(native::overlay_screen)
            .or_else(|| {
                self.monitors
                    .iter()
                    .find(|m| m.screen.primary)
                    .map(|m| m.screen)
            })
            .map(|s| s.handle)
            .filter(|id| native::island_allowed(*id, self.layout.hide_island_with_menu))
    }
    fn island_hover(&mut self, yes: bool, window: &Window, cx: &mut Context<Self>) {
        self.island.hover = None;
        if !yes {
            self.island.suppress_hover = false;
        }
        if !yes
            || self.island.suppress_hover
            || self.layout.island_hover != Some(true)
            || self.panel != Panel::Home
            || self.menu.is_some()
            || native::button_pressed()
        {
            return;
        }
        let Some(origin) = self.island_screen() else {
            return;
        };
        let source = shell::hwnd(window).map(|hwnd| hwnd.0 as isize);
        let start = Instant::now();
        self.island.hover = Some(start);
        let delay = self.original.hover_delay;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(delay as u64))
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.island.hover != Some(start) {
                    return;
                }
                d.island.hover = None;
                if !d.preview {
                    if !source.is_some_and(native::hover_still_here) {
                        return;
                    }
                    native::sync_fullscreen(d, cx);
                }
                if d.island_screen() == Some(origin)
                    && d.panel == Panel::Home
                    && d.menu.is_none()
                    && d.layout.island_hover == Some(true)
                    && !native::button_pressed()
                {
                    d.island.passive = true;
                    native::forward(Action::Panel(Panel::Island), cx);
                }
            });
        })
        .detach();
    }
    fn update_song(&mut self, action: Option<usize>, cx: &mut Context<Self>) {
        if self.island.pending {
            // A background playback-status read must not eat a user click.
            if action.is_some() && self.island.queued_action.is_none() {
                self.island.queued_action = action;
            }
            return;
        }
        self.island.pending = true;
        cx.spawn(async move |weak, cx| {
            let song = cx.background_spawn(async move { media(action).ok() }).await;
            let _ = weak.update(cx, |d, cx| {
                d.island.pending = false;
                d.island.media_error = action.is_some() && song.is_none();
                let (song, mut clock) = match song {
                    Some((song, clock)) => (Some(song), clock),
                    None => (None, Default::default()),
                };
                clock.follow(
                    &d.island.lyrics.clock,
                    d.island.song.as_ref(),
                    song.as_ref(),
                );
                d.island.lyrics.clock = clock;
                let line_changed = d.island.lyrics.tick();
                if song != d.island.song {
                    if d.panel == Panel::Island
                        && d.island.selection.is_none()
                        && !d.island.has_timer()
                    {
                        d.island.tab = if song.is_some() { 0 } else { 1 };
                    }
                    let new_track = d
                        .island
                        .song
                        .as_ref()
                        .map(|s| (&s.source, &s.name, &s.artist))
                        != song.as_ref().map(|s| (&s.source, &s.name, &s.artist));
                    d.island.song = song;
                    d.island.spin = d.island.playing().then(Instant::now);
                    if !d.island.playing() {
                        d.island.meter = Default::default();
                    }
                    if new_track || (d.island.playing() && !d.island.lyrics.loaded()) {
                        d.load_lyrics(cx);
                    }
                    if new_track || (d.island.cover.is_none() && d.island.playing()) {
                        d.load_cover(cx);
                    }
                    d.refresh_media(cx);
                } else if line_changed || action.is_some() {
                    d.refresh_media(cx);
                }
                if let Some(next) = d.island.queued_action.take() {
                    d.update_song(Some(next), cx);
                }
            });
        })
        .detach();
    }
    pub fn update_island(&mut self, cx: &mut Context<Self>) -> bool {
        self.island.refresh = self.island.refresh.wrapping_add(1);
        if self.island.song.is_some() || self.island.refresh.is_multiple_of(2) {
            self.update_song(None, cx);
        }
        let s = &mut self.island;
        if s.deadline.is_some_and(|end| Instant::now() >= end) {
            s.completed = true;
            s.deadline = None;
            self.store_timer();
            self.report("计时结束");
            return true;
        }
        if self.panel == Panel::Island && s.tab == 3 {
            if let Some(now) = cpu_sample()
                && let Some(prev) = s.sample.replace(now)
            {
                let total = now[1].saturating_sub(prev[1]);
                let busy = total.saturating_sub(now[0].saturating_sub(prev[0]));
                s.cpu = (busy * 100).checked_div(total);
            }
            self.sample_charts(cx);
            return true;
        }
        s.deadline.is_some()
    }

    fn load_cover(&mut self, cx: &mut Context<Self>) {
        self.island.cover = None;
        self.island.record = None;
        let Some(track) = self.island.song.clone() else {
            return;
        };
        cx.spawn(async move |weak, cx| {
            let art = cx
                .background_spawn(async move {
                    use windows::Storage::Streams::DataReader;
                    let manager = GlobalSystemMediaTransportControlsSessionManager::RequestAsync()
                        .ok()?
                        .join()
                        .ok()?;
                    let player = manager.GetCurrentSession().ok()?;
                    let meta = player.TryGetMediaPropertiesAsync().ok()?.join().ok()?;
                    let source = player
                        .SourceAppUserModelId()
                        .map(|n| n.to_string_lossy())
                        .unwrap_or_default();
                    let name = meta.Title().ok()?.to_string();
                    let artist = meta.Artist().ok()?.to_string();
                    let stream = meta.Thumbnail().ok()?.OpenReadAsync().ok()?.join().ok()?;
                    let len = stream.Size().ok()?;
                    if !(1..=8388608).contains(&len) {
                        return None;
                    }
                    let reader = DataReader::CreateDataReader(&stream).ok()?;
                    if reader.LoadAsync(len as u32).ok()?.join().ok()? != len as u32 {
                        return None;
                    }
                    let mut bytes = vec![0; len as usize];
                    reader.ReadBytes(&mut bytes).ok()?;
                    let cover = art::png(&bytes)?;
                    let disc = record::disc(&cover);
                    Some((cover, disc, name, artist, source))
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if let Some((cover, disc, name, artist, source)) = art
                    && name == track.name
                    && artist == track.artist
                    && source == track.source
                    && d.island
                        .song
                        .as_ref()
                        .is_some_and(|s| s.source == source && s.name == name && s.artist == artist)
                {
                    d.island.cover = Some(cover);
                    d.island.record = disc;
                    d.refresh_media(cx);
                }
            });
        })
        .detach();
    }
    pub fn readout(&self) -> Div {
        let s = &self.island;
        let pending = self.pending_tasks();
        let (date, time) = self.clock.split_once("  ").unwrap_or(("", &self.clock));
        let date = if s.playing() && s.has_timer() && pending > 0 {
            date.split_inclusive('日').next().unwrap_or(date)
        } else {
            date
        };
        // Segoe UI has proportional digits. Reserve a stable time slot so
        // minute and second ticks never resize the capsule or its hit region.
        let clock_width = match (
            self.layout.experience.twelve_hour,
            self.layout.experience.seconds,
        ) {
            (false, false) => 32.,
            (false, true) => 49.,
            (true, false) => 56.,
            (true, true) => 73.,
        };
        let mut cap = div()
            .h(px(26.))
            .max_w(px(260.))
            .flex_none()
            .px(px(12.))
            .flex()
            .items_center()
            .justify_center()
            .gap(px(6.))
            .rounded_full()
            .bg(rgb(0x030305))
            .overflow_hidden()
            .text_color(rgb(0xffffff))
            .text_size(px(12.))
            .font_family("Segoe UI")
            .font_weight(FontWeight::SEMIBOLD)
            .whitespace_nowrap()
            .when(s.playing(), |v| {
                v.w(px(self.playing_cap_width()))
                    .px(px(6.))
                    .justify_between()
                    .child(s.record())
            })
            .when(!date.is_empty(), |v| {
                v.child(
                    div()
                        .flex_none()
                        .text_color(rgb(0xc2c2c9))
                        .font_weight(FontWeight::MEDIUM)
                        .text_size(px(11.))
                        .child(date.to_owned()),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(px(clock_width))
                    .flex()
                    .justify_center()
                    .child(time.to_owned()),
            );
        if self.layout.paused() {
            cap = cap.child(
                div()
                    .flex_none()
                    .text_color(rgb(0xc1b5ff))
                    .font_family("Segoe Fluent Icons")
                    .text_size(px(12.))
                    .child("\u{e708}"),
            );
        }
        let mut badge = div()
            .min_w_0()
            .flex()
            .items_center()
            .gap(px(5.))
            .border_l_1()
            .border_color(rgb(0x393939))
            .pl(px(7.));
        let activity = if s.has_timer() {
            badge = badge.child(
                div()
                    .size(px(6.))
                    .rounded_full()
                    .when(s.paused.is_some(), |a| {
                        a.border_1().border_color(rgb(0xc6c6c6))
                    })
                    .when(s.paused.is_none(), |a| a.bg(rgb(COLORS[s.preset]))),
            );
            Some(if s.completed {
                if s.preset == 0 {
                    "专注结束".into()
                } else {
                    "休息结束".into()
                }
            } else {
                s.time()
            })
        } else {
            None
        };
        if let Some(label) = activity {
            cap = cap.child(badge.child(div().min_w_0().truncate().child(label)))
        }
        if pending > 0 {
            cap = cap.child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(3.))
                    .text_size(px(11.))
                    .text_color(rgb(tasks::BLUE))
                    .child(glyph(Icon::ViewList, 13., rgb(tasks::BLUE)))
                    .child(tasks::count_label(pending)),
            );
        }
        cap.when(s.playing(), |v| v.child(s.wave()))
    }
    fn playing_cap_width(&self) -> f32 {
        let compact = self.layout.experience.no_date;
        let expanded = self.layout.experience.seconds || self.layout.experience.twelve_hour;
        let base: f32 = if self.island.has_timer() {
            260.
        } else if self.pending_tasks() > 0 {
            236.
        } else {
            200.
        };
        (base + if expanded { 36. } else { 0. } - if compact { 36. } else { 0. }).clamp(160., 260.)
    }
    pub(crate) fn island_cap_width(&self) -> Rc<Cell<f32>> {
        self.island.cap_width.clone()
    }
    /// The banner shares the capsule's background, hit bounds and width measurement.
    /// The date, active timer and playback state remain mounted throughout the transition.
    pub(crate) fn readout_with_message(&self, message: Option<native::MessageFrame>) -> Div {
        self.chat_readout(message, None)
    }

    fn open_chat_cue(&mut self, index: usize, w: &mut Window, cx: &mut Context<Self>) {
        use dock_apps::Messenger::{self, Feishu, WeChat, WeCom};
        let Some(&client) = [WeChat, WeCom, Feishu].get(index) else {
            return;
        };
        self.island_press();
        self.island.suppress_hover = true;
        // Use running applications only. A display name or a message body
        // never provides an executable or a command.
        let candidates = self
            .tasks
            .iter()
            .filter(|t| Messenger::from_path(&t.path) == Some(client) && dock_apps::main_window(t))
            .take(2)
            .cloned()
            .collect::<Vec<_>>();
        if let [task] = candidates.as_slice() {
            self.attention.open(&task.path, "");
            self.bring_to_front(task.clone(), cx);
        } else if candidates.is_empty() {
            let mut running = self
                .background
                .iter()
                .filter(|item| Messenger::from_path(&item.path) == Some(client));
            if let Some(target) = running.next().map(|item| item.path.clone())
                && running.next().is_none()
                && let Some(icon) = self.unique_tray_icon(&target)
            {
                self.attention.open(&target, "");
                self.native_restore(icon, target.clone(), target, cx);
            } else {
                self.toggle_popup(Panel::Notices, w, cx);
            }
        } else {
            self.toggle_popup(Panel::Notices, w, cx);
        }
        self.prune_island_messages(Instant::now(), cx);
    }

    fn chat_readout(
        &self,
        message: Option<native::MessageFrame>,
        interactive: Option<&Context<Self>>,
    ) -> Div {
        let cap = self.readout();
        let Some(native::MessageFrame { amounts, progress }) = message else {
            return cap;
        };
        let mut labels = div().flex().items_center().flex_none().h(px(19.));
        let mut width = 75. * progress;
        for (i, (name, k)) in ["微信", "企业微信", "飞书"]
            .into_iter()
            .zip(amounts)
            .enumerate()
        {
            if k <= 0. {
                continue;
            }
            let size = (name.chars().count() as f32 * 12. + 10.) * k;
            width += size;
            let field = div()
                .flex()
                .flex_none()
                .justify_center()
                .items_center()
                .h(px(21.))
                .w(px(size))
                .rounded(px(6.))
                .overflow_hidden()
                .opacity(k)
                .child(div().flex_none().child(name));
            #[cfg(test)]
            let field = if interactive.is_some() {
                field.on_children_prepainted(move |bounds, _, _| {
                    let mut values = CHAT_LABELS.get();
                    values[i] = bounds.first().map(|b| b.center());
                    CHAT_LABELS.set(values);
                })
            } else {
                field
            };
            labels = if let Some(cx) = interactive {
                labels.child(
                    field
                        .id(("message-app", i))
                        .cursor_pointer()
                        .hover(|d| d.bg(rgba(0xffffff30)))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|d, _, _, cx| {
                                d.island_press();
                                cx.stop_propagation()
                            }),
                        )
                        .on_click(cx.listener(move |d, ev: &ClickEvent, w, cx| {
                            if !ev.modifiers().alt {
                                cx.stop_propagation();
                                d.open_chat_cue(i, w, cx);
                            }
                        })),
                )
            } else {
                labels.child(field)
            };
        }
        div()
            .flex_none()
            .flex()
            .h(px(26.))
            .items_center()
            .bg(rgb(0x030305))
            .rounded_full()
            .overflow_hidden()
            .child(cap)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .w(px(width))
                    .h(px(24.))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .font_family("Microsoft YaHei UI")
                    .font_weight(FontWeight::MEDIUM)
                    .text_size(px(12.))
                    .text_color(rgb(0xffffff))
                    .child(
                        div()
                            .flex_none()
                            .w(px(18.))
                            .h(px(15.))
                            .flex()
                            .items_center()
                            .justify_end()
                            .border_l_1()
                            .border_color(rgb(0x39393e))
                            .opacity(progress)
                            .child(
                                div()
                                    .flex_none()
                                    .size(px(7.))
                                    .rounded_full()
                                    .bg(rgb(0xff453a)),
                            ),
                    )
                    .child(labels)
                    .child(
                        div()
                            .flex_none()
                            .text_color(rgb(0xd6d6da))
                            .opacity(progress)
                            .child("· 新消息"),
                    ),
            )
    }

    pub fn island_cap(
        &self,
        message: Option<native::MessageFrame>,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let width = self.island_cap_width();
        self.chat_readout(message, Some(cx))
            .id("clock")
            .occlude()
            .cursor_pointer()
            .relative()
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, _, _| width.set(b.size.width.into()),
                )
                .absolute()
                .inset_0(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    d.island_press();
                    cx.stop_propagation()
                }),
            )
            .on_hover(cx.listener(move |d, yes: &bool, w, cx| {
                if message.is_some() && *yes {
                    d.island_press();
                } else {
                    d.island_hover(*yes, w, cx);
                }
            }))
            .on_click(cx.listener(|d, event: &ClickEvent, w, cx| {
                if event.modifiers().alt {
                    d.island.suppress_hover = true;
                    d.quiet_notifications(!d.layout.paused(), cx);
                } else {
                    d.toggle_popup(Panel::Island, w, cx);
                }
            }))
    }
    fn switch_tab(&mut self, i: usize, cx: &mut Context<Self>) {
        if !self.input.read(cx).text().is_empty() {
            self.clear(cx);
        }
        self.island.select(i);
        self.input_error = None;
        let placeholder = if self.island.showing_tasks() {
            "添加待办事项，回车保存"
        } else {
            "搜索剪贴板"
        };
        self.input
            .update(cx, |input, cx| input.set_placeholder(placeholder, cx));
        if i == 4 {
            self.read_clip(self.island.history.failed, cx)
        }
        if i == 3 {
            self.sample_charts(cx)
        }
        cx.notify();
    }
    pub(crate) fn clear_island_history(&mut self) {
        self.island.history.confirm = false;
        self.island.history.generation = self.island.history.generation.wrapping_add(1);
        self.island.history.seq = Some(transfer::sequence());
        self.island.history.items.retain(|(_, pinned)| *pinned);
    }
    pub(crate) fn refresh_clipboard_tab(&mut self, cx: &mut Context<Self>) {
        let s = &self.island;
        if self.panel != Panel::Island
            || s.tab != 4
            || s.passive
            || s.closing.is_some()
            || s.history.busy
        {
            return;
        }
        if !s.history.visible || s.history.seq != Some(transfer::sequence()) {
            self.read_clip(!s.history.visible && s.history.failed, cx);
        }
    }

    fn read_clip(&mut self, force: bool, cx: &mut Context<Self>) {
        let h = &mut self.island.history;
        h.visible = true;
        if h.busy || (!force && h.seq == Some(transfer::sequence())) {
            return;
        }
        h.busy = true;
        let generation = h.generation;
        cx.spawn(async move |weak, cx| {
            let result = cx.background_spawn(async { transfer::read() }).await;
            let _ = weak.update(cx, |d, cx| {
                let s = &mut d.island;
                let h = &mut s.history;
                h.busy = false;
                if generation != h.generation
                    || d.panel != Panel::Island
                    || s.tab != 4
                    || !h.visible
                    || s.passive
                    || s.closing.is_some()
                {
                    return;
                }
                h.failed = result.is_err();
                if let Ok((seq, value)) = result {
                    h.seq = Some(seq);
                    if let Some(value) = value {
                        h.remember(value)
                    }
                } else {
                    h.seq = Some(transfer::sequence());
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn island_height(&self) -> f32 {
        let s = &self.island;
        let height: f32 = match s.tab {
            0 => 160.,
            1 => self.calendar_height(),
            2 => 399.,
            3 => 448.,
            4 if s.history.visible && !s.history.items.is_empty() => {
                (170. + 52. * s.history.items.len() as f32).clamp(230., 490.)
            }
            4 => 309.,
            tasks::TAB => self.island_tasks_height(),
            _ if s.files.is_empty() => 309.,
            _ => (180. + 56. * s.files.len() as f32).min(506.),
        };
        height.min(self.screen[1] - 12.)
    }
    pub fn island_view(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let message = native::overlay_screen().and_then(|m| self.island_message(m.handle, w));
        let s = &self.island;
        let (k, opacity, moving) = s.progress(&self.original);
        if moving {
            w.on_next_frame(|w, _| w.refresh())
        }
        let measured = s.cap_width.clone();
        let cap = if s.cap_width.get() > 0. {
            s.cap_width.get()
        } else {
            126.
        };
        let height = self.island_height();
        let width = cap + (520. - cap) * k;
        let animate = !s.no_motion && !crate::motion::reduced(cx);
        let body_height = displayed_height(height, w, animate);
        let h = 26. + (body_height - 26.) * k;
        let tab_opacity = motion::enter(
            ("island-tab-in", s.tab),
            if animate { 135 } else { 0 },
            w,
            cx,
        );
        let mut tabs = div()
            .flex()
            .items_center()
            .flex_none()
            .gap(px(2.))
            .p(px(3.))
            .rounded_full()
            .border_1()
            .border_color(rgba(0xffffff0c))
            .bg(rgba(0xffffff0c))
            .h(px(38.));
        for (i, title, icon, accent) in [
            (0, "音乐", Icon::KfMusic, 0xff8ca6),
            (1, "日历", Icon::Calendar, 0xff877c),
            (tasks::TAB, "待办", Icon::ViewList, tasks::BLUE),
            (2, "专注", Icon::Clock, 0xffbd73),
            (3, "性能", Icon::Bolt, 0x7fe0bc),
            (4, "剪贴板", Icon::Paste, 0xc0abff),
            (5, "中转站", Icon::Tray, 0x83d3ff),
        ] {
            let selected = s.tab == i;
            let button = div()
                .id(("island-tab", i))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .flex_grow(1.)
                .gap(px(4.))
                .h(px(30.))
                .px(px(5.))
                .text_size(px(12.))
                .whitespace_nowrap()
                .cursor_pointer()
                .text_color(rgb(0xb9bac1))
                .when(selected, |b| {
                    b.bg(linear_gradient(
                        180.,
                        linear_color_stop(rgb(0x424248), 0.),
                        linear_color_stop(rgb(0x303036), 1.),
                    ))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(rgb(0xffffff))
                })
                .when(!selected, |b| {
                    b.hover(|b| b.bg(rgba(0xffffff11)).text_color(rgb(0xffffff)))
                })
                .on_click(cx.listener(move |d, _, w, cx| {
                    d.pin_island();
                    if d.island.tab != i || (i == 4 && !d.island.history.visible) {
                        d.switch_tab(i, cx);
                    }
                    if i == tasks::TAB {
                        w.focus(&d.input.focus_handle(cx), cx);
                    } else if i != 4 {
                        w.focus(&d.focus, cx);
                    }
                }))
                .child(glyph(
                    icon,
                    15.,
                    rgb(if selected { accent } else { 0xaaaab2 }),
                ))
                .child(title);
            tabs = tabs.child(button);
        }
        #[cfg(test)]
        let tabs = tabs.on_children_prepainted(|buttons, _, _| {
            TASK_TAB.set(buttons.get(2).map(|rect| rect.center()));
        });
        let tab = s.tab;
        let body = match tab {
            0 => self.activity(cx),
            1 => self.island_calendar(cx),
            2 => self.pomodoro(cx),
            3 => self.performance(w, cx),
            4 => self.clipboard_view(w, cx),
            tasks::TAB => self.island_tasks(w, cx),
            _ => self.shelf(cx),
        };
        let details = div()
            .absolute()
            .w(px(520.))
            .left(px((width - 520.) * 0.5))
            .top(px(26.))
            .h(px(height - 26.))
            .pt(px(8.))
            .px(px(16.))
            .pb(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .opacity(opacity)
            .child(tabs)
            .child(
                div()
                    .id(("island-body", tab))
                    .flex_1()
                    .min_h_0()
                    .opacity(tab_opacity)
                    .overflow_y_scroll()
                    .child(body),
            );
        div()
            .id("island")
            .absolute()
            .top(px(3.5))
            .left(px((self.screen[0] - width) * 0.5))
            .w(px(width))
            .h(px(h))
            .rounded(px(13. + 14. * k))
            .overflow_hidden()
            .occlude()
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0x030305), 0.),
                linear_color_stop(rgb(0x111114), 1.),
            ))
            .text_color(rgb(0xffffff))
            .text_size(px(13.))
            .on_hover(cx.listener(|d, in_view: &bool, _, cx| d.pointer_inside(*in_view, cx)))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|d, _, _, cx| {
                    d.pin_island();
                    cx.stop_propagation()
                }),
            )
            .on_drop(cx.listener(|d, p: &ExternalPaths, _, cx| {
                if !desktop_kit::shell::accepts_paths(p.paths()) {
                    return;
                }
                d.pin_island();
                d.island.select(5);
                d.island.add(p.0.iter().cloned());
                cx.notify()
            }))
            // A drag over a passive island must leave the user's source window
            // active. Only a completed drop may promote the shelf to a popup.
            .on_drag_move::<ExternalPaths>(desktop_kit::shell::path_feedback)
            .drag_over::<ExternalPaths>(|s, _, _, _| s.border_2().border_color(rgb(0xa7e8cc)))
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px((width - 520.) * 0.5))
                    .w(px(520.))
                    .flex()
                    .justify_center()
                    .child(
                        self.readout_with_message(message)
                            .id("collapse-island")
                            .relative()
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |b, _, _, _| measured.set(b.size.width.into()),
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .cursor_pointer()
                            .on_click(cx.listener(|d, event: &ClickEvent, w, cx| {
                                if event.modifiers().alt {
                                    d.quiet_notifications(!d.layout.paused(), cx)
                                } else {
                                    d.back(w, cx)
                                }
                            })),
                    ),
            )
            .child(details)
            .into_any_element()
    }
}
#[cfg(test)]
mod tests {
    use super::State;
    #[test]
    fn rapid_tab_changes_keep_a_continuous_height() {
        use super::{Duration, Instant, Resize};
        let start = Instant::now();
        let mut tween = Resize {
            from: 160.,
            to: 490.,
            start,
        };
        let turn = start + Duration::from_millis(60);
        let mid = tween.sample(turn);
        assert!((160.0..490.).contains(&mid));
        tween.retarget(244., turn);
        assert!((mid - tween.sample(turn)).abs() < 0.01);
        assert_eq!(tween.sample(turn + Duration::from_millis(200)), 244.);
    }
    #[test]
    fn pause_and_resume_preserve_duration() {
        let mut s = State::default();
        assert_eq!(s.time(), "25:00");
        s.toggle();
        s.toggle();
        assert!(s.paused.is_some());
        s.open();
        assert_eq!(s.tab, 2);
        s.toggle();
        assert!(s.deadline.is_some());
        s.reset();
        assert_eq!(s.time(), "25:00");
    }
}
