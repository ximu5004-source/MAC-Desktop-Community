//! Transparent topmost windows own only the controls and popovers they draw.
use windows::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::*,
    UI::WindowsAndMessaging::GetWindowRect,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Shape {
    bounds: [i32; 4],
    diameter: i32,
    clip: Option<[i32; 4]>,
}

#[derive(Default, Debug, PartialEq, Eq)]
pub(in crate::native) struct Mask {
    shapes: Vec<Shape>,
    decoration: Option<Shape>,
}

impl Mask {
    pub(super) fn bar(buttons: &[[f32; 4]], width: f32, height: f32, scale: f32) -> Self {
        // A transparent HWND still consumes clicks across processes.
        let mut mask = Self::default();
        for &[l, t, r, b] in buttons {
            mask.push(
                [l.max(0.), t.max(0.), r.min(width), b.min(height)],
                0.,
                scale,
            );
        }
        mask
    }

    pub(super) fn island(width: f32, height: f32, cap: f32, scale: f32) -> Self {
        let mut mask = Self::default();
        let x = (width - cap) * 0.5;
        let y = (height - 26.) * 0.5;
        mask.push([x, y, x + cap, y + 26.], 13., scale);
        mask
    }

    pub(super) fn dock(areas: &[[f32; 4]], floating: Option<[f32; 4]>, scale: f32) -> Self {
        let mut mask = Self::default();
        let Some((&[left, top, right, bottom], icons)) = areas.split_first() else {
            return mask;
        };
        let radius = ((bottom - top - 16.) * 0.36).max(0.);
        mask.push(
            [left - 1., top - 1., right + 1., bottom + 1.],
            radius,
            scale,
        );
        // An icon may extend above the plate during hover, bounce or insertion.
        // The resting icons inside it need no separate Win32 regions.
        for &[l, t, r, b] in icons {
            if t < top {
                mask.push([l - 1., t - 1., r + 1., b.min(top + radius)], 0., scale);
            }
        }
        if let Some([l, t, r, b]) = floating {
            mask.push(
                [l - 1., t - 1., r + 1., b + 1.],
                ((b - t) * 0.25).min(16.),
                scale,
            );
        }
        mask
    }

    pub(in crate::native) fn panel(&mut self, r: crate::frost::Region, strip: i32) {
        // Already measured in physical client pixels. Keep one pixel for the
        // antialiased edge and keep the menu strip uncovered during entry.
        let top = strip as f32;
        let mut visible = r
            .clip
            .unwrap_or([r.left, r.top, r.left + r.width, r.top + r.height]);
        visible[1] = visible[1].max(top);
        if visible[1] >= visible[3] {
            return;
        }
        self.push(
            [
                r.left - 1.,
                r.top - 1.,
                r.left + r.width + 1.,
                r.top + r.height + 1.,
            ],
            r.radius + 1.,
            1.,
        );
        if (r.clip.is_some() || r.top - 1. < top)
            && let Some(shape) = self.shapes.last_mut()
        {
            shape.clip = Some(visible.map(|v| v.round() as i32));
        }
    }

    fn push(&mut self, [left, top, right, bottom]: [f32; 4], radius: f32, scale: f32) {
        if right <= left || bottom <= top {
            return;
        }
        self.shapes.push(Shape {
            bounds: [
                (left * scale).floor() as i32,
                (top * scale).floor() as i32,
                (right * scale).ceil() as i32,
                (bottom * scale).ceil() as i32,
            ],
            diameter: (2. * radius * scale).round() as i32,
            clip: None,
        });
    }

    pub(in crate::native) fn visible(&self) -> bool {
        !self.shapes.is_empty()
    }

    pub(in crate::native) fn backdrop(&mut self, r: crate::frost::Region, strip: i32) {
        self.decoration = Some(Shape {
            bounds: [
                r.left.floor() as i32,
                (r.top.floor() as i32).max(strip),
                (r.left + r.width).ceil() as i32,
                (r.top + r.height).ceil() as i32,
            ],
            diameter: 0,
            clip: None,
        });
    }

