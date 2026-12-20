//! A clipped Windows Composition backdrop below the application's swap chain.
use std::cell::OnceCell;
use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::{
        IGraphicsEffect, IGraphicsEffect_Impl, IGraphicsEffectSource, IGraphicsEffectSource_Impl,
    },
    System::{DispatcherQueue, DispatcherQueueController},
    UI::Composition::{
        CompositionEffectBrush, CompositionEffectSourceParameter,
        CompositionRoundedRectangleGeometry, Compositor, Desktop::DesktopWindowTarget,
        SpriteVisual,
    },
    Win32::{
        Foundation::{E_INVALIDARG, E_POINTER, HWND},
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
    core::{BOOL, GUID, HSTRING, Interface, PCWSTR, Result, implement},
};
use windows_collections::IIterable;
use windows_numerics::Vector2;

// The effect graph consists of one Direct2D Gaussian blur with an adjustable standard deviation.
// The source is supplied by DWM and stays entirely in the compositor.
#[implement(IGraphicsEffect, IGraphicsEffectSource, IGraphicsEffectD2D1Interop)]
struct Gaussian {
    source: IGraphicsEffectSource,
}

impl IGraphicsEffectSource_Impl for Gaussian_Impl {}

impl IGraphicsEffect_Impl for Gaussian_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok("Frost".into())
    }
    fn SetName(&self, name: &HSTRING) -> Result<()> {
        if name == "Frost" {
            Ok(())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
}

impl IGraphicsEffectD2D1Interop_Impl for Gaussian_Impl {
    fn GetEffectId(&self) -> Result<GUID> {
        // CLSID_D2D1GaussianBlur
        Ok(GUID::from_u128(0x1feb6d69_2fe6_4ac9_8c58_1d7f93e7a6a5))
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
        // SAFETY: the compositor supplies a terminated property name and writable result slots.
        unsafe {
            if name.as_wide() != windows::core::w!("BlurAmount").as_wide() {
                return Err(E_INVALIDARG.into());
            }
            *index = 0;
            *mapping = GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT;
        }
        Ok(())
    }

    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(3)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        match index {
            0 => PropertyValue::CreateSingle(12.)?.cast(),
            // Balanced sampling, hard border to keep the edges free of dark halos.
            1 | 2 => PropertyValue::CreateUInt32(1)?.cast(),
            _ => Err(E_INVALIDARG.into()),
        }
    }
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(1)
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        if index == 0 {
            Ok(self.source.clone())
        } else {
            Err(E_INVALIDARG.into())
        }
    }
}

struct Session {
    compositor: Compositor,
    _queue: Option<DispatcherQueueController>,
}

impl Session {
    fn create() -> Result<Self> {
        let queue = if DispatcherQueue::GetForCurrentThread().is_ok() {
            None
        } else {
            let options = DispatcherQueueOptions {
                dwSize: std::mem::size_of::<DispatcherQueueOptions>() as u32,
                threadType: DQTYPE_THREAD_CURRENT,
                apartmentType: DQTAT_COM_NONE,
            };
            // SAFETY: GPUI has initialized COM and pumps messages on this window thread.
            Some(unsafe { CreateDispatcherQueueController(options)? })
        };
        Ok(Self {
            compositor: Compositor::new()?,
            _queue: queue,
        })
    }
}

thread_local! {
    static SESSION: OnceCell<Result<Session>> = const { OnceCell::new() };
}

/// One visual per window. Resizing and changing the radius reuse the brush and the effect graph.
pub struct FrostedBackdrop {
    target: DesktopWindowTarget,
    visual: SpriteVisual,
    geometry: CompositionRoundedRectangleGeometry,
    brush: CompositionEffectBrush,
}

impl FrostedBackdrop {
    /// # Safety
    /// The current thread must own the live window, with the lower composition target available.
    pub unsafe fn new(hwnd: HWND) -> Result<Self> {
        let compositor = SESSION.with(|session| {
            session
                .get_or_init(Session::create)
                .as_ref()
                .map(|v| v.compositor.clone())
                .map_err(Clone::clone)
        })?;
        let desktop: ICompositorDesktopInterop = compositor.cast()?;
        let enabled = BOOL(1);
        // SAFETY: the caller owns the window, and DWM reads a BOOL for this attribute.
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const enabled).cast(),
                std::mem::size_of_val(&enabled) as u32,
            )?;
        }
        let source = HSTRING::from("Desktop");
        let effect: IGraphicsEffect = Gaussian {
            source: CompositionEffectSourceParameter::Create(&source)?.cast()?,
        }
        .into();
        let names: IIterable<HSTRING> = vec![HSTRING::from("Frost.BlurAmount")].into();
        let brush = compositor
            .CreateEffectFactoryWithProperties(&effect, &names)?
            .CreateBrush()?;
        brush.SetSourceParameter(&source, &compositor.CreateHostBackdropBrush()?)?;
        let geometry = compositor.CreateRoundedRectangleGeometry()?;
        let visual = compositor.CreateSpriteVisual()?;
        visual.SetBrush(&brush)?;
        visual.SetClip(&compositor.CreateGeometricClipWithGeometry(&geometry)?)?;
        // SAFETY: the window belongs to this thread. GPUI presents in the upper tree.
        let target = unsafe { desktop.CreateDesktopWindowTarget(hwnd, false)? };
        target.SetRoot(&visual)?;
        Ok(Self {
            target,
            visual,
            geometry,
            brush,
        })
    }

    /// Geometry and standard deviation are in device pixels.
    pub fn update(&self, width: f32, height: f32, radius: f32, sigma: f32) -> Result<()> {
        let size = Vector2 {
            X: width,
            Y: height,
        };
        self.geometry.SetSize(size)?;
        self.geometry.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        self.visual.SetSize(size)?;
        self.brush
            .Properties()?
            .InsertScalar(&"Frost.BlurAmount".into(), sigma.clamp(0., 250.))?;
        self.visual.SetIsVisible(sigma > 0.)
    }
}

impl Drop for FrostedBackdrop {
    fn drop(&mut self) {
        let _ = self.target.Close();
    }
}
