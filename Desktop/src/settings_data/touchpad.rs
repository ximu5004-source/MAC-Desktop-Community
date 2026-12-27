use super::*;
use windows::Win32::UI::WindowsAndMessaging::*;

// WinUser.h (SDK 26100): windows 0.62 doesn't yet project this SPI structure.
// Use the stable v1 layout. Presence and the global enable bit are read-only.
// https://learn.microsoft.com/windows/win32/api/winuser/ns-winuser-touchpad_parameters_v1
const GET: SYSTEM_PARAMETERS_INFO_ACTION = SYSTEM_PARAMETERS_INFO_ACTION(0xae);
const SET: SYSTEM_PARAMETERS_INFO_ACTION = SYSTEM_PARAMETERS_INFO_ACTION(0xaf);

#[derive(Clone, Copy, Default, Debug, PartialEq)]
#[repr(C)]
struct Parameters {
    version: u32,
    contacts: u32,
    legacy_features: u32,
    status: u32,
    options: u32,
    sensitivity: u32,
    speed: u32,
    feedback: u32,
    force: u32,
    width: u32,
    height: u32,
}
const _: () = assert!(size_of::<Parameters>() == 44);

#[derive(Clone, Copy, Debug)]
enum Field {
    Bit(u32),
    Sensitivity,
    Speed,
    Feedback,
    Force,
    Width,
    Height,
}
use Field::*;
const SWITCHES: &[(&str, Field)] = &[
    ("连接鼠标时仍可使用触摸板", Bit(0)),
    ("轻点一下进行单击", Bit(2)),
    ("轻点两下并拖动以多选", Bit(3)),
    ("双指轻点进行辅助点按", Bit(4)),
    ("按触摸板下角进行辅助点按", Bit(5)),
    ("跟随鼠标指针加速设置", Bit(6)),
    ("双指滚动", Bit(7)),
    ("双指捏合缩放", Bit(8)),
    ("反转滚动方向", Bit(9)),
    ("触觉反馈", Bit(1)),
];
const SENSITIVITY: &[&str] = &["最高", "高", "中等", "低", "最低"];

#[derive(Clone, Copy)]
pub struct Change {
    field: Field,
    expected: u32,
    next: u32,
}
impl Change {
    pub(super) fn toggle(&self) -> Option<bool> {
        matches!(self.field, Bit(_)).then_some(self.next != 0)
    }
    fn edit(self, p: &mut Parameters) -> R<()> {
        if !p.supports(self.field) {
            return Err("触摸板不可用，请刷新后重试".into());
        }
        if p.value(self.field) != self.expected {
            return Err("选项已更改，请刷新后重试".into());
        }
        let n = self.next;
        match self.field {
            Bit(bit) if n <= 1 => p.options = (p.options & !(1 << bit)) | (n << bit),
            Sensitivity if n < SENSITIVITY.len() as u32 => p.sensitivity = n,
            Speed if (1..=20).contains(&n) => p.speed = n,
            Feedback if n <= 100 => p.feedback = n,
            Force if n <= 100 => p.force = n,
            Width if n <= 100 => p.width = n,
            Height if n <= 100 => p.height = n,
            _ => return Err("触摸板参数超出支持范围".into()),
        }
        Ok(())
    }
    pub(super) fn apply(self) -> R<()> {
        let mut p = Parameters::query()?;
        self.edit(&mut p)?;
        if cfg!(test) {
            return Ok(());
        }
        unsafe {
            SystemParametersInfoW(
                SET,
                size_of::<Parameters>() as _,
                Some((&raw mut p).cast()),
                SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
            )
        }
        .map_err(err)?;
        let saved = Parameters::query()?;
        if !saved.supports(self.field) || saved.value(self.field) != self.next {
            return Err("驱动程序没有接受修改，请确认设备仍然连接".into());
        }
        Ok(())
    }
}

