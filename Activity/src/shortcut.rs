//! Capture key choices inside the focused dialog only. The OS may register
//! one complete shortcut after explicit confirmation, never individual keys.
use super::*;
use prefs::Binding;
fn binding_overlaps_desktop(key: Binding) -> bool {
    key.alt && !key.shift && desktop_kit::DESKTOP_HOTKEYS.contains(&(key.code as u8))
}
fn choice(k: &Keystroke) -> Option<Binding> {
    let m = k.modifiers;
    if m.platform || !m.control {
        return None;
    }
    let code = match k.key.as_str() {
        "escape" => 0x1b,
        text if text.len() == 1 && text.as_bytes()[0].is_ascii_alphanumeric() => {
            text.as_bytes()[0].to_ascii_uppercase() as u16
        }
        text => {
            let f = text.strip_prefix('f')?.parse::<u16>().ok()?;
            if !(1..=11).contains(&f) {
                return None;
            }
            0x6f + f
        }
    };
    let binding = Binding {
        code,
        alt: m.alt,
        shift: m.shift,
    };
    binding.supported().then_some(binding)
}
impl Monitor {
    pub(super) fn start_binding(&mut self, w: &mut Window, cx: &mut Cx) {
        let began = Instant::now();
        self.present(
            Panel::Bind {
                began,
                key: None,
                error: false,
            },
            w,
            cx,
        );
        cx.spawn_in(w, async move |weak, cx| {
            cx.background_executor()
                .timer(Duration::from_secs(15))
                .await;
            let _ = weak.update_in(cx, |s, w, cx| {
                if matches!(s.panel,Some(Panel::Bind{began:v,key:None,..})if v==began) {
                    s.escape(w, cx);
                    s.toast("快捷键未更改", false, cx)
                }
            });
        })
        .detach()
    }
    fn finish_binding(&mut self, key: Option<Binding>, w: &mut Window, cx: &mut Cx) {
        self.prefs.hotkey = key.is_some();
        if let Some(chord) = key {
            self.prefs.chord = chord
        }
        self.panel = None;
        self.focus.focus(w, cx);
        self.settings_refresh(w, cx);
        self.unfreeze(cx);
    }
    pub(super) fn bind_key(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Cx) {
        if e.is_held {
            return;
        }
        let k = &e.keystroke;
        if k.modifiers == Modifiers::default() {
            match k.key.as_str() {
                "escape" => {
                    self.escape(w, cx);
                    return;
                }
                "backspace" => {
                    self.finish_binding(None, w, cx);
                    return;
                }
                "enter" => {
                    if let Some(Panel::Bind {
                        key: Some(chord), ..
                    }) = self.panel
                    {
                        self.finish_binding(Some(chord), w, cx);
                        return;
                    }
                }
                _ => (),
            }
        }
        if let Some(Panel::Bind { key, error, .. }) = &mut self.panel {
            *key = choice(k);
            *error = key.is_none();
            cx.notify()
        }
    }
    pub(super) fn binding_card(&self, key: Option<Binding>, error: bool, cx: &mut Cx) -> Div {
        let title = if error {
            "此组合不可用".to_string()
        } else {
            key.map_or_else(|| "请按下组合键".into(), Binding::text)
        };
        column()
            .gap(px(14.))
            .child(
                row()
                    .h(px(89.))
                    .bg(t::wash_strong())
                    .rounded(px(14.))
                    .justify_center()
                    .child(heading(title).text_color(if error {
                        t::danger()
                    } else {
                        t::signal()
                    })),
            )
            .child(label(
                "按 Ctrl + Alt 或 Ctrl + Shift，再按字母、数字或 F1 至 F11。",
            ))
            .child(if key.is_some_and(binding_overlaps_desktop) {
                quiet("桌面也会使用此组合，两个程序中只有一个能响应。").text_color(t::danger())
            } else {
                quiet("Esc 取消，Backspace 停用。切换窗口会取消录制。")
            })
            .child(
                row()
                    .gap(px(8.))
                    .child(Button::new("key-reset", "恢复默认").on_click(cx.listener(
                        |s, _, _, cx| {
                            if let Some(Panel::Bind { key, error, .. }) = &mut s.panel {
                                *key = Some(Binding::default());
                                *error = false;
                                cx.notify()
                            }
                        },
                    )))
                    .child(space())
                    .child(
                        Button::new("key-cancel", "取消")
                            .on_click(cx.listener(|s, _, w, cx| s.escape(w, cx))),
                    )
                    .child(
                        Button::new("key-apply", "使用并启用")
                            .variant(ButtonVariant::Primary)
                            .disabled(key.is_none())
                            .on_click(cx.listener(move |s, _, w, cx| {
                                if key.is_some() {
                                    s.finish_binding(key, w, cx)
                                }
                            })),
                    ),
            )
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn excludes_bare_modifiers_text_input_and_system_chords() {
        for keys in [
            "space",
            "ctrl-space",
            "alt-space",
            "ctrl-alt-space",
            "a",
            "escape",
            "ctrl-c",
            "ctrl-shift-escape",
            "ctrl-alt-delete",
            "ctrl-alt-f12",
            "ctrl-alt-f19",
        ] {
            assert_eq!(choice(&Keystroke::parse(keys).unwrap()), None, "{keys}")
        }
        let valid = |k| choice(&Keystroke::parse(k).unwrap()).unwrap();
        assert_eq!(valid("ctrl-alt-escape"), Binding::default());
        assert!(binding_overlaps_desktop(valid("ctrl-alt-n")));
        assert!(!binding_overlaps_desktop(valid("ctrl-shift-n")));
        assert!(!binding_overlaps_desktop(valid("ctrl-alt-escape")));
        assert_eq!(valid("ctrl-shift-f10").text(), "Ctrl + Shift + F10");
        assert_eq!(valid("ctrl-alt-m").text(), "Ctrl + Alt + M")
    }
}
