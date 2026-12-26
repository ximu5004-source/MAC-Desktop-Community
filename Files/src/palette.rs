//! A local command chooser. Bindings live on the browser window only.
use super::*;
use commands::{Act, keys};
use desktop_kit::components::Button;

#[derive(Clone)]
enum Target {
    Action(Act),
    Tab(usize),
}
struct Hit {
    title: String,
    hotkey: String,
    dest: Target,
}
fn score(query: &str, title: &str, hotkey: &str) -> Option<usize> {
    if query.is_empty() {
        return Some(0);
    }
    let name = title.to_lowercase();
    if name == query || hotkey == query {
        return Some(0);
    }
    if name.starts_with(query) {
        return Some(1);
    }
    if name.contains(query) || hotkey.contains(query) {
        return Some(2);
    }
    let mut iter = name.chars();
    query.chars().all(|c| iter.any(|v| v == c)).then_some(3)
}
impl Browser {
    fn hits(&self, cx: &App) -> Vec<Hit> {
        let q = self
            .text
            .read(cx)
            .committed_text()
            .trim()
            .replace(' ', "")
            .to_lowercase();
        let mut matches = Vec::with_capacity(100);
        let mut add = |title: String, hotkey: String, dest: Target| {
            if let Some(n) = score(&q, &title, &hotkey) {
                matches.push((
                    n,
                    Hit {
                        title,
                        hotkey,
                        dest,
                    },
                ))
            }
        };
        for (label, default, act) in keys() {
            if act == Act::Commands {
                continue;
            }
            let shortcut = self
                .prefs
                .shortcuts
                .get(label)
                .map(String::as_str)
                .unwrap_or(default);
            add(label.to_owned(), shortcut.into(), Target::Action(act));
        }
        for order in Order::ALL
            .into_iter()
            .filter(|k| k.available(self.pane().place()))
        {
            add(
                format!("排序 · {}", order.name()),
                String::new(),
                Target::Action(Act::Sort(order)),
            );
            add(
                format!("分组 · {}", order.name()),
                String::new(),
                Target::Action(Act::Group(Some(order))),
            );
        }
        for (i, tab) in self.tabs.iter().enumerate() {
            add(
                format!("转到标签页 · {}", tab.label()),
                if i < 9 {
                    format!("ctrl+{}", i + 1)
                } else {
                    String::new()
                },
                Target::Tab(i),
            );
        }
        let current = self.current;
        for (title, act) in [
            ("固定或取消固定标签页", Act::Pin(current)),
            ("在新窗口中移动此标签页", Act::Detach(current)),
            ("重命名当前标签页", Act::SaveTab(current)),
            ("关闭其他标签页", Act::CloseOther(current)),
            ("复制当前标签页", Act::DuplicateTab(current)),
        ] {
            add(title.into(), String::new(), Target::Action(act))
        }
        for (i, name) in self.prefs.workspaces.keys().enumerate() {
            add(
                format!("恢复工作区 · {name}"),
                String::new(),
                Target::Action(Act::Workspace(i)),
            )
        }
        matches.sort_by_key(|(score, _)| *score);
        matches.into_iter().map(|(_, row)| row).collect()
    }
    pub(super) fn run_command(&mut self, i: usize, w: &mut Window, cx: &mut Cx) {
        let Some(hit) = self.hits(cx).into_iter().nth(i) else {
            return;
        };
        self.prompt = None;
        self.panel_scroll = Default::default();
        self.reset_field(w, cx);
        match hit.dest {
            Target::Action(a) => self.perform(a, w, cx),
            Target::Tab(n) => self.activate_tab(n, w, cx),
        }
        cx.notify();
    }
    pub(super) fn command_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) -> bool {
        let key = e.keystroke.key.as_str();
        if matches!(self.prompt, Some(Prompt::Palette)) && !self.text.read(cx).is_composing() {
            if !matches!(key, "up" | "down") {
                return false;
            }
            let n = self.hits(cx).len();
            match key {
                "down" | "up" if n > 0 => {
                    self.command_index =
                        (self.command_index + if key == "down" { 1 } else { n - 1 }) % n;
                    self.panel_scroll.scroll_to_item(self.command_index);
                    cx.notify();
                    return true;
                }
                _ => (),
            }
        }
        if !matches!(self.prompt, Some(Prompt::Shortcut(_)))
            || self.input_active(w, cx)
            || key == "escape"
        {
            return false;
        }
        if key == "enter" {
            if !e.is_held {
                self.confirm(w, cx)
            };
            return true;
        }
        if e.keystroke.modifiers.platform
            || key.is_empty()
            || matches!(key, "shift" | "alt" | "control" | "ctrl" | "meta")
        {
            return true;
        }
        if !e.is_held {
            let code = if matches!(key, "backspace" | "delete")
                && e.keystroke.modifiers == Modifiers::default()
            {
                String::new()
            } else {
                interactions::chord(e)
            };
            self.err.clear();
            self.text.update(cx, |input, cx| input.set_text(code, cx));
            cx.notify();
        }
        true
    }
    pub(super) fn command_sheet(&self, w: &Window, cx: &mut Cx) -> Div {
        let list = self.hits(cx);
        let total = list.len();
        let mut rows = column()
            .id("command-results")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.panel_scroll)
            .pr(px(6.));
        for (i, hit) in list.into_iter().enumerate() {
            let active = i == self.command_index;
            let icon = if matches!(hit.dest, Target::Tab(_)) {
                Icon::Details
            } else {
                Icon::Forward
            };
            rows = rows.child(
                cell(("choice", i), hit.title, Some(icon), active)
                    .when(active, |d| {
                        d.text_color(t::signal()).font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!hit.hotkey.is_empty(), |d| {
                        d.child(quiet(hit.hotkey.replace('+', " + ")))
                    })
                    .on_click(cx.listener(move |s, _, w, cx| s.run_command(i, w, cx))),
            )
        }
        if total == 0 {
            rows = rows.child(empty(
                Icon::Search,
                "没有匹配的命令",
                "试试输入动作名，例如“压缩”或“分组”",
            ))
        }
        self.sheet("搜索命令", 548., 475., cx)
            .child(field("palette-search", &self.text, Some(Icon::Search), w, cx).w_full())
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(rows.size_full())
                    .child(scrollbar(
                        self.panel_scroll.clone(),
                        self.panel_thumb.clone(),
                    )),
            )
            .child(rule())
            .child(
                row()
                    .flex_none()
                    .h(px(24.))
                    .child(quiet(format!("{total} 项")))
                    .child(space())
                    .child(quiet("↑ ↓  选择    ⏎  执行    Esc  关闭"))
                    .child(space())
                    .child(
                        Button::new("keys-from-search", "快捷键…").on_click(cx.listener(
                            |s, _, w, cx| {
                                s.prompt = None;
                                s.reset_field(w, cx);
                                s.perform(Act::ShortcutHelp, w, cx)
                            },
                        )),
                    ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn command_matches_are_stable_and_keys_do_not_collide() {
        let mut labels = HashSet::new();
        let mut chords = HashSet::new();
        for (label, code, _) in keys() {
            assert!(labels.insert(label), "{label}");
            assert!(code.is_empty() || chords.insert(code), "{code}");
        }
        assert_eq!(score("文件夹", "新建文件夹", ""), Some(2));
        assert_eq!(score("建夹", "新建文件夹", ""), Some(3));
        assert_eq!(score("ctrl+k", "连接服务器", "ctrl+k"), Some(0));
        assert!(score("删除", "在右侧打开", "").is_none());
    }
}
