//! Clipped host backdrop blur for desktop panels and the settings window.
use desktop_kit::backdrop::{BLUR_PROPERTY as SIGMA, Host};
use windows::{
    UI::Composition::{
        CompositionEffectBrush, CompositionLinearGradientBrush,
        CompositionRoundedRectangleGeometry, Compositor, SpriteVisual,
    },
    Win32::Foundation::HWND,
};
use windows_core::{HSTRING, Result};
use windows_numerics::{Vector2, Vector3};

pub(super) const DEFAULT_BLUR: f32 = 20.;
pub(super) const RIM_RATIO: f32 = 4.5 / DEFAULT_BLUR;

/// A rounded area in physical client pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Region {
    /// Horizontal offset from the client origin.
    pub left: f32,
    /// Vertical offset from the client origin.
    pub top: f32,
    /// Width of the visual.
    pub width: f32,
    /// Height of the visual.
    pub height: f32,
    /// Radius of each corner.
    pub radius: f32,
    /// Intersection with the scroll viewport, in physical client coordinates.
    pub clip: Option<[f32; 4]>,
}

impl Region {
    fn bounds(&self) -> [f32; 4] {
        [
            self.left,
            self.top,
            self.left + self.width,
            self.top + self.height,
        ]
    }

    pub(super) fn clipped(mut self, [l, t, r, b]: [f32; 4]) -> Option<Self> {
        let [x, y, end, bottom] = self.bounds();
        let visible = [l.max(x), t.max(y), r.min(end), b.min(bottom)];
        if visible[2] <= visible[0] || visible[3] <= visible[1] {
            return None;
        }
        self.clip = (visible != self.bounds()).then_some(visible);
        Some(self)
    }

    /// Host backdrop brushes cannot be transformed. Keep a thin, less
    /// diffused band of the live background inside each rounded silhouette.
    pub(super) fn interior(&self, scale: f32) -> Option<Self> {
        if self.radius < 8. * scale || self.width.min(self.height) < 24. * scale {
            return None;
        }
        let inset = (self.radius * 0.16).min(4. * scale).round().max(1.);
        let inside = Self {
            left: self.left + inset,
            top: self.top + inset,
            width: self.width - inset * 2.,
            height: self.height - inset * 2.,
            radius: self.radius - inset,
            clip: None,
        };
        if let Some(clip) = self.clip {
            inside.clipped(clip)
        } else {
            Some(inside)
        }
    }

    /// Magnification in local coordinates. Limit travel at the rim for large
    /// sheets, and keep rectangular full-screen backgrounds registered 1:1.
    pub(super) fn magnification(&self) -> f32 {
        if self.radius < 1. {
            return 1.;
        }
        let long = self.width.max(self.height).max(1.);
        1. + (0.36 * self.radius / long).min(0.085)
    }
}

struct Layer {
    sprite: SpriteVisual,
    clip: CompositionRoundedRectangleGeometry,
    edge: bool,
    previous: Option<Region>,
}
impl Layer {
    fn place(&mut self, next: Region) -> Result<()> {
        let old = self.previous;
        if old == Some(next) {
            return Ok(());
        }
        let resized = old.is_none_or(|r| r.width != next.width || r.height != next.height);
        let clipped = old.is_none_or(|r| r.clip != next.clip);
        let [l, t, r, b] = next.clip.unwrap_or_else(|| next.bounds());
        let rounded = old.is_none_or(|r| r.radius != next.radius);
        if resized {
            let size = Vector2 {
                X: next.width,
                Y: next.height,
            };
            self.clip.SetSize(size)?;
        }
        if resized || clipped {
            self.sprite.SetSize(Vector2 { X: r - l, Y: b - t })?;
        }
        if rounded {
            self.clip.SetCornerRadius(Vector2 {
                X: next.radius,
                Y: next.radius,
            })?;
        }
        if clipped || old.is_none_or(|r| r.left != next.left || r.top != next.top) {
            // Crop the sprite but keep the original curve. Reducing the
            // radius or the geometry would round off the cut edge mid-scroll.
            if next.clip.is_some() || old.is_some_and(|r| r.clip.is_some()) {
                self.clip.SetOffset(Vector2 {
                    X: next.left - l,
                    Y: next.top - t,
                })?;
            }
            self.sprite.SetOffset(Vector3 { X: l, Y: t, Z: 0. })?;
        }
        self.previous = Some(next);
        Ok(())
    }
}

/// A single, unframed Gaussian field behind the control tiles. The alpha
/// ramps are relative to the sprite and stay attached when it moves.
struct Backdrop {
    sprite: SpriteVisual,
    brush: CompositionEffectBrush,
    region: Option<Region>,
}

