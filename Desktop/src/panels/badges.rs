use super::*;
use dock_apps::{Background, Messenger};
use shell::Task;
use system::Notice;

// Index once per notification snapshot, not on each frame of a magnified Dock.
#[derive(Default)]
pub(crate) struct NoticeCounts {
    ids: HashMap<String, usize>,
    names: HashMap<String, usize>,
    messengers: HashMap<Messenger, usize>,
    reported: HashMap<Messenger, u32>,
    cleared: HashMap<Messenger, u32>,
    dismissed: HashSet<(u32, i64)>,
    pub(super) divider: DividerClicks,
}

impl NoticeCounts {
    // The divider acknowledges only this Dock session. It never removes
    // Windows notifications or marks a conversation as read.
    pub(super) fn clear_current(&mut self, notices: &[Notice]) {
        self.dismissed = notices.iter().map(|n| (n.id, n.created)).collect();
        self.cleared.clone_from(&self.reported);
        self.refresh(notices);
    }
    pub(crate) fn clients(&mut self, tasks: &[Task], tray: &tray::Attention) {
        self.reported.clear();
        for t in tasks {
            if let Some(app) = Messenger::from_path(&t.path)
                && let Some(n) = app.title_count(&t.title)
            {
                let total = self.reported.entry(app).or_default();
                *total = (*total).max(n);
            }
        }
        for (app, n) in tray.reported_counts() {
            if let Some(n) = n {
                self.reported.entry(app).or_insert(n);
            }
        }
        // Reading older messages reduces the baseline. A new message can
        // then light up the badge even if the previous peak is never reached.
        self.cleared.retain(|app, n| {
            *n = (*n).min(self.reported.get(app).copied().unwrap_or(0));
            *n > 0
        });
    }
    pub(crate) fn refresh(&mut self, notices: &[Notice]) {
        self.ids.clear();
        self.names.clear();
        self.messengers.clear();
        for n in notices {
            if self.dismissed.contains(&(n.id, n.created)) {
                continue;
            }
            if let Some(id) = n.target.as_deref() {
                *self.ids.entry(id.to_ascii_lowercase()).or_default() += 1;
            }
            let name = n.name.trim();
            if let Some(app) = Messenger::from_label(name) {
                *self.messengers.entry(app).or_default() += 1;
            } else if !name.is_empty() && !name.eq_ignore_ascii_case("Windows") {
                *self.names.entry(name.to_ascii_lowercase()).or_default() += 1;
            }
        }
    }

    fn count(&self, target: &str, name: &str, tasks: &[Task], bg: Option<&Background>) -> usize {
        if self.reported.is_empty()
            && self.messengers.is_empty()
            && self.ids.is_empty()
            && self.names.is_empty()
        {
            return 0;
        }
        // The client, tray and notification centre can refer to the same message.
        // An explicit client count takes precedence over retained Windows toasts.
        let messenger = Messenger::from_path(target)
            .or_else(|| tasks.iter().find_map(|t| Messenger::from_path(&t.path)))
            .or_else(|| bg.and_then(|b| Messenger::from_path(&b.path)))
            .or_else(|| Messenger::from_label(name));
        if let Some(app) = messenger {
            if let Some(&n) = self.reported.get(&app) {
                if let Some(&baseline) = self.cleared.get(&app) {
                    let delta = n.saturating_sub(baseline) as usize;
                    return delta.max(self.messengers.get(&app).copied().unwrap_or(0));
                }
                return n as usize;
            }
            if let Some(n) = self.messengers.get(&app) {
                return *n;
            }
        }
        if !self.ids.is_empty() {
            let ids = std::iter::once(target)
                .chain(tasks.iter().filter_map(|t| t.app_id.as_deref()))
                .chain(bg.and_then(|b| b.app_id.as_deref()));
            if let Some(n) = ids
                .filter_map(|id| self.ids.get(&id.to_ascii_lowercase()))
                .max()
            {
                return *n;
            }
        }
        if self.names.is_empty() {
            return 0;
        }
        let lookup = |label: &str| self.names.get(&label.trim().to_ascii_lowercase()).copied();
        lookup(name)
            .or_else(|| lookup(&shell::label(target)))
            .unwrap_or(0)
    }
}

