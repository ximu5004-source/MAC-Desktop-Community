use super::*;
mod environment;
mod paper;
#[cfg(all(test, feature = "visual-tests"))]
pub(crate) mod visual;
use crate::frost::{DEFAULT_BLUR, NativeFrost, Region};
pub(crate) use environment::{
    Environment, take_wallpaper_change, wallpaper_changed, wallpaper_player,
};
use paper::{Paper, Sample};
use std::{cell::RefCell, sync::Arc};
use windows::Win32::Foundation::HWND;

const DEFAULT_TINT: u8 = 36;

#[derive(Clone, Copy)]
struct Appearance {
    tint: u8,
    solid: bool,
}
thread_local! {
    static LOCAL_SOLID: Cell<bool> = const {Cell::new(false)};
    static APPEARANCE: Cell<Appearance> = const {Cell::new(Appearance{tint:DEFAULT_TINT,solid:false})};
}

pub fn tint(value: Option<u8>) -> u8 {
    value.unwrap_or(DEFAULT_TINT).min(100)
}

pub fn set_tint(value: Option<u8>) {
    APPEARANCE.set(Appearance {
        tint: tint(value),
        ..APPEARANCE.get()
    });
}

pub fn local_solid(solid: bool) {
    LOCAL_SOLID.set(solid);
}

pub fn refresh_accessibility() -> bool {
    use windows::Win32::UI::{
        Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
        WindowsAndMessaging::{
            SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
        },
    };
    let mut high = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    let contrast = unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            high.cbSize,
            Some((&raw mut high).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .is_ok()
    } && high.dwFlags.contains(HCF_HIGHCONTRASTON);
    let old = APPEARANCE.get();
    let solid = LOCAL_SOLID.get()
        || contrast
        || crate::preferences::access("transparent", None).ok() == Some(false);
    APPEARANCE.set(Appearance { solid, ..old });
    old.solid != solid
}

pub fn forced_solid() -> bool {
    APPEARANCE.get().solid
}

impl Appearance {
    fn for_finish(self, finish: Finish) -> Self {
        if finish == Finish::Dock {
            // The plate and its floating labels share one composition brush.
            // Keep the system's high contrast and transparency preferences.
            Self {
                tint: DEFAULT_TINT,
                ..self
            }
        } else {
            self
        }
    }

    // Keep the default material as the middle calibration point. Both
    // transparency and the detail visible through the lens follow the slider.
    fn strength(self, clear: f32, usual: f32, opaque: f32) -> f32 {
        let pivot = DEFAULT_TINT as f32;
        let amount = self.tint as f32;
        if amount < pivot {
            clear + (usual - clear) * amount / pivot
        } else {
            usual + (opaque - usual) * ((amount - pivot) / (100. - pivot))
        }
    }

    fn blur(self) -> f32 {
        self.strength(7., DEFAULT_BLUR, 36.)
    }

    fn lens(self, mut base: Rgba, available: bool) -> Rgba {
        if !available || self.solid {
            return self.mix(base, false);
        }
        // A clear light lens transmits colour without adding any white.
        // Dark glass retains a little absorption, never an additive veil.
        // Use the old colour as the opaque endpoint, not as a minimum fill.
        let dark = base.b < 0.5;
        base.a = if dark {
            self.strength(0.08, 0.29, 1.)
        } else {
            self.strength(0., 0.14, 1.)
        };
        base
    }

    // Explicitly tinted surfaces (organizer colours, window panes and
    // Launchpad) keep their original pigment curve, independent of the lens.
    fn mix(self, mut base: Rgba, available: bool) -> Rgba {
        if !available || self.solid {
            return if theme::is_dark() {
                rgb(0x24252a)
            } else {
                rgb(0xf1f2f6)
            };
        }
        // Keep a little more tint behind text than in the gaps between
        // controls. At the clear end, the desktop may have the opposite theme.
        let clear = (base.a * 0.54).max((base.a - 0.135).min(0.395));
        base.a = self.strength(clear, base.a, 1.);
        base
    }
}

pub const CARD_RADIUS: f32 = 12.;
pub const MENU_RADIUS: f32 = 14.;
pub fn sheet_radius() -> f32 {
    theme::r_sheet().into()
}
pub fn window_radius(window: &Window) -> f32 {
    if window.is_maximized() || window.is_fullscreen() {
        return 0.;
    }
    let scale = window.scale_factor();
    (sheet_radius() * scale).round() / scale
}

