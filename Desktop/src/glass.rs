use super::*;
mod paper;
use crate::frost::{DEFAULT_BLUR, NativeFrost, Region};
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
        let clear = (base.a * 0.42).max((base.a - 0.12).min(0.46));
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
    source: Option<Picture>,
    // The windowed preview draws both adjustable glass and the fixed Dock.
    paper: [Option<Paper>; 2],
    sample: Option<Sample>,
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
            *state = Surface {
                scale: w.scale_factor(),
                ..Default::default()
            };
        }
        state.source = paper.cloned();
    });
}
pub fn finish() -> impl IntoElement {
    canvas(
        |_, _, _| (),
        |_, _, w, cx| {
            let raw = key(w);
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
fn edge(w: &mut Window, b: Bounds<Pixels>, radius: f32, style: Appearance) {
    // Edge highlights fade through the body. Keep the dark keyline on the
    // inside so no extra white outline is painted outside a frameless window.
    let bevel = (radius * 0.23).clamp(1.5, 8.);
    let reflection = style.strength(1.04, 1., 0.24);
    let highlight = |color| {
        let mut c = rgba(color);
        c.a *= reflection;
        c
    };
    let shade = if theme::is_dark() {
        0x03091442
    } else {
        0x34436032
    };
    w.paint_inset_shadows(
        b,
        px(radius).into(),
        &[
            BoxShadow::new(px(0.), px(0.), rgba(shade).into())
                .blur_radius(px(bevel))
                .inset(),
            BoxShadow::new(px(0.65), px(1.15), highlight(0xffffff58).into())
                .blur_radius(px(1.65))
                .inset(),
            BoxShadow::new(px(-1.25), px(-1.35), highlight(0xe6f2ff38).into())
                .blur_radius(px(2.75))
                .inset(),
        ],
    );
    let light = if theme::is_dark() {
        0xffffff1a
    } else {
        0xffffff2b
    };
    let sweep = linear_gradient(
        150.,
        linear_color_stop(highlight(light), 0.),
        linear_color_stop(rgba(0xffffff00), 0.5),
    );
    w.paint_quad(fill(b, sweep).corner_radii(px(radius)));
    let thickness = (1.20 / w.scale_factor()).max(0.82);
    let inset = px(thickness * 0.5);
    let (l, t, r, d) = (
        b.left() + inset,
        b.top() + inset,
        b.right() - inset,
        b.bottom() - inset,
    );
    let rad = px(radius) - inset;
    if rad <= px(0.) || r <= l || d <= t {
        return;
    }
    let mut path = PathBuilder::stroke(px(thickness));
    path.move_to(point(l + rad, t));
    for (from, to) in [
        (point(r - rad, t), point(r, t + rad)),
        (point(r, d - rad), point(r - rad, d)),
        (point(l + rad, d), point(l, d - rad)),
        (point(l, t + rad), point(l + rad, t)),
    ] {
        path.line_to(from);
        path.arc_to(point(rad, rad), px(0.), false, true, to);
    }
    path.close();
    if let Ok(path) = path.build() {
        let (shine, mid, shadow, glint) = if theme::is_dark() {
            (0xffffffdc, 0xffffff0e, 0x00000024, 0xdff3ffac)
        } else {
            (0xffffffed, 0xffffff16, 0x20283829, 0xffffffaf)
        };
        w.paint_path(
            path.clone(),
            linear_gradient(
                145.,
                linear_color_stop(highlight(shine), 0.),
                linear_color_stop(highlight(mid), 0.42),
            ),
        );
        w.paint_path(
            path,
            linear_gradient(
                145.,
                linear_color_stop(rgba(shadow), 0.58),
                linear_color_stop(highlight(glint), 1.),
            ),
        );
    }
}
#[derive(Clone, Copy, PartialEq)]
enum Finish {
    Panel,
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
    if finish == Finish::Panel {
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
            // Composition attaches the initial clips after the first client
            // present. Do not expose unblurred windows behind a new sheet.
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
            }
            !warming
        });
    // Only the individual controls have a tinted body, a lens and a bevel.
    if field {
        return;
    }
    let base =
        if finish == Finish::Launchpad && !available && (appearance.solid || appearance.tint < 100)
        {
            rgb(0x172238)
        } else {
            appearance.mix(tint, available || appearance.tint == 100)
        };
    w.paint_quad(quad(
        b,
        px(radius),
        base,
        px(0.),
        transparent_black(),
        BorderStyle::default(),
    ));
    if matches!(finish, Finish::Panel | Finish::Dock) && !appearance.solid {
        edge(w, b, radius, appearance);
    }
}
fn surface(radius: f32, tint: Rgba, finish: Finish) -> Div {
    div().rounded(px(radius)).overflow_hidden().child(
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
    surface(radius, tint, Finish::Panel)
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
pub fn dock_plate(radius: f32) -> Div {
    dock_material(
        radius,
        if theme::is_dark() {
            rgba(0x1a1c225c)
        } else {
            rgba(0xffffff1a)
        },
    )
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
pub fn example(paper: Picture) -> Div {
    const D: f32 = 58.;
    const WIDE: f32 = 172.;
    const GAP: f32 = 10.;
    let background = canvas(
        |_, _, _| (),
        move |b, _, w, _| {
            let style = APPEARANCE.get();
            let (factor, cover) = cover_rect(b, &paper);
            let _ = w.paint_image(b, cover, px(9.).into(), paper.clone(), 0, false);
            let blur = SURFACES.with(|map| {
                let mut map = map.borrow_mut();
                let slot = &mut map.entry(key(w)).or_default().sample;
                Sample::get(slot, &paper, factor, style.blur(), w)
            });
            let left = b.center() - point(px((WIDE + GAP + D) * 0.5), px(D * 0.5));
            for (offset, width) in [(0., WIDE), (WIDE + GAP, D)] {
                let tile = Bounds::new(left + point(px(offset), px(0.)), size(px(width), px(D)));
                let radius = px(D * 0.5);
                let available = blur.as_ref().is_some_and(|texture| {
                    let mut projected = cover;
                    let mid = tile.center();
                    projected.origin = mid + (cover.origin - mid) * 1.055;
                    projected.size.width *= 1.055;
                    projected.size.height *= 1.055;
                    w.paint_image(tile, projected, radius.into(), texture.clone(), 0, false)
                        .is_ok()
                });
                w.paint_quad(
                    fill(tile, style.mix(control_color(), available)).corner_radii(radius),
                );
                if !style.solid {
                    edge(w, tile, D * 0.5, style);
                }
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
    div()
        .h(px(145.))
        .w_full()
        .relative()
        .overflow_hidden()
        .flex()
        .items_center()
        .justify_center()
        .gap(px(GAP))
        .child(background.absolute().inset_0())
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
        )
}

pub fn control(radius: f32) -> Div {
    material(radius, control_color()).occlude().shadow_md()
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
    material(radius, panel_color()).occlude()
}
pub fn panel_color() -> Rgba {
    if theme::is_dark() {
        rgba(0x12151e88)
    } else {
        rgba(0xfafcff84)
    }
}
pub fn inner() -> Rgba {
    if theme::is_dark() {
        rgba(0xffffff13)
    } else {
        rgba(0xffffff36)
    }
}

#[cfg(test)]
mod tests {
    use super::{Appearance, DEFAULT_BLUR, DEFAULT_TINT, Finish, rgba, tint};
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
            for color in [0x1a1c225c, 0xffffff1a, 0x17191ea0, 0xffffff8c] {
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
    fn controls_gutters_and_panels_all_change_opacity_and_have_solid_fallbacks() {
        for color in [
            0x0b101d99, 0xf6faff92, 0x080f1b42, 0xc6d2e42a, 0x12151e88, 0xfafcff84,
        ] {
            let input = rgba(color);
            let mut previous = 0.;
            for tint in 0..=100 {
                let style = Appearance { tint, solid: false };
                let alpha = style.mix(input, true).a;
                assert!(alpha > previous && alpha <= 1.);
                assert_eq!(style.mix(input, false).a, 1.);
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