#[derive(Default)]
pub(super) struct DividerClicks(Option<(WindowId, Instant, u8)>);

impl DividerClicks {
    pub(super) fn press(&mut self, window: WindowId, now: Instant) -> bool {
        let (start, taps) = match self.0 {
            Some((id, start, n))
                if id == window
                    && now.saturating_duration_since(start) <= Duration::from_millis(650) =>
            {
                (start, n + 1)
            }
            _ => (now, 1),
        };
        self.0 = (taps < 3).then_some((window, start, taps));
        taps == 3
    }
}

#[derive(Default)]
pub(super) struct Status {
    pub windows: usize,
    pub alerts: usize,
    pub messenger: Option<Messenger>,
    pub running: bool,
}

impl Desktop {
    pub(super) fn app_status(
        &self,
        path: &str,
        title: &str,
        tasks: &[Task],
        bg: Option<&Background>,
    ) -> Status {
        let target = self.dock_target(path);
        let alerts = if self.layout.quiet_badges {
            0
        } else {
            self.notice_counts.count(target, title, tasks, bg)
        };
        Status {
            windows: tasks.len(),
            alerts,
            messenger: Messenger::from_path(target)
                .or_else(|| tasks.iter().find_map(|t| Messenger::from_path(&t.path)))
                .or_else(|| bg.and_then(|b| Messenger::from_path(&b.path)))
                .or_else(|| Messenger::from_label(title)),
            running: !tasks.is_empty() || bg.is_some(),
        }
    }
}

// A brief pair of progressively smaller hops. The row, hit target at rest
// and running indicator remain fixed even while the artwork moves.
pub(super) fn message_lift(elapsed: Duration, size: f32) -> Option<f32> {
    let ms = elapsed.as_secs_f32() * 1000.;
    let (phase, amplitude) = if ms < 610. {
        (ms / 610., 0.34)
    } else if ms < 1050. {
        ((ms - 610.) / 440., 0.17)
    } else {
        return None;
    };
    Some(size * amplitude * (phase * std::f32::consts::PI).sin().powi(2))
}

pub(super) fn alert_dot(diameter: f32) -> Div {
    div()
        .absolute()
        .size(px(diameter))
        .rounded_full()
        .bg(rgb(0xff3027))
        .border_1()
        .border_color(rgb(0xffffff))
        .shadow_sm()
}

pub(super) fn alert_badge(count: usize) -> Div {
    div()
        .absolute()
        .min_w(px(17.))
        .h(px(17.))
        .px(px(4.))
        .rounded_full()
        .bg(rgb(0xff3b30))
        .text_color(rgb(0xffffff))
        .text_size(px(11.))
        .line_height(px(17.))
        .font_weight(FontWeight::SEMIBOLD)
        .flex()
        .items_center()
        .justify_center()
        .child(if count > 99 {
            "99+".into()
        } else {
            count.to_string()
        })
}

#[cfg(test)]
mod tests {
    use super::{DividerClicks, Notice, NoticeCounts, Task, tray::Attention};
    use std::time::{Duration, Instant};
    fn notice(id: u32, name: &str, app_id: &str) -> Notice {
        Notice {
            id,
            name: name.into(),
            target: Some(app_id.into()),
            title: "微信 (58)".into(),
            text: String::new(),
            created: 0,
        }
    }
    fn task(title: &str, path: &str) -> Task {
        Task {
            pid: 1,
            handle: 0,
            path: path.into(),
            title: title.into(),
            app_id: None,
        }
    }

