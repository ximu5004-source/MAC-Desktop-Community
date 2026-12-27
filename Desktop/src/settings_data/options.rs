//! Windows' built-in pointer, caret and interaction options. Reads and writes
//! run on the detail worker. No input hooks or per-window adjustments.
use super::*;
use crate::preferences;
use windows::Win32::UI::{Accessibility::MOUSEKEYS, WindowsAndMessaging::*};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    LockDelay,
    Hover,
    Trail,
    Horizontal,
    Speed,
    Ramp,
    Contact,
    Caret,
    Blink,
    Notice,
    Submenu,
}
use Key::*;

#[derive(Clone, Copy)]
pub struct Change {
    key: Key,
    expected: u32,
    next: u32,
}

impl Key {
    fn values(self) -> &'static [u32] {
        match self {
            LockDelay => &[200, 400, 600, 800, 1000, 1200, 1500, 1800, 2200],
            Hover | Submenu => &[0, 100, 200, 300, 400, 500, 750, 1000, 1500],
            Trail => &[0, 2, 3, 4, 5, 6, 7],
            Horizontal => &[0, 1, 2, 3, 4, 5, 6, 8, 10, 12, 15, 20],
            Speed => &[10, 20, 40, 60, 80, 100, 120, 160, 200, 240, 300, 360],
            Ramp => &[1000, 1500, 2000, 2500, 3000, 3500, 4000, 4500, 5000],
            Contact => &[
                CONTACTVISUALIZATION_OFF,
                CONTACTVISUALIZATION_ON,
                CONTACTVISUALIZATION_PRESENTATIONMODE,
            ],
            Caret => &[
                1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18, 19, 20,
            ],
            Blink => &[200, 300, 400, 500, 530, 600, 700, 800, 900, 1000, u32::MAX],
            Notice => &[5, 7, 10, 15, 30, 60, 120, 300],
        }
    }
    fn label(self, n: u32) -> String {
        match (self, n) {
            (Trail, 0 | 1) | (Horizontal, 0) | (Contact, 0) => "关".into(),
            (Trail, _) => format!("{n} 级"),
            (Horizontal, _) => format!("{n} 字符"),
            (Speed, _) => format!("{n} 像素/秒"),
            (Contact, 1) => "标准".into(),
            (Contact, 2) => "加深并放大".into(),
            (Contact, _) => "系统自定义".into(),
            (Caret, _) => format!("{n} 像素"),
            (Blink, u32::MAX) => "不闪烁".into(),
            (Notice, _) if n.is_multiple_of(60) => format!("{} 分钟", n / 60),
            (Notice, _) => format!("{n} 秒"),
            _ => format!("{n} 毫秒"),
        }
    }
    fn entry(self, title: &str) -> Entry {
        let Ok(now) = self.read() else {
            return line(title, "系统未提供此选项");
        };
        self.values()
            .iter()
            .fold(line(title, self.label(now)), |row, &n| {
                let selected = now == n || (self == Trail && now == 1 && n == 0);
                row.option(
                    self.label(n),
                    (!selected).then_some(Op::Set(Change {
                        key: self,
                        expected: now,
                        next: n,
                    })),
                )
            })
    }
    fn api(self) -> (SYSTEM_PARAMETERS_INFO_ACTION, SYSTEM_PARAMETERS_INFO_ACTION) {
        match self {
            LockDelay => (SPI_GETMOUSECLICKLOCKTIME, SPI_SETMOUSECLICKLOCKTIME),
            Hover => (SPI_GETACTIVEWNDTRKTIMEOUT, SPI_SETACTIVEWNDTRKTIMEOUT),
            Trail => (SPI_GETMOUSETRAILS, SPI_SETMOUSETRAILS),
            Horizontal => (SPI_GETWHEELSCROLLCHARS, SPI_SETWHEELSCROLLCHARS),
            Contact => (SPI_GETCONTACTVISUALIZATION, SPI_SETCONTACTVISUALIZATION),
            Caret => (SPI_GETCARETWIDTH, SPI_SETCARETWIDTH),
            Notice => (SPI_GETMESSAGEDURATION, SPI_SETMESSAGEDURATION),
            Submenu => (SPI_GETMENUSHOWDELAY, SPI_SETMENUSHOWDELAY),
            Speed | Ramp | Blink => unreachable!("separate API"),
        }
    }
    fn read(self) -> R<u32> {
        #[cfg(test)]
        if let Some(n) = STAGED.lock().get(&self) {
            return Ok(*n);
        }
        match self {
            Speed => Ok(mouse_keys()?.iMaxSpeed),
            Ramp => Ok(mouse_keys()?.iTimeToMaxSpeed),
            Blink => match unsafe { GetCaretBlinkTime() } {
                0 => Err("无法读取闪烁间隔".into()),
                n => Ok(n),
            },
            _ => {
                let mut n = 0u32;
                unsafe {
                    SystemParametersInfoW(
                        self.api().0,
                        0,
                        Some((&raw mut n).cast()),
                        Default::default(),
                    )
                }
                .map_err(err)?;
                Ok(n)
            }
        }
    }
    fn write(self, mut n: u32) -> R<()> {
        if cfg!(test) {
            #[cfg(test)]
            STAGED.lock().insert(self, n);
            return Ok(());
        }
        let persist = SPIF_UPDATEINIFILE | SPIF_SENDCHANGE;
        unsafe {
            match self {
                Blink => SetCaretBlinkTime(n),
                Speed | Ramp => {
                    let mut keys = mouse_keys()?;
                    if self == Speed {
                        keys.iMaxSpeed = n;
                    } else {
                        keys.iTimeToMaxSpeed = n;
                    }
                    SystemParametersInfoW(
                        SPI_SETMOUSEKEYS,
                        keys.cbSize,
                        Some((&raw mut keys).cast()),
                        persist,
                    )
                }
                LockDelay | Contact => {
                    SystemParametersInfoW(self.api().1, 0, Some((&raw mut n).cast()), persist)
                }
                Horizontal | Trail | Submenu => {
                    SystemParametersInfoW(self.api().1, n, None, persist)
                }
                Hover | Caret | Notice => {
                    SystemParametersInfoW(self.api().1, 0, Some(n as usize as *mut _), persist)
                }
            }
        }
        .map_err(err)
    }
}
fn mouse_keys() -> R<MOUSEKEYS> {
    let mut keys = MOUSEKEYS {
        cbSize: size_of::<MOUSEKEYS>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETMOUSEKEYS,
            keys.cbSize,
            Some((&raw mut keys).cast()),
            Default::default(),
        )
    }
    .map_err(err)?;
    Ok(keys)
}
#[cfg(test)]
static STAGED: std::sync::LazyLock<parking_lot::Mutex<std::collections::HashMap<Key, u32>>> =
    std::sync::LazyLock::new(Default::default);

