//! Extended desktop layout. Keep the active paths and their exact display modes.
//! Only source positions change. A validated preview isn't saved until accepted.
pub(super) mod projection;
use super::*;
use windows::Win32::Foundation::{ERROR_INSUFFICIENT_BUFFER, ERROR_INVALID_PARAMETER, POINTL};

type R<T> = Result<T, String>;
const CHANGED: &str = "显示器已更改，请刷新后重新排列";
const UNSUPPORTED: &str = "当前显示器处于镜像或虚拟桌面模式，无法单独排列";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
    Above,
    Below,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    Center,
    End,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Arrangement {
    pub original: Vec<Screen>,
    pub screens: Vec<Screen>,
}

impl Arrangement {
    pub fn new(screens: &[Screen]) -> Self {
        Self {
            original: screens.to_vec(),
            screens: screens.to_vec(),
        }
    }

    fn index(&self, d: Device) -> R<usize> {
        self.screens
            .iter()
            .position(|s| s.device == d)
            .ok_or_else(|| CHANGED.into())
    }

    pub fn set_primary(&mut self, device: Device) -> R<()> {
        let origin = self.screens[self.index(device)?];
        let mut next = self.screens.clone();
        for s in &mut next {
            s.primary = s.device == device;
            s.left = pos(i64::from(s.left) - i64::from(origin.left))?;
            s.top = pos(i64::from(s.top) - i64::from(origin.top))?;
        }
        validate(&next)?;
        self.screens = next;
        Ok(())
    }

    pub fn beside(&mut self, device: Device, reference: Device, side: Side, align: Align) -> R<()> {
        let mut next = self.screens.clone();
        let b = next[self.index(reference)?];
        let a = &mut next[self.index(device)?];
        if device == reference {
            return Err(CHANGED.into());
        }
        let (x, y) = (i64::from(b.left), i64::from(b.top));
        let (w, h) = (i64::from(a.width), i64::from(a.height));
        let (bw, bh) = (i64::from(b.width), i64::from(b.height));
        let offset = |diff: i64| match align {
            Align::Start => 0,
            Align::Center => diff / 2,
            Align::End => diff,
        };
        let (left, top) = match side {
            Side::Left => (x - w, y + offset(bh - h)),
            Side::Right => (x + bw, y + offset(bh - h)),
            Side::Above => (x + offset(bw - w), y - h),
            Side::Below => (x + offset(bw - w), y + bh),
        };
        a.left = pos(left)?;
        a.top = pos(top)?;
        let main = next.iter().find(|s| s.primary).ok_or(CHANGED)?.device;
        let mut draft = Self::new(&next);
        draft.set_primary(main)?;
        self.screens = draft.screens;
        Ok(())
    }

    pub fn side(&self, device: Device, reference: Device) -> Option<Side> {
        let a = self.screens[self.index(device).ok()?];
        let b = self.screens[self.index(reference).ok()?];
        let (x, y) = intersection(&a, &b);
        if x == 0 && y > 0 {
            Some(if a.left < b.left {
                Side::Left
            } else {
                Side::Right
            })
        } else if y == 0 && x > 0 {
            Some(if a.top < b.top {
                Side::Above
            } else {
                Side::Below
            })
        } else {
            None
        }
    }
}

fn pos(x: i64) -> R<i32> {
    i32::try_from(x).map_err(|_| "显示器位置超出桌面范围".to_string())
}

fn intersection(a: &Screen, b: &Screen) -> (i64, i64) {
    let span = |x: i32, w: i32, y: i32, v: i32| {
        (i64::from(x) + i64::from(w)).min(i64::from(y) + i64::from(v)) - i64::from(x.max(y))
    };
    (
        span(a.left, a.width, b.left, b.width),
        span(a.top, a.height, b.top, b.height),
    )
}

fn validate(screens: &[Screen]) -> R<()> {
    let n = screens.len();
    if n < 2
        || screens.iter().filter(|s| s.primary).count() != 1
        || screens
            .iter()
            .any(|s| s.width <= 0 || s.height <= 0 || (s.primary && (s.left != 0 || s.top != 0)))
    {
        return Err(CHANGED.into());
    }
    let mut connected = vec![false; n];
    connected[0] = true;
    for _ in 1..n {
        for (i, a) in screens.iter().enumerate() {
            for (j, b) in screens.iter().enumerate().skip(i + 1) {
                let (w, h) = intersection(a, b);
                if a.device == b.device {
                    return Err(UNSUPPORTED.into());
                }
                if w > 0 && h > 0 {
                    return Err("这两个显示器会重叠，请选择另一个方向".into());
                }
                if ((w == 0 && h > 0) || (w > 0 && h == 0)) && (connected[i] || connected[j]) {
                    connected[i] = true;
                    connected[j] = true;
                }
            }
        }
    }
    if !connected.iter().all(|v| *v) {
        return Err("所有显示器需要边缘相连，请先移动最外侧的屏幕".into());
    }
    Ok(())
}

