use super::*;
use windows::Win32::{NetworkManagement::IpHelper::*, System::SystemInformation::*};

#[derive(Default)]
pub(super) struct Charts {
    pending: bool,
    prev: Option<(Instant, [u64; 2])>,
    data: std::sync::Arc<Vec<Sample>>,
    scale: Option<(Instant, f32, f32)>,
    mem: String,
    values: [Option<f32>; 5],
}
fn network() -> Option<[u64; 2]> {
    unsafe {
        let mut table = std::ptr::null_mut();
        GetIfTable2(&mut table).ok().ok()?;
        if table.is_null() {
            return None;
        }
        let rows =
            std::slice::from_raw_parts((*table).Table.as_ptr(), (*table).NumEntries as usize);
        let mut sum = [0u64; 2];
        for row in rows.iter().filter(|r| {
            r.Type != 24 && r.OperStatus.0 == 1 && r.InterfaceAndOperStatusFlags._bitfield & 1 != 0
        }) {
            sum[0] = sum[0].saturating_add(row.InOctets);
            sum[1] = sum[1].saturating_add(row.OutOctets);
        }
        FreeMibTable(table.cast());
        Some(sum)
    }
}
fn speed(v: Option<f32>) -> String {
    match v {
        None => "—".into(),
        Some(v) if v >= 1048576. => format!("{:.1} MB/s", v / 1048576.),
        Some(v) => format!("{:.1} KB/s", v / 1024.),
    }
}
const SPAN: f32 = 36.;
const LATENCY: f32 = 1.05;
#[derive(Clone, Copy)]
struct Sample {
    at: Instant,
    values: [Option<f32>; 5],
}

fn slope(a: f32, b: f32) -> f32 {
    if a * b <= 0. {
        0.
    } else {
        2. * a * b / (a + b)
    }
}