    #[test]
    fn two_dock_hops_settle_without_drift() {
        for size in [32., 44., 56., 72.] {
            let at = |ms| super::message_lift(Duration::from_millis(ms), size);
            assert_eq!(at(0), Some(0.));
            assert!(at(305).unwrap() > at(830).unwrap());
            assert_eq!(at(610), Some(0.));
            assert!(at(1049).unwrap() < 0.001);
            assert!(at(1050).is_none());
        }
    }
    #[test]
    fn wechat_windows_and_notifications_are_independent() {
        let mut badges = NoticeCounts::default();
        let mut entries = vec![
            notice(1, "微信", "wx"),
            notice(2, "WeChat", "wx"),
            notice(3, "WeChat Work", "work"),
        ];
        badges.refresh(&entries);
        let app = r"C:\Apps\Weixin.exe";
        let chats = [task("微信", app), task("李四 (8)", app), task("张三", app)];
        assert_eq!(badges.count(app, "微信", &chats, None), 2);
        assert_eq!(badges.count("WXWork.exe", "企业微信", &[], None), 1);
        for (title, count) in [
            ("微信（99+）", 100),
            ("(4) 微信", 4),
            ("WeChat [2]", 2),
            ("微信 (0)", 0),
        ] {
            badges.clients(&[task(title, app)], &Attention::default());
            assert_eq!(badges.count(app, "微信", &chats, None), count);
        }
        badges.clients(&chats, &Attention::default());
        entries.remove(0);
        badges.refresh(&entries);
        assert_eq!(badges.count(app, "微信", &[], None), 1);
        badges.refresh(&[]);
        assert_eq!(badges.count(app, "微信", &chats, None), 0);
    }

    #[test]
    fn three_quick_clicks_must_share_a_divider_and_expire() {
        let mut gesture = DividerClicks::default();
        let now = Instant::now();
        let mut press = |id: u64, ms| gesture.press(id.into(), now + Duration::from_millis(ms));
        assert!(!press(1, 0));
        assert!(!press(1, 200));
        assert!(!press(1, 800));
        assert!(!press(2, 900));
        assert!(!press(2, 1050));
        assert!(press(2, 1200));
        assert!(!press(2, 1350));
    }

    #[test]
    fn cleared_toasts_and_client_counts_do_not_reappear_on_refresh() {
        let mut badges = NoticeCounts::default();
        let app = "Weixin.exe";
        let tray = Attention::default();
        let mut list = vec![notice(1, "微信", "wx"), notice(2, "编辑器", "editor")];
        badges.clients(&[task("微信 (8)", app)], &tray);
        badges.refresh(&list);
        badges.clear_current(&list);
        badges.refresh(&list);
        for (title, expected) in [
            ("微信 (8)", 0),
            ("微信 (9)", 1),
            ("微信 (2)", 0),
            ("微信 (3)", 1),
        ] {
            badges.clients(&[task(title, app)], &tray);
            assert_eq!(badges.count(app, "微信", &[], None), expected);
        }
        badges.clients(&[], &tray);
        badges.clients(&[task("微信 (2)", app)], &tray);
        assert_eq!(badges.count(app, "微信", &[], None), 2);
        assert_eq!(badges.count("editor", "编辑器", &[], None), 0);
        list.push(notice(3, "编辑器", "editor"));
        badges.refresh(&list);
        assert_eq!(badges.count("editor", "编辑器", &[], None), 1);
    }

    #[test]
    fn packaged_and_named_notifications_do_not_use_content_or_substrings() {
        let mut badges = NoticeCounts::default();
        let id = r"shell:AppsFolder\Example!App";
        let notes = [notice(7, "示例", id), notice(8, "ChatGPT", "gpt")];
        badges.refresh(&notes);
        let mut app = task("Document", "ex.exe");
        app.app_id = Some(id.to_lowercase());
        assert_eq!(badges.count("ex.exe", "example", &[app], None), 1);
        assert_eq!(badges.count(id, "example", &[], None), 1);
        assert_eq!(badges.count("ChatGPT.exe", "自定义", &[], None), 1);
        assert_eq!(badges.count("Chat.exe", "Chat", &[], None), 0);
        assert_eq!(badges.count("Weixin.exe", "微信", &[], None), 0);
    }
}
