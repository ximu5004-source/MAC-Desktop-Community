//! The menu-bar popovers and Settings share device snapshots and operations.
//! Only the window which opened a password field may display or submit it.
use super::popups::symbol;
use super::*;
use crate::connections::Device;
use crate::wireless::{Network as AccessPoint, WifiAction};
#[cfg(test)]
mod tests;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Place {
    Popup,
    Settings,
}

struct Password {
    target: AccessPoint,
    place: Place,
    input: Entity<TextInput>,
    _events: Subscription,
}

#[derive(Default)]
pub(super) struct State {
    networks: Option<Result<Vec<AccessPoint>, String>>,
    devices: Option<Result<Vec<Device>, String>>,
    wifi: Operation,
    bluetooth: Operation,
    password: Option<Password>,
    retry: Option<AccessPoint>,
}

#[derive(Default)]
struct Operation {
    epoch: u64,
    scanning: bool,
    discovering: bool,
    busy: bool,
    message: Option<Result<String, String>>,
}

impl Operation {
    fn scan(&mut self, discover: bool) -> Option<u64> {
        if self.busy || (self.scanning && (!discover || self.discovering)) {
            return None;
        }
        self.epoch = self.epoch.wrapping_add(1);
        self.scanning = true;
        self.discovering = discover;
        Some(self.epoch)
    }

    fn scanned(&mut self, epoch: u64) -> bool {
        if !self.scanning || self.epoch != epoch {
            return false;
        }
        self.scanning = false;
        self.discovering = false;
        true
    }

    fn begin(&mut self, message: String) {
        // An enumeration started before the click must never undo the result.
        self.epoch = self.epoch.wrapping_add(1);
        self.busy = true;
        self.scanning = false;
        self.discovering = false;
        self.message = Some(Ok(message));
    }

    fn finish(&mut self, result: Result<(), String>, success: String) {
        self.busy = false;
        self.message = Some(result.map(|_| success));
    }

    fn feedback(&self, body: Div) -> Div {
        let Some(message) = &self.message else {
            return body;
        };
        let (text, color) = match message {
            Ok(text) => (text, theme::signal()),
            Err(text) => (text, theme::danger()),
        };
        body.child(
            div()
                .flex_none()
                .px(px(4.))
                .text_size(px(12.))
                .text_color(color)
                .child(text.clone()),
        )
    }
}

fn card() -> Div {
    group().bg(glass::inner())
}

fn list() -> Div {
    div().flex().flex_none().flex_col().gap(px(10.))
}

impl Desktop {
    pub fn refresh_wireless(&mut self, cx: &mut Context<Self>) {
        use detail::Pane;
        if self.panel == Panel::Network || self.details.pane == Some(Pane::Wireless) {
            self.scan_wifi(false, cx);
        }
        if self.panel == Panel::Bluetooth || self.details.pane == Some(Pane::Pair) {
            self.scan_bluetooth(false, cx);
        }
    }

