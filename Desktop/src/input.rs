mod icons;
use crate::art::Picture;
use parking_lot::Mutex;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        System::{
            Com::{CLSCTX_INPROC_SERVER, CoCreateInstance, CoTaskMemFree},
            SystemInformation::GetTickCount,
        },
        UI::{
            Input::{
                Ime::ImmGetDefaultIMEWnd,
                KeyboardAndMouse::{GetKeyboardLayout, GetLastInputInfo, LASTINPUTINFO},
            },
            TextServices::*,
            WindowsAndMessaging::*,
        },
    },
    core::{GUID, Interface},
};

fn services() -> windows::core::Result<(ITfInputProcessorProfiles, ITfInputProcessorProfileMgr)> {
    let profiles: ITfInputProcessorProfiles =
        unsafe { CoCreateInstance(&CLSID_TF_InputProcessorProfiles, None, CLSCTX_INPROC_SERVER)? };
    let manager = profiles.cast()?;
    Ok((profiles, manager))
}
fn language(id: u16) -> String {
    match id & 0x3ff {
        4 => "中文".into(),
        9 => "English".into(),
        17 => "日本語".into(),
        18 => "한국어".into(),
        _ => format!("{id:04X}"),
    }
}
fn description(
    profiles: &ITfInputProcessorProfiles,
    profile: &TF_INPUTPROCESSORPROFILE,
) -> Option<String> {
    if profile.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT {
        return None;
    }
    let name = unsafe {
        profiles.GetLanguageProfileDescription(&profile.clsid, profile.langid, &profile.guidProfile)
    }
    .ok()?
    .to_string();
    if name.is_empty() {
        return None;
    }
    Some(name)
}
fn mode(activity: Activity) -> Option<bool> {
    let ime = unsafe { ImmGetDefaultIMEWnd(activity.window) };
    if ime.is_invalid() {
        return None;
    }
    let read = |flag| {
        if !activity.current() {
            return None;
        }
        let mut value = 0;
        let status = unsafe {
            SendMessageTimeoutW(
                ime,
                WM_IME_CONTROL,
                WPARAM(flag),
                LPARAM(0),
                SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
                20,
                Some(&mut value),
            )
        };
        (status.0 != 0).then_some(value)
    };
    const IMC_GETOPENSTATUS: usize = 5;
    const IMC_GETCONVERSIONMODE: usize = 1;
    let open = read(IMC_GETOPENSTATUS)?;
    Some(
        open != 0
            && read(IMC_GETCONVERSIONMODE)?
                & windows::Win32::UI::Input::Ime::IME_CMODE_NATIVE.0 as usize
                != 0,
    )
}
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
pub(crate) struct Key {
    lang: u16,
    class: GUID,
    profile: GUID,
    layout: usize,
}
impl From<&TF_INPUTPROCESSORPROFILE> for Key {
    fn from(p: &TF_INPUTPROCESSORPROFILE) -> Self {
        Self {
            lang: p.langid,
            class: p.clsid,
            profile: p.guidProfile,
            layout: if p.dwProfileType == TF_PROFILETYPE_KEYBOARDLAYOUT {
                p.hkl.0 as usize
            } else {
                0
            },
        }
    }
}

fn active_key() -> Option<Key> {
    let (_, manager) = services().ok()?;
    active_profile_key(&manager)
}

