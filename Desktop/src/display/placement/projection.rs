//! Switching a two-monitor desktop between mirrored and independently-extended
//! screens can change both the source IDs and the negotiated display modes.
//! Keep this distinct from the position-only edit path.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Projection {
    Mirror,
    Extend,
}

impl Projection {
    pub fn from_counts(sources: usize, targets: usize) -> Option<Self> {
        match (sources, targets) {
            (1, 2) => Some(Self::Mirror),
            (2, 2) => Some(Self::Extend),
            _ => None,
        }
    }
    pub fn name(self) -> &'static str {
        match self {
            Self::Mirror => "镜像显示",
            Self::Extend => "扩展显示",
        }
    }
    fn request(self, op: SET_DISPLAY_CONFIG_FLAGS) -> R<()> {
        let topology = match self {
            Self::Mirror => SDC_TOPOLOGY_CLONE,
            Self::Extend => SDC_TOPOLOGY_EXTEND,
        };
        let code = unsafe { SetDisplayConfig(None, None, op | topology) };
        if code == 0 {
            Ok(())
        } else {
            Err(format!("显示驱动无法{}（{code}）", self.name()))
        }
    }
    fn current() -> R<Self> {
        // Ask for legacy source names: cloned outputs can have distinct
        // virtual-mode path indices while sharing a GDI surface.
        let paths = paths()?;
        let sources = paths
            .iter()
            .map(|(s, _, _)| s.device)
            .collect::<std::collections::BTreeSet<_>>();
        Self::from_counts(sources.len(), paths.len()).ok_or_else(|| CHANGED.into())
    }
}

impl NativeLayout {
    fn same_displays(&self, other: &Self) -> bool {
        self.paths.len() == other.paths.len()
            && self.contains_only(other)
            && other.contains_only(self)
    }
    fn contains_only(&self, other: &Self) -> bool {
        !self.paths.is_empty()
            && self.paths.iter().all(|p| {
                other.paths.iter().any(|old| {
                    old.targetInfo.adapterId == p.targetInfo.adapterId
                        && old.targetInfo.id == p.targetInfo.id
                })
            })
    }
}

pub(in crate::display) struct Projected {
    original: NativeLayout,
    mode: Projection,
}

impl Projected {
    pub(in crate::display) fn start(expected: Projection, mode: Projection) -> R<Self> {
        let original = NativeLayout::read()?;
        if expected == mode || original.paths.len() != 2 || Projection::current()? != expected {
            return Err(CHANGED.into());
        }
        original.send(SDC_VALIDATE)?;
        mode.request(SDC_VALIDATE)?;
        mode.request(SDC_APPLY)?;
        // The driver may not have a usable configuration for both outputs.
        // If it silently selected a single target, do not leave the user there.
        let result = Self { original, mode };
        if let Err(error) = result.applied() {
            if let Ok(now) = NativeLayout::read()
                && !now.contains_only(&result.original)
            {
                return Err(CHANGED.into());
            }
            result.original.send(SDC_VALIDATE)?;
            result.original.send(SDC_APPLY | SDC_SAVE_TO_DATABASE)?;
            return Err(error);
        }
        Ok(result)
    }
    fn applied(&self) -> R<NativeLayout> {
        let current = NativeLayout::read()?;
        if !self.original.same_displays(&current) || Projection::current()? != self.mode {
            return Err(CHANGED.into());
        }
        Ok(current)
    }
    pub(in crate::display) fn label(&self) -> String {
        format!("正在预览{} · 两台显示器", self.mode.name())
    }
    pub(in crate::display) fn finish(&self, keep: bool) -> R<()> {
        // Do not reprogram an unrelated monitor if an output was unplugged.
        let current = self.applied()?;
        let desired = if keep { &current } else { &self.original };
        desired.send(SDC_VALIDATE)?;
        desired.send(SDC_APPLY | SDC_SAVE_TO_DATABASE)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_offer_projection_for_two_live_targets() {
        assert_eq!(Projection::from_counts(1, 2), Some(Projection::Mirror));
        assert_eq!(Projection::from_counts(2, 2), Some(Projection::Extend));
        for (src, dest) in [(1, 1), (0, 2), (2, 3), (3, 3)] {
            assert_eq!(Projection::from_counts(src, dest), None);
        }
    }
    #[test]
    fn changing_sources_is_expected_but_switching_target_or_adapter_is_not() {
        let mut original = NativeLayout {
            paths: vec![DISPLAYCONFIG_PATH_INFO::default(); 2],
            modes: vec![],
            aware: SDC_VIRTUAL_MODE_AWARE,
        };
        original.paths[1].targetInfo.id = 1;
        let mut next = original.clone();
        next.paths.reverse();
        next.paths[1].sourceInfo.id = 8;
        assert!(next.same_displays(&original));
        next.paths[1].targetInfo.id = 4;
        assert!(!next.same_displays(&original));
        next.paths[1].targetInfo.id = 0;
        next.paths[1].targetInfo.adapterId.LowPart = 3;
        assert!(!next.same_displays(&original));
    }
    #[test]
    #[ignore = "Driver validation only, needs two active displays"]
    fn driver_validates_both_projections_without_applying() {
        let Ok(before) = Projection::current() else {
            return;
        };
        let layout = NativeLayout::read().unwrap();
        let screens = screens();
        for mode in [Projection::Extend, Projection::Mirror] {
            let result = mode.request(SDC_VALIDATE);
            eprintln!("requested {mode:?} validate={result:?}");
            if mode == before {
                result.unwrap()
            }
        }
        assert!(layout.same_displays(&NativeLayout::read().unwrap()));
        assert_eq!(before, Projection::current().unwrap());
        assert_eq!(screens, super::super::screens());
    }
}
