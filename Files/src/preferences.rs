//! Named preferences shared by the desktop and the file browser.
#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Section {
    General,
    Appearance,
    Customize,
    Browse,
    Shortcuts,
    Transfer,
    Windows,
    Search,
}
impl Section {
    const KEYS: &'static [(Self, &'static str)] = &[
        (Self::General, "general"),
        (Self::Appearance, "appearance"),
        (Self::Customize, "customize"),
        (Self::Browse, "browse"),
        (Self::Shortcuts, "shortcuts"),
        (Self::Transfer, "transfer"),
        (Self::Windows, "windows"),
        (Self::Search, "search"),
    ];
    pub fn key(self) -> &'static str {
        Self::KEYS.iter().find(|(s, _)| *s == self).unwrap().1
    }
    pub fn parse(key: &str) -> Option<Self> {
        Self::KEYS
            .iter()
            .find(|(_, name)| name.eq_ignore_ascii_case(key))
            .map(|p| p.0)
    }
}
#[test]
fn named_settings_round_trip_and_accept_no_paths() {
    for &(tab, name) in Section::KEYS {
        assert_eq!(tab.key(), name);
        assert_eq!(Section::parse(name), Some(tab));
    }
    assert!(Section::parse("../file").is_none());
}
