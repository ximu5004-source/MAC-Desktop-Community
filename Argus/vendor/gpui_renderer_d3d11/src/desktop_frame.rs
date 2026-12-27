//! A single, antialiased client outline for the main window. DirectComposition
//! may switch between the swap chain, a live chart tree and the dim layer. They
//! all reference the same clip, including while a display adapter takes over.

use super::{
    D3D11Renderer, DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR, DCOMPOSITION_BORDER_MODE_SOFT,
    IDCompositionDevice, IDCompositionRectangleClip, IDCompositionTarget, IDCompositionVisual,
};
use windows::core::Result;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Bounds {
    width: u32,
    height: u32,
    radius: u32,
}

impl Bounds {
    fn new(width: u32, height: u32, radius: f32) -> Self {
        Self {
            width,
            height,
            radius: (radius.round() as u32).min(width.min(height) / 2),
        }
    }
}

pub(super) struct FrameTarget {
    target: IDCompositionTarget,
    clip: Option<(IDCompositionRectangleClip, Bounds)>,
}

impl FrameTarget {
    pub(super) fn new(target: IDCompositionTarget) -> Self {
        Self { target, clip: None }
    }

    /// Reuse the clip on resize. Changing the right and bottom is sufficient
    /// while the physical radius is unchanged. Only the window owner commits.
    pub(super) fn resize(
        &mut self,
        device: &IDCompositionDevice,
        bounds: Bounds,
        swap: Option<&IDCompositionVisual>,
    ) -> Result<()> {
        let previous = self.clip.as_ref().map(|(_, bounds)| *bounds);
        if previous == Some(bounds) {
            return Ok(());
        }
        // SAFETY: these are live visuals on the same compositor and thread.
        unsafe {
            let clip = if let Some((clip, _)) = &self.clip {
                clip.clone()
            } else {
                let clip = device.CreateRectangleClip()?;
                clip.SetLeft2(0.)?;
                clip.SetTop2(0.)?;
                clip
            };
            clip.SetRight2(bounds.width as f32)?;
            clip.SetBottom2(bounds.height as f32)?;
            if previous.is_none_or(|old| old.radius != bounds.radius) {
                let r = bounds.radius as f32;
                clip.SetTopLeftRadiusX2(r)?;
                clip.SetTopLeftRadiusY2(r)?;
                clip.SetTopRightRadiusX2(r)?;
                clip.SetTopRightRadiusY2(r)?;
                clip.SetBottomLeftRadiusX2(r)?;
                clip.SetBottomLeftRadiusY2(r)?;
                clip.SetBottomRightRadiusX2(r)?;
                clip.SetBottomRightRadiusY2(r)?;
            }
            if previous.is_none()
                && let Some(swap) = swap
            {
                clip_surface(swap, &clip)?;
            }
            self.clip = Some((clip, bounds));
        }
        Ok(())
    }

    pub(super) fn set_root(&self, root: Option<&IDCompositionVisual>) -> Result<()> {
        // SAFETY: called instead of SetRoot on the compositor's owning thread.
        unsafe {
            if let (Some(root), Some((clip, _))) = (root, &self.clip) {
                clip_surface(root, clip)?;
            }
            self.target.SetRoot(root)
        }
    }
}

/// The root's inherited border mode is aliased on Windows. Select both
/// properties on the clip owner, keeping child sampling choices (notably
/// the dialog's solid pixel) local to their original visuals.
fn clip_surface(root: &IDCompositionVisual, clip: &IDCompositionRectangleClip) -> Result<()> {
    // SAFETY: the parent and its clip belong to the same live device.
    unsafe {
        root.SetBitmapInterpolationMode(DCOMPOSITION_BITMAP_INTERPOLATION_MODE_LINEAR)?;
        root.SetBorderMode(DCOMPOSITION_BORDER_MODE_SOFT)?;
        root.SetClip(clip)
    }
}

impl D3D11Renderer {
    /// Physical pixels, zero for a maximized or full-screen window. A steady
    /// frame, even with animated charts, makes no additional compositor call.
    pub fn sync_desktop_frame(&mut self, radius: f32) -> Result<()> {
        let bounds = Bounds::new(self.width, self.height, radius);
        self.desktop_frame = Some(bounds);
        let Some(comp) = self.direct_composition.as_mut() else {
            return Ok(());
        };
        let Some(swap) = comp.swap_visual.as_ref() else {
            return Ok(());
        };
        if comp
            .comp_target
            .clip
            .as_ref()
            .is_some_and(|(_, old)| *old == bounds)
        {
            return Ok(());
        }
        comp.comp_target
            .resize(&comp.comp_device, bounds, Some(swap))?;
        // SAFETY: no other device or visual is involved in this resize.
        unsafe { crate::ui_activity::commit(|| comp.comp_device.Commit()) }
    }
}

#[cfg(test)]
mod tests {
    use super::Bounds;

    #[test]
    fn frame_tracks_dpi_maximize_and_minimum_geometry() {
        for (scale, expected) in [(1., 26), (1.25, 33), (1.5, 39), (1.75, 46), (2., 52)] {
            let normal = Bounds::new(940, 720, 26. * scale);
            assert_eq!(normal.radius, expected);
            assert_eq!(Bounds::new(1920, 1080, 0.).radius, 0);
            assert_eq!(Bounds::new(1, 1, 26. * scale).radius, 0);
            assert_eq!(Bounds::new(32, 27, 26. * scale).radius, 13);
        }
    }
}
