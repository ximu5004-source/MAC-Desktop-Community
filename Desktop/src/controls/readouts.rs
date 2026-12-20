//! Device calls can cross a process boundary or wait for a monitor. Keep one
//! read in flight and discard stale levels if a newer slider write has won.
use super::*;
use Setting::{Brightness, Microphone, Volume};

pub(super) struct Needs {
    pub display: bool,
    pub audio: bool,
    pub network: bool,
    pub sliders: bool,
    pub storage: bool,
}

impl Needs {
    pub(super) fn for_view(page: Option<Page>, panel: Panel) -> Self {
        Self {
            display: page == Some(Display) || panel == Panel::Quick,
            audio: page == Some(Sound) || matches!(panel, Panel::Quick | Panel::Audio),
            network: page == Some(Network)
                || matches!(panel, Panel::Quick | Panel::Bluetooth | Panel::Network),
            sliders: matches!(page, Some(Input | Power)),
            storage: page == Some(Storage),
        }
    }
}

#[derive(Default)]
pub(super) struct Poll {
    active: bool,
    trailing: bool,
}
impl Poll {
    pub(super) fn begin(&mut self, required: bool) -> bool {
        if self.active {
            self.trailing |= required;
            return false;
        }
        self.active = true;
        true
    }
    pub(super) fn end(&mut self) -> bool {
        self.active = false;
        std::mem::take(&mut self.trailing)
    }
}