#[derive(Default)]
struct Surface {
    native: Option<NativeFrost>,
    scale: f32,
    failed: bool,
    current: Vec<Region>,
    pending: Vec<Region>,
    blur: f32,
    backdrop: Option<Region>,
    next_backdrop: Option<Region>,
    light_area: Option<Bounds<Pixels>>,
    light_position: Option<Point<Pixels>>,
    source: Option<Picture>,
    // Only when the native panel is over a known stationary desktop.
    projected: Option<(Picture, Bounds<Pixels>)>,
    // The windowed preview draws both adjustable glass and the fixed Dock.
    paper: [Option<Paper>; 2],
    sample: Option<Sample>,
    dock_sample: Option<Sample>,
}

thread_local! {
    static SURFACES:RefCell<HashMap<isize,Surface>> = RefCell::new(HashMap::new());
}

fn cover_rect(rect: Bounds<Pixels>, im: &Picture) -> (f32, Bounds<Pixels>) {
    let size = im.size(0);
    let view = rect.size;
    let x = size.width.0.max(1) as f32;
    let y = size.height.0.max(1) as f32;
    let factor = (f32::from(view.width) / x)
        .max(f32::from(view.height) / y)
        .max(0.01);
    let sz = gpui::size(px(x * factor), px(y * factor));
    (
        factor,
        Bounds::new(
            rect.origin
                + point(
                    (view.width - sz.width) * 0.5,
                    (view.height - sz.height) * 0.5,
                ),
            sz,
        ),
    )
}
fn cover(w: &Window, im: &Picture) -> (f32, Bounds<Pixels>) {
    cover_rect(Bounds::new(point(px(0.), px(0.)), w.viewport_size()), im)
}

// Choose one foreground for a whole control, never per glyph. Read a fixed
// set of points on the cached wallpaper. A covered desktop has no sample;
// it keeps the requested theme and gets a small shadow under text only.
fn light_ink(
    image: &Picture,
    cover: Bounds<Pixels>,
    tile: Bounds<Pixels>,
    pigment: Rgba,
    dark: bool,
) -> Option<bool> {
    let data = image.as_bytes(0)?;
    let size = image.size(0);
    let (width, height) = (size.width.0 as usize, size.height.0 as usize);
    if width == 0 || height == 0 || cover.is_empty() {
        return None;
    }
    let locate = |at: Pixels, origin: Pixels, length: Pixels, pixels: usize| {
        let fraction = f32::from(at - origin) / f32::from(length);
        ((fraction.clamp(0., 1.) * pixels as f32) as usize).min(pixels - 1)
    };
    let mut energy = 0.;
    for j in 0..5 {
        let y = locate(
            tile.top() + tile.size.height * (0.1 + 0.2 * j as f32),
            cover.top(),
            cover.size.height,
            height,
        );
        for i in 0..5 {
            let x = locate(
                tile.left() + tile.size.width * (0.1 + 0.2 * i as f32),
                cover.left(),
                cover.size.width,
                width,
            );
            let offset = (y * width + x) * 4;
            let p = data.get(offset..offset + 4)?;
            let channel = |c: u8, ink: f32| {
                let v = c as f32 * ((1. - pigment.a) / 255.) + ink * pigment.a;
                v * v
            };
            energy += 0.2126 * channel(p[2], pigment.r)
                + 0.7152 * channel(p[1], pigment.g)
                + 0.0722 * channel(p[0], pigment.b);
        }
    }
    // Slight theme preference for mid-tones. Large changes in luminance
    // (e.g. white wallpaper with dark mode) take precedence.
    Some(energy / 25. < if dark { 0.26 } else { 0.193 })
}

fn key(w: &Window) -> isize {
    shell::hwnd(w).map_or(0, |h| h.0 as isize)
}
pub fn clear(raw: isize) {
    SURFACES.with(|map| {
        map.borrow_mut().remove(&raw);
    });
}
#[cfg(test)]
pub(crate) fn active_regions(raw: isize) -> Vec<Region> {
    SURFACES.with(|map| map.borrow()[&raw].current.clone())
}
#[cfg(test)]
pub(crate) fn has_default_dock_blur(raw: isize) -> bool {
    SURFACES.with(|map| {
        let map = map.borrow();
        let s = &map[&raw];
        s.native.is_some()
            && !s.current.is_empty()
            && s.blur == DEFAULT_BLUR
            && s.backdrop.is_none()
    })
}