impl Change {
    pub(super) fn apply(self) -> R<()> {
        if !self.key.values().contains(&self.next) {
            return Err("数值超出可选范围".into());
        }
        if self.key.read()? != self.expected {
            return Err("设置已更改，请刷新后重试".into());
        }
        self.key.write(self.next)?;
        let actual = self.key.read()?;
        if actual != self.next && !(self.key == Trail && self.next == 0 && actual == 1) {
            return Err(format!("Windows 实际采用了 {}", self.key.label(actual)));
        }
        Ok(())
    }
}
pub(super) fn toggle(title: &str, id: &'static str) -> Entry {
    match preferences::access(id, None) {
        Ok(on) => line(title, "").button(action(on), Op::Access(id, !on)),
        Err(_) => line(title, "系统未提供状态"),
    }
}
pub(super) fn read(p: Pane, s: &mut Sheet) {
    match p {
        Pane::Pointer => {
            s.head(toggle("单击锁定", "click"));
            s.head(LockDelay.entry("按住多久后锁定"));
            s.head(toggle("将指针移到对话框默认按钮上", "snap"));
            s.head(toggle("悬停时激活窗口", "activate"));
            s.head(Hover.entry("悬停激活延迟"));
            s.head(Horizontal.entry("水平滚轮每次滚动"));
            s.head(Trail.entry("指针轨迹长度"));
            s.head(toggle("显示指针阴影", "cursor"));
            s.head(toggle("按 Ctrl 显示指针位置", "sonar"));
            s.head(Contact.entry("触屏轻触指示器"));
            s.add(toggle("用数字小键盘移动指针", "mousekeys"));
            s.add(toggle(
                "左 Alt + 左 Shift + Num Lock 切换鼠标键",
                "keys_hot",
            ));
            s.add(toggle("仅在 Num Lock 打开时使用鼠标键", "keys_num"));
            s.add(toggle("在任务栏中显示鼠标键图标", "keys_show"));
            s.add(toggle("按住 Ctrl 加速或 Shift 减速", "keys_mod"));
            s.add(Speed.entry("鼠标键最高速度"));
            s.add(Ramp.entry("达到最高速度所需时间"));
            s.system(p, "更换系统指针方案和硬件驱动");
        }
        Pane::Typing => {
            s.head(Caret.entry("文本光标粗细"));
            s.head(Blink.entry("文本光标闪烁间隔 · 当前会话"));
            s.head(toggle("启用粘滞键", "sticky"));
            s.head(toggle("连按五次 Shift 切换粘滞键", "sticky_hot"));
            s.head(toggle("连续按两次修饰键时将其锁定", "sticky_twice"));
            s.head(toggle("同时按两个键时关闭粘滞键", "sticky_cancel"));
            s.head(toggle("按下修饰键时播放声音", "sticky_sound"));
            s.head(toggle("显示粘滞键图标", "sticky_show"));
            s.head(toggle("使用快捷键启用粘滞键时提醒", "sticky_confirm"));
            s.head(toggle("使用快捷键切换粘滞键时播放声音", "sticky_beep"));
            s.add(toggle("启用筛选键", "filter"));
            s.add(toggle("长按右 Shift 八秒切换筛选键", "filter_hot"));
            s.add(toggle("筛选键接受按键时播放声音", "filter_sound"));
            s.add(toggle("显示筛选键图标", "filter_show"));
            s.add(toggle("使用快捷键启用筛选键时提醒", "filter_confirm"));
            s.add(toggle("使用快捷键切换筛选键时播放声音", "filter_beep"));
            s.add(toggle("启用切换键提示音", "toggle"));
            s.add(toggle("长按 Num Lock 五秒切换提示音", "toggle_hot"));
            s.add(toggle("使用快捷键启用切换键时提醒", "toggle_confirm"));
            s.add(toggle("使用快捷键切换提示音时播放声音", "toggle_beep"));
            s.system(p, "屏幕键盘与高级键盘辅助功能");
        }
        Pane::Effects => {
            s.head(toggle("最小化和最大化窗口时显示动画", "zoom_motion"));
            s.head(toggle("在窗口内部播放动画", "motion"));
            s.head(toggle("拖动时显示窗口内容", "dragwindow"));
            s.head(toggle("允许贴靠窗口", "arrange"));
            s.head(toggle("拖动到屏幕边缘时贴靠", "dockmoving"));
            s.head(toggle("将上、下边缘拉到屏幕边缘时纵向展开", "snapsizing"));
            s.head(Notice.entry("Windows 通知停留时间"));
            s.add(Submenu.entry("子菜单展开延迟"));
            s.add(toggle("打开菜单时播放动画", "menumotion"));
            s.add(toggle("菜单使用淡入效果", "menufade"));
            s.add(toggle("工具提示动画", "tipmotion"));
            s.add(toggle("工具提示使用淡入效果", "tipfade"));
            s.add(toggle("下拉框展开动画", "combomotion"));
            s.add(toggle("平滑滚动列表", "listmotion"));
            s.add(toggle("菜单阴影", "shadow"));
            s.note = "这些选项控制 Windows 的交互效果。自绘界面的应用可能使用自己的动画。".into();
            s.system(p, "多桌面和 Alt + Tab 的高级选项");
        }
        _ => unreachable!(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn numeric_options_are_bounded_and_ignore_stale_views() {
        for key in [
            LockDelay, Hover, Trail, Horizontal, Speed, Ramp, Contact, Caret, Blink, Notice,
            Submenu,
        ] {
            let values = key.values();
            assert!(values.windows(2).all(|v| v[0] < v[1]));
            let old = values[0];
            STAGED.lock().insert(key, old);
            let edit = Change {
                key,
                expected: old,
                next: values[1],
            };
            assert!(
                Change {
                    next: 456456,
                    ..edit
                }
                .apply()
                .is_err()
            );
            edit.apply().unwrap();
            assert_eq!(key.read().unwrap(), values[1]);
            assert!(edit.apply().is_err());
            STAGED.lock().remove(&key);
        }
    }
}
