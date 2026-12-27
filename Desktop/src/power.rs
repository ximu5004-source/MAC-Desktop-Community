use super::*;
use controls::{heading, sub};
use windows::Win32::{
    Foundation::{CloseHandle, ERROR_NOT_ALL_ASSIGNED, GetLastError, HANDLE, LUID},
    Security::*,
    System::{
        Power::*,
        Shutdown::*,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Command {
    Lock,
    LogOff,
    Shutdown,
    Restart,
    Sleep,
    Hibernate,
}
use Command::*;
const ITEMS: [(Command, &str, &str, &str); 6] = [
    (Lock, "锁定", "\u{e72e}", "保留当前会话"),
    (LogOff, "注销", "\u{f3b1}", "退出当前账户"),
    (Shutdown, "关机", "\u{e7e8}", "关闭电脑"),
    (Restart, "重新启动", "\u{e777}", "重新启动电脑"),
    (Sleep, "睡眠", "\u{e708}", "快速恢复工作"),
    (Hibernate, "休眠", "\u{e823}", "保存会话后关机"),
];

fn execute(command: Command) -> windows::core::Result<()> {
    unsafe {
        match command {
            Lock => return LockWorkStation(),
            LogOff => return ExitWindowsEx(EWX_LOGOFF, SHTDN_REASON_NONE),
            _ => {}
        }
        let mut luid = LUID::default();
        LookupPrivilegeValueW(None, SE_SHUTDOWN_NAME, &mut luid)?;
        let mut token = HANDLE::default();
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ADJUST_PRIVILEGES | TOKEN_QUERY,
            &mut token,
        )?;
        let enable = TOKEN_PRIVILEGES {
            PrivilegeCount: 1,
            Privileges: [LUID_AND_ATTRIBUTES {
                Luid: luid,
                Attributes: SE_PRIVILEGE_ENABLED,
            }],
        };
        let mut old = TOKEN_PRIVILEGES::default();
        let mut size = 0;
        let result = AdjustTokenPrivileges(
            token,
            false,
            Some(&enable),
            size_of::<TOKEN_PRIVILEGES>() as u32,
            Some(&mut old),
            Some(&mut size),
        )
        .and_then(|()| {
            if GetLastError() == ERROR_NOT_ALL_ASSIGNED {
                return Err(windows::core::Error::from_thread());
            }
            let outcome = match command {
                Shutdown => ExitWindowsEx(EWX_POWEROFF, SHTDN_REASON_NONE),
                Restart => ExitWindowsEx(EWX_REBOOT, SHTDN_REASON_NONE),
                _ if SetSuspendState(command == Hibernate, false, false) => Ok(()),
                _ => Err(windows::core::Error::from_thread()),
            };
            let _ = AdjustTokenPrivileges(token, false, Some(&old), 0, None, None);
            outcome
        });
        let _ = CloseHandle(token);
        result
    }
}
#[derive(Default)]
pub(crate) struct Modes {
    sleep: bool,
    hibernate: bool,
}
impl Modes {
    pub fn read() -> Self {
        let mut cap = SYSTEM_POWER_CAPABILITIES::default();
        let known = unsafe { GetPwrCapabilities(&mut cap) };
        Self {
            sleep: !known || cap.SystemS1 || cap.SystemS2 || cap.SystemS3 || cap.AoAc,
            hibernate: !known || (cap.SystemS4 && cap.HiberFilePresent),
        }
    }
    fn supports(&self, command: Command) -> bool {
        match command {
            Sleep => self.sleep,
            Hibernate => self.hibernate,
            _ => true,
        }
    }
}

struct Grid {
    compact: bool,
    width: f32,
    pad: f32,
    gap: f32,
    tile: f32,
}
impl Grid {
    fn fit([w, h]: [f32; 2]) -> Self {
        let width = (w - 24.).clamp(252., 560.);
        let compact = h < 570. || width < 500.;
        let (pad, gap) = if width < 402. {
            (12., 6.)
        } else if compact {
            (18., 8.)
        } else {
            (24., 10.)
        };
        // Align at integral points to avoid a wrapped fourth row at fractional DPI.
        let tile = ((width - 2. * (pad + gap)) / 3.).floor();
        Self {
            compact,
            width,
            pad,
            gap,
            tile,
        }
    }
}
impl Desktop {
    pub fn power_menu(&self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let grid = Grid::fit(self.screen);
        let compact = grid.compact;
        let stroke = if theme::is_dark() {
            rgba(0xffffff33)
        } else {
            rgba(0x15151922)
        };
        let light = if theme::is_dark() {
            rgba(0xffffff24)
        } else {
            rgba(0xffffff48)
        };
        let mut box_view = glass::panel(glass::sheet_radius())
            .p(px(grid.pad))
            .flex()
            .flex_col()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(12.))
                    .child(
                        img(self.mac.clone())
                            .size(px(44.))
                            .rounded_full()
                            .object_fit(ObjectFit::Cover),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .flex()
                            .flex_col()
                            .gap(px(2.))
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .child(std::env::var("USERNAME").unwrap_or_default()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.))
                                    .opacity(0.76)
                                    .child("MAC Desktop · JONA"),
                            ),
                    )
                    .child(
                        div()
                            .id("power-close")
                            .cursor_pointer()
                            .size(px(32.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(glass::inner())
                            .hover(move |s| s.bg(light))
                            .text_size(px(20.))
                            .child("×")
                            .on_click(cx.listener(|d, _, w, cx| d.show(Panel::Home, w, cx))),
                    ),
            );
        if let Some(choice) = self.power_choice {
            let title = ITEMS.iter().find(|i| i.0 == choice).unwrap().1;
            box_view = box_view
                .w(px(grid.width.min(418.)))
                .gap(px(15.))
                .child(heading(format!("确定要{title}吗？")))
                .child(sub(if matches!(choice, LogOff | Shutdown | Restart) {
                    "请先保存正在编辑的文件。"
                } else {
                    "当前打开的应用会保留。"
                }))
                .child(
                    div()
                        .flex()
                        .gap(px(12.))
                        .mt(px(8.))
                        .child(
                            Button::new("power-cancel", "取消")
                                .on_click(cx.listener(|d, _, w, cx| d.back(w, cx))),
                        )
                        .child(
                            Button::new("power-confirm", title)
                                .variant(ButtonVariant::Primary)
                                .on_click(cx.listener(move |d, _, w, cx| {
                                    if d.panel != Panel::PowerMenu
                                        || d.power_choice.take() != Some(choice)
                                    {
                                        return;
                                    }
                                    d.show(Panel::Home, w, cx);
                                    if let Err(err) = execute(choice) {
                                        diagnostics::win_error("power.execute", &err);
                                        d.report(format!("无法{title} · {err}"));
                                        cx.notify()
                                    }
                                })),
                        ),
                );
        } else {
            let mut options = div().flex().flex_wrap().justify_center().gap(px(grid.gap));
            for (index, (command, label, code, hint)) in ITEMS.into_iter().enumerate() {
                let enabled = self.power_modes.supports(command);
                options = options.child(
                    div()
                        .id(("power-action", index))
                        .w(px(grid.tile))
                        .h(px(if compact { 90. } else { 116. }))
                        .rounded(px(if compact { 14. } else { 18. }))
                        .flex()
                        .flex_col()
                        .justify_center()
                        .items_center()
                        .gap(px(if compact { 4. } else { 7. }))
                        .bg(glass::inner())
                        .when(!enabled, |d| d.opacity(0.46))
                        .when(enabled, |d| {
                            d.cursor_pointer()
                                .hover(move |s| s.bg(light))
                                .active(|s| s.opacity(0.76))
                                .on_click(cx.listener(move |d, _, _, cx| {
                                    if d.panel == Panel::PowerMenu {
                                        d.power_choice = Some(command);
                                        cx.notify()
                                    }
                                }))
                        })
                        .child(
                            div()
                                .font_family("Segoe Fluent Icons")
                                .text_size(px(if compact { 24. } else { 29. }))
                                .line_height(px(if compact { 27. } else { 34. }))
                                .child(code),
                        )
                        .child(div().font_weight(FontWeight::SEMIBOLD).child(label))
                        .when(grid.tile >= 96., |tile| {
                            tile.child(
                                div()
                                    .truncate()
                                    .child(if enabled { hint } else { "当前不可用" })
                                    .text_size(px(12.))
                                    .opacity(0.75),
                            )
                        }),
                );
            }
            box_view = box_view
                .w(px(grid.width))
                .when(self.screen[1] >= 412., |panel| {
                    panel.child(
                        div()
                            .mt(px(if compact { 12. } else { 24. }))
                            .text_size(px(25.))
                            .line_height(px(32.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("电源与会话"),
                    )
                })
                .when(self.screen[1] >= 460., |panel| {
                    panel.child(
                        div()
                            .mt(px(4.))
                            .opacity(0.77)
                            .child("选择这台电脑的下一步操作。"),
                    )
                })
                .child(options.mt(px(if compact { 12. } else { 22. })))
                .child(
                    div()
                        .mt(px(if compact { 12. } else { 22. }))
                        .pt(px(if compact { 10. } else { 18. }))
                        .border_t_1()
                        .border_color(stroke)
                        .flex()
                        .justify_between()
                        .items_center()
                        .child(
                            div()
                                .text_size(px(12.))
                                .opacity(0.78)
                                .child("Esc 返回或关闭"),
                        )
                        .child(
                            div()
                                .id("power-back")
                                .cursor_pointer()
                                .rounded_full()
                                .flex()
                                .items_center()
                                .justify_center()
                                .w(px(76.))
                                .h(px(36.))
                                .border_1()
                                .border_color(stroke)
                                .bg(glass::inner())
                                .hover(move |s| s.bg(light))
                                .child("取消")
                                .on_click(cx.listener(|d, _, w, cx| d.back(w, cx))),
                        ),
                );
        }
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .id("power-scroll")
                    .max_h(px((self.screen[1] - 24.).max(100.)))
                    .overflow_y_scroll()
                    .child(box_view.flex_none().opacity(motion::curve(
                        motion::enter("power-enter", 160, w, cx),
                        0.2,
                        0.8,
                        0.2,
                        1.,
                    ))),
            )
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::Grid;

    #[test]
    fn power_tiles_always_fit_three_per_row() {
        for dpi in [96., 120., 144., 168., 192., 240., 288.] {
            for width in (900..=5120).step_by(11) {
                let available = width as f32 * 96. / dpi;
                let m = Grid::fit([available, available * 0.5625]);
                let inner = m.width - 2. * m.pad;
                assert!(m.width + 24. <= available);
                assert!(3. * m.tile + 2. * m.gap <= inner + 0.01);
                assert!(4. * m.tile + 3. * m.gap > inner);
                assert!(m.tile >= 80.);
            }
        }
    }
}