pub fn begin(w: &mut Window, paper: Option<&Picture>, _: &App) {
    SURFACES.with(|map| {
        let mut map = map.borrow_mut();
        let state = map.entry(key(w)).or_default();
        state.pending.clear();
        state.next_backdrop = None;
        state.light_area = None;
        let rescaled = (state.scale - w.scale_factor()).abs() > 0.01;
        if rescaled || state.source.as_ref() != paper {
            for old in state.paper.iter_mut().filter_map(Option::take) {
                old.release(w);
            }
        }
        if rescaled {
            if let Some(old) = state.sample.take() {
                old.release(w);
            }
            if let Some(old) = state.dock_sample.take() {
                old.release(w);
            }
            *state = Surface {
                scale: w.scale_factor(),
                ..Default::default()
            };
        }
        state.source = paper.cloned();
        state.projected = None;
    });
}
fn move_light(raw: isize, position: Option<Point<Pixels>>, w: &mut Window) {
    let moved = SURFACES.with_borrow_mut(|map| {
        let Some(s) = map.get_mut(&raw) else {
            return false;
        };
        if s.light_position == position {
            return false;
        }
        s.light_position = position;
        true
    });
    if moved {
        w.refresh();
    }
}

pub fn finish() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, w, cx| {
            let raw = key(w);
            // Observe local pointer motion once per compact surface. Mark
            // only this window dirty and let the normal frame loop coalesce
            // input. No idle animation, capture, or desktop-wide redraw.
            let area = SURFACES.with_borrow_mut(|m| {
                let s = m.get_mut(&raw)?;
                if s.light_area.is_none() {
                    s.light_position = None;
                }
                s.light_area
            });
            if let Some(area) = area {
                w.on_mouse_event(move |event: &MouseMoveEvent, phase, w, _| {
                    if phase.capture() {
                        let inside =
                            event.pressed_button.is_none() && area.contains(&event.position);
                        move_light(raw, inside.then_some(event.position), w);
                    }
                });
                w.on_mouse_event(move |_: &MouseExitEvent, phase, w, _| {
                    if phase.capture() {
                        move_light(raw, None, w);
                    }
                });
            }
            // Tooltips paint after the root and share its native composition target.
            cx.defer(move |cx| {
                native::finish_status(raw);
                SURFACES.with(|map| {
                    let mut map = map.borrow_mut();
                    let Some(s) = map.get_mut(&raw) else {
                        return;
                    };
                    if (!s.pending.is_empty() || s.next_backdrop.is_some())
                        && let Some(native) = &mut s.native
                        && let Err(e) = native.set_blur(s.blur)
                    {
                        crate::diagnostics::win_error("glass.sigma", &e);
                    }
                    if s.current == s.pending && s.backdrop == s.next_backdrop {
                        return;
                    }
                    if let Some(native) = &mut s.native
                        && let Err(e) = native.paint_with_backdrop(&s.pending, s.next_backdrop)
                    {
                        crate::diagnostics::win_error("glass.paint", &e);
                        s.failed = true;
                        s.native = None;
                        cx.refresh_windows();
                    }
                    s.backdrop = s.next_backdrop;
                    std::mem::swap(&mut s.current, &mut s.pending);
                })
            });
        },
    )
    .absolute()
    .inset_0()
}
fn track_light(w: &Window, b: Bounds<Pixels>) {
    if theme::motion_enabled() {
        SURFACES.with_borrow_mut(|map| {
            if let Some(s) = map.get_mut(&key(w)) {
                s.light_area = Some(s.light_area.map_or(b, |r| r.union(&b)));
            }
        });
    }
}

