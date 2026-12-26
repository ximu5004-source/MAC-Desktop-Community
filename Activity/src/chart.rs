//! Pixel-independent plots. The x coordinate is elapsed wall time, not
//! ordinal sampling order, so sleep and long pauses remain visible.
use super::*;
#[derive(Clone, Default)]
pub struct Plot {
    pub lines: Vec<Vec<(f32, f32)>>,
    pub max: f32,
    pub cursor: Option<f32>,
    pub marker: Option<(f32, f32)>,
    pub grid: bool,
}
impl Plot {
    pub fn timed(
        samples: impl IntoIterator<Item = (i64, Option<f32>)>,
        start: i64,
        end: i64,
        ceiling: Option<f32>,
        gap: i64,
    ) -> Self {
        let mut p = Self {
            max: ceiling.unwrap_or(1.).max(1.),
            ..Self::default()
        };
        let duration = end.saturating_sub(start).max(1) as f32;
        let mut prev = None;
        for (i, reading) in samples {
            if i < start || i > end {
                continue;
            }
            let Some(value) = reading.filter(|v| v.is_finite()) else {
                prev = None;
                continue;
            };
            let value = value.max(0.);
            if ceiling.is_none() {
                p.max = p.max.max(value)
            }
            if prev.is_none_or(|t| i < t || i.saturating_sub(t) > gap) {
                p.lines.push(Vec::new())
            }
            prev = Some(i);
            let x = (i - start) as f32 / duration;
            p.lines.last_mut().unwrap().push((x, value))
        }
        if ceiling.is_none() {
            p.max *= 1.12
        }
        p
    }
    // A sparkline fits the observed data during warm-up. Preserve time
    // spacing and never fill gaps by inventing samples.
    pub fn spark_start(data: &history::Timeline, at: i64, seconds: i64) -> i64 {
        data.live
            .front()
            .map_or(at, |r| r.at)
            .clamp(at - seconds.max(4), at - 4)
    }
    pub fn recent(data: &history::Timeline, metric: Metric, seconds: i64) -> Self {
        let at = data.live.back().map_or(0, |r| r.at);
        Self::timed(
            data.live.iter().map(|r| (r.at, metric.read(&r.metrics))),
            Self::spark_start(data, at, seconds),
            at,
            metric.percent().then_some(100.),
            31,
        )
    }
    pub fn show(self, color: Rgba) -> impl IntoElement {
        let grid = t::line();
        canvas(
            |_, _, _| (),
            move |bounds, _, w, _| {
                let width = f32::from(bounds.size.width);
                let height = f32::from(bounds.size.height);
                if width <= 3. || height <= 3. {
                    return;
                }
                let at = |x: f32, y: f32| point(bounds.origin.x + px(x), bounds.origin.y + px(y));
                if self.grid {
                    for i in 1..4 {
                        w.paint_quad(fill(
                            Bounds::new(at(0., height * i as f32 / 4.), size(px(width), px(1.))),
                            grid,
                        ));
                    }
                    for i in 1..8 {
                        w.paint_quad(fill(
                            Bounds::new(at(width * i as f32 / 8., 0.), size(px(1.), px(height))),
                            grid,
                        ));
                    }
                }
                let point_for = |(time, v): (f32, f32)| {
                    at(
                        1.5 + (width - 3.) * time.clamp(0., 1.),
                        1.5 + (height - 3.) * (1. - (v / self.max).clamp(0., 1.)),
                    )
                };
                for line in self.lines {
                    if line.is_empty() {
                        continue;
                    }
                    let points = reduce(&line, width.ceil().max(1.) as usize);
                    let head = point_for(points[0]);
                    let end = point_for(*points.last().unwrap());
                    if points.len() > 1 {
                        let mut stroke =
                            PathBuilder::stroke(if self.grid { px(1.8) } else { px(1.45) });
                        let mut area = PathBuilder::fill();
                        stroke.move_to(head);
                        area.move_to(point(head.x, bounds.bottom()));
                        area.line_to(head);
                        for p in points.into_iter().skip(1) {
                            let next = point_for(p);
                            area.line_to(next);
                            stroke.line_to(next)
                        }
                        area.line_to(point(end.x, bounds.bottom()));
                        area.close();
                        if let Ok(path) = area.build() {
                            w.paint_path(
                                path,
                                Rgba {
                                    a: if self.grid { 0.135 } else { 0.18 },
                                    ..color
                                },
                            )
                        }
                        if let Ok(path) = stroke.build() {
                            w.paint_path(path, color)
                        }
                    }
                    if self.grid || line.len() == 1 {
                        let r = if self.grid { 2.25 } else { 1.5 };
                        w.paint_quad(
                            fill(
                                Bounds::new(
                                    point(end.x - px(r), end.y - px(r)),
                                    size(px(2. * r), px(2. * r)),
                                ),
                                color,
                            )
                            .corner_radii(px(r)),
                        )
                    }
                }
                if let Some(f) = self.cursor {
                    let x = (width * f).clamp(0., width - 1.);
                    w.paint_quad(fill(
                        Bounds::new(at(x, 0.), size(px(1.), px(height))),
                        Rgba { a: 0.68, ..color },
                    ));
                    if let Some(mark) = self.marker {
                        let pt = point_for(mark);
                        for (r, c) in [(5., color), (2.7, rgb(0xffffff))] {
                            w.paint_quad(
                                fill(
                                    Bounds::new(
                                        point(pt.x - px(r), pt.y - px(r)),
                                        size(px(r * 2.), px(r * 2.)),
                                    ),
                                    c,
                                )
                                .corner_radii(px(r)),
                            )
                        }
                    }
                }
            },
        )
        .size_full()
    }
}
/// Keep peak and trough in chronological order per display column.
fn reduce(line: &[(f32, f32)], width: usize) -> Vec<(f32, f32)> {
    if line.len() <= width.saturating_mul(2) {
        return line.to_vec();
    }
    let mut out = vec![line[0]];
    let x = |n: usize| (line[n].0 * width as f32) as usize;
    let mut a = 1;
    while a + 1 < line.len() {
        let mut b = a + 1;
        let mut hi = a;
        let mut lo = a;
        while b + 1 < line.len() && x(a) == x(b) {
            if line[hi].1 < line[b].1 {
                hi = b
            }
            if line[lo].1 > line[b].1 {
                lo = b
            }
            b += 1
        }
        out.push(line[hi.min(lo)]);
        if hi != lo {
            out.push(line[hi.max(lo)])
        }
        a = b
    }
    out.push(*line.last().unwrap());
    out
}
pub fn tone(metric: Metric) -> Rgba {
    match metric {
        Metric::Cpu => t::pick(0x087afaff, 0x549dffff),
        Metric::Memory => t::pick(0x8050deff, 0xb59bffff),
        Metric::Disk => t::pick(0xd16d09ff, 0xffad59ff),
        Metric::Network => t::pick(0x008d79ff, 0x42d8bcff),
        Metric::Gpu => t::pick(0xd9467cff, 0xff7eacff),
    }
}
pub fn symbol(metric: Metric) -> Icon {
    match metric {
        Metric::Cpu => Icon::Chip,
        Metric::Memory => Icon::Memory,
        Metric::Disk => Icon::Drive,
        Metric::Network => Icon::Network,
        Metric::Gpu => Icon::Window,
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn gaps_and_downsampled_spikes() {
        let p = Plot::timed(
            [(1, Some(2.)), (3, None), (4, Some(1.)), (15, Some(0.))],
            0,
            18,
            None,
            3,
        );
        assert_eq!(p.lines.len(), 3);
        assert!(p.max >= 2.);
        let data: Vec<_> = (0..14400)
            .map(|i| (i as f32 / 14400., if i == 427 { 99. } else { 0. }))
            .collect();
        let slim = reduce(&data, 200);
        assert!(slim.windows(2).all(|s| s[0].0 <= s[1].0));
        assert!(slim.len() < 404);
        assert!(slim.iter().any(|p| p.1 == 99.));
    }
}