// The Hermite form of a monotone cubic. Tangents flatten at extrema.
// Use physical sample times rather than a fixed number of samples per pixel.
fn curve(a: f32, b: f32, prev: f32, next: f32, t: f32) -> f32 {
    let delta = b - a;
    let m = slope(prev, delta);
    let n = slope(next, delta);
    a + t * (m + t * (3. * delta - 2. * m - n + t * (m + n - 2. * delta)))
}
fn x_at(now: Instant, at: Instant, delay: f32) -> f32 {
    1. + (delay - now.saturating_duration_since(at).as_secs_f32()) / SPAN
}
fn level(scale: Option<(Instant, f32, f32)>, now: Instant) -> f32 {
    scale.map_or(1024., |(at, from, to)| {
        let t = (now.saturating_duration_since(at).as_secs_f32() / 0.65).min(1.);
        from + (to - from) * t * t * (3. - 2. * t)
    })
}
impl Charts {
    #[cfg(all(test, feature = "visual-tests"))]
    pub(super) fn demo_samples(&mut self) {
        // Keep the input fixed while exercising animation between readings.
        self.pending = true;
        let now = Instant::now();
        for i in 0..44 {
            let x = i as f32;
            self.values = [
                Some(42. + 20. * (x * 0.5).cos() + 11. * x.sin()),
                Some(60. + 5. * (x * 0.4).sin()),
                Some(19. + 13. * x.cos()),
                Some(58000. + 37000. * (x * 1.5).cos()),
                Some(22000. + 19000. * (x * 0.6).sin()),
            ];
            self.append(now - Duration::from_millis((43 - i) * 900));
        }
        self.mem = "12.3 / 24 GB".into();
    }
    fn append(&mut self, now: Instant) {
        let data = std::sync::Arc::make_mut(&mut self.data);
        if data
            .last()
            .is_some_and(|last| now.saturating_duration_since(last.at).as_secs_f32() < 0.1)
        {
            data.pop();
        }
        let cut = data.partition_point(|s| {
            now.saturating_duration_since(s.at).as_secs_f32() > SPAN + LATENCY + 3.
        });
        data.drain(..cut);
        data.push(Sample {
            at: now,
            values: self.values,
        });
        let peak = data
            .iter()
            .flat_map(|s| s.values[3..].iter().copied().flatten())
            .fold(1024., f32::max)
            * 1.2;
        let from = level(self.scale, now);
        self.scale = Some((now, from, peak));
    }
}
// A one-sample delay exposes the incoming curve continuously, without guessing
// the next reading. Missing values and long pauses start a new segment.
fn line(
    w: &mut Window,
    b: Bounds<Pixels>,
    data: &[Sample],
    channel: usize,
    max: f32,
    color: u32,
    delay: f32,
) {
    let Some(last) = data.last() else { return };
    let now = if delay == 0. { last.at } else { Instant::now() };
    #[cfg(all(test, feature = "visual-tests"))]
    if channel == 0 && delay > 0. {
        super::behavior_tests::chart_frame(x_at(now, last.at, delay));
    }
    let point_at = |x: f32, y: f32| {
        point(
            b.left() + px(3.) + (b.size.width - px(6.)) * x,
            b.bottom() - px(4.) - (b.size.height - px(8.)) * (y / max).clamp(0., 1.),
        )
    };
    let mut path = PathBuilder::stroke(px(1.75));
    let mut tip = None;
    let mut pen = false;
    let segment = |i: usize| -> Option<(f32, f32, f32)> {
        let a = data.get(i)?;
        let b = data.get(i + 1)?;
        let dt = b.at.saturating_duration_since(a.at).as_secs_f32();
        if !(0.01..3.).contains(&dt) {
            return None;
        }
        Some((a.values[channel]?, b.values[channel]?, dt))
    };
    for (i, pair) in data.windows(2).enumerate() {
        let Some((a, v, dt)) = segment(i) else {
            pen = false;
            continue;
        };
        let x = x_at(now, pair[0].at, delay);
        let width = dt / SPAN;
        if x >= 1. || x + width <= 0. {
            continue;
        }
        let prev = i
            .checked_sub(1)
            .and_then(segment)
            .map_or(v - a, |(l, r, d)| (r - l) * dt / d);
        let next = segment(i + 1).map_or(v - a, |(l, r, d)| (r - l) * dt / d);
        let start = (-x / width).max(0.);
        let end = ((1. - x) / width).min(1.);
        for n in 0..=6 {
            let t = start + (end - start) * (n as f32 / 6.);
            let p = point_at((x + t * width).clamp(0., 1.), curve(a, v, prev, next, t));
            if !pen {
                path.move_to(p);
                pen = true;
            } else if n != 0 {
                path.line_to(p);
            }
            tip = Some(p);
        }
    }
    if let Ok(path) = path.build() {
        w.paint_path(path, rgb(color))
    }
    if tip.is_none()
        && let Some(v) = last.values[channel]
    {
        tip = Some(point_at(x_at(now, last.at, delay).clamp(0., 1.), v))
    }
    if let Some(p) = tip {
        for (r, ink) in [(4., rgba((color << 8) | 0x35)), (2.35, rgb(color))] {
            w.paint_quad(
                fill(
                    Bounds::new(
                        point(p.x - px(r), p.y - px(r)),
                        size(px(2. * r), px(2. * r)),
                    ),
                    ink,
                )
                .corner_radii(px(r)),
            );
        }
    }
}
impl Desktop {
    pub(super) fn sample_charts(&mut self, cx: &mut Context<Self>) {
        if self.island.charts.pending {
            return;
        }
        self.island.charts.pending = true;
        cx.spawn(async move |weak, cx| {
            let (gpu, mem, net) = cx
                .background_spawn(async {
                    let mut mem = MEMORYSTATUSEX {
                        dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                        ..Default::default()
                    };
                    let mem = unsafe { GlobalMemoryStatusEx(&mut mem).ok() }.map(|_| mem);
                    (gpu::usage(), mem, network())
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                let cpu = d.island.cpu;
                let c = &mut d.island.charts;
                c.pending = false;
                if d.panel != Panel::Island || d.island.tab != 3 {
                    return;
                }
                c.values = [
                    cpu.map(|v| v as f32),
                    mem.map(|m| m.dwMemoryLoad as f32),
                    gpu.map(|v| v as f32),
                    None,
                    None,
                ];
                if let Some(m) = mem {
                    c.mem = format!(
                        "{:.1} / {:.1} GB",
                        (m.ullTotalPhys - m.ullAvailPhys) as f64 / 1073741824.,
                        m.ullTotalPhys as f64 / 1073741824.
                    );
                }
                if let Some(net) = net
                    && let Some((at, prev)) = c.prev.replace((Instant::now(), net))
                {
                    let dt = at.elapsed().as_secs_f32();
                    if (0.05..4.).contains(&dt) {
                        for i in 0..2 {
                            c.values[i + 3] = net[i].checked_sub(prev[i]).map(|n| n as f32 / dt)
                        }
                    }
                }
                c.append(Instant::now());
                cx.notify();
            });
        })
        .detach();
    }
    pub(super) fn performance(&self, w: &mut Window, cx: &Context<Self>) -> Div {
        let charts = &self.island.charts;
        let now = Instant::now();
        let smooth = !self.island.no_motion && !crate::motion::reduced(cx);
        let delay = if smooth { LATENCY } else { 0. };
        if smooth
            && charts.data.len() >= 2
            && charts
                .data
                .last()
                .is_some_and(|s| s.at.elapsed().as_secs_f32() < 2.5)
        {
            w.on_next_frame(|w, _| w.refresh());
        }
        let colors = [0x68acff, 0xbc9cff, 0x72d7a0, 0xffab66, 0x73c7ff];
        let mut grid = div().flex().flex_none().flex_wrap().gap(px(8.));
        for (i, name) in ["CPU", "内存", "GPU", "网络"].into_iter().enumerate() {
            let points = charts.data.clone();
            let max = if i != 3 {
                100.
            } else if smooth {
                level(charts.scale, now)
            } else {
                charts.scale.map_or(1024., |(_, _, to)| to)
            };
            let value = if i == 3 {
                format!("↓ {}", speed(charts.values[3]))
            } else {
                charts.values[i].map_or_else(|| "—".into(), |n| format!("{n:.0}%"))
            };
            let description = match i {
                1 => charts.mem.clone(),
                3 => format!("↑ {}", speed(charts.values[4])),
                0 => "处理器使用率".into(),
                _ => "图形处理器使用率".into(),
            };
            grid = grid.child(
                div()
                    .w(px(240.))
                    .h(px(145.))
                    .p(px(13.))
                    .rounded(px(16.))
                    .bg(rgb(0x121214))
                    .flex()
                    .flex_col()
                    .gap(px(5.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(name)
                            .child(
                                div()
                                    .text_size(px(17.))
                                    .text_color(rgb(colors[i]))
                                    .child(value),
                            ),
                    )
                    .child(
                        div()
                            .text_size(px(12.))
                            .text_color(rgb(if i == 3 { colors[4] } else { 0x99999e }))
                            .child(description),
                    )
                    .child(
                        canvas(
                            |_, _, _| (),
                            move |b, _, w, _| {
                                for n in 0..=3 {
                                    w.paint_quad(fill(
                                        Bounds::new(
                                            point(
                                                b.left(),
                                                b.top() + b.size.height * (n as f32 / 3.),
                                            ),
                                            size(b.size.width, px(1.)),
                                        ),
                                        rgba(0xffffff0e),
                                    ))
                                }
                                line(w, b, &points, i, max, colors[i], delay);
                                if i == 3 {
                                    line(w, b, &points, 4, max, colors[4], delay);
                                }
                            },
                        )
                        .w_full()
                        .h(px(63.)),
                    ),
            );
        }
        div().flex().flex_col().gap(px(10.)).child(grid).child(
            div().flex().items_center().justify_end().child(
                div()
                    .id("island-activity")
                    .h(px(28.))
                    .px(px(13.))
                    .rounded_full()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .bg(rgb(0x202024))
                    .hover(|s| s.bg(rgb(0x303037)))
                    .text_size(px(12.))
                    .text_color(rgb(0x83c5ff))
                    .child(if self.layout.windows_task_manager {
                        "打开任务管理器"
                    } else {
                        "打开活动监视器"
                    })
                    .child(glyph(Icon::External, 13., rgb(0x83c5ff)))
                    .on_click(cx.listener(|d, _, w, cx| {
                        cx.stop_propagation();
                        d.dispatch(Action::Open(d.layout.monitor_target().into()), w, cx);
                    })),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::{Charts, Duration, Instant, LATENCY, curve, level, slope, x_at};
    #[test]
    fn readings_slide_between_samples_and_stop_at_extrema() {
        let start = Instant::now();
        let mut prev = 2.;
        for n in 0..120 {
            let x = x_at(start + Duration::from_millis(1200 + n * 8), start, LATENCY);
            assert!(x < prev && (n == 0 || (prev - x) < 0.00024));
            prev = x;
            for (a, b) in [(0., 100.), (98., 1.), (20., 20.)] {
                let y = curve(a, b, 50., -40., n as f32 / 120.);
                assert!((a.min(b)..=a.max(b)).contains(&y));
            }
        }
        assert_eq!(slope(30., -20.), 0.);
    }
    #[test]
    fn history_tracks_time_and_keeps_missing_samples() {
        let mut c = Charts::default();
        let now = Instant::now();
        for i in 0..500 {
            c.values[0] = (i % 2 == 0).then_some(51.);
            c.append(now + Duration::from_millis(i * 900));
        }
        assert!(c.data.len() < 50);
        assert!(c.data.last().unwrap().values[0].is_none());
        assert_eq!(
            level(Some((now, 100., 300.)), now + Duration::from_millis(325)),
            200.
        );
    }
}