#[derive(Default)]
pub(super) struct Output {
    poll: Poll,
    pub(super) hdr: Option<bool>,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) enum Scope {
    Settings,
    Quick,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(super) struct Binding {
    pub(super) device: display::Device,
    pub(super) epoch: u64,
    scope: Scope,
}

impl Binding {
    pub(super) fn current(self, d: &Desktop) -> bool {
        d.display_binding(self.scope) == Some(self)
    }
}

impl Desktop {
    pub(super) fn display_binding(&self, scope: Scope) -> Option<Binding> {
        let requested = match scope {
            Scope::Quick if self.panel == Panel::Quick => self.quick_display,
            Scope::Quick => return None,
            Scope::Settings => self.chosen.map(|mode| mode.device),
        };
        let device = display::selected_device(&self.monitors, requested)?;
        if requested.is_some_and(|id| id != device) {
            return None;
        }
        Some(Binding {
            device,
            epoch: self.brightness_epoch,
            scope,
        })
    }

    pub(crate) fn reset_display_readouts(&mut self) {
        self.brightness_epoch = self.brightness_epoch.wrapping_add(1);
        self.hardware.outputs.clear();
        self.dragging_slider.reset_brightness();
    }

    #[cfg(test)]
    pub(crate) fn verify_display_targets(&mut self) {
        let settings = self.display_binding(Scope::Settings).unwrap();
        let panel = self.panel;
        let original = self.quick_display;
        self.panel = Panel::Quick;
        let mut stale = 0;
        for m in &self.monitors {
            self.quick_display = Some(m.screen.device);
            let quick = self.display_binding(Scope::Quick).unwrap();
            assert_eq!(quick.device, m.screen.device);
            assert!(quick.current(self) && settings.current(self));
            self.quick_display = Some(settings.device);
            if quick.device != settings.device {
                assert!(!quick.current(self));
                stale += 1;
            }
        }
        let last = self.display_binding(Scope::Quick).unwrap();
        self.panel = Panel::Home;
        assert!(!last.current(self));
        self.quick_display = original;
        self.panel = panel;
        self.reset_display_readouts();
        assert!(!settings.current(self));
        assert_ne!(self.display_binding(Scope::Settings), Some(settings));
        println!(
            "quick_screens={} stale_targets_rejected={}",
            self.monitors.len(),
            stale + 2
        );
    }

    pub(crate) fn refresh_audio(&mut self, refreshed: bool, cx: &mut Context<Self>) {
        if !self.hardware.audio_poll.begin(refreshed) {
            return;
        }
        let list = refreshed
            && (self.panel == Panel::Audio || self.visible_settings_page(cx) == Some(Sound));
        let revisions = [Volume, Microphone].map(|s| self.dragging_slider.revision(s));
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    settings_data::com(|| {
                        Ok((
                            system::audio(false, None, None).ok(),
                            system::audio(true, None, None).ok(),
                            list.then(|| {
                                [
                                    system::devices(false).unwrap_or_default(),
                                    system::devices(true).unwrap_or_default(),
                                ]
                            }),
                        ))
                    })
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.hardware.audio_poll.end() {
                    d.refresh_audio(true, cx);
                    return;
                }
                let Ok((output, input, devices)) = result else {
                    diagnostics::error("settings.audio", "read_failed");
                    return;
                };
                let mut changed = false;
                if d.dragging_slider.accepts(Volume, revisions[0]) && output != d.hardware.audio {
                    if output.map(|value| value.1) != d.hardware.audio.map(|value| value.1) {
                        cx.emit(crate::Redraw::Menu);
                    }
                    d.hardware.audio = output;
                    changed = true;
                }
                if d.dragging_slider.accepts(Microphone, revisions[1]) && input != d.hardware.mic {
                    d.hardware.mic = input;
                    changed = true;
                }
                if let Some(devices) = devices
                    && devices != d.hardware.devices
                {
                    d.hardware.devices = devices;
                    changed = true;
                }
                if changed {
                    d.refresh_device_views(cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn select_quick_display(&mut self, device: display::Device, cx: &mut Context<Self>) {
        if self.panel != Panel::Quick || !self.monitors.iter().any(|m| m.screen.device == device) {
            return;
        }
        self.quick_display = Some(device);
        self.read_output(device, cx);
        cx.emit(crate::Redraw::Overlay);
    }

    pub fn refresh_display_controls(&mut self, cx: &mut Context<Self>) {
        let quick = self.display_binding(Scope::Quick);
        if let Some(binding) = quick {
            self.read_output(binding.device, cx);
        }
        if (quick.is_none() || self.visible_settings_page(cx) == Some(Display))
            && let Some(binding) = self.display_binding(Scope::Settings)
            && quick.is_none_or(|q| q.device != binding.device)
        {
            self.read_output(binding.device, cx);
        }
    }

    fn read_output(&mut self, device: display::Device, cx: &mut Context<Self>) {
        if !self
            .hardware
            .outputs
            .entry(device)
            .or_default()
            .poll
            .begin(true)
        {
            return;
        }
        let epoch = self.brightness_epoch;
        let revision = self.dragging_slider.display_revision(device);
        cx.spawn(async move |weak, cx| {
            let start = Instant::now();
            let (hdr, val) = cx
                .background_spawn(async move {
                    (
                        system::hdr(Some(device), None).ok(),
                        system::brightness(Some(device), None).ok(),
                    )
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                // A dock/undock can reuse a Windows device name. Do not clear
                // a new screen's poll or apply a level from the old topology.
                if epoch != d.brightness_epoch {
                    return;
                }
                let Some(output) = d.hardware.outputs.get_mut(&device) else {
                    return;
                };
                let again = output.poll.end();
                output.hdr = hdr;
                d.dragging_slider.accept_display(device, revision, val);
                diagnostics::state(
                    "display.read",
                    format_args!(
                        "ddc={} hdr={} elapsed_ms={}",
                        val.is_some(),
                        hdr.is_some(),
                        start.elapsed().as_millis()
                    ),
                    false,
                );
                let in_settings = d
                    .display_binding(Scope::Settings)
                    .is_some_and(|s| s.device == device);
                let in_quick = d
                    .display_binding(Scope::Quick)
                    .is_some_and(|s| s.device == device);
                if in_settings {
                    cx.emit(crate::Redraw::Settings);
                }
                if in_quick {
                    cx.emit(crate::Redraw::Overlay);
                }
                if again && (in_settings || in_quick) {
                    d.read_output(device, cx);
                }
            });
        })
        .detach();
    }

    pub(super) fn display_level(&self, cx: &Context<Self>) -> AnyElement {
        if self.slider_display(Brightness).is_some() {
            return self.slider("亮度", Brightness, cx);
        }
        if self.reading_brightness(Scope::Settings) {
            return row("亮度", sub("正在读取显示器…")).into_any_element();
        }
        row(
            "亮度",
            div()
                .flex()
                .items_center()
                .gap(px(9.))
                .child(sub("未收到显示器响应，请检查 DDC/CI"))
                .child(Button::new("read-brightness", "重试").on_click(cx.listener(
                    |d, _, _, cx| {
                        d.refresh_display_controls(cx);
                        d.refresh_device_views(cx);
                    },
                ))),
        )
        .into_any_element()
    }
    pub(super) fn reading_brightness(&self, scope: Scope) -> bool {
        self.display_binding(scope)
            .and_then(|b| self.hardware.outputs.get(&b.device))
            .is_some_and(|o| o.poll.active)
    }
}

#[cfg(test)]
mod tests {
    use super::Poll;
    #[test]
    fn hardware_requests_do_not_follow_unrelated_settings_pages() {
        use super::{Needs, Page, Panel};
        for (page, _, _, _, _) in crate::controls::PAGES {
            let view = Needs::for_view(Some(page), Panel::Home);
            assert_eq!(view.display, page == Page::Display);
            assert_eq!(view.network, page == Page::Network);
            assert_eq!(view.storage, page == Page::Storage);
            assert_eq!(view.audio, page == Page::Sound);
            assert_eq!(view.sliders, matches!(page, Page::Input | Page::Power));
        }
        assert!(Page::matching("全局快捷键").contains(&Page::Input));
        let quick = Needs::for_view(None, Panel::Quick);
        assert!(quick.display && quick.audio && quick.network);
        assert!(!quick.storage && !quick.sliders);
        let sound = Needs::for_view(None, Panel::Audio);
        assert!(sound.audio && !sound.display && !sound.network);
        let combined = Needs::for_view(Some(Page::Display), Panel::Bluetooth);
        assert!(combined.display && combined.network);
    }
    #[test]
    fn device_requests_collapse_to_one_trailing_read() {
        let mut p = Poll::default();
        assert!(p.begin(true));
        for n in 0..10000 {
            assert!(!p.begin(n == 7));
        }
        assert!(p.end());
        assert!(p.begin(true));
        for _ in 0..10000 {
            assert!(!p.begin(false));
        }
        assert!(!p.end());
        assert!(p.begin(false));
    }
}
