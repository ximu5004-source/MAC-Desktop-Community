use super::*;
use chart::{Plot, symbol, tone};
fn title(text: impl Into<SharedString>) -> Div {
    left_title(text).pt(px(6.)).pl(px(3.))
}
fn value(v: impl Into<SharedString>) -> Div {
    label(v)
        .font_weight(FontWeight::SEMIBOLD)
        .text_size(px(22.))
        .line_height(px(27.))
}
fn summary(metrics: impl IntoIterator<Item = (&'static str, String)>) -> Div {
    row()
        .w_full()
        .gap(px(13.))
        .flex_none()
        .children(metrics.into_iter().map(|(k, v)| detail(k, v)))
}
fn number(n: Option<u64>, unit: &str) -> String {
    n.map_or_else(|| "—".into(), |n| format!("{n} {unit}"))
}
fn engine_name(key: &str) -> String {
    let label = key.split_once("_engtype_").map_or(key, |p| p.1);
    let index = key.split_once("_eng_").and_then(|p| p.1.split('_').next());
    let title = match label {
        "3D" => "3D",
        "Copy" => "复制",
        "VideoDecode" => "视频解码",
        "VideoEncode" => "视频编码",
        "VideoProcessing" => "视频处理",
        "Compute" => "计算",
        _ => label,
    };
    if let Some(n) = index {
        format!("{title} · {n}")
    } else {
        title.into()
    }
}
type GpuGroup<'a> = (String, Vec<&'a (String, f32)>);
pub(super) fn adapter_groups<'a>(
    frame: &'a Snapshot,
    cards: &[desktop_activity::hardware::Adapter],
) -> Vec<GpuGroup<'a>> {
    let mut keys: Vec<_> = cards
        .iter()
        .filter(|a| !a.software)
        .map(|a| a.luid.clone())
        .collect();
    let mut counters = std::collections::BTreeMap::<String, Vec<&(String, f32)>>::new();
    for item in &frame.engines {
        let key = item
            .0
            .split_once("_phys_")
            .map_or("", |(id, _)| id)
            .to_ascii_lowercase();
        counters.entry(key).or_default().push(item);
    }
    for key in frame.gpu_memory.keys() {
        counters.entry(key.clone()).or_default();
    }
    let mut groups = Vec::new();
    for key in keys.drain(..) {
        let engines = counters.remove(&key).unwrap_or_default();
        groups.push((key, engines));
    }
    groups.extend(counters);
    groups
}
impl Monitor {
    pub(super) fn summaries(&self, cx: &mut Cx) -> Div {
        let header = self.page == Page::Tasks;
        let narrow = self.main_width() < 795.;
        let mut line = row()
            .w_full()
            .flex_none()
            .gap(px(if narrow { 6. } else { 10. }))
            .px(px(15.))
            .pt(px(if header { 0. } else { 13. }))
            .pb(px(9.));
        for metric in Metric::ALL {
            let color = tone(metric);
            let selected = !header && metric == self.data.metric;
            let plot = Plot::recent(self.series(), metric, 60);
            let next = if self.page == Page::History {
                Page::History
            } else {
                Page::Performance
            };
            let shown = if self.frame.time == 0 {
                "—".into()
            } else {
                metric.describe(&self.frame.metrics)
            };
            let details = column()
                .flex_1()
                .gap(px(3.))
                .child(
                    row()
                        .gap(px(6.))
                        .child(mark(symbol(metric), 14., color))
                        .child(quiet(metric.label()).text_size(px(11.))),
                )
                .child(strong(shown).text_size(px(if narrow { 13. } else { 15. })));
            let box_item = column()
                .flex_1()
                .min_w_0()
                .id(("focus-resource", metric as usize))
                .h(px(if header { 80. } else { 86. }))
                .rounded(px(13.))
                .bg(if selected {
                    Rgba { a: 0.09, ..color }
                } else {
                    layer()
                })
                .border_1()
                .border_color(if selected { color } else { t::line() })
                .cursor_pointer()
                .hover(move |d| d.border_color(Rgba { a: 0.77, ..color }))
                .overflow_hidden()
                .child(details.px(px(if narrow { 8. } else { 12. })).pt(px(9.)))
                .child(
                    div()
                        .w_full()
                        .flex_none()
                        .h(px(if header { 23. } else { 28. }))
                        .child(plot.show(color)),
                )
                .on_click(cx.listener(move |s, _, w, cx| {
                    s.data.metric = metric;
                    if s.page != next {
                        s.go(next, w, cx)
                    }
                    cx.notify()
                }));
            line = line.child(box_item)
        }
        line
    }
    fn graph(&self, metric: Metric, length: i64, interactive: bool, cx: &mut Cx) -> Div {
        let series = self.series();
        let end = series
            .live
            .back()
            .or_else(|| series.minutes.back())
            .map_or(self.frame.time, |p| p.at);
        let span = if interactive {
            self.data.span
        } else {
            Span::FiveMinutes
        };
        let rows = series.range(end, span);
        let start = (end - length).max(
            rows.first()
                .map_or(end, |p| p.at)
                .min(end - if interactive { 20 } else { 60 }),
        );
        let mut plot = Plot::timed(
            rows.iter().map(|p| (p.at, metric.read(&p.metrics))),
            start,
            end,
            metric.percent().then_some(100.),
            if length > 600 { 65 } else { 31 },
        );
        plot.grid = true;
        let cursor = self
            .data
            .at
            .or(self.data.hover)
            .filter(|p| *p >= start && *p <= end);
        let point = cursor
            .and_then(|t| Timeline::nearest(&rows, t))
            .or_else(|| cursor.is_none().then(|| rows.last().copied()).flatten());
        let cursor = cursor.map(|at| point.filter(|p| p.at >= start).map_or(at, |p| p.at));
        plot.cursor = cursor.map(|t| (t - start) as f32 / (end - start).max(1) as f32);
        plot.marker = plot.cursor.zip(point.and_then(|p| metric.read(&p.metrics)));
        let big = point.map_or_else(|| "—".into(), |p| metric.describe(&p.metrics));
        let top = if metric.percent() {
            "100%".into()
        } else {
            rate(plot.max as u64)
        };
        let color = tone(metric);
        let mut head = row()
            .w_full()
            .gap(px(9.))
            .child(indicator(color))
            .child(left_title(metric.label()))
            .child(value(big));
        if let Some(reading) = point {
            let io = match metric {
                Metric::Network => Some(reading.metrics.network),
                Metric::Disk => Some(reading.metrics.disk),
                _ => None,
            };
            if let Some(io) = io {
                head = head.child(quiet(format!(
                    "↓ {}    ↑ {}",
                    rate(io.input),
                    rate(io.output)
                )))
            } else if metric == Metric::Cpu {
                if let Some(t) = reading.metrics.degrees {
                    head = head.child(quiet(format!("{t:.1} °C")))
                }
                if let Some(p) = reading.metrics.power {
                    head = head.child(quiet(format!("{p:.1} W")))
                }
            }
            if interactive && let Some(n) = reading.battery {
                head = head.child(quiet(format!("电池 {n}%")))
            }
        }
        head = head.child(space()).child(quiet(if let Some(at) = cursor {
            timestamp(at, "%m/%d %H:%M:%S")
        } else if interactive {
            "拖动或使用左右键查看历史".into()
        } else {
            "最近 60 秒".into()
        }));
        let format = if length >= 86400 {
            "%m/%d %H:%M"
        } else {
            "%H:%M:%S"
        };
        let mut canvas_box = div()
            .relative()
            .id("main-plot")
            .w_full()
            .h(px(if self.height < 580. {
                88.
            } else if interactive {
                166.
            } else {
                134.
            }))
            .child(plot.show(color));
        let bounds = self.chart_bounds.clone();
        canvas_box = canvas_box
            .cursor_col_resize()
            .child(
                canvas(move |r, _, _| bounds.set(r), |_, _, _, _| {})
                    .absolute()
                    .inset_0(),
            )
            .on_hover(cx.listener(|s, over: &bool, _, cx| {
                if !*over && s.data.hover.take().is_some() {
                    cx.notify()
                }
            }))
            .on_mouse_move(cx.listener(move |s, e: &MouseMoveEvent, _, cx| {
                if s.menu.is_some() || s.panel.is_some() {
                    return;
                }
                let drag =
                    interactive && s.grid.pressed && e.pressed_button == Some(MouseButton::Left);
                s.sample_at(e.position.x, start, end, drag, cx)
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |s, e: &MouseDownEvent, w, cx| {
                    if !interactive {
                        s.go(Page::History, w, cx);
                        s.data.span = Span::FiveMinutes;
                    } else {
                        s.grid.pressed = true
                    }
                    s.focus.focus(w, cx);
                    s.sample_at(e.position.x, start, end, true, cx)
                }),
            );
        let labels = row()
            .w_full()
            .child(quiet(timestamp(start, format)).text_size(px(11.)))
            .child(space())
            .child(quiet(top).text_size(px(11.)))
            .child(space())
            .child(quiet(timestamp(end, format)).text_size(px(11.)));
        group()
            .p(px(14.))
            .gap(px(7.))
            .child(head)
            .child(canvas_box)
            .child(labels)
    }
    pub(super) fn performance(&self, cx: &mut Cx) -> Div {
        let metric = self.data.metric;
        let mut page = page_scroll(("resources", metric as usize))
            .pt(px(4.))
            .px(px(15.))
            .child(self.graph(metric, 60, false, cx));
        let f = &self.frame;
        let hw = self.data.devices.as_ref();
        let spark_start = Plot::spark_start(self.series(), f.time, 60);
        match metric {
            Metric::Cpu => {
                let count = f.cpu.logical.len();
                let freq = f.cpu.frequency();
                let head = group()
                    .p(px(15.))
                    .gap(px(12.))
                    .child(strong(f.cpu.brand.clone()))
                    .child(summary([
                        ("物理核心", f.cpu.physical.to_string()),
                        ("逻辑处理器", count.to_string()),
                        (
                            "平均频率",
                            if freq > 0 {
                                format!("{:.2} GHz", freq as f32 / 1000.)
                            } else {
                                "—".into()
                            },
                        ),
                        ("运行时间", elapsed(f.uptime)),
                    ]));
                page = page.child(head).child(title("逻辑处理器"));
                let cols = if self.main_width() > 810. { 4 } else { 3 };
                let heterogeneous = hw.is_some_and(|d| {
                    d.cores
                        .first()
                        .is_some_and(|a| d.cores.iter().any(|v| a.efficiency != v.efficiency))
                });
                let fastest = hw.and_then(|d| d.cores.iter().map(|c| c.efficiency).max());
                for row_idx in 0..count.div_ceil(cols) {
                    let mut strip = row().gap(px(9.)).flex_none().w_full();
                    for c in row_idx * cols..row_idx * cols + cols {
                        let Some(load) = f.cpu.logical.get(c) else {
                            strip = strip.child(space());
                            continue;
                        };
                        let end = f.time;
                        let p = Plot::timed(
                            self.series()
                                .live
                                .iter()
                                .map(|r| (r.at, r.cores.get(c).copied())),
                            spark_start,
                            end,
                            Some(100.),
                            31,
                        );
                        let core = hw.and_then(|d| d.cores.get(c));
                        let kind = if heterogeneous && let Some(core) = core {
                            if Some(core.efficiency) == fastest {
                                "性能"
                            } else {
                                "能效"
                            }
                        } else {
                            ""
                        };
                        let text = format!("CPU {c}  {kind}");
                        let line = row()
                            .px(px(9.))
                            .pt(px(6.))
                            .child(quiet(text))
                            .child(space())
                            .child(strong(ratio(Some(*load))).text_size(px(12.)));
                        let speed = f.cpu.mhz.get(c).copied().unwrap_or_default();
                        let tooltip = if let Some(core) = core {
                            format!("组 {}  ·  核心 {}  ·  {} MHz", core.group, core.core, speed)
                        } else {
                            format!("{speed} MHz")
                        };
                        strip = strip.child(
                            group()
                                .w_auto()
                                .flex_1()
                                .h(px(66.))
                                .id(("core", c))
                                .child(line)
                                .child(div().flex_1().child(p.show(tone(metric))))
                                .tooltip(show_tip(tooltip)),
                        );
                    }
                    page = page.child(strip)
                }
                if f.metrics.degrees.is_none() && f.metrics.power.is_none() {
                    page = page.child(quiet(if self.prefs.sensors {
                        "没有可用的 CPU 传感器提供程序"
                    } else {
                        "可在设置中启用本地传感器读数"
                    }))
                }
            }
            Metric::Memory => {
                let r = &f.memory;
                page = page
                    .child(
                        group()
                            .p(px(14.))
                            .gap(px(12.))
                            .child(summary([
                                ("物理内存", bytes(r.physical)),
                                ("使用中", bytes(r.used)),
                                ("可用", bytes(r.available)),
                                ("缓存", bytes(r.cache)),
                            ]))
                            .child(bar(r.percent(), tone(metric))),
                    )
                    .child(
                        group()
                            .child(entry(
                                "已提交",
                                format!("{} / {}", bytes(r.commit), bytes(r.limit)),
                            ))
                            .child(rule())
                            .child(entry("提交峰值", bytes(r.peak)))
                            .child(rule())
                            .child(entry("分页池", bytes(r.paged)))
                            .child(rule())
                            .child(entry("非分页池", bytes(r.fixed)))
                            .child(rule())
                            .child(entry(
                                "交换空间",
                                format!("{} / {}", bytes(r.swapped), bytes(r.swap)),
                            )),
                    );
                if let Some(dev) = hw
                    && !dev.memory.is_empty()
                {
                    let mut cards = group();
                    for (i, (cap, speed)) in dev.memory.iter().enumerate() {
                        if i > 0 {
                            cards = cards.child(rule())
                        }
                        cards = cards.child(entry(
                            format!("内存模块 {}", i + 1),
                            format!("{}   ·   {} MT/s", bytes(*cap), speed),
                        ))
                    }
                    page = page.child(cards)
                }
            }
            Metric::Disk => {
                page = page.child(title("卷"));
                for d in &f.drives {
                    let used = d.size.saturating_sub(d.available);
                    let p = Plot::timed(
                        self.series().live.iter().map(|r| {
                            (
                                r.at,
                                r.drives
                                    .iter()
                                    .find(|v| v.0 == d.mount)
                                    .map(|v| v.1.total() as f32),
                            )
                        }),
                        spark_start,
                        f.time,
                        None,
                        31,
                    );
                    let head = row()
                        .gap(px(8.))
                        .child(mark(Icon::Drive, 19., tone(metric)))
                        .child(strong(format!("{}  {}", d.label, d.mount.display())))
                        .child(quiet(format!("{} · {}", d.kind, d.format)))
                        .child(space())
                        .child(quiet(format!(
                            "可用 {} / {}",
                            bytes(d.available),
                            bytes(d.size)
                        )));
                    page = page.child(
                        group()
                            .p(px(14.))
                            .gap(px(10.))
                            .child(head)
                            .child(bar(percent(used, d.size), tone(metric)))
                            .child(
                                row()
                                    .gap(px(9.))
                                    .child(detail("读取", rate(d.speed.input)))
                                    .child(detail("写入", rate(d.speed.output)))
                                    .child(
                                        div()
                                            .w(relative(0.45))
                                            .h(px(35.))
                                            .child(p.show(tone(metric))),
                                    ),
                            ),
                    );
                }
                if let Some(dev) = hw {
                    page = page.child(title("物理磁盘与健康状态"));
                    for d in &dev.drives {
                        page = page.child(
                            group()
                                .p(px(14.))
                                .gap(px(10.))
                                .child(
                                    row()
                                        .gap(px(8.))
                                        .child(indicator(if d.health == "正常" {
                                            accent()
                                        } else {
                                            t::text_muted()
                                        }))
                                        .child(strong(format!(
                                            "{} {}  ·  {}",
                                            d.kind, d.number, d.name
                                        )))
                                        .child(space())
                                        .child(quiet(format!(
                                            "{}  {}",
                                            d.size.map(bytes).unwrap_or_default(),
                                            d.health
                                        ))),
                                )
                                .child(summary([
                                    ("温度", number(d.temp, "°C")),
                                    ("已用寿命", number(d.wear, "%")),
                                    ("通电时间", number(d.hours, "小时")),
                                    ("读取错误", number(d.read_errors, "次")),
                                    ("写入错误", number(d.write_errors, "次")),
                                ])),
                        )
                    }
                    for e in &dev.warnings {
                        page = page.child(quiet(e.clone()))
                    }
                }
            }
            Metric::Network => {
                page = page.child(title("网络适配器"));
                for n in &f.net {
                    let p = Plot::timed(
                        self.series().live.iter().map(|r| {
                            (
                                r.at,
                                r.interfaces
                                    .iter()
                                    .find(|v| v.0 == n.title)
                                    .map(|v| v.1.total() as f32),
                            )
                        }),
                        spark_start,
                        f.time,
                        None,
                        31,
                    );
                    page = page.child(
                        group()
                            .gap(px(9.))
                            .p(px(14.))
                            .child(
                                row()
                                    .gap(px(10.))
                                    .child(mark(Icon::Network, 19., tone(metric)))
                                    .child(strong(n.title.clone()))
                                    .child(quiet(n.addresses.join("  ")))
                                    .child(space())
                                    .child(badge(if n.capacity > 0 {
                                        format!("{} Mbps", n.capacity / 1_000_000)
                                    } else {
                                        "接口".into()
                                    })),
                            )
                            .child(div().w_full().h(px(42.)).child(p.show(tone(metric))))
                            .child(summary([
                                ("接收", rate(n.speed.input)),
                                ("发送", rate(n.speed.output)),
                                ("累计接收", bytes(n.cumulative.input)),
                                ("累计发送", bytes(n.cumulative.output)),
                                ("错误", n.errors.to_string()),
                            ])),
                    )
                }
                if f.net.is_empty() {
                    page = page.child(quiet("未检测到活动适配器"))
                }
            }
            Metric::Gpu => {
                let cards = hw.map_or(&[][..], |hw| hw.adapters.as_slice());
                let groups = adapter_groups(f, cards);
                if groups.is_empty() {
                    page = page.child(quiet("当前系统未返回显卡数据"))
                }
                for (n, (key, engines)) in groups.into_iter().enumerate() {
                    let card = cards.iter().find(|a| a.luid == key);
                    let mem = f.gpu_memory.get(&key).copied().unwrap_or_default();
                    let description = match card {
                        Some(a) if a.software => format!("{} · 软件渲染", a.name),
                        Some(a) => a.name.clone(),
                        None => format!("其他图形适配器 · {}", n + 1),
                    };
                    let report = |amount: Option<u64>, capacity: Option<u64>| match (
                        amount,
                        capacity.filter(|&c| c > 0),
                    ) {
                        (Some(v), Some(c)) => format!("{} / {}", bytes(v), bytes(c)),
                        (None, Some(c)) => format!("容量 {}", bytes(c)),
                        (Some(v), None) => bytes(v),
                        _ => "—".into(),
                    };
                    let load = engines.iter().map(|(_, v)| *v).reduce(f32::max);
                    let summary = summary([
                        ("专用显存", report(mem.dedicated, card.map(|a| a.dedicated))),
                        ("共享显存", report(mem.shared, card.map(|a| a.shared))),
                        (
                            "图形引擎",
                            if engines.is_empty() {
                                "—".into()
                            } else {
                                engines.len().to_string()
                            },
                        ),
                    ]);
                    page = page.child(
                        group()
                            .p(px(14.))
                            .gap(px(10.))
                            .child(
                                row()
                                    .gap(px(7.))
                                    .child(strong(description))
                                    .child(space())
                                    .child(strong(ratio(load))),
                            )
                            .when_some(
                                mem.dedicated
                                    .zip(card.map(|a| a.dedicated))
                                    .filter(|(_, c)| *c > 0),
                                |d, (used, cap)| d.child(bar(percent(used, cap), tone(metric))),
                            )
                            .child(summary),
                    );
                    for chunk in engines.chunks(3) {
                        let mut strip = row().w_full().flex_none().gap(px(9.));
                        for (engine, v) in chunk {
                            let p = Plot::timed(
                                self.series().live.iter().map(|r| {
                                    (r.at, r.engines.iter().find(|e| &e.0 == engine).map(|e| e.1))
                                }),
                                spark_start,
                                f.time,
                                Some(100.),
                                31,
                            );
                            strip = strip.child(
                                group()
                                    .w_auto()
                                    .flex_1()
                                    .gap(px(5.))
                                    .child(
                                        row()
                                            .px(px(11.))
                                            .pt(px(8.))
                                            .gap(px(6.))
                                            .child(quiet(engine_name(engine)))
                                            .child(space())
                                            .child(strong(ratio(Some(*v)))),
                                    )
                                    .child(
                                        div()
                                            .h(px(48.))
                                            .w_full()
                                            .px(px(4.))
                                            .pb(px(3.))
                                            .child(p.show(tone(metric))),
                                    ),
                            )
                        }
                        for _ in chunk.len()..3 {
                            strip = strip.child(space())
                        }
                        page = page.child(strip)
                    }
                }
            }
        }
        column().flex_1().child(self.summaries(cx)).child(page)
    }
}

impl Monitor {
    pub(super) fn history(&self, cx: &mut Cx) -> Div {
        let data = &self.data;
        let end = self
            .series()
            .live
            .back()
            .or_else(|| self.series().minutes.back())
            .map_or(self.frame.time, |p| p.at);
        let rows = self.series().range(end, data.span);
        let at = data.at.or(data.hover).unwrap_or(end);
        let picked = Timeline::nearest(&rows, at);
        let mut modes = caps();
        for (i, span) in Span::ALL.into_iter().enumerate() {
            modes = modes.child(
                chip(("timescale", i), span.label(), data.span == span)
                    .px(px(7.))
                    .on_click(cx.listener(move |s, _, _, cx| {
                        s.data.span = span;
                        s.data.at = None;
                        s.data.hover = None;
                        s.unfreeze(cx)
                    })),
            )
        }
        let controls = toolbar()
            .child(modes)
            .child(space())
            .child(
                Button::new("follow", "跟随最新")
                    .disabled(data.at.is_none())
                    .on_click(cx.listener(|s, _, _, cx| {
                        s.data.at = None;
                        s.data.hover = None;
                        s.unfreeze(cx)
                    })),
            )
            .child(
                action(
                    "export-history",
                    "导出此时间段的资源数据",
                    Icon::Upload,
                    false,
                )
                .on_click(cx.listener(|s, _, _, cx| s.export_history(cx))),
            )
            .child(
                action("clear-history", "清除历史记录", Icon::Trash, false)
                    .on_click(cx.listener(|s, _, w, cx| s.ask(Confirm::Clear, w, cx))),
            );
        let mut view = page_scroll("history-page")
            .px(px(15.))
            .pt(px(0.))
            .child(self.graph(data.metric, data.span.seconds(), true, cx));
        if let Some(p) = picked {
            let metric = if data.metric == Metric::Network {
                Metric::Cpu
            } else {
                data.metric
            };
            let sort = if metric == Metric::Disk {
                "进程 I/O"
            } else {
                metric.label()
            };
            let top = row()
                .flex_none()
                .gap(px(9.))
                .child(left_title(format!("{} 占用排行", sort)))
                .child(quiet(timestamp(p.at, "%m/%d  %H:%M:%S")))
                .child(space())
                .child(quiet(if data.metric == Metric::Network {
                    "按采样时的 CPU 排列，网络按适配器统计"
                } else {
                    "采样时的高占用与关注进程"
                }));
            view = view.child(top);
            let mut table = group();
            let q = self.search.trim().to_lowercase();
            let cell = |v: String| quiet(v).w(px(82.)).flex_none().text_right();
            let mut header = space_row().child(quiet("应用").flex_1());
            for label in ["PID", "CPU", "内存", "进程 I/O", "GPU"] {
                header = header.child(cell(label.into()))
            }
            table = table.child(header);
            let mut visible = 0;
            for counter in p.ranked(metric).into_iter().filter(|c| {
                q.is_empty() || c.name.to_lowercase().contains(&q) || c.pid.to_string().contains(&q)
            }) {
                table = table.child(rule()).child(
                    space_row()
                        .child(label(counter.name.clone()).flex_1())
                        .child(cell(counter.pid.to_string()))
                        .child(cell(ratio(Some(counter.cpu))))
                        .child(cell(bytes(counter.memory)))
                        .child(cell(rate(counter.io)))
                        .child(cell(ratio(counter.gpu))),
                );
                visible += 1
            }
            if visible > 0 {
                view = view.child(table)
            } else {
                view = view.child(quiet(if p.top.is_empty() {
                    "此时刻没有记录进程名称"
                } else {
                    "没有匹配的记录"
                }))
            }
        } else {
            view = view.child(group().child(entry("此时没有数据", "请选择曲线上其他位置")))
        }
        column()
            .flex_1()
            .child(self.summaries(cx))
            .child(controls)
            .child(view)
    }
    fn export_history(&mut self, cx: &mut Cx) {
        let series = self.series();
        let end = series
            .live
            .back()
            .or_else(|| series.minutes.back())
            .map_or(self.frame.time, |p| p.at);
        let rows: Vec<_> = series
            .range(end, self.data.span)
            .into_iter()
            .map(|r| {
                Arc::new(Reading {
                    top: Vec::new(),
                    cores: Vec::new(),
                    engines: Vec::new(),
                    drives: Vec::new(),
                    interfaces: Vec::new(),
                    at: r.at,
                    metrics: r.metrics,
                    battery: r.battery,
                })
            })
            .collect();
        if rows.is_empty() {
            self.toast("当前时间段没有数据", true, cx);
            return;
        }
        self.save_file(
            "活动历史.csv",
            move |target| history::export(&target, &rows),
            cx,
        )
    }
}

impl Monitor {
    fn sample_at(&mut self, x: Pixels, start: i64, end: i64, lock: bool, cx: &mut Cx) {
        let bounds = self.chart_bounds.get();
        if bounds.size.width <= px(0.) || end <= 0 {
            return;
        }
        let f = (f32::from(x - bounds.left()) / f32::from(bounds.size.width)).clamp(0., 1.);
        let time = start + ((end - start) as f32 * f).round() as i64;
        if lock {
            if self.data.at == Some(time) {
                return;
            }
            self.pause_history();
            self.data.at = Some(time);
            self.data.hover = None;
        } else {
            if self.data.at.is_some() || self.data.hover == Some(time) {
                return;
            }
            self.data.hover = Some(time);
        }
        cx.notify()
    }
    pub(super) fn history_key(&mut self, key: &str, cx: &mut Cx) {
        let end = self
            .series()
            .live
            .back()
            .or_else(|| self.series().minutes.back())
            .map_or(self.frame.time, |v| v.at);
        let rows = self.series().range(end, self.data.span);
        if rows.is_empty() {
            return;
        }
        let at = self.data.at.or(self.data.hover).unwrap_or(end);
        let index = match key {
            "home" => 0,
            "end" => rows.len() - 1,
            "left" => rows.partition_point(|p| p.at < at).saturating_sub(1),
            _ => rows.partition_point(|p| p.at <= at).min(rows.len() - 1),
        };
        let time = rows[index].at;
        self.pause_history();
        self.data.at = Some(time);
        self.data.hover = None;
        cx.notify()
    }
}