/// Paint one optical surface. The pigment, internal shadow and reflection
/// share a single antialiased silhouette, including while the window moves.
fn coat(
    w: &mut Window,
    bounds: Bounds<Pixels>,
    radius: f32,
    base: Rgba,
    style: Appearance,
    available: bool,
) {
    let background = if available && !style.solid && style.tint < 100 && radius >= 4. {
        let scale = w.scale_factor();
        // Transparent/no-activate hosts can receive moves without ever
        // becoming the active window. Use their local event coordinates.
        let position = SURFACES.with_borrow(|map| {
            let s = map.get(&key(w))?;
            if s.light_area.is_some() {
                s.light_position
            } else {
                w.is_window_hovered().then(|| w.mouse_position())
            }
        });
        let light = if theme::motion_enabled()
            && let Some(position) = position
        {
            let p = position - bounds.center();
            [f32::from(p.x) * scale, f32::from(p.y) * scale]
        } else {
            // No extra timer or global pointer polling. When motion is reduced
            // only the two fixed lights contribute to the coating.
            [-10000.; 2]
        };
        gpui::Background::liquid_glass(base, scale, light, style.strength(1., 0.90, 0.))
    } else {
        base.into()
    };
    w.paint_quad(fill(bounds, background).corner_radii(px(radius)));
}
#[derive(Clone, Copy, PartialEq)]
enum Finish {
    Panel,
    Custom,
    Dock,
    ControlBackdrop,
    Window,
    Launchpad,
}
fn paint(b: Bounds<Pixels>, radius: f32, tint: Rgba, finish: Finish, w: &mut Window, cx: &App) {
    let scale = w.scale_factor();
    let physical = |v: Pixels| (f32::from(v) * scale).round();
    let width = physical(b.right()) - physical(b.left());
    let height = physical(b.bottom()) - physical(b.top());
    if width < 2. || height < 2. {
        return;
    }
    let radius = radius.min(0.5 * width.min(height) / scale);
    let raw = key(w);
    let viewport = w.content_mask().bounds;
    let Some(region) = (Region {
        left: physical(b.left()),
        top: physical(b.top()),
        width,
        height,
        radius: radius * scale,
        clip: None,
    })
    .clipped([
        physical(viewport.left()),
        physical(viewport.top()),
        physical(viewport.right()),
        physical(viewport.bottom()),
    ]) else {
        return;
    };
    let appearance = APPEARANCE.get().for_finish(finish);
    // Hit testing follows layout even when transparency or composition is off.
    if matches!(finish, Finish::Panel | Finish::Custom) {
        native::status_tile(raw, region);
    }
    let field = finish == Finish::ControlBackdrop;
    let available = !appearance.solid
        && (field || appearance.tint < 100)
        && SURFACES.with(|map| {
            let mut map = map.borrow_mut();
            let s = map.entry(raw).or_default();
            let blur = appearance.blur();
            if let Some(source) = &s.source {
                let index = usize::from(appearance.tint != DEFAULT_TINT);
                let slot = &mut s.paper[index];
                Paper::prepare(slot, index, source, blur, w, cx);
                return slot.as_mut().is_some_and(|paper| {
                    if field {
                        paper.paint_backdrop(w, b, region)
                    } else {
                        paper.paint(w, b, region)
                    }
                });
            }
            if raw == 0 || s.failed {
                return false;
            }
            if s.native.is_none() {
                match NativeFrost::create(HWND(raw as _), scale) {
                    Ok(native) => s.native = Some(native),
                    Err(e) => {
                        crate::diagnostics::win_error("glass.backdrop", &e);
                        s.failed = true;
                        return false;
                    }
                }
            }
            // The compositor attaches its clips after the first present.
            // Keep the requested panel and dock pigment from frame one so a
            // clear surface never flashes an opaque white plate as it opens.
            s.blur = blur;
            let warming = s.current.is_empty() && s.backdrop.is_none();
            if warming && s.pending.is_empty() && s.next_backdrop.is_none() {
                w.on_next_frame(|w, _| w.refresh());
            }
            if field {
                native::status_backdrop(raw, region);
                s.next_backdrop = Some(region);
            } else {
                s.pending.push(region);
                if !warming
                    && radius >= 4.
                    && let Some((image, cover)) = &s.projected
                {
                    // The diffuse core stays live. Only the refracted edge
                    // samples the same wallpaper that the desktop is showing.
                    let _ = w.paint_glass_image(b, *cover, px(radius), image.clone(), true);
                }
            }
            !warming || matches!(finish, Finish::Panel | Finish::Dock)
        });
    // Only the individual controls have a tinted body, a lens and a bevel.
    if field {
        return;
    }
    let composited = available || appearance.tint == 100;
    let base = match finish {
        Finish::Launchpad if !available && (appearance.solid || appearance.tint < 100) => {
            rgb(0x172238)
        }
        Finish::Panel => appearance.lens(tint, composited),
        _ => appearance.mix(tint, composited),
    };
    if available && finish == Finish::Panel && base.a < 0.63 {
        let dark = theme::is_dark();
        let choice = SURFACES.with_borrow(|map| {
            let state = map.get(&raw)?;
            if let Some(paper) = &state.source {
                light_ink(paper, cover(w, paper).1, b, base, dark)
            } else {
                let (paper, crop) = state.projected.as_ref()?;
                light_ink(paper, *crop, b, base, dark)
            }
        });
        let light = choice.unwrap_or(dark);
        let color = rgb(if light { 0xfcfdff } else { 0x090e18 });
        let shadow = if choice.is_some() { 0.24 } else { 0.44 };
        w.set_glass_ink(color.into(), shadow * (1. - base.a));
    }
    let view = w.viewport_size();
    if available
        && matches!(finish, Finish::Panel | Finish::Custom)
        && view.width <= px(850.)
        && view.height <= px(1024.)
    {
        track_light(w, b);
    }
    // App windows put their two panes above this fill. Only shade the edge
    // once, on top of both panes, without washing out the text between them.
    coat(
        w,
        b,
        radius,
        base,
        appearance,
        available && finish != Finish::Window,
    );
}