fn fade_gradient(
    compositor: &Compositor,
    end: Vector2,
    length: f32,
    near: f32,
    far: f32,
) -> Result<CompositionLinearGradientBrush> {
    let gradient = compositor.CreateLinearGradientBrush()?;
    gradient.SetStartPoint(Vector2::default())?;
    gradient.SetEndPoint(end)?;
    let stops = gradient.ColorStops()?;
    // Sample smoothstep on each shoulder. The plateau remains fully diffused.
    for (width, reverse) in [(near, false), (far, true)] {
        for step in 0..=8 {
            let t = (if reverse { 8 - step } else { step }) as f32 / 8.;
            let d = t * width / length;
            let offset = if reverse { 1. - d } else { d };
            let color = windows::UI::Color {
                A: (255. * t * t * (3. - 2. * t)).round() as u8,
                R: 255,
                G: 255,
                B: 255,
            };
            stops.Append(&compositor.CreateColorGradientStopWithOffsetAndColor(offset, color)?)?;
        }
    }
    Ok(gradient)
}

impl Backdrop {
    fn place(&mut self, compositor: &Compositor, region: Region, scale: f32) -> Result<()> {
        if self.region == Some(region) {
            return Ok(());
        }
        if self
            .region
            .is_none_or(|old| old.width != region.width || old.height != region.height)
        {
            let [left, top, right, bottom] =
                crate::glass::backdrop_fades(region.width, region.height, scale);
            let x = fade_gradient(
                compositor,
                Vector2 { X: 1., Y: 0. },
                region.width,
                left,
                right,
            )?;
            let y = fade_gradient(
                compositor,
                Vector2 { X: 0., Y: 1. },
                region.height,
                top,
                bottom,
            )?;
            self.brush.SetSourceParameter(&"Horizontal".into(), &x)?;
            self.brush.SetSourceParameter(&"Vertical".into(), &y)?;
            self.sprite.SetSize(Vector2 {
                X: region.width,
                Y: region.height,
            })?;
        }
        self.sprite.SetOffset(Vector3 {
            X: region.left,
            Y: region.top,
            Z: 0.,
        })?;
        self.region = Some(region);
        Ok(())
    }
}

/// One composition target behind the client rendering of a single window.
pub struct NativeFrost {
    host: Host,
    center: CompositionEffectBrush,
    rim: Option<CompositionEffectBrush>,
    sigma: Option<f32>,
    scale: f32,
    layers: Vec<Layer>,
    backdrop: Option<Backdrop>,
    backdrop_failed: bool,
    #[cfg(test)]
    created: u32,
}

impl Drop for NativeFrost {
    fn drop(&mut self) {
        self.layers.clear();
        self.backdrop.take();
        let _ = self.center.Close();
        if let Some(edge) = self.rim.take() {
            let _ = edge.Close();
        }
    }
}

impl NativeFrost {
    /// Bind the background composition target to a live GPUI window on its UI thread.
    pub fn create(hwnd: HWND, scale: f32) -> Result<Self> {
        let host = Host::attach(hwnd)?;
        let pixels = DEFAULT_BLUR * scale;
        let (center, rim, sigma) = match host.material(pixels, Some(1.38), false) {
            Ok(primary) => {
                let edge = host.material(pixels * RIM_RATIO, Some(1.56), false).ok();
                (primary, edge, Some(pixels))
            }
            Err(e) => {
                crate::diagnostics::win_error("glass.effect_fallback", &e);
                (host.material(pixels, None, false)?, None, None)
            }
        };
        crate::diagnostics::info(
            "glass.effect",
            format_args!("diffused_rim={}", rim.is_some()),
        );
        Ok(Self {
            host,
            center,
            rim,
            sigma,
            scale,
            layers: Vec::new(),
            backdrop: None,
            backdrop_failed: false,
            #[cfg(test)]
            created: 0,
        })
    }

    /// Update both parts of the lens without replacing the live target, clips
    /// or sprites. This also applies when a slider changes but no bounds move.
    pub fn set_blur(&mut self, blur: f32) -> Result<()> {
        let sigma = (blur * self.scale).clamp(0., 250.);
        if self.sigma.is_none_or(|old| old == sigma) {
            return Ok(());
        }
        let name = HSTRING::from(SIGMA);
        self.center.Properties()?.InsertScalar(&name, sigma)?;
        if let Some(rim) = &self.rim {
            rim.Properties()?.InsertScalar(&name, sigma * RIM_RATIO)?;
        }
        if let Some(field) = &self.backdrop
            && let Err(error) = field
                .brush
                .Properties()
                .and_then(|p| p.InsertScalar(&name, sigma))
        {
            self.disable_backdrop(&error);
        }
        self.sigma = Some(sigma);
        Ok(())
    }

