//! Windows Composition host for a client-drawn window.
//! A tree owns one target. Effects are assembled from immutable typed nodes
//! and instantiated once; moving controls and sliders only mutate properties.
use std::cell::RefCell;
use windows::{
    Foundation::{IPropertyValue, PropertyValue},
    Graphics::Effects::*,
    System::{DispatcherQueue, DispatcherQueueController},
    UI::Composition::{Desktop::DesktopWindowTarget, *},
    Win32::{
        Foundation::{E_INVALIDARG, E_NOTIMPL, E_POINTER, HWND},
        Graphics::{
            Direct2D::*,
            Dwm::{DWMWA_USE_HOSTBACKDROPBRUSH, DwmSetWindowAttribute},
        },
        System::WinRT::{Composition::ICompositorDesktopInterop, Graphics::Direct2D::*, *},
    },
};
use windows_core::{GUID, HSTRING, Interface, PCWSTR, Result, implement};
use windows_numerics::Vector2;

pub const BLUR_PROPERTY: &str = "Diffusion.Sigma";
#[implement(IGraphicsEffectSource, IGraphicsEffect, IGraphicsEffectD2D1Interop)]
struct Stage {
    op: GUID,
    id: &'static str,
    inputs: Box<[IGraphicsEffectSource]>,
    arguments: Box<[(&'static str, IPropertyValue)]>,
}
impl Stage {
    fn make<const I: usize, const P: usize>(
        op: GUID,
        id: &'static str,
        inputs: [IGraphicsEffectSource; I],
        arguments: [(&'static str, IPropertyValue); P],
    ) -> IGraphicsEffect {
        Self {
            op,
            id,
            inputs: Box::new(inputs),
            arguments: Box::new(arguments),
        }
        .into()
    }
}
impl IGraphicsEffectSource_Impl for Stage_Impl {}
impl IGraphicsEffect_Impl for Stage_Impl {
    fn Name(&self) -> Result<HSTRING> {
        Ok(self.id.into())
    }
    fn SetName(&self, name: &HSTRING) -> Result<()> {
        if name == self.id {
            Ok(())
        } else {
            Err(E_NOTIMPL.into())
        }
    }
}
impl IGraphicsEffectD2D1Interop_Impl for Stage_Impl {
    fn GetSourceCount(&self) -> Result<u32> {
        Ok(self.inputs.len() as u32)
    }
    fn GetSource(&self, index: u32) -> Result<IGraphicsEffectSource> {
        self.inputs
            .get(index as usize)
            .cloned()
            .ok_or_else(|| E_INVALIDARG.into())
    }
    fn GetPropertyCount(&self) -> Result<u32> {
        Ok(self.arguments.len() as u32)
    }
    fn GetProperty(&self, index: u32) -> Result<IPropertyValue> {
        self.arguments
            .get(index as usize)
            .map(|(_, v)| v.clone())
            .ok_or_else(|| E_INVALIDARG.into())
    }
    fn GetEffectId(&self) -> Result<GUID> {
        Ok(self.op)
    }
    fn GetNamedPropertyMapping(
        &self,
        key: &PCWSTR,
        slot: *mut u32,
        how: *mut GRAPHICS_EFFECT_PROPERTY_MAPPING,
    ) -> Result<()> {
        if key.is_null() || slot.is_null() || how.is_null() {
            return Err(E_POINTER.into());
        }
        // All three pointers are passed by the compositor for the duration of this call.
        let wide = unsafe { key.as_wide() };
        let position = self
            .arguments
            .iter()
            .position(|(name, _)| name.encode_utf16().eq(wide.iter().copied()))
            .ok_or(E_INVALIDARG)?;
        unsafe {
            how.write(GRAPHICS_EFFECT_PROPERTY_MAPPING_DIRECT);
            slot.write(position as u32);
        }
        Ok(())
    }
}

thread_local! {
    static CONTROLLER:RefCell<Option<DispatcherQueueController>>=const{RefCell::new(None)};
}
/// Release a queue created by this module before the owning thread calls
/// RoUninitialize. A pre-existing dispatcher is never stored here.
pub fn release_dispatcher() {
    CONTROLLER.with_borrow_mut(|owner| {
        owner.take();
    })
}
fn dispatcher() -> Result<()> {
    if DispatcherQueue::GetForCurrentThread().is_err() {
        CONTROLLER.with(|owner| -> Result<()> {
            if owner.borrow().is_none() {
                let spec = DispatcherQueueOptions {
                    threadType: DQTYPE_THREAD_CURRENT,
                    apartmentType: DQTAT_COM_NONE,
                    dwSize: size_of::<DispatcherQueueOptions>() as _,
                };
                let value = unsafe { CreateDispatcherQueueController(spec)? };
                *owner.borrow_mut() = Some(value);
            }
            Ok(())
        })?;
    }
    Ok(())
}
fn input(name: &str) -> Result<IGraphicsEffectSource> {
    CompositionEffectSourceParameter::Create(&HSTRING::from(name))?.cast()
}
pub struct Host {
    target: DesktopWindowTarget,
    behind: CompositionBackdropBrush,
    pub scene: Compositor,
    pub stack: ContainerVisual,
}
impl Host {
    /// Bind only to a window owned by the current UI thread.
    pub fn attach(hwnd: HWND) -> Result<Self> {
        dispatcher()?;
        let on = windows_core::BOOL(1);
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_HOSTBACKDROPBRUSH,
                (&raw const on).cast(),
                size_of_val(&on) as _,
            )?;
        }
        let scene = Compositor::new()?;
        let bridge: ICompositorDesktopInterop = scene.cast()?;
        let behind = scene.CreateHostBackdropBrush()?;
        let stack = scene.CreateContainerVisual()?;
        let target = unsafe { bridge.CreateDesktopWindowTarget(hwnd, false)? };
        target.SetRoot(&stack)?;
        Ok(Self {
            target,
            behind,
            scene,
            stack,
        })
    }
    pub fn material(
        &self,
        sigma: f32,
        chroma: Option<f32>,
        feather: bool,
    ) -> Result<CompositionEffectBrush> {
        let mut graph = Stage::make(
            CLSID_D2D1GaussianBlur,
            "Diffusion",
            [input("Source")?],
            [
                (
                    "Sigma",
                    PropertyValue::CreateSingle(sigma.clamp(0., 250.))?.cast()?,
                ),
                (
                    "Quality",
                    PropertyValue::CreateUInt32(D2D1_GAUSSIANBLUR_OPTIMIZATION_BALANCED.0 as u32)?
                        .cast()?,
                ),
                ("Boundary", PropertyValue::CreateUInt32(1)?.cast()?),
            ],
        );
        if let Some(value) = chroma {
            graph = Stage::make(
                CLSID_D2D1Saturation,
                "Vibrance",
                [graph.cast()?],
                [(
                    "Amount",
                    PropertyValue::CreateSingle(value.clamp(0., 2.))?.cast()?,
                )],
            );
        }
        if feather {
            for (name, mask) in [("FalloffX", "Horizontal"), ("FalloffY", "Vertical")] {
                graph = Stage::make(CLSID_D2D1AlphaMask, name, [graph.cast()?, input(mask)?], []);
            }
        }
        let blueprint = match chroma {
            None => self.scene.CreateEffectFactory(&graph)?,
            Some(_) => {
                let animated: windows_collections::IIterable<HSTRING> =
                    vec![BLUR_PROPERTY.into()].into();
                self.scene
                    .CreateEffectFactoryWithProperties(&graph, &animated)?
            }
        };
        let material = blueprint.CreateBrush()?;
        material.SetSourceParameter(&"Source".into(), &self.behind)?;
        Ok(material)
    }
}
impl Drop for Host {
    fn drop(&mut self) {
        let _ = self.target.Close();
        let _ = self.stack.Close();
        let _ = self.behind.Close();
        let _ = self.scene.Close();
    }
}

/// A single rounded sheet behind a utility window. If the composition
/// backend is absent the caller can draw an opaque surface in the same view.
#[derive(Default)]
pub struct Sheet {
    current: Option<ActiveSheet>,
    unsupported: bool,
}
struct ActiveSheet {
    viewport: SpriteVisual,
    cut: CompositionRoundedRectangleGeometry,
    key: (f32, f32, f32),
    _host: Host,
}
impl Sheet {
    fn create(w: &gpui::Window) -> Result<ActiveSheet> {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        let raw = HasWindowHandle::window_handle(w).map_err(|_| E_INVALIDARG)?;
        let RawWindowHandle::Win32(win) = raw.as_raw() else {
            return Err(E_INVALIDARG.into());
        };
        let host = Host::attach(HWND(win.hwnd.get() as *mut _))?;
        let viewport = host.scene.CreateSpriteVisual()?;
        viewport.SetBrush(&host.material(18. * w.scale_factor(), Some(1.23), false)?)?;
        let cut = host.scene.CreateRoundedRectangleGeometry()?;
        viewport.SetClip(&host.scene.CreateGeometricClipWithGeometry(&cut)?)?;
        host.stack.Children()?.InsertAtBottom(&viewport)?;
        Ok(ActiveSheet {
            viewport,
            cut,
            key: (0., 0., 0.),
            _host: host,
        })
    }
    pub fn sync(&mut self, w: &gpui::Window, radius: f32, enabled: bool) -> bool {
        if !enabled {
            self.current = None;
            return false;
        }
        if self.unsupported {
            return false;
        }
        if self.current.is_none() {
            self.current = Self::create(w).ok();
            self.unsupported = self.current.is_none();
        }
        let Some(active) = &mut self.current else {
            return false;
        };
        let view = w.viewport_size();
        let scale = w.scale_factor();
        let key = (
            f32::from(view.width) * scale,
            f32::from(view.height) * scale,
            radius * scale,
        );
        if key != active.key {
            let size = Vector2 { X: key.0, Y: key.1 };
            let corner = Vector2 { X: key.2, Y: key.2 };
            if active
                .viewport
                .SetSize(size)
                .and_then(|_| active.cut.SetSize(size))
                .and_then(|_| active.cut.SetCornerRadius(corner))
                .is_err()
            {
                self.unsupported = true;
                self.current = None;
                return false;
            }
            active.key = key;
        }
        true
    }
}