/// No border element, input target or extra window. Scissor the full optical
/// profile to four disjoint strips, even on a large, high-DPI display.
pub(crate) fn window_rim(radius: f32, active: bool) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let style = APPEARANCE.get();
            if radius < 4.
                || style.solid
                || style.tint >= 100
                || !SURFACES.with_borrow(|map| {
                    map.get(&key(w))
                        .is_some_and(|s| !s.failed && (s.native.is_some() || s.source.is_some()))
                })
            {
                return;
            }
            let edge = px((radius + 1.).min(24.));
            let (width, height) = (b.size.width, b.size.height);
            if width <= edge * 2. || height <= edge * 2. {
                return;
            }
            let glass = gpui::Background::liquid_glass(
                rgba(0),
                w.scale_factor(),
                [-10000.; 2],
                style.strength(1., 0.90, 0.) * if active { 0.65 } else { 0.37 },
            );
            let sides = size(edge, height - edge * 2.);
            for bounds in [
                Bounds::new(b.origin, size(width, edge)),
                Bounds::new(point(b.left(), b.bottom() - edge), size(width, edge)),
                Bounds::new(point(b.left(), b.top() + edge), sides),
                Bounds::new(point(b.right() - edge, b.top() + edge), sides),
            ] {
                w.with_content_mask(Some(gpui::ContentMask { bounds }), |w| {
                    w.paint_quad(fill(b, glass).corner_radii(px(radius)));
                });
            }
        },
    )
    .absolute()
    .inset_0()
}
fn surface(radius: f32, tint: Rgba, finish: Finish) -> Div {
    let mut body = div().rounded(px(radius)).overflow_hidden();
    if finish == Finish::Panel {
        body.style().text_on_glass = Some(true);
    }
    body.child(
        canvas(
            |_, _, _| (),
            move |b, _, w, cx| paint(b, radius, tint, finish, w, cx),
        )
        .absolute()
        .inset_0(),
    )
}
pub fn launch_backdrop() -> Div {
    surface(0., rgba(0x07112856), Finish::Launchpad)
        .absolute()
        .inset_0()
}
pub fn material(radius: f32, tint: Rgba) -> Div {
    surface(radius, tint, Finish::Custom)
}
pub fn window_surface(radius: f32, active: bool) -> Div {
    let tint = match (theme::is_dark(), active) {
        (true, true) => 0x27272bb0,
        (true, false) => 0x2b2b2ee0,
        (false, true) => 0xe8e9efad,
        (false, false) => 0xececf0df,
    };
    surface(radius, rgba(tint), Finish::Window)
}
pub fn popover() -> Div {
    panel(sheet_radius())
}
pub fn dock_material(radius: f32, tint: Rgba) -> Div {
    surface(radius, tint, Finish::Dock)
}
pub fn dock_tint(value: Option<u8>) -> u8 {
    value.unwrap_or(0).min(100)
}

