use super::executable;
use crate::shell::Task;

#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub(crate) enum Messenger {
    WeChat,
    WeCom,
    Feishu,
    DingTalk,
}

impl Messenger {
    pub fn from_path(path: &str) -> Option<Self> {
        let file = executable(path);
        let (stem, ext) = file.rsplit_once('.')?;
        if !ext.eq_ignore_ascii_case("exe") {
            return None;
        }
        Some(match stem.to_ascii_lowercase().as_str() {
            "weixin" | "wechat" | "wechatstore" | "微信" => Self::WeChat,
            "wxwork" | "wecom" | "wechatwork" | "企业微信" | "企業微信" => Self::WeCom,
            "feishu" | "lark" | "飞书" | "飛書" => Self::Feishu,
            "dingtalk" | "钉钉" | "釘釘" => Self::DingTalk,
            _ => return None,
        })
    }
    fn names(self) -> &'static [&'static str] {
        match self {
            Self::WeChat => &["微信", "wechat", "weixin"],
            Self::WeCom => &[
                "企业微信",
                "企業微信",
                "wecom",
                "wechat work",
                "wechatwork",
                "wxwork",
            ],
            Self::Feishu => &["飞书", "飛書", "feishu", "lark"],
            Self::DingTalk => &["钉钉", "釘釘", "dingtalk"],
        }
    }
    pub fn from_label(name: &str) -> Option<Self> {
        let name = name.trim().to_ascii_lowercase();
        [Self::WeCom, Self::WeChat, Self::Feishu, Self::DingTalk]
            .into_iter()
            .find(|app| {
                app.names().iter().any(|brand| {
                    name.strip_prefix(brand).is_some_and(|tail| {
                        tail.is_empty()
                            || tail.starts_with(|c: char| {
                                c.is_whitespace() || "([（【·:：-".contains(c)
                            })
                    })
                })
            })
    }
    fn counter(s: &str) -> Option<u32> {
        let s = s.trim();
        let n = [('(', ')'), ('（', '）'), ('[', ']'), ('【', '】')]
            .iter()
            .find_map(|&(l, r)| s.strip_prefix(l)?.strip_suffix(r))?
            .trim();
        let digits = n.strip_suffix('+').unwrap_or(n);
        if digits.len() > 5 || !digits.bytes().all(|c| c.is_ascii_digit()) {
            return None;
        }
        let count: u32 = digits.parse().ok()?;
        Some(if n == "99+" { 100 } else { count })
    }
    pub(crate) fn title_count(self, title: &str) -> Option<u32> {
        let title = title.trim().to_ascii_lowercase();
        self.names().iter().find_map(|name| {
            let rest = title
                .strip_prefix(name)
                .or_else(|| title.strip_suffix(name))?;
            Self::counter(rest)
        })
    }
    fn title_matches(self, title: &str) -> bool {
        let title = title.trim().to_ascii_lowercase();
        self.names().iter().any(|name| {
            if title == *name {
                return true;
            }
            let Some(rest) = title
                .strip_prefix(name)
                .or_else(|| title.strip_suffix(name))
            else {
                return false;
            };
            Self::counter(rest).is_some()
                || matches!(
                    rest.trim_matches(|c: char| c.is_whitespace() || "-–—|·".contains(c)),
                    "消息"
                        | "訊息"
                        | "messages"
                        | "messenger"
                        | "工作台"
                        | "workplace"
                        | "通讯录"
                        | "通訊錄"
                        | "contacts"
                        | "日历"
                        | "日曆"
                        | "calendar"
                        | "云文档"
                        | "docs"
                )
        })
    }
}

pub(crate) fn main_window(t: &Task) -> bool {
    let Some(app) = Messenger::from_path(&t.path) else {
        return false;
    };
    app.title_matches(&t.title)
        || (app == Messenger::WeChat && t.handle != 0 && crate::shell::wechat_main_class(t))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn titles_allow_badges_and_sections_but_not_calls_or_messages() {
        for title in ["(2) 微信", "微信（99+）", "WeChat [3]", "微信"] {
            assert!(Messenger::WeChat.title_matches(title), "{title}");
        }
        for title in ["消息 - 飞书", "Lark - Messages", "飛書"] {
            assert!(Messenger::Feishu.title_matches(title), "{title}");
        }
        for title in [
            "飞书会议",
            "飞书 - 正在通话",
            "文档预览 - 飞书",
            "Lark Meeting",
            "微信",
        ] {
            assert!(!Messenger::Feishu.title_matches(title), "{title}");
        }
        assert_eq!(
            Messenger::from_label("WeChat Work (2)"),
            Some(Messenger::WeCom)
        );
        assert_eq!(
            Messenger::from_label("钉钉 - 工作"),
            Some(Messenger::DingTalk)
        );
        assert_eq!(Messenger::from_label("飞书会议"), None);
        for file in [
            "WeixinAppEx.exe",
            "WXWorkWeb.exe",
            "FeishuHelper.exe",
            "DingTalkUpdater.exe",
            "wechat.lnk",
        ] {
            assert_eq!(Messenger::from_path(file), None);
        }
    }
}