    pub(super) fn scan_wifi(&mut self, force: bool, cx: &mut Context<Self>) {
        let Some(epoch) = self.hardware.radios.wifi.scan(force) else {
            return;
        };
        if force {
            self.hardware.radios.wifi.message = None;
            self.hardware.radios.retry = None;
            self.refresh_device_views(cx);
        }
        cx.spawn(async move |weak, cx| {
            let rows = cx
                .background_spawn(async move {
                    settings_data::com(if force {
                        wireless::scan_networks
                    } else {
                        wireless::networks
                    })
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                let state = &mut d.hardware.radios;
                if state.wifi.scanned(epoch) {
                    match rows {
                        Err(e) if force && matches!(state.networks, Some(Ok(_))) => {
                            state.wifi.message = Some(Err(e));
                        }
                        rows => {
                            if let Ok(list) = &rows {
                                state.retry.take_if(|old| {
                                    !list.iter().any(|n| !n.connected && n.same_target(old))
                                });
                            }
                            state.networks = Some(rows);
                        }
                    }
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }

    fn scan_bluetooth(&mut self, discover: bool, cx: &mut Context<Self>) {
        let Some(epoch) = self.hardware.radios.bluetooth.scan(discover) else {
            return;
        };
        if discover {
            self.hardware.radios.bluetooth.message = None;
            self.refresh_device_views(cx);
        }
        cx.spawn(async move |weak, cx| {
            let rows = cx
                .background_spawn(
                    async move { settings_data::com(|| connections::bluetooth(discover)) },
                )
                .await;
            let _ = weak.update(cx, |d, cx| {
                let radios = &mut d.hardware.radios;
                if radios.bluetooth.scanned(epoch) {
                    match rows {
                        Ok(list) if discover => {
                            let count = list.iter().filter(|d| !d.paired).count();
                            radios.bluetooth.message = Some(Ok(if count == 0 {
                                "未发现新设备，请确认设备处于配对模式".to_owned()
                            } else {
                                format!("发现 {count} 台附近的设备")
                            }));
                            radios.devices = Some(Ok(list));
                        }
                        Err(e) if discover && matches!(radios.devices, Some(Ok(_))) => {
                            radios.bluetooth.message = Some(Err(e));
                        }
                        rows => radios.devices = Some(rows),
                    }
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn radio_locked(&self, t: Toggle) -> bool {
        match t {
            Wifi | Hotspot => {
                self.hardware.radios.wifi.busy || self.hardware.radios.wifi.discovering
            }
            Bluetooth => self.hardware.radios.bluetooth.busy,
            _ => false,
        }
    }

    pub(super) fn prepare_radio_toggle(&mut self, t: Toggle) {
        let state = &mut self.hardware.radios;
        let op = match t {
            Wifi => {
                state.password = None;
                state.retry = None;
                &mut state.wifi
            }
            Bluetooth => &mut state.bluetooth,
            _ => return,
        };
        op.begin(format!("正在切换 {}…", t.name()));
    }

    pub(super) fn finish_radio_toggle(&mut self, t: Toggle, on: bool, result: &Result<(), String>) {
        let hw = &mut self.hardware;
        let op = match t {
            Wifi => {
                if result.is_ok() {
                    hw.wifi = Some(on);
                    hw.radios.networks = None;
                }
                &mut hw.radios.wifi
            }
            Bluetooth => {
                if result.is_ok() {
                    hw.bt = Some(on);
                    hw.radios.devices = None;
                }
                &mut hw.radios.bluetooth
            }
            _ => return,
        };
        op.busy = false;
        op.message = result.as_ref().err().map(|e| Err(e.clone()));
    }

    fn radio_busy(&self, t: Toggle) -> bool {
        self.radio_locked(t)
            || matches!(
                (t, self.hardware.busy),
                (Bluetooth, Some(Bluetooth)) | (Wifi | Hotspot, Some(Wifi | Hotspot))
            )
    }

    fn cancel_password(&mut self, place: Place) -> bool {
        self.hardware
            .radios
            .password
            .take_if(|p| p.place == place)
            .is_some()
    }

    pub(crate) fn cancel_settings_password(&mut self) -> bool {
        self.cancel_password(Place::Settings)
    }

    pub(crate) fn cancel_popup_password(&mut self) {
        self.cancel_password(Place::Popup);
    }

    pub(crate) fn wifi_password_focused(&self, w: &Window, cx: &App) -> bool {
        self.hardware
            .radios
            .password
            .as_ref()
            .is_some_and(|p| p.input.focus_handle(cx).is_focused(w))
    }

    fn ask_password(
        &mut self,
        target: AccessPoint,
        place: Place,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.radio_busy(Wifi) || !target.can_enter_password() {
            return;
        }
        let input = cx.new(|cx| {
            let mut field = TextInput::new("输入 Wi-Fi 密码", cx).key_stop();
            field.set_masked(true, cx);
            field
        });
        let events = cx.subscribe(&input, |d, input, event: &InputEvent, cx| {
            if !d
                .hardware
                .radios
                .password
                .as_ref()
                .is_some_and(|p| p.input == input)
            {
                return;
            }
            match event {
                InputEvent::Confirm => d.submit_password(cx),
                InputEvent::Cancel => {
                    d.hardware.radios.password = None;
                    d.refresh_device_views(cx);
                }
                InputEvent::Changed => {}
            }
        });
        w.focus(&input.focus_handle(cx), cx);
        let state = &mut self.hardware.radios;
        state.wifi.message = None;
        state.retry = None;
        state.password = Some(Password {
            target,
            input,
            _events: events,
            place,
        });
        self.refresh_device_views(cx);
    }

    fn submit_password(&mut self, cx: &mut Context<Self>) {
        if self.radio_busy(Wifi) {
            return;
        }
        let Some(p) = self.hardware.radios.password.take() else {
            return;
        };
        let password = p.input.read(cx).committed_text();
        // Discard both the field contents and its undo history on submission.
        p.input.update(cx, |field, cx| field.set_text("", cx));
        self.change_wifi(p.target, Some(password), cx);
    }

    fn change_wifi(
        &mut self,
        network: AccessPoint,
        password: Option<String>,
        cx: &mut Context<Self>,
    ) {
        if self.radio_busy(Wifi) {
            return;
        }
        let state = &mut self.hardware.radios;
        state.password = None;
        state.retry = None;
        let (doing, done) = if network.connected {
            ("正在断开", "已断开")
        } else {
            ("正在连接", "已连接")
        };
        state.wifi.begin(format!("{doing}「{}」…", network.name));
        self.refresh_device_views(cx);
        cx.spawn(async move |weak, cx| {
            let (target, result) = cx
                .background_spawn(async move {
                    let result = settings_data::com(|| network.change(password.as_deref()));
                    (network, result)
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                let state = &mut d.hardware.radios;
                let note = format!("{done}「{}」", target.name);
                if result.is_err() && !target.connected && target.can_enter_password() {
                    state.retry = Some(target);
                }
                state.wifi.finish(result, note);
                d.scan_wifi(false, cx);
                d.dismiss_radio_result(Wifi, cx);
                d.refresh_network_state(cx);
                d.refresh_device_views(cx);
            });
        })
        .detach()
    }

    fn change_bluetooth(&mut self, device: Device, cx: &mut Context<Self>) {
        if self.radio_busy(Bluetooth) {
            return;
        }
        let Some((_, doing, done)) = bluetooth_action(&device) else {
            return;
        };
        self.hardware
            .radios
            .bluetooth
            .begin(format!("{doing}「{}」…", device.name));
        self.refresh_device_views(cx);
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    let note = format!("{done}「{}」", device.name);
                    (settings_data::com(|| device.change()), note)
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                d.hardware.radios.bluetooth.finish(result.0, result.1);
                d.scan_bluetooth(false, cx);
                d.dismiss_radio_result(Bluetooth, cx);
                d.refresh_audio(true, cx);
                d.refresh_device_views(cx);
            });
        })
        .detach()
    }

    // A later scan or click can change the result. Never clear its progress
    // or error when a previous successful action's timer expires.
    fn dismiss_radio_result(&self, kind: Toggle, cx: &mut Context<Self>) {
        let state = &self.hardware.radios;
        let op = if kind == Wifi {
            &state.wifi
        } else {
            &state.bluetooth
        };
        if !matches!(op.message, Some(Ok(_))) {
            return;
        }
        let message = op.message.clone();
        let epoch = op.epoch;
        cx.spawn(async move |weak, cx| {
            cx.background_executor().timer(Duration::from_secs(5)).await;
            let _ = weak.update(cx, |d, cx| {
                let state = &mut d.hardware.radios;
                let op = if kind == Wifi {
                    &mut state.wifi
                } else {
                    &mut state.bluetooth
                };
                if op.epoch == epoch && op.message == message && !op.busy {
                    op.message = None;
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn bluetooth_panel(&self, cx: &Context<Self>) -> Div {
        let state = &self.hardware.radios;
        let op = &state.bluetooth;
        let mut body = op.feedback(list());
        if self.hardware.bt == Some(false) {
            return body.child(sub("蓝牙已关闭"));
        }
        let busy = self.radio_busy(Bluetooth);
        body = body.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(section("我的设备"))
                .child(
                    Button::new(
                        "bt-discover",
                        if op.discovering {
                            "正在搜索…"
                        } else {
                            "搜索附近设备"
                        },
                    )
                    .disabled(busy || op.discovering)
                    .on_click(cx.listener(|d, _, _, cx| d.scan_bluetooth(true, cx))),
                ),
        );
        let devices = match &state.devices {
            None => return body.child(sub("正在读取设备…")),
            Some(Err(e)) => return body.child(sub(e.clone())),
            Some(Ok(rows)) => rows,
        };
        for paired in [true, false] {
            let mut count = 0;
            let mut rows = card();
            for (i, device) in devices
                .iter()
                .enumerate()
                .filter(|(_, d)| d.paired == paired)
            {
                let action = bluetooth_action(device);
                let code = if device.is_audio {
                    "\u{e7f6}"
                } else {
                    "\u{e702}"
                };
                let status = match (paired, device.connected, action.is_some()) {
                    (false, _, true) => "可配对",
                    (false, _, false) => "暂不可配对",
                    (true, true, true) => "已连接",
                    (true, true, false) => "已连接 · 系统管理",
                    (true, false, true) => "未连接",
                    (true, false, false) => "已配对 · 系统管理",
                };
                let item = div()
                    .id(("bt-device", i))
                    .min_w_0()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(symbol(code, device.connected))
                    .child(visual::captions(device.name.clone(), status));
                let mut row = radio_row();
                if let Some((name, _, _)) = action {
                    let chosen = device.clone();
                    let button_device = chosen.clone();
                    row = row
                        .child(item.when(!busy, |item| {
                            item.cursor_pointer()
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    d.change_bluetooth(chosen.clone(), cx)
                                }))
                        }))
                        .child(Button::new(("bt-action", i), name).disabled(busy).on_click(
                            cx.listener(move |d, _, _, cx| {
                                d.change_bluetooth(button_device.clone(), cx)
                            }),
                        ));
                } else {
                    row = row.child(item);
                }
                rows = rows.child(row);
                count += 1;
            }
            if count > 0 {
                if !paired {
                    body = body.child(section("附近的设备"));
                }
                body = body.child(rows);
            } else if paired {
                body = body.child(sub("没有已配对的蓝牙设备"));
            }
        }
        body
    }

    fn password_card(&self, prompt: &Password, w: &Window, cx: &Context<Self>) -> Div {
        let field = &prompt.input;
        let place = prompt.place;
        card()
            .p(px(12.))
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(9.))
                    .child(symbol("\u{e701}", true))
                    .child(visual::captions(
                        prompt.target.name.clone(),
                        "输入网络密码以加入",
                    )),
            )
            .child(
                desktop_kit::components::search_frame(
                    field.focus_handle(cx).is_focused(w),
                    !field.read(cx).text().is_empty(),
                )
                .h(px(34.))
                .rounded(px(9.))
                .child(glyph(Icon::Lock, 15., theme::text_muted()))
                .child(field.clone()),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap(px(8.))
                    .child(Button::new("wifi-cancel", "取消").on_click(cx.listener(
                        move |d, _, _, cx| {
                            d.cancel_password(place);
                            d.refresh_device_views(cx);
                        },
                    )))
                    .child(
                        Button::new("wifi-submit", "加入")
                            .disabled(self.radio_busy(Wifi))
                            .variant(ButtonVariant::Primary)
                            .on_click(cx.listener(|d, _, _, cx| d.submit_password(cx))),
                    ),
            )
    }

    fn choose_wifi(
        &mut self,
        network: AccessPoint,
        place: Place,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.radio_busy(Wifi) {
            return;
        }
        match network.action() {
            WifiAction::Password => self.ask_password(network, place, w, cx),
            WifiAction::Connect | WifiAction::Disconnect => self.change_wifi(network, None, cx),
            WifiAction::System => {
                if let Err(e) = shell::open("ms-availablenetworks:") {
                    self.hardware.radios.wifi.message =
                        Some(Err(format!("无法打开 Windows 网络验证窗口 · {e}")));
                    self.refresh_device_views(cx);
                }
            }
        }
    }

    pub(super) fn network_panel(&self, place: Place, w: &Window, cx: &Context<Self>) -> Div {
        let state = &self.hardware.radios;
        let mut body = list().child(
            card().child(
                div()
                    .flex()
                    .items_center()
                    .px(px(12.))
                    .py(px(10.))
                    .gap(px(10.))
                    .child(symbol("\u{e839}", self.hardware.network != "未连接"))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .child(div().truncate().child(self.hardware.network.clone()))
                            .when(!self.hardware.ip.is_empty(), |s| {
                                s.child(sub(self.hardware.ip.clone()))
                            }),
                    ),
            ),
        );
        if self.hardware.hotspot.is_some() {
            body = body.child(card().child(row("移动热点", self.quick_switch(Hotspot, cx))));
        }
        body = state.wifi.feedback(body);
        if self.hardware.wifi == Some(false) {
            return body.child(sub("Wi-Fi 已关闭"));
        }
        if let Some(prompt) = state.password.as_ref().filter(|p| p.place == place) {
            return body.child(self.password_card(prompt, w, cx));
        }
        if let Some(retry) = state.retry.clone() {
            body = body.child(
                div().flex().justify_end().child(
                    Button::new("wifi-retry", "重新输入密码")
                        .on_click(cx.listener(move |d, _, w, cx| {
                            d.ask_password(retry.clone(), place, w, cx)
                        }))
                        .disabled(self.radio_busy(Wifi)),
                ),
            );
        }
        let networks = match &state.networks {
            None => return body.child(sub("正在读取附近的网络…")),
            Some(Err(e)) => return body.child(sub(e.clone())),
            Some(Ok(rows)) if rows.is_empty() => return body.child(sub("未发现附近的网络")),
            Some(Ok(rows)) => rows,
        };
        let mut rows = card();
        let busy = self.radio_busy(Wifi);
        for (i, network) in networks.iter().enumerate() {
            let action = network.action();
            let (button, detail) = match action {
                WifiAction::Disconnect => ("断开", "已连接"),
                WifiAction::Password => ("连接", "需要密码"),
                WifiAction::Connect if !network.profile.is_empty() => ("连接", "已保存"),
                WifiAction::Connect => ("连接", "无需密码"),
                WifiAction::System => ("系统验证 ↗", "需要 Windows 验证"),
            };
            let chosen = network.clone();
            let button_target = chosen.clone();
            let entry = div()
                .id(("wifi-device", i))
                .flex_1()
                .min_w_0()
                .h_full()
                .flex()
                .items_center()
                .gap(px(10.))
                .child(symbol("\u{e701}", network.connected))
                .child(visual::captions(network.name.clone(), detail))
                .when(!busy && !network.connected, |item| {
                    item.cursor_pointer().on_click(
                        cx.listener(move |d, _, w, cx| d.choose_wifi(chosen.clone(), place, w, cx)),
                    )
                });
            let row = radio_row();
            #[cfg(test)]
            let row = row.on_children_prepainted(move |children, _, _| {
                if i == 0 {
                    tests::WIFI_BUTTON.set(children.last().map(|r| r.center()));
                }
            });
            rows = rows.child(
                row.child(entry)
                    .child(sub(format!("{}%", network.signal)))
                    .child(
                        Button::new(("wifi-action", i), button)
                            .disabled(busy)
                            .on_click(cx.listener(move |d, _, w, cx| {
                                d.choose_wifi(button_target.clone(), place, w, cx)
                            })),
                    ),
            );
        }
        body.child(section(if state.wifi.scanning {
            "正在查找网络…"
        } else {
            "附近的网络"
        }))
        .child(rows)
    }
}

fn radio_row() -> Div {
    div()
        .relative()
        .h(px(54.))
        .flex_none()
        .px(px(11.))
        .flex()
        .gap(px(9.))
        .items_center()
        .child(row_separator())
}

fn bluetooth_action(device: &Device) -> Option<(&'static str, &'static str, &'static str)> {
    if !device.paired && device.can_pair {
        Some(("配对", "正在配对", "已配对"))
    } else if device.can_disconnect {
        Some(("断开", "正在断开", "已断开"))
    } else if device.can_connect {
        Some(("连接", "正在连接", "已连接"))
    } else {
        None
    }
}