fn plate_color(value: Option<u8>) -> Rgba {
    Rgba {
        a: dock_tint(value) as f32 / 100.,
        ..theme::pick(0xe9eff7ff, 0x171c26ff)
    }
}

pub fn dock_plate(radius: f32, value: Option<u8>) -> Div {
    // Change only the plate pigment. Runtime badges, icons, menus and
    // window thumbnails are separate siblings with their own opacity.
    dock_material(radius, plate_color(value))
}
pub struct Tip(pub String);
impl Render for Tip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        material(
            9.,
            if theme::is_dark() {
                rgba(0x17191ea0)
            } else {
                rgba(0xffffff8c)
            },
        )
        .max_w(px(310.))
        .px(px(9.))
        .py(px(4.))
        .text_color(theme::text())
        .text_size(px(12.))
        .child(self.0.clone())
    }
}

fn control_color() -> Rgba {
    if theme::is_dark() {
        rgba(0x0b101d99)
    } else {
        rgba(0xf6faff92)
    }
}

// The settings example sits inside the window, so a native backdrop brush
// would pick up the application behind Settings instead of the sample image.
pub fn example(paper: Picture, dock_value: Option<u8>, grid: Picture, manager: Picture) -> Div {
    const DOCK_H: f32 = 44.;
    const DOCK_W: f32 = 174.;
    const DOCK_RADIUS: f32 = 13.;
    const ROW_GAP: f32 = 14.;
    const D: f32 = 58.;
    const WIDE: f32 = 172.;
    const GAP: f32 = 10.;
    let background = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let style = APPEARANCE.get();
            let (factor, cover) = cover_rect(b, &paper);
            let _ = w.paint_image(b, cover, px(9.).into(), paper.clone(), 0, false);
            let blur = (!style.solid && style.tint < 100)
                .then(|| {
                    SURFACES.with(|map| {
                        let mut map = map.borrow_mut();
                        let slot = &mut map.entry(key(w)).or_default().sample;
                        Sample::get(slot, &paper, factor, style.blur(), w)
                    })
                })
                .flatten();
            let top = (D + ROW_GAP + DOCK_H) * 0.5;
            let left = b.center() - point(px((WIDE + GAP + D) * 0.5), px(top));
            let plate = Bounds::new(
                b.center() + point(px(-DOCK_W * 0.5), px(D + ROW_GAP - top)),
                size(px(DOCK_W), px(DOCK_H)),
            );
            let dock_available = !style.solid
                && SURFACES.with_borrow_mut(|map| {
                    let slot = &mut map.entry(key(w)).or_default().dock_sample;
                    Sample::get(slot, &paper, factor, DEFAULT_BLUR, w)
                        .is_some_and(|pair| pair.paint(w, plate, cover, px(DOCK_RADIUS)))
                });
            let dock_style = style.for_finish(Finish::Dock);
            coat(
                w,
                plate,
                DOCK_RADIUS,
                dock_style.mix(plate_color(dock_value), dock_available),
                dock_style,
                dock_available,
            );
            if blur.is_some() || dock_available {
                track_light(w, b);
            }
            for (offset, width) in [(0., WIDE), (WIDE + GAP, D)] {
                let tile = Bounds::new(left + point(px(offset), px(0.)), size(px(width), px(D)));
                let radius = px(D * 0.5);
                let available = blur
                    .as_ref()
                    .is_some_and(|textures| textures.paint(w, tile, cover, radius));
                coat(
                    w,
                    tile,
                    D * 0.5,
                    style.lens(control_color(), available || style.tint == 100),
                    style,
                    available,
                );
            }
        },
    );
    let item = |icon, selected| {
        div()
            .size(px(44.))
            .rounded_full()
            .flex()
            .items_center()
            .justify_center()
            .when(selected, |s| s.bg(theme::signal()))
            .child(glyph(
                icon,
                23.,
                if selected {
                    theme::on_signal()
                } else {
                    theme::text()
                },
            ))
    };
    let controls = div()
        .flex()
        .items_center()
        .gap(px(GAP))
        .child(
            div()
                .w(px(WIDE))
                .h(px(D))
                .flex()
                .items_center()
                .justify_evenly()
                .child(item(Icon::Sidebar, false))
                .child(item(Icon::ViewGrid, true))
                .child(item(Icon::Folder, false)),
        )
        .child(
            div()
                .size(px(D))
                .flex()
                .items_center()
                .justify_center()
                .child(item(Icon::Search, false)),
        );
    let icons = div()
        .w(px(DOCK_W))
        .h(px(DOCK_H))
        .flex()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .child(picture(SystemIcon::Finder.image(), 32.))
        .child(picture(grid, 32.))
        .child(picture(manager, 32.))
        .child(div().w(px(1.)).h(px(24.)).bg(theme::line_strong()))
        .child(picture(SystemIcon::Settings.image(), 32.));
    div()
        .h(px(146.))
        .w_full()
        .relative()
        .overflow_hidden()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(ROW_GAP))
        .child(background.absolute().inset_0())
        .child(controls)
        .child(icons)
}