#[derive(Clone)]
struct NativeLayout {
    paths: Vec<DISPLAYCONFIG_PATH_INFO>,
    modes: Vec<DISPLAYCONFIG_MODE_INFO>,
    aware: SET_DISPLAY_CONFIG_FLAGS,
}

impl NativeLayout {
    fn read() -> R<Self> {
        for (flags, aware) in [
            (
                QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE | QDC_VIRTUAL_REFRESH_RATE_AWARE,
                SDC_VIRTUAL_MODE_AWARE | SDC_VIRTUAL_REFRESH_RATE_AWARE,
            ),
            (
                QDC_ONLY_ACTIVE_PATHS | QDC_VIRTUAL_MODE_AWARE,
                SDC_VIRTUAL_MODE_AWARE,
            ),
        ] {
            for _ in 0..3 {
                let (mut n, mut len) = (0, 0);
                let size = unsafe { GetDisplayConfigBufferSizes(flags, &mut n, &mut len) };
                if size == ERROR_INVALID_PARAMETER {
                    break;
                }
                size.ok().map_err(|e| e.to_string())?;
                if n == 0 || len == 0 {
                    return Err(CHANGED.into());
                }
                let mut paths = vec![DISPLAYCONFIG_PATH_INFO::default(); n as usize];
                let mut modes = vec![DISPLAYCONFIG_MODE_INFO::default(); len as usize];
                let query = unsafe {
                    QueryDisplayConfig(
                        flags,
                        &mut n,
                        paths.as_mut_ptr(),
                        &mut len,
                        modes.as_mut_ptr(),
                        None,
                    )
                };
                if query == ERROR_INSUFFICIENT_BUFFER {
                    continue;
                }
                if query == ERROR_INVALID_PARAMETER {
                    break;
                }
                query.ok().map_err(|e| e.to_string())?;
                paths.truncate(n as usize);
                modes.truncate(len as usize);
                return Ok(Self {
                    paths,
                    modes,
                    aware,
                });
            }
        }
        Err(CHANGED.into())
    }

    fn send(&self, op: SET_DISPLAY_CONFIG_FLAGS) -> R<()> {
        let result = unsafe {
            SetDisplayConfig(
                Some(&self.paths),
                Some(&self.modes),
                op | SDC_USE_SUPPLIED_DISPLAY_CONFIG | self.aware,
            )
        };
        if result != 0 {
            return Err(format!("当前显示模式不支持此排列（{result}）"));
        }
        Ok(())
    }

    fn edit(&self, plan: &Arrangement) -> R<Self> {
        let mut next = self.clone();
        let before = &plan.original;
        if before.len() != self.paths.len() || before.len() != plan.screens.len() {
            return Err(UNSUPPORTED.into());
        }
        validate(before)?;
        validate(&plan.screens)?;
        let mut sources = std::collections::BTreeSet::new();
        for path in &self.paths {
            let src = path.sourceInfo;
            let mut name = DISPLAYCONFIG_SOURCE_DEVICE_NAME::default();
            name.header = DISPLAYCONFIG_DEVICE_INFO_HEADER {
                r#type: DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME,
                size: size_of_val(&name) as _,
                adapterId: src.adapterId,
                id: src.id,
            };
            if unsafe { DisplayConfigGetDeviceInfo(&mut name.header) } != 0 {
                return Err(CHANGED.into());
            }
            let device = name.viewGdiDeviceName;
            if !sources.insert(device) {
                return Err(UNSUPPORTED.into());
            }
            let original = before.iter().find(|s| s.device == device).ok_or(CHANGED)?;
            let planned = plan.screens[plan.index(device)?];
            // Locate the right union member by its discriminant and adapter
            // rather than interpreting a virtual-mode path index as a u32.
            let mode = next
                .modes
                .iter_mut()
                .find(|m| {
                    m.infoType == DISPLAYCONFIG_MODE_INFO_TYPE_SOURCE
                        && m.adapterId == src.adapterId
                        && m.id == src.id
                })
                .ok_or(UNSUPPORTED)?;
            let m = unsafe { &mut mode.Anonymous.sourceMode };
            if (m.width, m.height, m.position.x, m.position.y)
                != (
                    original.width as u32,
                    original.height as u32,
                    original.left,
                    original.top,
                )
                || (original.width, original.height) != (planned.width, planned.height)
            {
                return Err(CHANGED.into());
            }
            m.position = POINTL {
                x: planned.left,
                y: planned.top,
            };
        }
        Ok(next)
    }
}

pub(super) struct Preview {
    previous: NativeLayout,
    plan: Arrangement,
}