    fn update_backdrop(&mut self, region: Option<Region>) -> Result<()> {
        let Some(region) = region else {
            if let Some(field) = self.backdrop.take() {
                self.host.stack.Children()?.Remove(&field.sprite)?;
            }
            return Ok(());
        };
        if let Some(field) = &mut self.backdrop {
            return field.place(&self.host.scene, region, self.scale);
        }
        let mut field = Backdrop {
            sprite: self.host.scene.CreateSpriteVisual()?,
            brush: self.host.material(
                self.sigma.unwrap_or(DEFAULT_BLUR * self.scale),
                Some(1.38),
                true,
            )?,
            region: None,
        };
        field.place(&self.host.scene, region, self.scale)?;
        field.sprite.SetBrush(&field.brush)?;
        self.host.stack.Children()?.InsertAtBottom(&field.sprite)?;
        self.backdrop = Some(field);
        Ok(())
    }

    fn disable_backdrop(&mut self, error: &windows_core::Error) {
        // Unsupported mask effects must not disable the individual controls.
        crate::diagnostics::win_error("glass.backdrop_fade", error);
        self.backdrop_failed = true;
        let _ = self.update_backdrop(None);
    }

    /// Keep the sprite and rounded clip attached through animation. Only
    /// changed properties are sent to DWM within a composition frame.
    pub fn paint_with_backdrop(
        &mut self,
        regions: &[Region],
        backdrop: Option<Region>,
    ) -> Result<()> {
        if !self.backdrop_failed
            && let Err(error) = self.update_backdrop(backdrop)
        {
            self.disable_backdrop(&error);
        }
        let mut count = 0;
        for &region in regions {
            if let Some(inside) = self.rim.as_ref().and_then(|_| region.interior(self.scale)) {
                self.place(count, region, true)?;
                count += 1;
                self.place(count, inside, false)?;
            } else {
                self.place(count, region, false)?;
            }
            count += 1;
        }
        if self.layers.len() > count {
            let children = self.host.stack.Children()?;
            for layer in self.layers.drain(count..) {
                children.Remove(&layer.sprite)?;
            }
        }
        Ok(())
    }
    fn place(&mut self, index: usize, region: Region, edge: bool) -> Result<()> {
        let brush = if edge {
            self.rim.as_ref().unwrap_or(&self.center)
        } else {
            &self.center
        };
        if let Some(layer) = self.layers.get_mut(index) {
            if layer.edge != edge {
                layer.sprite.SetBrush(brush)?;
                layer.edge = edge;
            }
            return layer.place(region);
        }
        let sprite = self.host.scene.CreateSpriteVisual()?;
        let clip = self.host.scene.CreateRoundedRectangleGeometry()?;
        sprite.SetClip(&self.host.scene.CreateGeometricClipWithGeometry(&clip)?)?;
        sprite.SetBrush(brush)?;
        let mut layer = Layer {
            sprite,
            clip,
            edge,
            previous: None,
        };
        layer.place(region)?;
        self.host.stack.Children()?.InsertAtTop(&layer.sprite)?;
        self.layers.push(layer);
        #[cfg(test)]
        {
            self.created += 1;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lens_does_not_displace_fullscreen_or_enlarge_small_controls_excessively() {
        let pane = Region {
            left: 0.,
            top: 0.,
            width: 1920.,
            height: 1080.,
            radius: 0.,
            clip: None,
        };
        assert_eq!(pane.magnification(), 1.);
        let circle = Region {
            width: 64.,
            height: 64.,
            radius: 32.,
            ..pane
        };
        let sheet = Region {
            width: 512.,
            height: 180.,
            ..circle
        };
        assert!(circle.magnification() > sheet.magnification());
        assert!(circle.magnification() <= 1.085 && sheet.magnification() > 1.);
    }
    #[test]
    #[ignore = "needs Windows Composition on a live Windows 11 session"]
    fn live_glass_layer_reuse() {
        use windows::Win32::{System::WinRT::*, UI::WindowsAndMessaging::*};
        use windows_core::{Interface, w};
        unsafe { RoInitialize(RO_INIT_SINGLETHREADED) }.unwrap();
        let hwnd = unsafe {
            CreateWindowExW(
                WS_EX_NOACTIVATE | WS_EX_TOOLWINDOW,
                w!("STATIC"),
                w!(""),
                WS_POPUP,
                0,
                0,
                500,
                720,
                None,
                None,
                None,
                None,
            )
        }
        .unwrap();
        let mut backend = NativeFrost::create(hwnd, 1.).unwrap();
        let mut frames = Vec::new();
        let mut regions: Vec<_> = (0..12)
            .map(|i| Region {
                left: 16. + (i % 3) as f32 * 106.,
                top: 40. + (i / 3) as f32 * 108.,
                width: 96.,
                height: 78.,
                radius: 34.,
                clip: None,
            })
            .collect();
        let area = Region {
            left: 0.,
            top: 32.,
            width: 448.,
            height: 620.,
            radius: 0.,
            clip: None,
        };
        backend.paint_with_backdrop(&regions, Some(area)).unwrap();
        let field = backend
            .backdrop
            .as_ref()
            .expect("missing control-center diffusion");
        let sprite = field.sprite.clone();
        let horizontal = field
            .brush
            .GetSourceParameter(&"Horizontal".into())
            .unwrap();
        let vertical = field.brush.GetSourceParameter(&"Vertical".into()).unwrap();
        for gradient in [&horizontal, &vertical] {
            let stops = gradient
                .cast::<CompositionLinearGradientBrush>()
                .unwrap()
                .ColorStops()
                .unwrap();
            assert_eq!(stops.GetAt(0).unwrap().Color().unwrap().A, 0);
            assert_eq!(stops.GetAt(8).unwrap().Color().unwrap().A, 255);
            assert_eq!(
                stops
                    .GetAt(stops.Size().unwrap() - 1)
                    .unwrap()
                    .Color()
                    .unwrap()
                    .A,
                0
            );
        }
        assert_eq!(backend.host.stack.Children().unwrap().Count().unwrap(), 25);
        // A stationary open popup must respond to the slider without a
        // geometry change, window recreation or an extra pair of sprites.
        for blur in [7., 12., 36., DEFAULT_BLUR] {
            backend.set_blur(blur).unwrap();
            for (brush, expected) in [
                (&backend.center, blur),
                (backend.rim.as_ref().unwrap(), blur * RIM_RATIO),
                (&backend.backdrop.as_ref().unwrap().brush, blur),
            ] {
                let mut actual = 0.;
                let status = brush
                    .Properties()
                    .unwrap()
                    .TryGetScalar(&SIGMA.into(), &mut actual)
                    .unwrap();
                assert_eq!(
                    status,
                    windows::UI::Composition::CompositionGetValueStatus::Succeeded
                );
                assert!((actual - expected).abs() < 0.001);
            }
        }
        assert_eq!(backend.created, 24);
        for n in 0..1800 {
            let t = (n as f32 * 0.012).sin();
            regions[0].width = 96. + t * 4.;
            for r in &mut regions {
                r.top += t * 0.2;
            }
            let start = std::time::Instant::now();
            backend.paint_with_backdrop(&regions, Some(area)).unwrap();
            frames.push(start.elapsed().as_micros());
        }
        crate::native::stress::stats("glass_12_controls_submit", frames);
        println!(
            "rim={} layers_created={}",
            backend.rim.is_some(),
            backend.created
        );
        assert_eq!(backend.created, 24);
        let field = backend.backdrop.as_ref().unwrap();
        assert_eq!(field.sprite, sprite);
        assert_eq!(
            horizontal,
            field
                .brush
                .GetSourceParameter(&"Horizontal".into())
                .unwrap()
        );
        let resized = Region {
            top: 40.,
            height: 580.,
            ..area
        };
        backend
            .paint_with_backdrop(&regions, Some(resized))
            .unwrap();
        assert_eq!(sprite.Size().unwrap().Y, resized.height);
        assert_eq!(sprite.Offset().unwrap().Y, resized.top);
        assert_eq!(backend.backdrop.as_ref().unwrap().sprite, sprite);
        drop((sprite, horizontal, vertical));
        backend.paint_with_backdrop(&regions, None).unwrap();
        assert!(backend.backdrop.is_none());
        assert_eq!(backend.host.stack.Children().unwrap().Count().unwrap(), 24);
        let original = regions[0];
        regions[0] = original
            .clipped([0., original.top + 18., 500., 720.])
            .unwrap();
        backend.paint_with_backdrop(&regions, None).unwrap();
        assert_eq!(backend.layers[0].clip.Offset().unwrap().Y, -18.);
        assert_eq!(backend.layers[0].sprite.Size().unwrap().Y, 60.);
        regions[0] = original;
        backend.paint_with_backdrop(&regions, None).unwrap();
        assert_eq!(backend.layers[0].clip.Offset().unwrap().Y, 0.);
        assert_eq!(backend.created, 24);
        backend.paint_with_backdrop(&regions[..4], None).unwrap();
        assert_eq!(backend.layers.len(), 8);
        backend.paint_with_backdrop(&[], None).unwrap();
        assert!(backend.layers.is_empty());
        let rim = backend.rim.is_some();
        drop(backend);
        unsafe { DestroyWindow(hwnd) }.unwrap();
        desktop_kit::backdrop::release_dispatcher();
        unsafe { RoUninitialize() };
        assert!(rim, "Composition used the fallback");
    }
}