pub fn control(radius: f32) -> Div {
    let mut tile = surface(radius, control_color(), Finish::Panel).occlude();
    tile.style().contact_shadow = Some(rgba(0x07122a45).into());
    tile
}
// The controls sit 14 dp from the right and 8 dp below the menu strip.
// Allow a much longer falloff on the two sides facing the desktop.
pub(crate) fn backdrop_fades(width: f32, height: f32, scale: f32) -> [f32; 4] {
    [
        (100. * scale).min(width * 0.4),
        (16. * scale).min(height * 0.25),
        (14. * scale).min(width * 0.25),
        (76. * scale).min(height * 0.5),
    ]
}

/// Stay outside the scroll viewport. The blur fades at the viewport edges
/// even when the controls scroll or slide into place.
pub fn control_backdrop(width: f32, height: f32, window: &Window) -> Div {
    let viewport = window.viewport_size();
    surface(0., rgba(0), Finish::ControlBackdrop)
        .absolute()
        .right_0()
        .top(px(33.))
        .w(px(width + 14. + 92.).min(viewport.width))
        .h(px(height + 8. + 72.).min((viewport.height - px(33.)).max(px(0.))))
}
pub fn panel(radius: f32) -> Div {
    surface(radius, panel_color(), Finish::Panel).occlude()
}
pub fn panel_color() -> Rgba {
    if theme::is_dark() {
        rgba(0x12151e88)
    } else {
        rgba(0xfafcff84)
    }
}
pub fn inner() -> Rgba {
    // Nested rows share the outer lens. Only separate the content, never
    // stack another opaque white sheet over the same backdrop.
    let style = APPEARANCE.get();
    let mut color = theme::pick(0xffffff36, 0xffffff13);
    if !style.solid {
        color.a = style.strength(0.046, 0.078, color.a.max(0.078));
    }
    color
}

