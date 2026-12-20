use super::{Item, wechat_file, wechat_label, wecom_label};
use crate::{dock_apps, shell, system::Notice};
use dock_apps::Messenger;
use std::{
    cell::Cell,
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::{Duration, Instant},
};
use windows::{
    Foundation::TypedEventHandler,
    UI::Notifications::Management::UserNotificationListener,
    Win32::{
        Foundation::HWND,
        UI::{
            Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent},
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const PULSE: Duration = Duration::from_secs(15);
const ACTIVITY: Duration = Duration::from_secs(6);
const BURST_GAP: Duration = Duration::from_millis(1500);
const DOCK_REVEAL: Duration = Duration::from_millis(1800);

fn index(app: Messenger) -> Option<usize> {
    match app {
        Messenger::WeChat => Some(0),
        Messenger::WeCom => Some(1),
        _ => None,
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Announcement {
    System,
    Messages([bool; 2]),
}

pub(crate) struct Update {
    pub changed: bool,
    pub dock_settled: bool,
    pub announcement: Option<Announcement>,
}

pub(super) fn client(path: &str, name: &str) -> Option<usize> {
    if dock_apps::wecom(path) {
        Some(1)
    } else if wechat_file(path) {
        Some(0)
    } else if wecom_label(name) {
        Some(1)
    } else if wechat_label(name) {
        Some(0)
    } else {
        None
    }
}

// A hint is enough for a pulse and a dot, never for a numeric count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Unread {
    #[default]
    None,
    Hint,
    Count(u32),
}
impl Unread {
    fn activity(self) -> u32 {
        match self {
            Self::None => 0,
            Self::Hint => 1,
            Self::Count(n) => n,
        }
    }
    fn positive(self) -> Option<u32> {
        match self {
            Self::Count(n) if n > 0 => Some(n),
            _ => None,
        }
    }
}

fn number(value: &str) -> Option<u32> {
    let digits = value.strip_suffix('+').unwrap_or(value);
    // Exclude phone numbers, compact dates and account IDs.
    if digits.len() > 5 || !digits.bytes().all(|c| c.is_ascii_digit()) {
        return None;
    }
    if value == "99+" {
        return Some(100);
    }
    digits.parse().ok()
}

pub(super) fn unread(text: &str) -> Unread {
    let mut result = Unread::None;
    for line in text.to_ascii_lowercase().lines() {
        if let Some(n) =
            dock_apps::Messenger::from_label(line).and_then(|app| app.title_count(line))
        {
            return if n == 0 {
                Unread::None
            } else {
                Unread::Count(n)
            };
        }
        for marker in [
            "未读消息",
            "未读",
            "新消息",
            "新信息",
            "未讀訊息",
            "未讀",
            "新訊息",
            "unread messages",
            "unread message",
            "unread",
            "new messages",
            "new message",
        ] {
            let Some((before, after)) = line.split_once(marker) else {
                continue;
            };
            let prefix =
                before.trim_end_matches(|c: char| c.is_whitespace() || "条个條個".contains(c));
            if ["没有", "暂无", "无", "沒有", "暫無", "無", "no"]
                .iter()
                .any(|s| prefix.ends_with(s))
            {
                return Unread::None;
            }
            // Only accept a whole token on this line. A time like 16:45 or
            // the last part of an account name must not become the count.
            let head = prefix
                .trim_end_matches('+')
                .trim_end_matches(|c: char| c.is_ascii_digit());
            let left = head.is_empty()
                || head.ends_with(|c: char| c.is_whitespace() || "有共计計(（[【".contains(c))
                || head.ends_with("收到")
                || head
                    .strip_suffix([':', '：'])
                    .is_some_and(|s| !s.trim_end().ends_with(|c: char| c.is_ascii_digit()));
            let suffix = after
                .trim_start_matches(|c: char| c.is_whitespace() || "：:(（[【".contains(c))
                .trim_end_matches(|c: char| c.is_whitespace() || "条條个個)）]】".contains(c));
            let n = if left && head.len() < prefix.len() {
                number(&prefix[head.len()..])
            } else {
                number(suffix)
            };
            result = match n {
                Some(0) => return Unread::None,
                Some(n) => return Unread::Count(n),
                None => Unread::Hint,
            };
            break;
        }
    }
    result
}
#[derive(Default)]
struct Pulse {
    started: Option<Instant>,
    burst: Option<Instant>,
    toast: Option<Instant>,
    tray: Option<Instant>,
    title: Option<Instant>,
    activity: Option<Instant>,
    acknowledged: Option<Instant>,
    previous: Option<Unread>,
}
impl Pulse {
    fn active(&self, now: Instant) -> bool {
        [self.toast, self.tray, self.title, self.activity]
            .into_iter()
            .flatten()
            .any(|t| t > now)
    }
    fn begin(&mut self, now: Instant) {
        if !self.active(now) {
            self.started = Some(now);
            self.burst = Some(now);
        }
    }
    // Several sources may announce the same arrival. Restart the short Dock
    // animation for a later message, never for repeated shell flash frames.
    fn arrival(&mut self, now: Instant) {
        self.begin(now);
        if self
            .burst
            .is_none_or(|at| now.saturating_duration_since(at) >= BURST_GAP)
        {
            self.burst = Some(now);
        }
    }
    fn open(&mut self, now: Instant) {
        self.started = None;
        self.burst = None;
        self.toast = None;
        self.tray = None;
        self.title = None;
        self.activity = None;
        self.acknowledged = Some(now);
    }
    fn alert(&mut self, now: Instant) {
        if self
            .acknowledged
            .is_some_and(|t| now.saturating_duration_since(t) < Duration::from_millis(850))
        {
            return;
        }
        self.begin(now);
        self.activity = Some(now + ACTIVITY);
    }
    fn tooltip(&mut self, count: Option<Unread>, now: Instant) {
        if let (Some(old), Some(new)) = (self.previous, count)
            && new.activity() > old.activity()
        {
            self.arrival(now);
            self.tray = Some(now + PULSE);
        }
        if count.unwrap_or_default() == Unread::None {
            self.tray = None;
        }
        self.previous = count;
    }
}
thread_local! {
    static SIGNAL:Cell<u8>=const{Cell::new(0)};
    static SHELL_MESSAGE:Cell<u32>=const{Cell::new(0)};
    static CHAT_WINDOWS:std::cell::RefCell<Vec<isize>>=const{std::cell::RefCell::new(Vec::new())};
}
fn source(h: HWND) -> Option<usize> {
    client(shell::window_executable(h)?.to_str()?, "")
}
fn signal(h: HWND) {
    if let Some(index) = source(h) {
        SIGNAL.set(SIGNAL.get() | (1 << index));
    }
}
pub(crate) fn register(h: HWND) {
    unsafe {
        let id = RegisterWindowMessageW(w!("SHELLHOOK"));
        if id != 0 && RegisterShellHookWindow(h).as_bool() {
            SHELL_MESSAGE.set(id);
        }
    }
}
pub(crate) fn shell_event(h: HWND, msg: u32, code: usize, raw: isize) {
    let registered = SHELL_MESSAGE.get();
    if registered == 0 {
        return;
    }
    if msg == WM_NCDESTROY {
        unsafe {
            let _ = DeregisterShellHookWindow(h);
        }
        SHELL_MESSAGE.set(0);
    } else if msg == registered
        && (code == HSHELL_WINDOWCREATED as usize || code == HSHELL_WINDOWDESTROYED as usize)
    {
        crate::native::tasks_changed();
    } else if msg == registered && code & !(HSHELL_HIGHBIT as usize) == HSHELL_REDRAW as usize {
        if code & HSHELL_HIGHBIT as usize != 0 {
            signal(HWND(raw as _));
        }
        // Redraw can be a title update. Only request a coalesced background
        // read for tracked messenger windows, not for every editor keystroke.
        if CHAT_WINDOWS.with_borrow(|handles| handles.contains(&raw)) {
            crate::native::tasks_changed();
        }
    }
}
unsafe extern "system" fn popup(
    _: HWINEVENTHOOK,
    event: u32,
    h: HWND,
    obj: i32,
    child: i32,
    _: u32,
    _: u32,
) {
    if h.is_invalid() {
        return;
    }
    if event == EVENT_SYSTEM_ALERT {
        signal(h);
        return;
    }
    if obj != 0 || child != 0 {
        return;
    }
    if event == EVENT_OBJECT_NAMECHANGE {
        // No text queries, enumeration or UI Automation in this callback.
        if CHAT_WINDOWS.with_borrow(|handles| handles.contains(&(h.0 as isize))) {
            crate::native::tasks_changed();
        }
        return;
    }
    unsafe {
        let mut class = [0; 80];
        let n = GetClassNameW(h, &mut class);
        let class = String::from_utf16_lossy(&class[..n as usize]);
        let named = matches!(
            class.as_str(),
            "TrayNotifyWnd" | "WeChatNewMsgWnd" | "WeChatNotifyWnd" | "WXWorkMessageTipWindow"
        );
        let ex = GetWindowLongPtrW(h, GWL_EXSTYLE) as u32;
        if !named {
            if ex & WS_EX_NOACTIVATE.0 == 0
                || ex & WS_EX_TOPMOST.0 == 0
                || GetWindowLongPtrW(h, GWL_STYLE) as u32 & WS_POPUP.0 == 0
            {
                return;
            }
            let mut r = Default::default();
            if GetWindowRect(h, &mut r).is_err()
                || !(160..=1100).contains(&(r.right - r.left))
                || !(50..=680).contains(&(r.bottom - r.top))
            {
                return;
            }
        }
        signal(h);
    }
}
struct Watch {
    listener: Option<(UserNotificationListener, i64)>,
    dirty: Arc<AtomicBool>,
    hooks: [HWINEVENTHOOK; 3],
}
impl Drop for Watch {
    fn drop(&mut self) {
        if let Some((l, t)) = &self.listener {
            let _ = l.RemoveNotificationChanged(*t);
        }
        for hook in self.hooks {
            if !hook.is_invalid() {
                unsafe {
                    let _ = UnhookWinEvent(hook);
                }
            }
        }
    }
}
#[derive(Default)]
pub struct Attention {
    clients: [Pulse; 2],
    known: Option<std::collections::HashSet<(Option<usize>, u32, i64)>>,
    system_arrival: bool,
    revealing: bool,
    watch: Option<Watch>,
    visible: [Option<Instant>; 2],
    reduced: bool,
}
impl Attention {
    pub fn start(&mut self) {
        let dirty = Arc::new(AtomicBool::new(false));
        let changed = dirty.clone();
        let listener = UserNotificationListener::Current().ok().and_then(|l| {
            let token = l
                .NotificationChanged(&TypedEventHandler::new(move |_, _| {
                    changed.store(true, Ordering::Release);
                    Ok(())
                }))
                .ok()?;
            Some((l, token))
        });
        let hooks = [
            EVENT_OBJECT_SHOW,
            EVENT_OBJECT_NAMECHANGE,
            EVENT_SYSTEM_ALERT,
        ]
        .map(|event| unsafe {
            SetWinEventHook(
                event,
                event,
                None,
                Some(popup),
                0,
                0,
                WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS,
            )
        });
        self.watch = Some(Watch {
            listener,
            dirty,
            hooks,
        });
        let mut enabled = 1i32;
        unsafe {
            let _ = SystemParametersInfoW(
                SPI_GETCLIENTAREAANIMATION,
                0,
                Some((&raw mut enabled).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            );
        }
        self.reduced = enabled == 0;
    }
    pub fn notifications_changed(&self) -> bool {
        self.watch
            .as_ref()
            .is_some_and(|w| w.dirty.swap(false, Ordering::AcqRel))
    }
    pub fn notices(&mut self, entries: &[Notice]) {
        let now = Instant::now();
        let current = entries
            .iter()
            .map(|n| {
                (
                    client(n.target.as_deref().unwrap_or(""), &n.name),
                    n.id,
                    n.created,
                )
            })
            .collect::<std::collections::HashSet<_>>();
        if let Some(previous) = self.known.as_ref() {
            self.system_arrival |= current
                .iter()
                .any(|key| key.0.is_none() && !previous.contains(key));
        }
        for (id, state) in self.clients.iter_mut().enumerate() {
            if let Some(previous) = self.known.as_ref()
                && current
                    .iter()
                    .any(|key| key.0 == Some(id) && !previous.contains(key))
            {
                state.arrival(now);
                state.toast = Some(now + PULSE);
            }
            if !current.iter().any(|key| key.0 == Some(id)) {
                state.toast = None;
            }
        }
        self.known = Some(current);
    }
    pub(crate) fn titles(&mut self, tasks: &[shell::Task], previous: &[shell::Task]) {
        let now = Instant::now();
        let mut present = [false; 2];
        CHAT_WINDOWS.with_borrow_mut(|handles| {
            handles.clear();
            for task in tasks {
                let Some(app) = Messenger::from_path(&task.path) else {
                    continue;
                };
                let Some(i) = index(app) else { continue };
                handles.push(task.handle);
                let Some(n) = app.title_count(&task.title).filter(|&n| n > 0) else {
                    continue;
                };
                present[i] = true;
                // A newly discovered window may already have unread history.
                if previous.iter().any(|old| {
                    old.handle == task.handle
                        && old.pid == task.pid
                        && n > app.title_count(&old.title).unwrap_or(0)
                }) {
                    self.clients[i].arrival(now);
                    self.clients[i].title = Some(now + PULSE);
                }
            }
        });
        for (pulse, has_count) in self.clients.iter_mut().zip(present) {
            if !has_count {
                pulse.title = None;
            }
        }
    }
    pub(crate) fn reported_counts(&self) -> [(dock_apps::Messenger, Option<u32>); 2] {
        use dock_apps::Messenger::{WeChat, WeCom};
        let [chat, work] = self
            .clients
            .each_ref()
            .map(|p| p.previous.and_then(Unread::positive));
        [(WeChat, chat), (WeCom, work)]
    }
    pub(super) fn tray(&mut self, icons: &[Item]) -> bool {
        let mut changed = false;
        for (id, state) in self.clients.iter_mut().enumerate() {
            // A tray icon can appear in both areas while Explorer moves it.
            let unread = icons
                .iter()
                .filter(|icon| client(&icon.path, &icon.name) == Some(id))
                .map(|icon| icon.unread)
                .max();
            changed |=
                state.previous.and_then(Unread::positive) != unread.and_then(Unread::positive);
            state.tooltip(unread, Instant::now());
        }
        changed
    }
    pub fn open(&mut self, path: &str, name: &str) {
        if let Some(index) = client(path, name) {
            self.clients[index].open(Instant::now())
        }
    }
    pub(crate) fn acknowledge_all(&mut self) {
        SIGNAL.take();
        let now = Instant::now();
        for pulse in &mut self.clients {
            pulse.open(now);
        }
    }
    pub(crate) fn tick(&mut self) -> Update {
        let signal = SIGNAL.take();
        let now = Instant::now();
        for (i, state) in self.clients.iter_mut().enumerate() {
            if signal & (1 << i) != 0 {
                state.alert(now);
            }
        }
        if self.clients.iter().any(|p| p.active(now))
            && let Some(i) = source(unsafe { GetForegroundWindow() })
        {
            self.clients[i].open(now);
        }
        self.update(now)
    }
    fn update(&mut self, now: Instant) -> Update {
        let active = self
            .clients
            .each_ref()
            .map(|p| p.burst.filter(|_| p.active(now)));
        let changed = active != self.visible;
        let new = active
            .iter()
            .zip(self.visible)
            .any(|(&current, previous)| current.is_some() && current != previous);
        let system = std::mem::take(&mut self.system_arrival);
        let announcement = if new {
            Some(Announcement::Messages(active.map(|p| p.is_some())))
        } else {
            system.then_some(Announcement::System)
        };
        self.visible = active;
        let revealing = active
            .into_iter()
            .flatten()
            .any(|at| now.saturating_duration_since(at) < DOCK_REVEAL);
        let dock_settled = self.revealing && !revealing;
        self.revealing = revealing;
        Update {
            changed,
            dock_settled,
            announcement,
        }
    }
    pub(crate) fn label(&self, announcement: Announcement) -> Option<&'static str> {
        let Announcement::Messages(ids) = announcement else {
            return Some("有新通知");
        };
        let now = Instant::now();
        match (
            ids[0] && self.clients[0].active(now),
            ids[1] && self.clients[1].active(now),
        ) {
            (true, true) => Some("微信、企业微信 · 新消息"),
            (true, false) => Some("微信 · 新消息"),
            (false, true) => Some("企业微信 · 新消息"),
            _ => None,
        }
    }
    pub(crate) fn reduced(&self) -> bool {
        self.reduced
    }
    pub(crate) fn reveal_dock(&self, app: Messenger, now: Instant) -> bool {
        self.dock_pulse(app, now)
            .is_some_and(|age| age < DOCK_REVEAL)
    }
    pub(crate) fn dock_pulse(&self, app: Messenger, now: Instant) -> Option<Duration> {
        let pulse = &self.clients[index(app)?];
        pulse
            .active(now)
            .then_some(now.saturating_duration_since(pulse.burst?))
    }
    pub fn animating(&self) -> bool {
        let now = Instant::now();
        !self.reduced && self.clients.iter().any(|p| p.active(now))
    }
    pub fn flashing(&self, icon: &Item) -> bool {
        client(&icon.path, &icon.name).is_some_and(|i| self.clients[i].active(Instant::now()))
    }
    pub fn alpha(&self, icon: &Item) -> Option<f32> {
        if self.reduced {
            return None;
        }
        let pulse = &self.clients[client(&icon.path, &icon.name)?];
        let now = Instant::now();
        let start = pulse.started?;
        pulse
            .active(now)
            .then(|| opacity(now.saturating_duration_since(start)))
    }
}

fn opacity(elapsed: Duration) -> f32 {
    const MIN: f32 = 0.22;
    let phase = elapsed.subsec_nanos() as f32 / 1_000_000_000.;
    MIN + (1. - MIN) * (2. * phase - 1.).abs()
}

#[cfg(test)]
mod tests {
    use super::{ACTIVITY, Attention, PULSE, Pulse, Unread, client, opacity, unread};
    use crate::system::Notice;
    use std::time::Instant;
    #[test]
    fn separate_accounts_and_tray_hints() {
        assert_eq!(client("", "企业微信-测试(Demo)"), Some(1));
        assert_eq!(client("WXWork.exe", "微信"), Some(1));
        assert_eq!(client("Weixin.exe", "企业微信"), Some(0));
        assert_eq!(client("", "微信开发者工具"), None);
        for (tip, count) in [
            ("企业微信-账号(2)", 0),
            ("微信\n10 条未读消息", 10),
            ("微信 无新消息", 0),
            ("WeCom 0 unread", 0),
            ("微信 未读消息：3", 3),
            ("WeChat New message", 1),
        ] {
            assert_eq!(unread(tip).activity(), count);
        }
    }
    #[test]
    fn only_explicit_unread_counts_make_a_badge() {
        for (tip, count) in [
            ("企业微信-账号(2)\n您有 17 条新消息", 17),
            ("微信\n未读消息：3 条", 3),
            ("微信：2条未读消息", 2),
            ("微信\n收到5条新消息", 5),
            ("微信 未读消息（6）", 6),
            ("WeChat\r\n1 unread message", 1),
            ("WeCom - Unread messages: 23", 23),
            ("微信 99+条未读消息", 100),
            ("微信（99+）", 100),
            ("WeChat [14]", 14),
            ("企業微信 有 4 條未讀訊息", 4),
        ] {
            assert_eq!(unread(tip).positive(), Some(count), "{tip}");
        }
        for tip in [
            "企业微信-账号(2)",
            "微信 2026-12-18 12:30 未读消息",
            "企业微信-账号123 未读消息",
            "企业微信 123\n未读消息",
            "微信 新消息：2026/12/18",
            "微信 新消息：20261218",
            "微信 新消息：6个窗口",
            "微信 (3) 有新消息",
            "WeChat New message",
            "WeCom no unread messages",
            "WeCom 0 unread",
        ] {
            assert_eq!(unread(tip).positive(), None, "{tip}");
        }
        assert_eq!(unread("WeChat New message"), Unread::Hint);
    }
    #[test]
    fn pulses_on_arrival_acknowledges_once_and_stops_on_removal() {
        let note = |id, name: &str| Notice {
            id,
            name: name.into(),
            title: String::new(),
            text: String::new(),
            target: None,
            created: 0,
        };
        let mut a = Attention::default();
        a.notices(&[note(1, "微信")]);
        assert!(!a.clients[0].active(Instant::now()));
        let fresh = [note(2, "微信"), note(3, "企业微信")];
        a.notices(&fresh);
        let now = Instant::now();
        assert!(
            a.clients
                .iter()
                .all(|p| p.active(now) && !p.active(now + PULSE))
        );
        a.open("Weixin.exe", "");
        a.notices(&fresh);
        assert!(!a.clients[0].active(now) && a.clients[1].active(now));
        a.notices(&[]);
        assert!(!a.clients[1].active(now));
    }
    #[test]
    fn native_and_unread_signals_respect_ack_and_duration() {
        let mut p = Pulse::default();
        let t = Instant::now();
        p.tooltip(Some(Unread::Count(2)), t);
        assert!(!p.active(t));
        p.tooltip(Some(Unread::Count(3)), t);
        assert!(p.active(t));
        p.open(t);
        p.alert(t);
        assert!(!p.active(t));
        p.alert(t + ACTIVITY);
        assert!(p.active(t + ACTIVITY));
        assert!(!p.active(t + ACTIVITY * 2));
    }
    #[test]
    fn first_new_toast_is_announced_but_history_and_removals_are_silent() {
        use super::{Announcement::*, Messenger};
        let note = |name: &str, id, created| Notice {
            id,
            created,
            name: name.into(),
            title: String::new(),
            text: String::new(),
            target: None,
        };
        let mut a = Attention::default();
        a.notices(&[note("微信", 1, 80)]);
        assert_eq!(a.update(Instant::now()).announcement, None);
        a.notices(&[]);
        a.notices(&[note("微信", 1, 81)]);
        let event = a.update(Instant::now());
        assert!(event.changed);
        assert_eq!(event.announcement, Some(Messages([true, false])));
        assert!(a.dock_pulse(Messenger::WeChat, Instant::now()).is_some());
        assert!(a.dock_pulse(Messenger::WeCom, Instant::now()).is_none());
        a.notices(&[note("微信", 1, 81)]);
        assert_eq!(a.update(Instant::now()).announcement, None);
        a.notices(&[]);
        let removed = a.update(Instant::now());
        assert!(removed.changed && removed.announcement.is_none());
        a.notices(&[note("邮件", 1, 82)]);
        assert_eq!(a.update(Instant::now()).announcement, Some(System));
        assert_eq!(a.update(Instant::now()).announcement, None);
    }
    #[test]
    fn hints_flash_dock_without_inventing_counts_or_repeating_bursts() {
        use super::{Announcement::*, Messenger};
        let mut a = Attention::default();
        let t = Instant::now();
        a.clients[1].tooltip(Some(Unread::None), t);
        a.clients[1].tooltip(Some(Unread::Hint), t);
        a.clients[0].alert(t);
        let event = a.update(t);
        assert!(event.changed);
        assert_eq!(event.announcement, Some(Messages([true, true])));
        assert!(a.reported_counts().iter().all(|x| x.1.is_none()));
        a.reduced = true;
        assert!(!a.animating());
        for i in 1..1000 {
            let now = t + std::time::Duration::from_millis(i * 3);
            a.clients[0].alert(now);
            assert!(a.dock_pulse(Messenger::WeChat, now).is_some());
            assert!(a.dock_pulse(Messenger::WeCom, now).is_some());
            assert!(!a.update(now).changed);
        }
        a.open("Weixin.exe", "");
        assert_eq!(
            a.label(event.announcement.unwrap()),
            Some("企业微信 · 新消息")
        );
        a.acknowledge_all();
        assert_eq!(a.label(event.announcement.unwrap()), None);
        assert!(a.dock_pulse(Messenger::WeCom, t).is_none());
        a.clients[1].tooltip(Some(Unread::Hint), t);
        assert!(a.update(t).announcement.is_none());
        a.clients[1].tooltip(Some(Unread::Count(3)), t);
        assert_eq!(a.update(t).announcement, Some(Messages([false, true])));
        assert!(a.update(t + PULSE).changed);
        assert!(!a.update(t + PULSE).changed);
    }
    #[test]
    fn auto_hidden_dock_has_one_short_reveal_not_a_permanent_wake() {
        let mut a = Attention::default();
        let t = Instant::now();
        let app = super::Messenger::WeCom;
        a.clients[1].alert(t);
        assert!(a.update(t).changed);
        assert!(a.reveal_dock(app, t));
        let end = t + super::DOCK_REVEAL;
        a.clients[1].alert(end);
        assert!(a.update(end).dock_settled);
        assert!(!a.reveal_dock(app, end));
        assert!(!a.update(end).dock_settled);
        assert!(a.dock_pulse(app, end).is_some());
    }
    #[test]
    fn existing_window_title_increment_announces_only_its_client() {
        let mut a = Attention::default();
        let task = |title: &str| crate::shell::Task {
            pid: 42,
            handle: 17,
            path: "WXWork.exe".into(),
            title: title.into(),
            app_id: None,
        };
        let old = [task("企业微信 (2)")];
        let next = [task("企业微信 (3)")];
        a.titles(&old, &[]);
        assert!(!a.update(Instant::now()).changed);
        a.titles(&next, &old);
        assert_eq!(
            a.update(Instant::now()).announcement,
            Some(super::Announcement::Messages([false, true]))
        );
        a.titles(&old, &next);
        assert!(a.update(Instant::now()).announcement.is_none());
        a.titles(&[], &old);
        assert!(a.update(Instant::now()).changed);
    }
    #[test]
    fn linear_fades_keep_the_icon_visible_and_preserve_phase() {
        use std::time::Duration;
        let mut p = Pulse::default();
        let t = Instant::now();
        p.alert(t);
        p.alert(t + Duration::from_millis(217));
        assert_eq!(p.started, Some(t));
        for hz in [60u64, 120, 144, 240] {
            let step = 1.56 / hz as f32;
            let mut previous = 1.;
            for frame in 1..=hz {
                let value = opacity(Duration::from_secs_f64(frame as f64 / hz as f64));
                assert!((0.22..=1.).contains(&value));
                assert!(((value - previous).abs() - step).abs() < 0.00001);
                assert_eq!(value > previous, frame > hz / 2);
                previous = value;
            }
        }
        p.open(t + ACTIVITY);
        assert!(p.started.is_none());
    }
}