impl Parameters {
    fn query() -> R<Self> {
        let mut p = Self {
            version: 1,
            ..Self::default()
        };
        unsafe {
            SystemParametersInfoW(
                GET,
                size_of::<Self>() as _,
                Some((&raw mut p).cast()),
                Default::default(),
            )
        }
        .map_err(err)?;
        if p.version != 1 {
            return Err("触摸板接口版本不受支持".into());
        }
        Ok(p)
    }
    fn supports(&self, field: Field) -> bool {
        self.status & 1 != 0
            && match field {
                Bit(1) | Feedback => self.status & 32 != 0,
                Bit(index) => index < 10,
                Force => self.status & 64 != 0,
                _ => true,
            }
    }
    fn value(&self, field: Field) -> u32 {
        match field {
            Bit(bit) => self.options >> bit & 1,
            Sensitivity => self.sensitivity,
            Speed => self.speed,
            Feedback => self.feedback,
            Force => self.force,
            Width => self.width,
            Height => self.height,
        }
    }
    fn menu(&self, title: &str, field: Field) -> Entry {
        let label = |v: u32| match field {
            Sensitivity => SENSITIVITY
                .get(v as usize)
                .copied()
                .unwrap_or("自定义")
                .to_owned(),
            Speed => v.to_string(),
            Width | Height if v == 0 => "设备默认".into(),
            _ => format!("{v}%"),
        };
        let expected = self.value(field);
        let (start, end, step) = match field {
            Sensitivity => (0, 4, 1),
            Speed => (1, 20, 1),
            Width | Height => (0, 100, 5),
            _ => (0, 100, 10),
        };
        (start..=end)
            .step_by(step)
            .fold(line(title, label(expected)), |row, next| {
                row.option(
                    label(next),
                    (expected != next).then_some(Op::Touch(Change {
                        field,
                        expected,
                        next,
                    })),
                )
            })
    }
    fn populate(&self, s: &mut Sheet) {
        if self.status & 1 == 0 {
            s.head(if self.status & 2 != 0 {
                line("传统触摸板", "更多功能由设备厂商的驱动程序提供")
            } else {
                line("未检测到精确式触摸板", "连接触摸板后请点按右上角的刷新按钮")
            });
            return;
        }
        let status = if self.status & 16 != 0 {
            "使用中"
        } else if self.status & 8 == 0 {
            "已关闭"
        } else {
            "已暂停"
        };
        let mouse = if self.status & 4 != 0 {
            "已连接鼠标"
        } else {
            "未连接外接鼠标"
        };
        s.head(line(
            "精确式触摸板",
            format!("{status}  ·  最多 {} 指  ·  {mouse}", self.contacts),
        ));
        s.head(self.menu("光标速度", Speed));
        s.head(self.menu("轻点灵敏度", Sensitivity));
        for &(title, field) in SWITCHES {
            if self.supports(field) {
                let expected = self.value(field);
                s.head(line(title, "").button(
                    action(expected != 0),
                    Op::Touch(Change {
                        field,
                        expected,
                        next: 1 - expected,
                    }),
                ));
            }
        }
        for (title, field) in [
            ("辅助点按区域宽度", Width),
            ("辅助点按区域高度", Height),
            ("触觉反馈强度", Feedback),
            ("点按力度灵敏度", Force),
        ] {
            if self.supports(field) {
                s.add(self.menu(title, field));
            }
        }
    }
}
pub(super) fn read(s: &mut Sheet) {
    match Parameters::query() {
        Ok(p) => p.populate(s),
        Err(e) => s.head(line("系统未提供精确式触摸板控制", e)),
    }
    s.system(Pane::Touchpad, "设备总开关与三指、四指手势");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn unsupported_devices_have_no_interactive_rows() {
        for status in [0, 2, 4, 6] {
            let mut s = Sheet::default();
            Parameters {
                status,
                ..Default::default()
            }
            .populate(&mut s);
            assert!(
                s.rows.is_empty()
                    && s.top.len() == 1
                    && s.top[0].actions.is_empty()
                    && s.top[0].menu.is_empty()
            );
        }
    }
    #[test]
    fn only_the_requested_field_changes_on_supported_devices() {
        for status in [1, 33, 65, 97] {
            let p = Parameters {
                version: 1,
                status,
                options: 0xaaaa_aaaa,
                speed: 10,
                feedback: 60,
                force: 40,
                ..Default::default()
            };
            let mut s = Sheet::default();
            p.populate(&mut s);
            assert_eq!(s.top.len(), 12 + usize::from(status & 32 != 0));
            assert_eq!(
                s.rows.len(),
                2 + usize::from(status & 32 != 0) + usize::from(status & 64 != 0)
            );
            for row in s.rows.iter().chain(&s.top) {
                for op in row
                    .actions
                    .iter()
                    .map(|a| &a.1)
                    .chain(row.menu.iter().filter_map(|a| a.1.as_ref()))
                {
                    let Op::Touch(edit) = *op else {
                        panic!("non-touch action")
                    };
                    let mut current = p;
                    edit.edit(&mut current).unwrap();
                    assert_eq!(current.value(edit.field), edit.next);
                    assert!(edit.edit(&mut current).is_err());
                    assert_eq!(current.status, p.status);
                    if let Bit(_) = edit.field {
                        assert_eq!((current.options ^ p.options).count_ones(), 1);
                    }
                    Change {
                        expected: edit.next,
                        next: edit.expected,
                        ..edit
                    }
                    .edit(&mut current)
                    .unwrap();
                    assert_eq!(current, p);
                }
            }
        }
    }
}
