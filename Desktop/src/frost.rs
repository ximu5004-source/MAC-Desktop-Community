//! Clipped host backdrop blur for desktop panels and the settings window.
use std::cell::RefCell;
use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
    },
    System::{DispatcherQueue, DispatcherQueueController},
    UI::Composition::{
        CompositionBackdropBrush, CompositionEffectBrush, CompositionEffectSourceParameter,
        CompositionLinearGradientBrush, CompositionRoundedRectangleGeometry, Compositor,
        ContainerVisual, Desktop::DesktopWindowTarget, SpriteVisual,
    },
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, HWND},
        Graphics::Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
        System::WinRT::{
            Composition::ICompositorDesktopInterop,
            CreateDispatcherQueueController, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT,
            DispatcherQueueOptions,
            Graphics::Direct2D::{
                GRAPHICS_EFFECT_PROPERTY_MAPPING, GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT,
                IGraphicsEffectD2D1Interop, IGraphicsEffectD2D1Interop_Impl,
            },
        },
    },
};
use windows_collections::IIterable;
use windows_core::{GUID, HSTRING, Interface, PCWSTR, Result, implement};
use windows_numerics::{Vector2, Vector3};

const SIGMA: &str = "Frost.BlurAmount";
pub(super) const DEFAULT_BLUR: f32 = 20.;
pub(super) const RIM_RATIO: f32 = 4.5 / DEFAULT_BLUR;

thread_local! {
    static QUEUE: RefCell<Option<DispatcherQueueController>> = const { RefCell::new(None) };
}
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

enum Filter {
    Blur(f32),
    Saturate(f32),
    AlphaMask(IGraphicsEffectSource),
}