impl Preview {
    pub(super) fn begin(plan: Arrangement) -> R<Self> {
        if plan.original == plan.screens {
            return Err("尚未更改显示器排列".into());
        }
        let previous = NativeLayout::read()?;
        let proposed = previous.edit(&plan)?;
        // Windows tests both the new placement and the rollback before the screen changes.
        previous.send(SDC_VALIDATE)?;
        proposed.send(SDC_VALIDATE)?;
        proposed.send(SDC_APPLY)?;
        Ok(Self { previous, plan })
    }

    pub(super) fn end(&self, keep: bool) -> R<()> {
        // Never save an unrelated hot-plug/rotation or restore an obsolete
        // path after the user has switched to another set of monitors.
        let current = NativeLayout::read()?;
        if current.paths.len() != self.previous.paths.len()
            || current.paths.iter().any(|p| {
                !self.previous.paths.iter().any(|old| {
                    old.targetInfo.adapterId == p.targetInfo.adapterId
                        && old.targetInfo.id == p.targetInfo.id
                        && old.sourceInfo.adapterId == p.sourceInfo.adapterId
                        && old.sourceInfo.id == p.sourceInfo.id
                })
            })
        {
            return Err(CHANGED.into());
        }
        let rollback = current.edit(&Arrangement {
            original: self.plan.screens.clone(),
            screens: self.plan.original.clone(),
        })?;
        if keep {
            current.send(SDC_APPLY | SDC_SAVE_TO_DATABASE)
        } else {
            rollback.send(SDC_APPLY)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn screen(n: u16, x: i32, w: i32, h: i32) -> Screen {
        Screen {
            handle: n as _,
            device: [n; 32],
            primary: n == 1,
            dpi: 96,
            left: x,
            top: 0,
            width: w,
            height: h,
        }
    }
    #[test]
    fn rebase_preserves_spacing_and_can_revert() {
        let a = screen(1, 0, 3840, 2160);
        let b = screen(2, -2560, 2560, 1440);
        let mut p = Arrangement::new(&[a, b]);
        p.set_primary(b.device).unwrap();
        assert_eq!(p.screens[0].left, 2560);
        assert!(p.screens[1].primary);
        assert_eq!(p.screens[1].left, 0);
        p.set_primary(a.device).unwrap();
        assert_eq!(p.original, p.screens);
    }

    #[test]
    fn different_resolutions_snap_to_edges_without_changing_modes() {
        let a = screen(1, 0, 3840, 2160);
        let b = screen(2, -1920, 1920, 1080);
        let mut p = Arrangement::new(&[a, b]);
        for (direction, align, x, y) in [
            (Side::Left, Align::Center, -1920, 540),
            (Side::Above, Align::End, 1920, -1080),
            (Side::Right, Align::Start, 3840, 0),
            (Side::Below, Align::Center, 960, 2160),
        ] {
            p.beside(b.device, a.device, direction, align).unwrap();
            assert_eq!(
                p.screens[1],
                Screen {
                    left: x,
                    top: y,
                    ..b
                }
            );
            assert_eq!(p.side(b.device, a.device), Some(direction));
            assert_eq!(p.screens[0], a);
        }
        p.beside(a.device, b.device, Side::Left, Align::Start)
            .unwrap();
        assert_eq!(p.screens[0], a);
        assert_eq!(p.screens[1].left, a.width);
    }

    #[test]
    fn rejects_overlap_disconnected_chain_clones_and_removed_screens() {
        let a = screen(1, 0, 1000, 800);
        let b = screen(2, 1000, 1200, 800);
        let c = screen(3, 2200, 1024, 768);
        let mut p = Arrangement::new(&[a, b, c]);
        assert!(
            p.beside(c.device, a.device, Side::Right, Align::Start)
                .is_err()
        );
        assert!(
            p.beside(b.device, a.device, Side::Left, Align::Center)
                .is_err()
        );
        assert!(p.set_primary([5; 32]).is_err());
        assert_eq!(p.original, p.screens);
        assert!(validate(&[a, a]).is_err());
        assert!(validate(&[a, Screen { top: 800, ..b }]).is_err());
    }

    #[test]
    #[ignore = "requires two physical extended displays, SDC_VALIDATE only"]
    fn driver_tests_placements_without_applying_them() {
        let screens = screens();
        assert_eq!(screens.len(), 2);
        let main = screens.iter().find(|a| a.primary).unwrap().device;
        let other = screens.iter().find(|a| !a.primary).unwrap().device;
        let layout = NativeLayout::read().unwrap();
        let mut plan = Arrangement::new(&screens);
        for side in [Side::Left, Side::Right, Side::Above, Side::Below] {
            plan.beside(other, main, side, Align::Center).unwrap();
            layout.edit(&plan).unwrap().send(SDC_VALIDATE).unwrap();
        }
        plan.set_primary(other).unwrap();
        layout.edit(&plan).unwrap().send(SDC_VALIDATE).unwrap();
        assert_eq!(screens, super::screens());
        println!("validated sides=4 primary=1 display_changes=0");
    }
}