    // Extending the visual into the desktop must not extend the buttons.
    pub(in crate::native) fn decoration_only(&self, x: i32, y: i32) -> bool {
        self.decoration.is_some()
            && !self.shapes.iter().any(|shape| {
                let [l, t, r, b] = shape.clip.unwrap_or(shape.bounds);
                if x < l || x >= r || y < t || y >= b {
                    return false;
                }
                let [l, t, r, b] = shape.bounds;
                let radius = (shape.diameter / 2).min((r - l) / 2).min((b - t) / 2);
                let dx = x.clamp(l + radius, r - radius) - x;
                let dy = y.clamp(t + radius, b - radius) - y;
                dx * dx + dy * dy <= radius * radius
            })
    }

    fn build(&self, x: i32, y: i32) -> Option<HRGN> {
        unsafe {
            let dest = CreateRectRgn(0, 0, 0, 0);
            if dest.is_invalid() {
                return None;
            }
            for shape in self.shapes.iter().chain(&self.decoration) {
                let [l, t, r, b] = shape.bounds;
                let d = shape.diameter;
                let part = if d > 0 {
                    CreateRoundRectRgn(l + x, t + y, r + x + 1, b + y + 1, d, d)
                } else {
                    CreateRectRgn(l + x, t + y, r + x, b + y)
                };
                let valid = !part.is_invalid();
                let clipped = if valid && let Some([l, t, r, b]) = shape.clip {
                    let viewport = CreateRectRgn(l + x, t + y, r + x, b + y);
                    if viewport.is_invalid() {
                        false
                    } else {
                        let ok = CombineRgn(Some(part), Some(part), Some(viewport), RGN_AND)
                            != RGN_ERROR;
                        let _ = DeleteObject(viewport.into());
                        ok
                    }
                } else {
                    valid
                };
                let ok =
                    clipped && CombineRgn(Some(dest), Some(dest), Some(part), RGN_OR) != RGN_ERROR;
                if valid {
                    let _ = DeleteObject(part.into());
                }
                if !ok {
                    let _ = DeleteObject(dest.into());
                    return None;
                }
            }
            Some(dest)
        }
    }

