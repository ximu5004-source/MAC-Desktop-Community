use super::*;
use ::image::{Frame, RgbaImage, imageops};
use std::{cell::RefCell, sync::Arc};
use windows::Win32::{
    Media::Audio::{Endpoints::IAudioMeterInformation, *},
    System::Com::{CLSCTX_ALL, CoCreateInstance},
};

const FRAMES: usize = 128;
const SIZE: u32 = 48;

pub(super) fn disc(cover: &Picture) -> Option<Picture> {
    let sz = cover.size(0);
    let pixels = ::image::ImageBuffer::<::image::Rgba<u8>, _>::from_raw(
        sz.width.0 as u32,
        sz.height.0 as u32,
        cover.as_bytes(0)?,
    )?;
    let side = pixels.width().min(pixels.height());
    if side < 1 {
        return None;
    }
    let square = imageops::crop_imm(
        &pixels,
        (pixels.width() - side) / 2,
        (pixels.height() - side) / 2,
        side,
        side,
    );
    let scaled = imageops::resize(&*square, SIZE, SIZE, imageops::FilterType::Triangle);
    let c = SIZE as f32 * 0.5 - 0.5;
    let frames = (0..FRAMES)
        .map(|index| {
            let (sin, cos) = (std::f32::consts::TAU * index as f32 / FRAMES as f32).sin_cos();
            Frame::new(RgbaImage::from_fn(SIZE, SIZE, |x, y| {
                let (x, y) = (x as f32 - c, y as f32 - c);
                let (u, v) = (c + x * cos + y * sin, c + y * cos - x * sin);
                let (u, v) = (
                    u.round().clamp(0., 2. * c) as u32,
                    v.round().clamp(0., 2. * c) as u32,
                );
                *scaled.get_pixel(u, v)
            }))
        })
        .collect::<Vec<_>>();
    Some(Arc::new(RenderImage::new(frames)))
}
#[derive(Default)]
pub(super) struct Meter {
    input: Option<IAudioMeterInformation>,
    checked: Option<Instant>,
    last: Option<Instant>,
    history: [f32; 7],
    scheduled: HashSet<WindowId>,
}
impl Meter {
    fn sample(&mut self) -> [f32; 7] {
        if self
            .last
            .is_some_and(|t| t.elapsed() < Duration::from_millis(48))
        {
            return self.history;
        }
        self.last = Some(Instant::now());
        if self
            .checked
            .is_none_or(|t| t.elapsed() >= Duration::from_secs(5))
        {
            self.checked = self.last;
            self.input = (|| unsafe {
                let devices: IMMDeviceEnumerator =
                    CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
                let device = devices.GetDefaultAudioEndpoint(eRender, eMultimedia).ok()?;
                device.Activate(CLSCTX_ALL, None).ok()
            })();
        }
        let peak = self
            .input
            .as_ref()
            .and_then(|m| unsafe { m.GetPeakValue() }.ok())
            .unwrap_or(0.)
            .clamp(0., 1.)
            .sqrt();
        self.history.rotate_left(1);
        self.history[6] = peak;
        self.history
    }
}
impl State {
    pub(crate) fn playing(&self) -> bool {
        self.song
            .as_ref()
            .is_some_and(|s| s.playing && !s.name.trim().is_empty())
    }
    pub(super) fn record(&self) -> Div {
        let disc = self.record.clone();
        let start = self.spin;
        let mut node = div()
            .size(px(21.))
            .rounded_full()
            .bg(rgb(0x29292c))
            .relative()
            .flex_none()
            .flex()
            .items_center()
            .justify_center();
        if let Some(frames) = disc {
            node = node
                .child(
                    canvas(
                        |_, _, _| (),
                        move |b, _, w, cx| {
                            let frame = if crate::motion::reduced(cx) {
                                0
                            } else {
                                start
                                    .map_or(0, |s| (s.elapsed().as_millis() / 62) as usize % FRAMES)
                            };
                            let _ = w.paint_image(b, b, px(10.5).into(), frames, frame, false);
                        },
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .size(px(4.))
                        .rounded_full()
                        .bg(rgb(0x111115))
                        .border_1()
                        .border_color(rgba(0xffffffbc)),
                );
        } else {
            node = node.child(div().text_size(px(12.)).child("♫"));
        }
        node
    }
    pub(super) fn wave(&self) -> Div {
        let meter: Rc<RefCell<Meter>> = self.meter.clone();
        div().flex_none().w(px(25.)).h(px(19.)).child(
            canvas(
                |_, _, _| (),
                move |b, _, w, cx| {
                    let peaks = if crate::motion::reduced(cx) {
                        [0.18, 0.48, 0.68, 0.3, 0.75, 0.4, 0.2]
                    } else {
                        let id = w.window_handle().window_id();
                        if meter.borrow_mut().scheduled.insert(id) {
                            let pending = meter.clone();
                            w.spawn(cx, async move |cx| {
                                cx.background_executor()
                                    .timer(Duration::from_millis(40))
                                    .await;
                                pending.borrow_mut().scheduled.remove(&id);
                                let _ = cx.update(|w, _| w.refresh());
                            })
                            .detach();
                        }
                        meter.borrow_mut().sample()
                    };
                    for (i, value) in peaks.into_iter().enumerate() {
                        let gain = [0.62, 0.79, 1., 0.73, 0.91, 0.83, 0.55][i];
                        let height = px(2.5 + 9.5 * value * gain);
                        let bounds = Bounds::new(
                            point(b.left() + px(i as f32 * 3.7), b.center().y - height * 0.5),
                            size(px(2.3), height),
                        );
                        w.paint_quad(fill(bounds, rgb(0xf4f4f7)).corner_radii(px(1.15)));
                    }
                },
            )
            .size_full(),
        )
    }
}
impl Desktop {
    pub(crate) fn lyric_pill(&self, slots: usize, cx: &Context<Self>) -> Option<AnyElement> {
        let state = &self.island;
        if !state.playing() || self.panel == Panel::Island {
            return None;
        }
        let title = &state.song.as_ref()?.name;
        let line = state.lyrics.line().unwrap_or(title);
        let occupied = 228. + if self.preview { 82. } else { 0. } + slots as f32 * 29.;
        let half = self.playing_cap_width() * 0.5;
        let room = (self.screen[0] * 0.5 - half - occupied - 10.).min(354.);
        if room < 70. {
            return None;
        }
        Some(
            div()
                .id("island-lyric")
                .absolute()
                .left(px(self.screen[0] * 0.5 + half + 6.))
                .top(px(3.5))
                .occlude()
                .cursor_pointer()
                .max_w(px(room))
                .h(px(26.))
                .px(px(12.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(rgba(0x000000ee))
                .hover(|s| s.bg(rgb(0x202023)))
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .on_click(cx.listener(|d, _, w, cx| {
                    d.island.select(0);
                    d.toggle_popup(Panel::Island, w, cx)
                }))
                .child(div().min_w_0().truncate().child(line.to_owned()))
                .into_any_element(),
        )
    }
}
#[cfg(test)]
mod tests {
    use super::{FRAMES, Song, State, disc};
    #[test]
    fn playback_gates_music_indicators() {
        let mut s = State::default();
        assert!(!s.playing());
        s.song = Some(Song {
            name: "A".into(),
            artist: "B".into(),
            source: "QQMusic".into(),
            playing: true,
        });
        assert!(s.playing());
        s.song.as_mut().unwrap().playing = false;
        assert!(!s.playing());
    }
    #[test]
    fn album_art_rotates_and_returns_to_first_frame() {
        let pic=crate::art::vector(br##"<svg width="128" height="128" xmlns="http://www.w3.org/2000/svg"><rect x="0" y="0" width="64" height="128" fill="red"/></svg>"##);
        let frames = disc(&pic).unwrap();
        assert_eq!(frames.frame_count(), FRAMES);
        assert_ne!(
            frames.as_bytes(0).unwrap(),
            frames.as_bytes(FRAMES / 2).unwrap()
        );
    }
}