#[cfg(test)]
mod tests {
    use super::{Appearance, DEFAULT_BLUR, DEFAULT_TINT, Finish, rgba, tint};
    #[test]
    fn dock_pigment_is_explicit_and_independent_of_panel_tint() {
        use super::{dock_tint, plate_color};
        let old: crate::Layout = serde_json::from_str(r#"{"glass_tint":87}"#).unwrap();
        assert_eq!(dock_tint(old.dock_tint), 0);
        assert_eq!(tint(old.glass_tint), 87);
        assert_eq!(dock_tint(Some(254)), 100);
        for value in [0, 1, 36, 50, 99, 100] {
            let plate = plate_color(Some(value));
            for tint in 0..=100 {
                let style = Appearance { tint, solid: false }.for_finish(Finish::Dock);
                assert_eq!(style.mix(plate, true).a, value as f32 / 100.);
                assert_eq!(style.mix(plate, false).a, 1.);
            }
        }
    }

    #[test]
    fn neutral_foreground_uses_only_the_local_wallpaper_crop() {
        use super::{Bounds, art, light_ink, point, px, size};
        let wallpaper = art::from_rgba(image::RgbaImage::from_fn(100, 100, |x, _| {
            image::Rgba(if x < 50 {
                [12, 16, 20, 255]
            } else {
                [242, 245, 249, 255]
            })
        }));
        let region = |x, width| Bounds::new(point(px(x), px(0.)), size(px(width), px(100.)));
        for dark in [false, true] {
            for (left, expected) in [(0., true), (55., false)] {
                let crop = region(-10., 100.);
                let label = region(left, 30.);
                assert_eq!(
                    light_ink(&wallpaper, crop, label, rgba(0), dark),
                    Some(expected)
                );
                assert_eq!(
                    light_ink(&wallpaper, crop, label, rgba(0xffffffff), dark),
                    Some(false)
                );
                assert_eq!(
                    light_ink(&wallpaper, crop, label, rgba(0x000000ff), dark),
                    Some(true)
                );
            }
        }
    }

    #[test]
    fn dock_keeps_its_lens_at_every_slider_value_in_both_themes() {
        for value in 0..=100 {
            let style = Appearance {
                tint: value,
                solid: false,
            };
            let dock = style.for_finish(Finish::Dock);
            assert_eq!(dock.tint, DEFAULT_TINT);
            assert_eq!(dock.blur(), DEFAULT_BLUR);
            assert_eq!(dock.strength(1.04, 1., 0.24), 1.);
            for color in [0xe9eff700, 0x171c2680, 0xe9eff7ff, 0x17191ea0, 0xffffff8c] {
                let input = rgba(color);
                assert_eq!(dock.mix(input, true).a, input.a);
                assert_eq!(
                    Appearance {
                        solid: true,
                        ..style
                    }
                    .for_finish(Finish::Dock)
                    .mix(input, true)
                    .a,
                    1.
                );
            }
            for finish in [
                Finish::Panel,
                Finish::Custom,
                Finish::ControlBackdrop,
                Finish::Window,
                Finish::Launchpad,
            ] {
                assert_eq!(style.for_finish(finish).tint, value);
            }
        }
    }
    #[test]
    fn slider_changes_lens_and_preserves_the_default_diffusion() {
        let lens = |tint| Appearance { tint, solid: false };
        assert_eq!(lens(0).blur(), 7.);
        assert_eq!(lens(DEFAULT_TINT).blur(), DEFAULT_BLUR);
        assert_eq!(lens(100).blur(), 36.);
        for value in 1..=100 {
            assert!(lens(value).blur() > lens(value - 1).blur());
        }
    }
    #[test]
    fn panel_lenses_have_no_white_floor_and_keep_their_solid_fallbacks() {
        for color in [0x0b101d99, 0xf6faff92, 0x12151e88, 0xfafcff84] {
            let input = rgba(color);
            let mut previous = -1.;
            for tint in 0..=100 {
                let style = Appearance { tint, solid: false };
                let alpha = style.lens(input, true).a;
                match tint {
                    0 if input.b > 0.5 => assert_eq!(alpha, 0.),
                    0 => assert!(alpha < 0.1),
                    DEFAULT_TINT if input.b > 0.5 => assert!(alpha < 0.16),
                    100 => assert_eq!(alpha, 1.),
                    _ => {}
                }
                assert!(alpha > previous && alpha <= 1.);
                assert_eq!(style.lens(input, false).a, 1.);
                assert_eq!(
                    Appearance {
                        solid: true,
                        ..style
                    }
                    .lens(input, true)
                    .a,
                    1.
                );
                previous = alpha;
            }
        }
    }
    #[test]
    fn opaque_glass_keeps_its_hue_and_accessibility_never_leaks_a_background() {
        for value in 0..=100 {
            for color in [0x10131d86, 0xf5f8fd89, 0x07112856] {
                let input = rgba(color);
                let style = Appearance {
                    tint: value,
                    solid: false,
                };
                let mixed = style.mix(input, true);
                assert_eq!((mixed.r, mixed.g, mixed.b), (input.r, input.g, input.b));
                if value == 100 {
                    assert_eq!(mixed.a, 1.);
                }
                assert_eq!(style.mix(input, false).a, 1.);
                assert_eq!(
                    Appearance {
                        solid: true,
                        ..style
                    }
                    .mix(input, true)
                    .a,
                    1.
                );
            }
        }
    }

    #[test]
    fn opacity_is_monotonic_and_the_unmodified_default_is_preserved() {
        let glass = rgba(0x10203070);
        assert_eq!(tint(None), DEFAULT_TINT);
        assert_eq!(tint(Some(255)), 100);
        let mut last = 0.;
        for value in 0..=100 {
            let style = Appearance {
                tint: value,
                solid: false,
            };
            let alpha = style.mix(glass, true).a;
            assert!(alpha > last && alpha <= 1.);
            if value == DEFAULT_TINT {
                assert_eq!(alpha, glass.a);
            }
            last = alpha;
        }
        assert_eq!(last, 1.);
    }
}