    pub(in crate::native) fn apply(&self, h: HWND) -> bool {
        unsafe {
            let mut rect = RECT::default();
            let mut origin = POINT::default();
            if GetWindowRect(h, &mut rect).is_err() || !ClientToScreen(h, &mut origin).as_bool() {
                return false;
            }
            let Some(region) = self.build(origin.x - rect.left, origin.y - rect.top) else {
                return false;
            };
            // GPUI is already presenting this frame. A synchronous redraw would
            // invalidate the windows underneath every time magnification changes.
            if SetWindowRgn(h, Some(region), false) == 0 {
                let _ = DeleteObject(region.into());
                return false;
            }
            true
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clipped_glass_keeps_its_curve_and_never_intercepts_the_scroll_margin() {
        let tile = crate::frost::Region {
            left: 50.,
            top: -10.,
            width: 100.,
            height: 98.,
            radius: 36.,
            clip: None,
        };
        assert!(tile.clipped([0., 90., 200., 180.]).is_none());
        let mut mask = Mask::default();
        mask.panel(tile.clipped([0., 41., 200., 180.]).unwrap(), 33);
        let r = mask.build(0, 0).unwrap();
        unsafe {
            assert!(!PtInRegion(r, 90, 40).as_bool());
            assert!(PtInRegion(r, 51, 42).as_bool());
            assert!(!PtInRegion(r, 51, 86).as_bool());
            assert!(PtInRegion(r, 90, 85).as_bool());
            DeleteObject(r.into()).unwrap();
        }
    }

    #[test]
    fn native_regions_leave_transparent_pixels_to_other_apps() {
        for step in 4..=12 {
            let scale = step as f32 / 4.;
            let areas = [
                [300., 255., 980., 322.],
                [310., 262., 360., 322.],
                [450., 209., 540., 322.],
            ];
            for preview in [None, Some([365., 18., 628., 194.])] {
                let mask = Mask::dock(&areas, preview, scale);
                let r = mask.build(5, 7).unwrap();
                let contains = |x: f32, y: f32| unsafe {
                    PtInRegion(r, (x * scale) as i32 + 5, (y * scale) as i32 + 7).as_bool()
                };
                assert!(contains(800., 300.) && contains(500., 225.));
                assert_eq!(contains(494., 102.), preview.is_some());
                for (x, y) in [
                    (100., 300.),
                    (803., 204.),
                    (1120., 19.),
                    (250., 292.),
                    (380., 228.),
                    (571., 326.),
                ] {
                    assert!(!contains(x, y), "{scale} {x} {y}");
                }
                unsafe { DeleteObject(r.into()).unwrap() };
            }
        }
    }

    #[test]
    #[ignore = "creates two test windows on a private Win32 desktop"]
    fn isolated_mouse_targets_follow_the_animated_dock() {
        use crate::native::stress;
        use windows::{Win32::UI::WindowsAndMessaging::*, core::w};
        stress::isolated(|| unsafe {
            let make = || {
                let h = CreateWindowExW(
                    WS_EX_NOACTIVATE,
                    w!("BUTTON"),
                    w!("Dock input fixture"),
                    WS_POPUP,
                    12,
                    12,
                    960,
                    340,
                    None,
                    None,
                    None,
                    None,
                )
                .unwrap();
                stress::disable_animation(h);
                let _ = ShowWindow(h, SW_SHOWNOACTIVATE);
                h
            };
            let app = make();
            let dock = make();
            SetWindowPos(
                dock,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOSIZE | SWP_NOMOVE | SWP_NOACTIVATE,
            )
            .unwrap();
            let mut origin = POINT::default();
            assert!(ClientToScreen(dock, &mut origin).as_bool());
            let hit = |x, y| {
                WindowFromPoint(POINT {
                    x: x + origin.x,
                    y: y + origin.y,
                })
            };
            let bar = Mask::bar(
                &[[12., 3., 134., 29.], [740., 3., 796., 29.]],
                960.,
                33.,
                1.,
            );
            assert!(bar.apply(dock));
            stress::pump();
            assert_eq!(hit(60, 14), dock);
            assert_eq!(hit(380, 14), app);
            assert!(Mask::default().apply(dock));
            stress::pump();
            assert_eq!(hit(760, 14), app);
            let mut samples = vec![];
            for frame in 0..512 {
                let x = 260 + (frame % 200);
                let popup = frame % 8 < 4;
                let hidden = frame % 11 == 0;
                let mask = if hidden {
                    Mask::default()
                } else {
                    Mask::dock(
                        &[
                            [110., 250., 810., 328.],
                            [x as f32, 212., (x + 62) as f32, 324.],
                        ],
                        popup.then_some([130., 16., 520., 190.]),
                        1.,
                    )
                };
                let start = std::time::Instant::now();
                assert!(mask.apply(dock));
                samples.push(start.elapsed().as_micros());
                stress::pump();
                assert_eq!(hit(160, 280), if hidden { app } else { dock });
                assert_eq!(hit(x + 20, 225), if hidden { app } else { dock });
                assert_eq!(hit(240, 90), if !hidden && popup { dock } else { app });
                for (x, y) in [(52, 280), (450, 201), (630, 143), (650, 231), (780, 334)] {
                    assert_eq!(hit(x, y), app, "transparent pixel intercepted at {x},{y}");
                }
            }
            stress::stats("native_mask", samples);
            DestroyWindow(dock).unwrap();
            DestroyWindow(app).unwrap();
        });
    }

    #[test]
    fn transparent_menu_gaps_are_not_native_mouse_targets() {
        for scale in [1., 1.25, 1.5, 2.] {
            let r = Mask::bar(
                &[[13., 3., 125., 29.], [710., 3., 787., 29.]],
                800.,
                33.,
                scale,
            )
            .build(0, 0)
            .unwrap();
            unsafe {
                for (x, y, hit) in [
                    (15., 14., true),
                    (749., 11., true),
                    (375., 14., false),
                    (749., 1., false),
                    (796., 17., false),
                ] {
                    assert_eq!(
                        PtInRegion(r, (x * scale) as i32, (y * scale) as i32).as_bool(),
                        hit
                    );
                }
                DeleteObject(r.into()).unwrap();
            }
        }
    }

    #[test]
    fn hidden_dock_has_an_empty_native_region() {
        let r = Mask::default().build(0, 0).unwrap();
        unsafe {
            assert_eq!(GetRgnBox(r, &mut RECT::default()), NULLREGION);
            DeleteObject(r.into()).unwrap();
        }
    }

    #[test]
    fn resting_icons_do_not_change_the_native_shape() {
        let plate = [100., 100., 800., 180.];
        let icon = [120., 104., 168., 180.];
        assert_eq!(
            Mask::dock(&[plate], None, 1.5),
            Mask::dock(&[plate, icon], None, 1.5)
        );
    }
}
