use super::*;
use crate::native;
use windows::Win32::{
    Storage::FileSystem::*, System::SystemServices::FILE_READ_ONLY_VOLUME, UI::Shell::*,
};

// The SSF request mask is NOT the bit offset. SHELLSTATEA has two separate
// packs of BOOL bitfields, with several legacy members in between.
#[derive(Clone, Copy)]
struct Field {
    title: &'static str,
    mask: SSF_MASK,
    word: u8,
    bit: u8,
}
const FIELDS: &[Field] = &[
    Field {
        title: "显示隐藏的文件和文件夹",
        mask: SSF_SHOWALLOBJECTS,
        word: 1,
        bit: 0,
    },
    Field {
        title: "显示已知文件类型的扩展名",
        mask: SSF_SHOWEXTENSIONS,
        word: 1,
        bit: 1,
    },
    Field {
        title: "双击打开项目",
        mask: SSF_DOUBLECLICKINWEBVIEW,
        word: 1,
        bit: 5,
    },
    Field {
        title: "以彩色显示加密或压缩的 NTFS 文件",
        mask: SSF_SHOWCOMPCOLOR,
        word: 1,
        bit: 4,
    },
    Field {
        title: "悬停时显示文件夹和桌面项目的提示",
        mask: SSF_SHOWINFOTIP,
        word: 1,
        bit: 11,
    },
    Field {
        title: "使用复选框选择项目",
        mask: SSF_AUTOCHECKSELECT,
        word: 2,
        bit: 3,
    },
    Field {
        title: "只显示图标，隐藏缩略图",
        mask: SSF_ICONSONLY,
        word: 2,
        bit: 4,
    },
    Field {
        title: "在缩略图上显示文件类型图标",
        mask: SSF_SHOWTYPEOVERLAY,
        word: 2,
        bit: 5,
    },
    Field {
        title: "显示状态栏",
        mask: SSF_SHOWSTATUSBAR,
        word: 2,
        bit: 6,
    },
    Field {
        title: "在单独的进程中打开文件夹窗口",
        mask: SSF_SEPPROCESS,
        word: 2,
        bit: 0,
    },
];
impl Field {
    fn state(self, ss: SHELLSTATEA) -> bool {
        let bits = if self.word == 1 {
            ss._bitfield1
        } else {
            ss._bitfield2
        };
        bits & (1 << self.bit) != 0
    }
    fn encode(self, on: bool) -> SHELLSTATEA {
        let bits = i32::from(on) << self.bit;
        SHELLSTATEA {
            _bitfield1: if self.word == 1 { bits } else { 0 },
            _bitfield2: if self.word == 2 { bits } else { 0 },
            ..Default::default()
        }
    }
    fn current(self) -> Option<bool> {
        // A void API can leave an unsupported field untouched.
        let query = |initial| {
            let mut ss = self.encode(initial);
            unsafe { SHGetSetSettings(Some(&mut ss), self.mask, false) };
            self.state(ss)
        };
        let value = query(false);
        (value == query(true)).then_some(value)
    }
}
fn explorer(s: &mut Sheet) {
    s.note="这些选项只影响 Windows 文件资源管理器。Arke 的隐藏项目和系统文件在它自己的“显示”菜单中单独设置。".into();
    for (idx, f) in FIELDS.iter().enumerate() {
        let entry = match f.current() {
            Some(on) => line(f.title, "").button(action(on), Op::Explorer(idx, !on)),
            None => line(f.title, "当前系统未提供状态"),
        };
        if idx < 5 {
            s.head(entry);
        } else {
            s.add(entry);
        }
    }
    s.system(Pane::Explorer, "系统保护文件和高级搜索行为");
}
pub(super) fn set_explorer(idx: usize, on: bool) -> R<()> {
    let field = *FIELDS.get(idx).ok_or("未知文件夹选项")?;
    if field.current() != Some(!on) {
        return Err("文件夹选项已更改，请先刷新".into());
    }
    if !cfg!(test) {
        let mut ss = field.encode(on);
        unsafe { SHGetSetSettings(Some(&mut ss), field.mask, true) };
        if field.current() != Some(on) {
            return Err("文件资源管理器没有接受当前修改".into());
        }
    }
    Ok(())
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub root: String,
    pub label: String,
    mount: String,
    serial: u32,
    fs: String,
    writable: bool,
}
fn valid_drive(root: &str) -> bool {
    matches!(root.as_bytes(), [b'A'..=b'Z', b':', b'\\'])
}
impl Volume {
    fn get(root: &str) -> R<Self> {
        if !valid_drive(root) {
            return Err("无效驱动器".into());
        }
        let mut fs = [0u16; 128];
        let mut label = [0u16; 256];
        let mut mount = [0u16; 64];
        let mut flags = 0;
        let mut serial = 0;
        let path = HSTRING::from(root);
        unsafe {
            if !matches!(GetDriveTypeW(&path), 2 | 3) {
                return Err("当前磁盘未连接".into());
            }
            GetVolumeInformationW(
                &path,
                Some(&mut label),
                Some(&mut serial),
                None,
                Some(&mut flags),
                Some(&mut fs),
            )
            .map_err(err)?;
            GetVolumeNameForVolumeMountPointW(&path, &mut mount).map_err(err)?;
        }
        Ok(Self {
            root: root.into(),
            label: wide(&label),
            fs: wide(&fs),
            mount: wide(&mount),
            serial,
            writable: flags & FILE_READ_ONLY_VOLUME == 0,
        })
    }
    fn paths(&self) -> Vec<String> {
        let mut len = 0;
        let name = HSTRING::from(&self.mount);
        unsafe {
            let _ = GetVolumePathNamesForVolumeNameW(&name, None, &mut len);
        }
        if !(2..=65536).contains(&len) {
            return vec![];
        }
        let mut buf = vec![0u16; len as usize];
        if unsafe { GetVolumePathNamesForVolumeNameW(&name, Some(&mut buf), &mut len) }.is_err() {
            return vec![];
        }
        buf.split(|n| *n == 0)
            .take_while(|s| !s.is_empty())
            .map(wide)
            .filter(|p| !p.eq_ignore_ascii_case(&self.root))
            .collect()
    }
    pub(super) fn limit(&self) -> usize {
        if matches!(self.fs.as_str(), "FAT" | "FAT32" | "exFAT") {
            11
        } else {
            32
        }
    }
    fn validate(&self, name: &str) -> R<()> {
        if !self.writable || self.mount.is_empty() {
            return Err("此卷不可更名".into());
        }
        if name.is_empty()
            || name != name.trim()
            || name.encode_utf16().count() > self.limit()
            || name
                .chars()
                .any(|c| c.is_control() || "\\/:*?\"<>|".contains(c))
        {
            return Err(format!(
                "请输入 1 至 {} 个字符。不能包含路径符号或首尾空格。",
                self.limit()
            ));
        }
        Ok(())
    }
    pub(super) fn rename(&self, name: &str) -> R<()> {
        self.validate(name)?;
        if Self::get(&self.root)? != *self {
            return Err("驱动器或卷标已改变，请先刷新".into());
        }
        if !cfg!(test) && name != self.label {
            unsafe { SetVolumeLabelW(&HSTRING::from(&self.root), &HSTRING::from(name)) }
                .map_err(err)?;
            let saved = Self::get(&self.root)?;
            if saved.mount != self.mount || !saved.label.eq_ignore_ascii_case(name) {
                return Err("未能确认新卷标，请刷新".into());
            }
        }
        Ok(())
    }
}
fn volumes(s: &mut Sheet) {
    s.note =
        "显示已连接的本地磁盘、可移动磁盘及其装载路径。更改卷标只会修改磁盘的显示名称。".into();
    s.empty = "没有可读取的本地磁盘";
    for d in native::drives() {
        let Ok(v) = Volume::get(&d.path) else {
            s.add(line(&d.path, "暂时无法读取卷信息").button("打开", Op::External(d.path.clone())));
            continue;
        };
        let title = if v.label.is_empty() {
            if d.removable {
                "可移动磁盘"
            } else {
                "本地磁盘"
            }
        } else {
            &v.label
        };
        let gb = |bytes: u64| bytes as f64 / 1073741824.;
        let info = format!(
            "{} · 可用 {:.1} GB，共 {:.1} GB{}",
            v.fs,
            gb(d.free),
            gb(d.total),
            if v.writable { "" } else { " · 只读" }
        );
        let mut row = line(format!("{title}  {}", v.root.trim_end_matches('\\')), info)
            .button("打开", Op::External(d.path.clone()))
            .button("复制路径", Op::Clipboard(d.path));
        let paths = v.paths();
        if v.writable {
            row = row.button("更改卷标…", Op::Label(v));
        }
        s.add(row);
        for path in paths {
            s.add(line("其他装载路径", path.clone()).button("复制路径", Op::Clipboard(path)));
        }
    }
    s.system(Pane::Volumes, "分区、格式化与驱动器号等磁盘管理选项");
}
pub(super) fn read(p: Pane, s: &mut Sheet) {
    if p == Pane::Explorer {
        explorer(s);
    } else {
        volumes(s);
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn shell_mask_does_not_alias_the_state_bitfield() {
        for (i, f) in FIELDS.iter().enumerate() {
            let on = f.encode(true);
            assert!(f.state(on));
            assert!(!f.state(f.encode(false)));
            for g in FIELDS.iter().skip(i + 1) {
                assert!(g.mask != f.mask && !g.state(on));
            }
        }
    }
    #[test]
    fn labels_use_utf16_limits_and_local_mounts_only() {
        assert!(valid_drive("D:\\"));
        for bad in ["", "C:", "Z:/", "1:\\", "F:\\other", "\\\\host\\share\\"] {
            assert!(!valid_drive(bad));
        }
        let mut v = Volume {
            root: "D:\\".into(),
            label: "".into(),
            mount: "m".into(),
            serial: 3,
            fs: "NTFS".into(),
            writable: true,
        };
        for bad in ["", " ", "bad:path", "x\0y", "broken ", "bad|name"] {
            assert!(v.validate(bad).is_err());
        }
        assert!(v.validate(&"🌱".repeat(16)).is_ok());
        assert!(v.validate(&"🌱".repeat(17)).is_err());
        v.fs = "exFAT".into();
        assert!(v.validate("123456789012").is_err());
        v.writable = false;
        assert!(v.validate("a").is_err());
    }
}