fn active_profile_key(manager: &ITfInputProcessorProfileMgr) -> Option<Key> {
    let mut p = TF_INPUTPROCESSORPROFILE::default();
    unsafe {
        manager
            .GetActiveProfile(&GUID_TFCAT_TIP_KEYBOARD, &mut p)
            .ok()?
    };
    (p.langid != 0
        && matches!(
            p.dwProfileType,
            TF_PROFILETYPE_KEYBOARDLAYOUT | TF_PROFILETYPE_INPUTPROCESSOR
        ))
    .then(|| Key::from(&p))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Reading {
    lang: u16,
    key: Option<Key>,
    native: Option<bool>,
}

fn artwork(monitor: &Mutex<Monitor>, key: Key) -> icons::Artwork {
    if let Some(art) = monitor.lock().artwork.get(&key) {
        return art.clone();
    }
    // Resource extraction may touch a provider's DLL. Never hold the
    // mailbox across I/O, even when the user explicitly opens the menu.
    let loaded = icons::Artwork::load(key);
    monitor.lock().artwork.entry(key).or_insert(loaded).clone()
}

fn needs_mode(provider: Option<(Key, icons::Artwork)>) -> bool {
    // Plain keyboard layouts also use the language badge, but they do not
    // identify a specific IME to which we can safely send a mode request.
    provider.is_some_and(|(key, art)| {
        key.lang & 0x3ff == 4 && key.class != GUID::zeroed() && key.layout == 0 && art.system
    })
}

fn read(activity: Activity, monitor: &Mutex<Monitor>) -> Option<Reading> {
    let lang = activity.layout as u16;
    let key = active_key().filter(|k| k.lang == lang);
    if !activity.current() {
        return None;
    }
    // Resolve a provider on first sight, before contacting its IME window.
    // An unknown profile can't safely be assumed to be a built-in IME.
    let provider = key.map(|key| (key, artwork(monitor, key)));
    let native = if needs_mode(provider) && activity.current() {
        mode(activity)
    } else {
        None
    };
    activity.current().then_some(Reading { lang, key, native })
}

fn caption(lang: u16, native: Option<bool>) -> String {
    match lang & 0x3ff {
        4 if native == Some(false) => "英".into(),
        4 => "中".into(),
        9 => "英".into(),
        17 => "あ".into(),
        18 => "한".into(),
        _ => language(lang).chars().take(2).collect(),
    }
}

#[derive(Default)]
pub struct Indicator {
    current: Option<Reading>,
    artwork: HashMap<Key, icons::Artwork>,
    monitor: std::sync::Arc<Mutex<Monitor>>,
}

impl Indicator {
    pub(crate) fn take_probes(&mut self) -> u32 {
        std::mem::take(&mut self.monitor.lock().probes)
    }

    pub(crate) fn apply_pending(&mut self) -> bool {
        let mut monitor = self.monitor.lock();
        let Some(next) = monitor.pending.take() else {
            return false;
        };
        if let Some(key) = next.key
            && let Some(art) = monitor.artwork.get(&key)
        {
            self.artwork.entry(key).or_insert_with(|| art.clone());
        }
        drop(monitor);
        self.update(next)
    }

    fn update(&mut self, mut next: Reading) -> bool {
        if let Some(prev) = self.current.filter(|p| p.lang == next.lang) {
            next.key = next.key.or(prev.key);
            if next.key == prev.key {
                next.native = next.native.or(prev.native);
            }
        }
        if self.current == Some(next) {
            return false;
        }
        self.current = Some(next);
        true
    }

    pub fn sources(&mut self) -> Vec<(String, TF_INPUTPROCESSORPROFILE)> {
        let entries = choices();
        for (_, p) in &entries {
            let key = Key::from(p);
            self.artwork
                .entry(key)
                .or_insert_with(|| artwork(&self.monitor, key));
        }
        self.apply_pending();
        entries
    }

    pub fn selected(&mut self, p: &TF_INPUTPROCESSORPROFILE) {
        // Do not replace a manual selection with an older sample.
        self.monitor.lock().invalidate();
        self.update(Reading {
            lang: p.langid,
            key: Some(p.into()),
            native: None,
        });
    }

    pub fn badge(&self) -> gpui::AnyElement {
        use gpui::{prelude::*, *};
        let Some(now) = self.current else {
            return keyboard_symbol();
        };
        if let Some(art) = now
            .key
            .and_then(|k| self.artwork.get(&k))
            .filter(|art| !art.system)
        {
            return art.icon.as_ref().map(icon).unwrap_or_else(keyboard_symbol);
        }
        div()
            .min_w(px(19.))
            .h(px(17.))
            .px(px(3.))
            .flex()
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .bg(rgba(0xffffffeb))
            .text_color(rgb(0x25272b))
            .font_weight(FontWeight::BOLD)
            .text_size(px(11.5))
            .child(caption(now.lang, now.native))
            .into_any_element()
    }
}

fn icon(image: &Picture) -> gpui::AnyElement {
    use gpui::{prelude::*, *};
    img(image.clone())
        .size(px(crate::tray::ICON_SIZE))
        .flex_none()
        .object_fit(ObjectFit::Contain)
        .into_any_element()
}

fn keyboard_symbol() -> gpui::AnyElement {
    use gpui::{prelude::*, *};
    div()
        .font_family("Segoe Fluent Icons")
        .text_size(px(15.))
        .child("\u{e765}")
        .into_any_element()
}

// A single independent observer, as in MAC UI's Input Profile Monitor.
// Keep only the newest change. Never hold the mailbox while calling COM or
// sending messages to another process.
#[derive(Default)]
struct Monitor {
    last: Option<Reading>,
    pending: Option<Reading>,
    probes: u32,
    generation: u64,
    artwork: HashMap<Key, icons::Artwork>,
}
impl Monitor {
    fn publish(&mut self, generation: u64, sample: Option<Reading>) {
        self.probes = self.probes.saturating_add(1);
        if self.generation != generation {
            return;
        }
        if sample.is_some() && self.last != sample {
            self.last = sample;
            self.pending = sample;
        }
    }
    fn invalidate(&mut self) {
        self.generation = self.generation.wrapping_add(1);
        self.pending = None;
        self.last = None;
    }
}

const QUIET_MS: u32 = 350;
const IDLE_REFRESH: Duration = Duration::from_secs(15);

fn quiet(now: u32, last_input: u32) -> bool {
    // A future/invalid timestamp is not evidence of idleness. Allow the
    // normal wrap of the 32-bit tick counter.
    (QUIET_MS..=i32::MAX as u32).contains(&now.wrapping_sub(last_input))
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Activity {
    window: HWND,
    thread: u32,
    layout: usize,
    last_input: u32,
}

impl Activity {
    fn idle() -> Option<Self> {
        let mut input = LASTINPUTINFO {
            cbSize: size_of::<LASTINPUTINFO>() as u32,
            ..Default::default()
        };
        unsafe {
            if !GetLastInputInfo(&mut input).as_bool() || !quiet(GetTickCount(), input.dwTime) {
                return None;
            }
            let window = GetForegroundWindow();
            if window.is_invalid() {
                return None;
            }
            let thread = GetWindowThreadProcessId(window, None);
            if thread == 0 {
                return None;
            }
            let layout = GetKeyboardLayout(thread).0 as usize;
            (layout as u16 != 0).then_some(Self {
                window,
                thread,
                layout,
                last_input: input.dwTime,
            })
        }
    }

    fn current(self) -> bool {
        // A slow TSF query can span a whole burst of typing and end in
        // another quiet period, even with the same foreground window.
        Self::idle() == Some(self)
    }
}

#[derive(Default)]
struct Schedule {
    previous: Option<(Activity, u64, Instant)>,
}

impl Schedule {
    fn due(&mut self, activity: Activity, generation: u64, now: Instant) -> bool {
        // Keep a slow fallback for programmatic profile changes without
        // input or a change in keyboard layout.
        if self.previous.is_some_and(|(last, revision, at)| {
            last == activity && revision == generation && now.duration_since(at) < IDLE_REFRESH
        }) {
            return false;
        }
        self.previous = Some((activity, generation, now));
        true
    }
}

impl Indicator {
    pub(crate) fn watch(&self) {
        use windows::Win32::System::Com::{COINIT_MULTITHREADED, CoInitializeEx, CoUninitialize};
        let target = std::sync::Arc::downgrade(&self.monitor);
        let worker = std::thread::Builder::new()
            .name("input-profile".into())
            .spawn(move || {
                let initialized = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.is_ok();
                let mut schedule = Schedule::default();
                while let Some(monitor) = target.upgrade() {
                    if let Some(activity) = Activity::idle() {
                        let generation = monitor.lock().generation;
                        if schedule.due(activity, generation, Instant::now()) {
                            let reading = read(activity, &monitor);
                            monitor.lock().publish(generation, reading);
                        }
                    }
                    drop(monitor);
                    std::thread::sleep(Duration::from_secs(1));
                }
                if initialized {
                    unsafe { CoUninitialize() };
                }
            });
        if let Err(e) = worker {
            crate::diagnostics::io_error("input.monitor", &e);
        } else {
            crate::diagnostics::info(
                "input.monitor",
                format_args!(
                    "interval_ms=1000 quiet_ms={QUIET_MS} idle_refresh_ms={}",
                    IDLE_REFRESH.as_millis()
                ),
            );
        }
    }
}

pub fn active(profile: &TF_INPUTPROCESSORPROFILE) -> bool {
    profile.dwFlags & TF_IPP_FLAG_ACTIVE != 0
}
/// Store only the identity, not a stale layout handle or a COM interface.
/// The foreground thread resolves and activates the current profile on click.
pub(crate) struct Source {
    pub key: Key,
    pub name: String,
    pub language: String,
    pub selected: bool,
    pub default: Option<Key>,
}
fn default_source(profiles: &ITfInputProcessorProfiles, lang: u16) -> Option<Key> {
    let mut key = Key {
        lang,
        ..Default::default()
    };
    unsafe {
        profiles
            .GetDefaultLanguageProfile(
                lang,
                &GUID_TFCAT_TIP_KEYBOARD,
                &mut key.class,
                &mut key.profile,
            )
            .ok()?;
    }
    Some(key)
}
pub(crate) fn installed() -> Vec<Source> {
    let Ok((profiles, manager)) = services() else {
        return vec![];
    };
    let current = active_profile_key(&manager);
    enabled_profiles(&profiles, &manager)
        .into_iter()
        .map(|profile| {
            let key = Key::from(&profile);
            Source {
                name: description(&profiles, &profile).unwrap_or_else(|| language(profile.langid)),
                language: language(profile.langid),
                key,
                selected: current.map_or_else(|| active(&profile), |now| key == now),
                default: if profile.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR {
                    default_source(&profiles, profile.langid)
                } else {
                    None
                },
            }
        })
        .collect()
}
pub(crate) fn choose_source(key: Key) -> Result<TF_INPUTPROCESSORPROFILE, String> {
    let (profiles, manager) = services().map_err(|e| e.to_string())?;
    let target = enabled_profiles(&profiles, &manager)
        .into_iter()
        .find(|p| Key::from(p) == key)
        .ok_or("输入法已不可用，请刷新")?;
    if !cfg!(test) {
        activate(&profiles, &manager, &target).map_err(|e| e.to_string())?;
    }
    Ok(target)
}
pub(crate) fn default_for_language(expected: Key, key: Key) -> Result<(), String> {
    let (profiles, manager) = services().map_err(|e| e.to_string())?;
    if expected.lang != key.lang
        || default_source(&profiles, key.lang) != Some(expected)
        || !enabled_profiles(&profiles, &manager)
            .iter()
            .any(|p| p.dwProfileType == TF_PROFILETYPE_INPUTPROCESSOR && Key::from(p) == key)
    {
        return Err("语言或输入法已更改，请先刷新".into());
    }
    if !cfg!(test) {
        unsafe { profiles.SetDefaultLanguageProfile(key.lang, &key.class, &key.profile) }
            .map_err(|e| e.to_string())?;
        if default_source(&profiles, key.lang) != Some(key) {
            return Err("系统未应用此默认输入法".into());
        }
    }
    Ok(())
}
pub fn choices() -> Vec<(String, TF_INPUTPROCESSORPROFILE)> {
    let Ok((profiles, manager)) = services() else {
        return vec![];
    };
    enabled_profiles(&profiles, &manager)
        .into_iter()
        .map(|p| {
            let name = description(&profiles, &p).unwrap_or_else(|| language(p.langid));
            (name, p)
        })
        .collect()
}

fn enabled_profiles(
    profiles: &ITfInputProcessorProfiles,
    manager: &ITfInputProcessorProfileMgr,
) -> Vec<TF_INPUTPROCESSORPROFILE> {
    let mut languages = std::ptr::null_mut();
    let mut len = 0;
    if unsafe { profiles.GetLanguageList(&mut languages, &mut len) }.is_err() || languages.is_null()
    {
        return vec![];
    }
    let languages = unsafe {
        let ids = std::slice::from_raw_parts(languages, len as usize).to_vec();
        CoTaskMemFree(Some(languages.cast()));
        ids
    };
    let mut out = Vec::new();
    for lang in languages {
        let Ok(list) = (unsafe { manager.EnumProfiles(lang) }) else {
            continue;
        };
        loop {
            let mut one = [TF_INPUTPROCESSORPROFILE::default()];
            let mut count = 0;
            if unsafe { list.Next(&mut one, &mut count) }.is_err() || count == 0 {
                break;
            }
            let p = one[0];
            if p.dwFlags & TF_IPP_FLAG_ENABLED == 0
                || p.dwProfileType != TF_PROFILETYPE_KEYBOARDLAYOUT
                    && p.catid != GUID_TFCAT_TIP_KEYBOARD
            {
                continue;
            }
            out.push(p);
        }
    }
    out
}
pub fn popup(
    indicator: &Indicator,
    menu: &crate::Menu,
    [sw, sh]: [f32; 2],
    cx: &gpui::Context<crate::Desktop>,
) -> gpui::AnyElement {
    use crate::{Action, glass, theme};
    use gpui::{prelude::*, *};
    let width = 252.;
    let x = (menu.pos[0] - width * 0.5).clamp(8., (sw - width - 8.).max(8.));
    let mut panel = glass::panel(18.)
        .absolute()
        .left(px(x))
        .top(px(37.))
        .w(px(width))
        .p(px(6.))
        .text_size(px(13.))
        .font_weight(FontWeight::MEDIUM)
        .on_mouse_down_out(cx.listener(|d, e: &MouseDownEvent, _, cx| {
            if d.preview && e.position.y < px(33.) {
                return;
            }
            d.menu = None;
            d.sync_layer();
            cx.notify();
        }))
        .id("input-sources")
        .max_h(px((sh - 54.).max(60.)))
        .overflow_y_scroll();
    let mut grouped = false;
    for (index, (label, action)) in menu.items.iter().enumerate() {
        let mut row = div()
            .id(("input-method", index))
            .h(px(33.))
            .px(px(7.))
            .rounded(px(10.))
            .flex()
            .gap(px(8.))
            .items_center()
            .cursor_pointer()
            .hover(|s| s.bg(theme::signal()).text_color(rgb(0xffffff)));
        let mut check = div()
            .w(px(13.))
            .flex_none()
            .font_family("Segoe Fluent Icons")
            .text_size(px(12.));
        if let Action::Keyboard(profile) = action {
            let key = Key::from(profile.as_ref());
            if indicator
                .current
                .and_then(|r| r.key)
                .map_or_else(|| active(profile), |k| k == key)
            {
                check = check.child("\u{e73e}");
            }
            let badge = indicator
                .artwork
                .get(&key)
                .and_then(|art| art.icon.as_ref())
                .map(icon)
                .unwrap_or_else(keyboard_symbol);
            row = row.child(check).child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .flex()
                    .justify_center()
                    .items_center()
                    .child(badge),
            );
        } else {
            if (!grouped && index > 0) || (grouped && matches!(action, Action::Page(_))) {
                panel = panel.child(
                    div()
                        .mx(px(9.))
                        .my(px(4.))
                        .h(px(1.))
                        .bg(theme::line_strong()),
                );
            }
            grouped = true;
            let symbol = match action {
                Action::Page(_) => "\u{e713}",
                Action::Open(path) if path.ends_with("osk.exe") => "\u{e765}",
                _ => "\u{e76e}",
            };
            row = row.child(check).child(
                div()
                    .w(px(20.))
                    .text_center()
                    .font_family("Segoe Fluent Icons")
                    .child(symbol),
            );
        }
        let selected = action.clone();
        panel = panel.child(
            row.child(div().min_w_0().truncate().child(label.clone()))
                .on_click(cx.listener(move |d, _, w, cx| d.dispatch(selected.clone(), w, cx))),
        );
    }
    panel.into_any_element()
}
fn next_source(count: usize, current: Option<usize>, reverse: bool) -> Option<usize> {
    if count < 2 {
        return None;
    }
    Some(match (current, reverse) {
        (Some(0) | None, true) => count - 1,
        (Some(index), true) => index - 1,
        (Some(index), false) => (index + 1) % count,
        (None, false) => 0,
    })
}

fn cycle_target(
    entries: &[TF_INPUTPROCESSORPROFILE],
    current_key: Option<Key>,
    reverse: bool,
) -> Option<&TF_INPUTPROCESSORPROFILE> {
    let current = current_key
        .and_then(|key| entries.iter().position(|p| Key::from(p) == key))
        .or_else(|| entries.iter().position(active));
    next_source(entries.len(), current, reverse).map(|index| &entries[index])
}

pub fn cycle(reverse: bool) -> windows::core::Result<()> {
    // Stay on the requesting thread, but avoid creating a separate TSF
    // service for each step or resolving menu labels on Win+Space.
    let (profiles, manager) = services()?;
    let entries = enabled_profiles(&profiles, &manager);
    if entries.len() < 2 {
        return Ok(());
    }
    if let Some(target) = cycle_target(&entries, active_profile_key(&manager), reverse) {
        activate(&profiles, &manager, target)?;
    }
    Ok(())
}

pub fn select(p: &TF_INPUTPROCESSORPROFILE) -> windows::core::Result<()> {
    let (profiles, manager) = services()?;
    activate(&profiles, &manager, p)
}

fn activate(
    profiles: &ITfInputProcessorProfiles,
    manager: &ITfInputProcessorProfileMgr,
    p: &TF_INPUTPROCESSORPROFILE,
) -> windows::core::Result<()> {
    unsafe {
        profiles.ChangeCurrentLanguage(p.langid)?;
        manager.ActivateProfile(
            p.dwProfileType,
            p.langid,
            &p.clsid,
            &p.guidProfile,
            p.hkl,
            TF_IPPMF_FORPROCESS | TF_IPPMF_FORSESSION,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn continuous_typing_never_queries_the_editor() {
        for start in [0, u32::MAX - 100, u32::MAX] {
            for age in 0..350 {
                assert!(!quiet(start.wrapping_add(age), start));
            }
            assert!(quiet(start.wrapping_add(350), start));
            assert!(!quiet(start, start.wrapping_add(1)));
        }
    }

    #[test]
    fn unchanged_foreground_has_four_probes_per_idle_minute() {
        let activity = Activity {
            window: HWND::default(),
            thread: 1,
            layout: 0x804,
            last_input: 100,
        };
        let start = Instant::now();
        let mut schedule = Schedule::default();
        let probes: Vec<_> = (0..60)
            .filter(|&sec| schedule.due(activity, 0, start + Duration::from_secs(sec)))
            .collect();
        assert_eq!(probes, [0, 15, 30, 45]);
        let mut now = start + Duration::from_secs(59);
        for change in [
            Activity {
                window: HWND(std::ptr::dangling_mut()),
                ..activity
            },
            Activity {
                thread: 2,
                ..activity
            },
            Activity {
                layout: 0x10804,
                ..activity
            },
            Activity {
                last_input: 101,
                ..activity
            },
        ] {
            now += Duration::from_secs(1);
            assert!(schedule.due(change, 0, now));
            assert!(!schedule.due(change, 0, now));
            now += Duration::from_secs(1);
            assert!(schedule.due(activity, 0, now));
        }
        assert!(schedule.due(activity, 1, now));
        assert!(!schedule.due(activity, 1, now));
    }

    #[test]
    fn unknown_and_third_party_profiles_never_request_conversion_mode() {
        let system = icons::Artwork {
            system: true,
            icon: None,
        };
        let third_party = icons::Artwork {
            system: false,
            icon: None,
        };
        let key = Key {
            lang: 0x804,
            class: GUID::from_u128(1),
            ..Default::default()
        };
        let layout = Key {
            lang: 0x804,
            layout: 0x804,
            ..Default::default()
        };
        let english = Key { lang: 0x409, ..key };
        assert!(needs_mode(Some((key, system.clone()))));
        assert!(!needs_mode(Some((english, system.clone()))));
        assert!(!needs_mode(Some((layout, system))));
        assert!(!needs_mode(None));
        assert!(!needs_mode(Some((key, third_party.clone()))));

        let mut state = Indicator::default();
        let reading = Reading {
            lang: key.lang,
            key: Some(key),
            native: None,
        };
        state.monitor.lock().artwork.insert(key, third_party);
        state.monitor.lock().publish(0, Some(reading));
        assert!(state.apply_pending());
        assert!(!state.artwork[&key].system);
        assert!(!state.apply_pending());
    }

    #[test]
    fn only_changed_profiles_are_published_and_stale_samples_do_not_replace_manual_choices() {
        let mut m = Monitor::default();
        let first = Reading {
            lang: 0x804,
            key: None,
            native: Some(true),
        };
        let other = Reading {
            native: Some(false),
            ..first
        };
        m.publish(0, Some(first));
        assert_eq!(m.pending.take(), Some(first));
        for _ in 0..60 {
            m.publish(0, Some(first));
        }
        assert_eq!(m.pending, None);
        m.publish(0, Some(other));
        m.publish(0, None);
        assert_eq!(m.pending, Some(other));
        m.publish(0, Some(first));
        assert_eq!(m.pending, Some(first));
        m.invalidate();
        assert_eq!(m.pending, None);
        m.publish(0, Some(other));
        assert_eq!(m.pending, None);
        m.publish(m.generation, Some(first));
        assert_eq!(m.pending, Some(first));
    }

    #[test]
    fn input_cycle_wraps_in_both_directions() {
        assert_eq!(next_source(0, None, false), None);
        assert_eq!(next_source(1, Some(0), true), None);
        assert_eq!(next_source(3, Some(0), true), Some(2));
        assert_eq!(next_source(3, Some(1), false), Some(2));
        assert_eq!(next_source(3, Some(2), false), Some(0));
        assert_eq!(next_source(3, Some(2), true), Some(1));
        assert_eq!(next_source(3, None, false), Some(0));
    }

    #[test]
    fn cycling_uses_the_active_profile_even_when_languages_match() {
        let entries = [1, 2, 3].map(|id| TF_INPUTPROCESSORPROFILE {
            dwProfileType: TF_PROFILETYPE_INPUTPROCESSOR,
            langid: 0x804,
            guidProfile: GUID::from_u128(id),
            dwFlags: if id == 1 { TF_IPP_FLAG_ACTIVE } else { 0 },
            ..Default::default()
        });
        let active = Some(Key::from(&entries[1]));
        let target = |key, reverse| cycle_target(&entries, key, reverse).map(Key::from);
        assert_eq!(target(active, false), Some(Key::from(&entries[2])));
        assert_eq!(target(active, true), Some(Key::from(&entries[0])));
        assert_eq!(target(None, false), Some(Key::from(&entries[1])));
        assert_eq!(target(None, true), Some(Key::from(&entries[2])));
    }
    #[test]
    fn builtin_uses_the_current_conversion_mode() {
        assert_eq!(caption(0x804, Some(true)), "中");
        assert_eq!(caption(0x804, Some(false)), "英");
        assert_eq!(caption(0x409, None), "英");
    }

    #[test]
    fn a_missing_reading_does_not_replace_a_valid_mode_or_provider() {
        let key = Key {
            lang: 0x804,
            ..Default::default()
        };
        let mut state = Indicator::default();
        let current = Reading {
            lang: key.lang,
            key: Some(key),
            native: Some(false),
        };
        assert!(state.update(current));
        assert!(!state.update(Reading {
            lang: key.lang,
            key: None,
            native: None
        }));
        assert_eq!(state.current, Some(current));
        assert!(state.update(Reading {
            lang: 0x409,
            key: None,
            native: None
        }));
        assert_eq!(state.current.unwrap().key, None);
    }

    #[test]
    #[ignore = "temporary input profile round trip on the interactive desktop"]
    fn live_cycle_and_restore() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        if std::env::var_os("MAC_DESKTOP_TEST_INPUT").is_none() {
            return;
        }
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        struct Session(Option<TF_INPUTPROCESSORPROFILE>);
        impl Drop for Session {
            fn drop(&mut self) {
                if let Some(p) = &self.0
                    && active_key() != Some(Key::from(p))
                {
                    let _ = select(p);
                }
                unsafe { CoUninitialize() };
            }
        }
        let mut session = Session(None);
        let settle = |target: Key| {
            let start = std::time::Instant::now();
            let mut consecutive = 0;
            while start.elapsed() < std::time::Duration::from_secs(2) {
                let mut msg = MSG::default();
                unsafe {
                    while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                        let _ = TranslateMessage(&msg);
                        DispatchMessageW(&msg);
                    }
                }
                if active_key() == Some(target) {
                    consecutive += 1;
                    if consecutive >= 8 {
                        return;
                    }
                } else {
                    consecutive = 0;
                }
                std::thread::sleep(std::time::Duration::from_millis(15));
            }
            assert_eq!(active_key(), Some(target));
        };
        let entries = choices();
        let before = active_key().expect("active profile");
        let index = entries
            .iter()
            .position(|(_, p)| Key::from(p) == before)
            .unwrap();
        let next =
            next_source(entries.len(), Some(index), false).expect("two installed input sources");
        session.0 = Some(entries[index].1);
        cycle(false).expect("select next input profile");
        settle(Key::from(&entries[next].1));
        cycle(true).expect("select previous input profile");
        settle(before);
    }

    #[test]
    #[ignore = "reads the interactive Windows input profiles"]
    fn live_input_profiles() {
        use windows::Win32::System::Com::{
            COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize,
        };
        unsafe {
            CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok().unwrap();
        }
        let mut state = Indicator::default();
        let profiles = state.sources();
        for (name, p) in &profiles {
            let art = &state.artwork[&Key::from(p)];
            let visible = art
                .icon
                .as_ref()
                .and_then(|im| im.as_bytes(0))
                .is_some_and(|data| data.as_chunks::<4>().0.iter().any(|c| c[3] > 128));
            println!(
                "{} active={} system={} icon={} lang={:04X} class={:?} sub={:?}",
                name,
                active(p),
                art.system,
                visible,
                p.langid,
                p.clsid,
                p.hklSubstitute
            );
            if name.contains("搜狗") {
                assert!(!art.system && visible);
            }
            if name.contains("微软拼音") {
                assert!(art.system);
            }
        }
        println!("foreground={:?} TSF={:?}", state.current, active_key());
        assert!(!profiles.is_empty());
        unsafe {
            CoUninitialize();
        }
    }
}