#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Effect {
    source: IGraphicsEffectSource,
    filter: Filter,
}
impl IGraphicsEffect_Impl for Effect_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(match self.filter {
            Filter::Blur(_) => "Frost",
            Filter::Saturate(_) => "Colour",
            Filter::AlphaMask(_) => "",
        }
        .into())
    }
    fn SetName(&self, _name: &HSTRING) -> Result<()> {
        Err(E_NOTIMPL.into())
    }
}
impl IGraphicsEffectSource_Impl for Effect_Impl {}
impl IGraphicsEffectD2D1Interop_Impl for Effect_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(GUID::from_u128(match self.filter {
            Filter::Blur(_) => 0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5,
            Filter::Saturate(_) => 0x5cb2d9cf_327d_459f_a0ce_40c0b2086bf7,
            Filter::AlphaMask(_) => 0xc80ecff0_3fd5_4f05_8328_c5d1724b4f0a,
        }))
    }
    fn GetNamedPropertyMapping(
        &self,
        name: &PCWSTR,
        index: *mut u32,
        mapping: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if name.is_null() || index.is_null() || mapping.is_null() {
            return Err(E_POINTER.into());
        }
        // SAFETY: the compositor passes a terminated name and two writable slots.
        unsafe {
            if !matches!(self.filter, Filter::Blur(_))
                || name.as_wide() != windows_core::w!("BlurAmount").as_wide()
            {
                return Err(E_INVALIDARG.into());
            }
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(match self.filter {
            Filter::Blur(_) => 3,
            Filter::Saturate(_) => 1,
            Filter::AlphaMask(_) => 0,
        })
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match (&self.filter, index) {
            (Filter::Blur(amount) | Filter::Saturate(amount), 0) => {
                PropertyValue::CreateSingle(*amount)?.cast()
            }
            (Filter::Blur(_), 1 | 2) => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        match (index, &self.filter) {
            (0, _) => Ok(self.source.clone()),
            (1, Filter::AlphaMask(mask)) => Ok(mask.clone()),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(if matches!(self.filter, Filter::AlphaMask(_)) {
            2
        } else {
            1
        })
    }
}

fn brush(
    compositor: &Compositor,
    backdrop: &CompositionBackdropBrush,
    blur: f32,
    chroma: Option<f32>,
    feathered: bool,
) -> Result<CompositionEffectBrush> {
    let desktop = CompositionEffectSourceParameter::Create(&"Desktop".into())?;
    let mut effect: IGraphicsEffect = Effect {
        source: desktop.cast()?,
        filter: Filter::Blur(blur),
    }
    .into();
    if let Some(amount) = chroma {
        effect = Effect {
            source: effect.cast()?,
            filter: Filter::Saturate(amount),
        }
        .into();
    }
    // Apply both gradients to the blurred pixels in one effect graph.
    // Composition does not accept an EffectBrush as a MaskBrush.Mask.
    if feathered {
        for name in ["Horizontal", "Vertical"] {
            let mask = CompositionEffectSourceParameter::Create(&name.into())?;
            effect = Effect {
                source: effect.cast()?,
                filter: Filter::AlphaMask(mask.cast()?),
            }
            .into();
        }
    }
    // Keep the simple, static blur as a fallback on older composition hosts.
    let factory = if chroma.is_some() {
        let properties: IIterable<HSTRING> = vec![HSTRING::from(SIGMA)].into();
        compositor.CreateEffectFactoryWithProperties(&effect, &properties)?
    } else {
        compositor.CreateEffectFactory(&effect)?
    };
    let brush = factory.CreateBrush()?;
    brush.SetSourceParameter(&"Desktop".into(), backdrop)?;
    Ok(brush)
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
    compositor: Compositor,
    target: DesktopWindowTarget,
    root: ContainerVisual,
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
        let _ = self.target.Close();
        self.layers.clear();
        self.backdrop.take();
        let _ = self.center.Close();
        if let Some(edge) = self.rim.take() {
            let _ = edge.Close();
        }
        let _ = self.root.Close();
        let _ = self.compositor.Close();
    }
}

fn ensure_dispatcher_queue() -> Result<()> {
    if DispatcherQueue::GetForCurrentThread().is_ok() {
        return Ok(());
    }
    QUEUE.with(|slot| -> Result<()> {
        if slot.borrow().is_none() {
            // SAFETY: the controller belongs to this thread and is kept in thread-local storage.
            let queue = unsafe {
                CreateDispatcherQueueController(DispatcherQueueOptions {
                    dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                })?
            };
            *slot.borrow_mut() = Some(queue);
        }
        Ok(())
    })
}

fn enable_host_backdrop(hwnd: HWND) -> Result<()> {
    let enabled = 1i32;
    // SAFETY: DWM reads the BOOL during the call.
    unsafe {
        DwmSetWindowAttribute(
            hwnd,
            DWMWA_USE_HOSTBACKDROPBRUSH,
            &enabled as *const _ as _,
            std::mem::size_of_val(&enabled) as u32,
        )?;
    }
    Ok(())
}

impl NativeFrost {
    /// Bind the background composition target to a live GPUI window on its UI thread.
    pub fn create(hwnd: HWND, scale: f32) -> Result<Self> {
        ensure_dispatcher_queue()?;
        enable_host_backdrop(hwnd)?;
        let compositor = Compositor::new()?;
        let backdrop = compositor.CreateHostBackdropBrush()?;
        let sigma = DEFAULT_BLUR * scale;
        let (center, rim, sigma) = match brush(&compositor, &backdrop, sigma, Some(1.38), false) {
            Ok(main) => (
                main,
                brush(&compositor, &backdrop, sigma * RIM_RATIO, Some(1.56), false).ok(),
                Some(sigma),
            ),
            Err(e) => {
                crate::diagnostics::win_error("glass.effect_fallback", &e);
                (
                    brush(&compositor, &backdrop, sigma, None, false)?,
                    None,
                    None,
                )
            }
        };
        crate::diagnostics::info(
            "glass.effect",
            format_args!("diffused_rim={}", rim.is_some()),
        );
        // SAFETY: the caller owns the live HWND on this thread.
        let target = unsafe {
            compositor
                .cast::<ICompositorDesktopInterop>()?
                .CreateDesktopWindowTarget(hwnd, false)?
        };
        let root = compositor.CreateContainerVisual()?;
        let state = Self {
            compositor,
            target,
            root,
            center,
            rim,
            sigma,
            scale,
            layers: Vec::new(),
            backdrop: None,
            backdrop_failed: false,
            #[cfg(test)]
            created: 0,
        };
        state.target.SetRoot(&state.root)?;
        Ok(state)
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
                self.root.Children()?.Remove(&field.sprite)?;
            }
            return Ok(());
        };
        if let Some(field) = &mut self.backdrop {
            return field.place(&self.compositor, region, self.scale);
        }
        let desktop = self.center.GetSourceParameter(&"Desktop".into())?.cast()?;
        let mut field = Backdrop {
            sprite: self.compositor.CreateSpriteVisual()?,
            brush: brush(
                &self.compositor,
                &desktop,
                self.sigma.unwrap_or(DEFAULT_BLUR * self.scale),
                Some(1.38),
                true,
            )?,
            region: None,
        };
        field.place(&self.compositor, region, self.scale)?;
        field.sprite.SetBrush(&field.brush)?;
        self.root.Children()?.InsertAtBottom(&field.sprite)?;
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
            let children = self.root.Children()?;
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
        let sprite = self.compositor.CreateSpriteVisual()?;
        let clip = self.compositor.CreateRoundedRectangleGeometry()?;
        sprite.SetClip(&self.compositor.CreateGeometricClipWithGeometry(&clip)?)?;
        sprite.SetBrush(brush)?;
        let mut layer = Layer {
            sprite,
            clip,
            edge,
            previous: None,
        };
        layer.place(region)?;
        self.root.Children()?.InsertAtTop(&layer.sprite)?;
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
        use windows_core::w;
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
        assert_eq!(backend.root.Children().unwrap().Count().unwrap(), 25);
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
        assert_eq!(backend.root.Children().unwrap().Count().unwrap(), 24);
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
        QUEUE.with_borrow_mut(|x| {
            x.take();
        });
        unsafe { RoUninitialize() };
        assert!(rim, "Composition used the fallback");
    }
}
