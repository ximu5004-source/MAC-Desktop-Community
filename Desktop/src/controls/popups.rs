use super::*;

pub(super) fn symbol(code: &'static str, on: bool) -> Div {
    div()
        .size(px(30.))
        .rounded_full()
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .bg(if on {
            theme::signal()
        } else {
            theme::wash_strong()
        })
        .text_color(if on { rgb(0xffffff) } else { theme::text() })
        .font_family("Segoe Fluent Icons")
        .text_size(px(15.))
        .child(code)
}

impl Desktop {
    pub(super) fn quick_switch(&self, t: Toggle, cx: &Context<Self>) -> AnyElement {
        let Some(on) = self.state(t) else {
            return sub("不可用").into_any_element();
        };
        let weak = cx.weak_entity();
        Switch::new(t.name(), on)
            .label(t.name())
            .disabled(self.hardware.busy.is_some() || self.radio_locked(t))
            .on_toggle(move |_, _, cx| {
                let _ = weak.update(cx, |d, cx| d.toggle(t, cx));
            })
            .into_any_element()
    }

    fn audio_panel(&self, cx: &Context<Self>) -> Div {
        let mut list = div().flex().flex_col().gap(px(12.));
        for (i, (label, setting, mute, code)) in [
            ("输出", Setting::Volume, Mute, "\u{e767}"),
            ("输入", Setting::Microphone, Mic, "\u{e720}"),
        ]
        .into_iter()
        .enumerate()
        {
            let mut card = group()
                .bg(glass::inner())
                .child(self.control_slider("音量", setting, cx));
            for (j, (name, id, selected)) in self.hardware.devices[i].iter().enumerate() {
                let device = id.clone();
                card = card.child(
                    div()
                        .id(("sound-device", i * 1000 + j))
                        .h(px(43.))
                        .flex_none()
                        .px(px(11.))
                        .flex()
                        .items_center()
                        .gap(px(10.))
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .on_click(cx.listener(move |d, _, w, cx| {
                            d.dispatch(Action::Device(device.clone()), w, cx)
                        }))
                        .child(symbol(code, *selected))
                        .child(
                            div()
                                .text_size(px(13.))
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .child(name.clone()),
                        )
                        .when(*selected, |s| {
                            s.child(div().text_color(theme::signal()).child("✓"))
                        }),
                );
            }
            let mut header = div()
                .flex()
                .items_center()
                .justify_between()
                .px(px(3.))
                .child(section(label));
            if let Some(off) = self.state(mute) {
                header = header.child(
                    Button::new(("sound-mute", i), if off { "取消静音" } else { "静音" })
                        .on_click(cx.listener(move |d, _, _, cx| d.toggle(mute, cx))),
                );
            }
            list = list.child(header).child(card);
        }
        list
    }

    pub fn status_panel(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let (name, body, toggle) = match self.panel {
            Panel::Bluetooth => ("蓝牙", self.bluetooth_panel(cx), Some(Bluetooth)),
            Panel::Network => (
                "网络",
                self.network_panel(radios::Place::Popup, w, cx),
                Some(Wifi),
            ),
            _ => ("声音", self.audio_panel(cx), None),
        };
        let header = div()
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .child(heading(name))
            .child(
                div()
                    .flex()
                    .gap(px(10.))
                    .items_center()
                    .child(
                        div()
                            .id("devices-refresh")
                            .size(px(29.))
                            .rounded_full()
                            .hover(|s| s.bg(theme::wash_strong()))
                            .cursor_pointer()
                            .font_family("Segoe Fluent Icons")
                            .flex()
                            .justify_center()
                            .items_center()
                            .on_click(cx.listener(|d, _, _, cx| {
                                if d.panel == Panel::Network {
                                    d.scan_wifi(true, cx);
                                }
                                d.refresh_devices(cx);
                                cx.notify()
                            }))
                            .child("\u{e72c}"),
                    )
                    .when_some(toggle, |s, t| s.child(self.quick_switch(t, cx))),
            );
        glass::popover()
            .absolute()
            .right(px(12.))
            .top(px(41.))
            .w(px(350.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(header)
            .child(
                div()
                    .id(("devices-list", self.panel as usize))
                    .max_h(px((self.screen[1] - 152.).min(563.)))
                    .overflow_y_scroll()
                    .child(body),
            )
            .map(|s| motion::popover(self.panel, 41., w, cx, s))
            .into_any_element()
    }
}
