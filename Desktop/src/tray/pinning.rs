//! Resolve saved preferences against the current buttons. Pinning is a display
//! decision only. Never use a guessed path to dispatch a tray action.
use super::{Item, Messenger, discovery};
use crate::shell;

const BUTTON: &str = "tray-button:";

fn only(mut items: impl Iterator<Item = usize>) -> Option<usize> {
    let first = items.next()?;
    items.next().is_none().then_some(first)
}

fn resolve(items: &[Item], saved: &str) -> Option<usize> {
    let find = |matches: &dyn Fn(&Item) -> bool| {
        only(
            items
                .iter()
                .enumerate()
                .filter_map(|(i, t)| matches(t).then_some(i)),
        )
    };
    if let Some(value) = saved.strip_prefix(BUTTON) {
        let (app, label, ordinal): (String, String, usize) = serde_json::from_str(value).ok()?;
        let matches = |t: &Item| {
            t.name.eq_ignore_ascii_case(&label)
                && (shell::packaged::same_executable(&app, &t.id)
                    || t.ambiguous_for(&app)
                    || app.eq_ignore_ascii_case(&label))
        };
        return find(&|t| matches(t) && t.ordinal == ordinal).or_else(|| find(&matches));
    }
    // Existing pins from MAC UI may use different case or separators.
    let key = saved.trim().replace('/', "\\");
    if key.is_empty() {
        return None;
    }
    if let Some(i) = items.iter().position(|t| t.id.eq_ignore_ascii_case(&key)) {
        return Some(i);
    }
    if let Some(i) =
        find(&|t| !t.path.is_empty() && shell::packaged::same_executable(&t.path, &key))
    {
        return Some(i);
    }
    if let Some(i) = find(&|t| t.path.is_empty() && t.ambiguous_for(&key)) {
        return Some(i);
    }
    if let Some(app) = Messenger::from_path(&key).or_else(|| Messenger::from_label(&key)) {
        return find(&|t| {
            Messenger::from_path(&t.path).or_else(|| Messenger::from_label(&t.name)) == Some(app)
        });
    }
    // A button pinned before its executable was known can later resolve.
    if !key.contains('\\') && key != discovery::UNNAMED {
        return find(&|t| t.name.eq_ignore_ascii_case(&key));
    }
    None
}

pub(super) fn key(items: &[Item], icon: &Item) -> String {
    if items.iter().filter(|t| t.id == icon.id).count() > 1 {
        let detail = serde_json::json!([icon.id, icon.name, icon.ordinal]);
        return format!("{BUTTON}{detail}");
    }
    icon.id.clone()
}

pub(super) fn indices(items: &[Item], saved: &[String]) -> Vec<usize> {
    let mut result = Vec::new();
    for pin in saved {
        if let Some(index) = resolve(items, pin)
            && !result.contains(&index)
        {
            result.push(index);
        }
    }
    result
}

pub(super) fn toggle(items: &[Item], saved: &mut Vec<String>, icon: &Item) -> bool {
    let Some(index) = items.iter().position(|t| t.same_icon(icon)) else {
        return false;
    };
    let before = saved.len();
    saved.retain(|s| resolve(items, s) != Some(index));
    if before == saved.len() {
        saved.push(key(items, &items[index]));
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon(name: &str, path: &str, n: i32) -> Item {
        Item {
            name: name.into(),
            path: path.into(),
            id: if path.is_empty() { name } else { path }.to_lowercase(),
            possible: vec![],
            runtime: Some(vec![42, n]),
            ordinal: 0,
            unread: Default::default(),
            hidden: true,
        }
    }

    #[test]
    fn pins_survive_store_updates_and_late_identification() {
        let items = [
            icon(
                "Mail",
                r"C:\Program Files\WindowsApps\Acme.Mail_2.0.0.0_x64__1234567890abc\App.exe",
                1,
            ),
            icon("Other", r"C:\Acme\Other.exe", 2),
            icon("企业微信 (3)", r"D:\Work\WXWork.exe", 3),
        ];
        let mut saved = vec![
            r"C:\Program Files\WindowsApps\Acme.Mail_1.0.0.0_x64__1234567890abc\App.exe".into(),
            "other".into(),
            "c:/acme/other.exe".into(),
            "企业微信".into(),
            "unrelated".into(),
        ];
        assert_eq!(indices(&items, &saved), [0, 1, 2]);
        assert!(toggle(&items, &mut saved, &items[1]));
        assert_eq!(indices(&items, &saved), [0, 2]);
        assert!(saved.contains(&"unrelated".to_string()));
    }
    #[test]
    fn same_executable_can_have_separately_pinned_buttons() {
        let path = r"C:\Acme\Tools.exe";
        let mut items = [
            icon("Audio", path, 1),
            icon("Display", path, 2),
            icon("Display", path, 3),
        ];
        items[2].ordinal = 1;
        let mut saved = vec![];
        for n in [2, 0, 1] {
            toggle(&items, &mut saved, &items[n]);
        }
        assert_eq!(indices(&items, &saved), [2, 0, 1]);
        toggle(&items, &mut saved, &items[1]);
        assert_eq!(indices(&items, &saved), [2, 0]);
        items.swap(0, 2);
        assert_eq!(indices(&items, &saved), [0, 2]);
    }
    #[test]
    fn ambiguous_display_fallback_does_not_choose_between_two_buttons() {
        let mut one = icon("Tool", "", 1);
        one.possible = vec![r"C:\One\Tool.exe".into(), r"D:\Two\Tool.exe".into()];
        let saved = vec![one.possible[0].clone()];
        assert_eq!(indices(&[one.clone()], &saved), [0]);
        let mut two = one.clone();
        two.runtime = Some(vec![42, 2]);
        assert!(indices(&[one, two], &saved).is_empty());
    }
}
