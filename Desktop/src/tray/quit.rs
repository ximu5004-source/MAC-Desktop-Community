use super::{Item, invoke, menu, shell, with_com};
use windows::Win32::{System::Com::*, UI::Accessibility::*};

fn quit_label(label: &str, name: &str) -> bool {
    let label = label
        .split('\t')
        .next()
        .unwrap_or("")
        .replace('&', "")
        .replace('…', "");
    let label = label.trim().trim_end_matches("...");
    [
        "退出应用",
        "退出程序",
        "退出软件",
        "退出",
        "結束",
        "離開",
        "結束程式",
        "Quit",
        "Exit",
    ]
    .iter()
    .any(|s| label.eq_ignore_ascii_case(s))
        || ["Quit ", "Exit ", "退出", "退出 "]
            .iter()
            .any(|p| label.eq_ignore_ascii_case(&format!("{p}{name}")))
}

pub(crate) fn request_quit(icon: Item, path: &str) -> Result<(), String> {
    let anchor = menu::Anchor::at_cursor().ok_or("无法定位应用菜单")?;
    let name = shell::label(path);
    let popup = invoke(icon, true, Some(anchor), "quit")?.ok_or("请在应用菜单中选择退出")?;
    let invoked = with_com(|| unsafe {
        let h = popup.window()?;
        let owner = shell::window_executable(h)?;
        if !shell::packaged::same_executable(path, owner.to_str()?) {
            return None;
        }
        let api: IUIAutomation =
            CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER).ok()?;
        let element = api.ElementFromHandle(h).ok()?;
        let all = element
            .FindAll(TreeScope_Descendants, &api.CreateTrueCondition().ok()?)
            .ok()?;
        let mut quit = None;
        for i in 0..all.Length().ok()? {
            let e = all.GetElement(i).ok()?;
            if e.CurrentControlType().ok()? != UIA_MenuItemControlTypeId
                || !e.CurrentIsEnabled().ok()?.as_bool()
                || !quit_label(&e.CurrentName().ok()?.to_string(), &name)
            {
                continue;
            }
            if quit.is_some() {
                return None;
            }
            quit = e
                .GetCurrentPatternAs::<IUIAutomationInvokePattern>(UIA_InvokePatternId)
                .ok();
        }
        if popup.window() != Some(h) {
            return None;
        }
        quit?.Invoke().ok()
    });
    invoked.ok_or_else(|| "请在应用菜单中选择退出".into())
}

#[cfg(test)]
mod tests {
    #[test]
    fn only_exact_app_exit_commands_are_accepted() {
        for label in ["退出", "退出微信", "Quit 微信", "Exit\tCtrl+Q"] {
            assert!(super::quit_label(label, "微信"));
        }
        for label in [
            "退出登录",
            "退出群聊",
            "退出其他应用",
            "退出游戏模式",
            "注销",
            "Exit settings",
        ] {
            assert!(!super::quit_label(label, "微信"));
        }
    }
}
