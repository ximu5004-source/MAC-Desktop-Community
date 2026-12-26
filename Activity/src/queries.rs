//! Read-only projections for local clients. Keep raw file locations, command
//! lines, addresses and window captions out of every response.
use super::*;
use anyhow::{Result, ensure};
use desktop_activity::types::{Metrics, Usage};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::BTreeMap;

const FIELDS: [&str; 8] = [
    "cpu", "memory", "gpu", "disk", "network", "degrees", "watts", "battery",
];
const SORTS: [&str; 4] = ["cpu", "memory", "gpu", "io"];
const CATALOG: [(&str, &str, &[&str]); 12] = [
    (
        "get_overview",
        "Latest activity, battery, memory, aggregate throughput and retained time range.",
        &[],
    ),
    (
        "list_processes",
        "Running applications ordered by a usage counter, optionally combined by executable.",
        &["filter", "sort", "limit", "group"],
    ),
    (
        "get_process",
        "One process and its immediate relatives, resource counters and priority. Paths and titles excluded.",
        &["pid"],
    ),
    (
        "list_history_metrics",
        "Available metrics and recorded time range. Times are Unix seconds.",
        &["from", "to"],
    ),
    (
        "get_history_series",
        "Time buckets with observed average, peak and sample count. Empty periods are omitted.",
        &["from", "to", "metrics", "points"],
    ),
    (
        "find_history_events",
        "Highest observed readings, optionally above a threshold.",
        &["from", "to", "metric", "threshold", "limit"],
    ),
    (
        "get_history_processes",
        "Observed average and peak use for applications retained in performance history.",
        &["from", "to", "filter", "sort", "limit"],
    ),
    (
        "get_history_moment",
        "Closest retained sample within one minute of a Unix timestamp.",
        &["at"],
    ),
    (
        "list_services",
        "Service names, states, startup modes and process identifiers.",
        &["filter", "active", "limit"],
    ),
    (
        "list_startup_items",
        "Login item names, scope, source and enabled state. Command lines excluded.",
        &["filter", "active", "limit"],
    ),
    (
        "resource_summary",
        "Local CPU, memory, GPU utilization and I/O rates.",
        &[],
    ),
    (
        "busy_apps",
        "Top eight CPU users and their memory usage.",
        &[],
    ),
];
fn schema(name: &str) -> Value {
    match name {
        "filter" => json!({"type":"string","maxLength":96}),
        "sort" => json!({"type":"string","enum":SORTS}),
        "metric" => json!({"type":"string","enum":FIELDS}),
        "metrics" => {
            json!({"type":"array","items":{"type":"string","enum":FIELDS},"minItems":1,"maxItems":8,"uniqueItems":true})
        }
        "limit" | "points" => json!({"type":"integer","minimum":1,"maximum":200}),
        "active" | "group" => json!({"type":"boolean"}),
        "threshold" => json!({"type":"number","minimum":0}),
        "pid" => json!({"type":"integer","minimum":1,"maximum":u32::MAX}),
        _ => {
            json!({"type":"integer","minimum":0,"maximum":253402300799i64,"description":"Unix timestamp (seconds)"})
        }
    }
}
pub(super) fn tools() -> Value {
    let items=CATALOG.iter().map(|(name,desc,fields)|{
        let mut props=json!({});
        for &field in *fields{props[field]=schema(field);}
        let required=fields.iter().copied().filter(|s|matches!(*s,"pid"|"at")).collect::<Vec<_>>();
        json!({"name":name,"description":desc,"inputSchema":{"type":"object","properties":props,"required":required,"additionalProperties":false},
            "annotations":{"readOnlyHint":true,"destructiveHint":false,"openWorldHint":false}})
    }).collect::<Vec<_>>();
    json!({"tools":items})
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Query {
    pub(super) tool: String,
    pub(super) arguments: Value,
}
impl Query {
    pub(super) fn validate(&self) -> bool {
        let Some((_, _, fields)) = CATALOG.iter().find(|(k, _, _)| *k == self.tool) else {
            return false;
        };
        let Some(args) = self.arguments.as_object() else {
            return false;
        };
        for &field in *fields {
            if matches!(field, "pid" | "at") && !args.contains_key(field) {
                return false;
            }
        }
        for (k, v) in args {
            if !fields.contains(&k.as_str()) {
                return false;
            }
            let valid = match k.as_str() {
                "filter" => v.as_str().is_some_and(|s| s.chars().count() <= 96),
                "sort" => v.as_str().is_some_and(|s| SORTS.contains(&s)),
                "metric" => v.as_str().is_some_and(|s| FIELDS.contains(&s)),
                "metrics" => v.as_array().is_some_and(|a| {
                    !a.is_empty()
                        && a.len() <= 8
                        && a.iter().enumerate().all(|(i, m)| {
                            m.as_str().is_some_and(|s| FIELDS.contains(&s)) && !a[..i].contains(m)
                        })
                }),
                "limit" | "points" => v.as_u64().is_some_and(|n| (1..=200).contains(&n)),
                "active" | "group" => v.is_boolean(),
                "threshold" => v.as_f64().is_some_and(|n| n.is_finite() && n >= 0.),
                "pid" => v.as_u64().is_some_and(|n| n > 0 && n <= u32::MAX as u64),
                _ => v
                    .as_i64()
                    .is_some_and(|n| (0..=253402300799i64).contains(&n)),
            };
            if !valid {
                return false;
            }
        }
        self.arguments["from"].as_i64().unwrap_or_default()
            <= self.arguments["to"].as_i64().unwrap_or(i64::MAX)
    }
    fn history(&self) -> bool {
        self.tool.contains("history") || self.tool == "get_overview"
    }
}
pub(super) struct Data {
    pub frame: Arc<Snapshot>,
    pub history: Timeline,
    pub elevated: bool,
    pub names: bool,
}
fn activity_value(u: &Usage, sort: &str) -> f64 {
    match sort {
        "memory" => u.resident as f64,
        "io" => u.io.total() as f64,
        "gpu" => u.gpu.map_or(-1., |pct| pct as f64),
        _ => u.cpu as f64,
    }
}
fn sampled(p: &Reading, k: &str) -> Option<f64> {
    let m = &p.metrics;
    match k {
        "cpu" => Some(m.cpu as f64),
        "memory" => Some(m.memory as f64),
        "disk" => Some(m.disk.total() as f64),
        "network" => Some(m.network.total() as f64),
        "gpu" => m.gpu.map(f64::from),
        "degrees" => m.degrees.map(f64::from),
        "watts" => m.power.map(f64::from),
        "battery" => p.battery.map(f64::from),
        _ => None,
    }
    .filter(|n| n.is_finite())
}
fn unit(k: &str) -> &'static str {
    match k {
        "degrees" => "C",
        "watts" => "W",
        "disk" | "network" => "B/s",
        _ => "%",
    }
}
#[derive(Default)]
struct Aggregate {
    n: usize,
    sum: f64,
    max: f64,
}
impl Aggregate {
    fn add(&mut self, x: f64) {
        self.max = if self.n > 0 { self.max.max(x) } else { x };
        self.sum += x;
        self.n += 1
    }
    fn stats(&self) -> Value {
        if self.n == 0 {
            return Value::Null;
        }
        json!({"mean":self.sum/self.n as f64,"peak":self.max,"samples":self.n})
    }
}
fn metrics(at: i64, m: &Metrics) -> Value {
    json!({"time":at,"cpuPct":m.cpu,"memoryPct":m.memory,"gpuPct":m.gpu,"diskBytesPerSec":m.disk,"networkBytesPerSec":m.network,"cpuDegrees":m.degrees,"watts":m.power})
}

impl Data {
    fn from_monitor(s: &Monitor, req: &Query) -> Self {
        Self {
            frame: s.data.latest.clone(),
            history: if req.history() {
                s.data.timeline.clone()
            } else {
                Timeline::default()
            },
            elevated: s.admin,
            names: s.prefs.processes_in_history,
        }
    }
    fn run(&self, q: &Query) -> Result<Value> {
        ensure!(q.validate(), "Unsupported activity query");
        let f = &self.frame;
        let a = &q.arguments;
        let method = q.tool.as_str();
        let filter = a["filter"].as_str().unwrap_or("").to_lowercase();
        let has = |name: &str| filter.is_empty() || name.to_lowercase().contains(&filter);
        let max = a["limit"].as_u64().unwrap_or(40) as usize;
        let sort = a["sort"].as_str().unwrap_or("cpu");
        let active = a["active"].as_bool();
        if method == "list_services" {
            let list = services::list()
                .map_err(|_| anyhow::anyhow!("Cannot query the service manager"))?;
            let rows=list.iter().filter(|s|active.is_none_or(|v|v==s.running())&&(has(&s.key)||has(&s.name)))
                .map(|s|json!({"name":s.key,"label":s.name,"state":s.label(),"running":s.running(),"startup":s.startup.label(),"pid":s.pid})).collect::<Vec<_>>();
            return Ok(
                json!({"total":rows.len(),"services":rows.iter().take(max).collect::<Vec<_>>()}),
            );
        }
        if method == "list_startup_items" {
            let list = startup::load();
            let rows=list.items.iter().filter(|item|active.is_none_or(|v|Some(v)==item.enabled)&&has(&item.title)).map(|item|{
                // Do not return paths or raw command labels from startup providers.
                let label=if item.title.contains(['\\','/',':','"']){"(local item)"}else{&item.title};
                json!({"name":label,"scope":item.scope(),"source":item.kind(),"enabled":item.enabled,"manageable":item.can_edit(self.elevated)})
            }).collect::<Vec<_>>();
            return Ok(
                json!({"total":rows.len(),"items":rows.iter().take(max).collect::<Vec<_>>(),"warnings":list.warnings.len()}),
            );
        }
        ensure!(f.time != 0, "Waiting for the first local sample");
        match method {
            "resource_summary" => {
                return Ok(
                    json!({"time":f.time,"metrics":f.metrics,"memoryBytes":f.memory.physical,"running":f.tasks.len()}),
                );
            }
            "get_overview" => {
                let mut info = metrics(f.time, &f.metrics);
                info["batteryPct"] = json!(f.battery);
                info["memoryBytes"] = json!(f.memory.physical);
                info["availableBytes"] = json!(f.memory.available);
                info["processes"] = json!(f.tasks.len());
                info["threads"] = json!(f.total_threads);
                info["handles"] = json!(f.total_handles);
                info["uptimeSec"] = json!(f.uptime);
                info["growingProcesses"] =
                    json!(f.tasks.iter().filter(|p| p.trend.is_some()).count());
                info["drives"]=Value::Array(f.drives.iter().enumerate().map(|(i,v)|json!({"index":i,"total":v.size,"available":v.available,"bytesPerSec":v.speed})).collect());
                info["adapters"] = Value::Array(
                    f.net
                        .iter()
                        .enumerate()
                        .map(|(i, n)| json!({"index":i,"bytesPerSec":n.speed}))
                        .collect(),
                );
                let history = self.history.range(f.time, Span::ThirtyDays);
                info["history"] = json!({"from":history.first().map(|p|p.at),"to":history.last().map(|p|p.at),"samples":history.len()});
                return Ok(info);
            }
            "busy_apps" => {
                let mut rows = f.tasks.iter().filter(|t| !t.system()).collect::<Vec<_>>();
                rows.sort_by(|a, b| b.usage.cpu.total_cmp(&a.usage.cpu));
                return Ok(Value::Array(rows.iter().take(8).map(|p|json!({"app":p.app_name(),"cpuPct":p.usage.cpu,"residentBytes":p.usage.resident})).collect()));
            }
            "list_processes" => {
                let group = a["group"].as_bool() == Some(true);
                let mut table = BTreeMap::<String, (&str, Vec<u32>, Usage)>::new();
                for t in f.tasks.iter().filter(|t| has(&t.name) && t.id.pid > 0) {
                    let key = if group { t.key() } else { t.id.pid.to_string() };
                    let row = table
                        .entry(key)
                        .or_insert_with(|| (t.name.as_str(), Vec::new(), Usage::default()));
                    row.1.push(t.id.pid);
                    row.2 += t.usage;
                }
                let mut table = table.into_values().collect::<Vec<_>>();
                table.sort_by(|l, r| {
                    activity_value(&r.2, sort)
                        .total_cmp(&activity_value(&l.2, sort))
                        .then_with(|| l.0.cmp(r.0))
                });
                let rows = table
                    .iter()
                    .take(max)
                    .map(|(app, pids, u)| json!({"name":app,"pids":pids,"usage":u}))
                    .collect::<Vec<_>>();
                return Ok(json!({"time":f.time,"total":table.len(),"processes":rows}));
            }
            "get_process" => {
                let pid = a["pid"].as_u64().unwrap() as u32;
                let p = f
                    .pid(pid)
                    .ok_or_else(|| anyhow::anyhow!("Process not in latest sample"))?;
                let parent = f
                    .pid(p.parent)
                    .filter(|t| t.id.pid != pid && t.id.created <= p.id.created)
                    .map(|t| t.id.pid);
                let children = f
                    .tasks
                    .iter()
                    .filter(|t| t.parent == pid && t.id.pid != pid && t.id.created >= p.id.created)
                    .map(|t| t.id.pid)
                    .collect::<Vec<_>>();
                let vram = f.video_clients.get(&pid);
                return Ok(
                    json!({"time":f.time,"name":p.name,"pid":pid,"parent":parent,"children":children,"started":p.id.time(),"usage":p.usage,
                    "memoryTrend":p.trend.is_some(),"efficiency":p.eco,"priority":p.class,"visibleWindow":p.window.is_some(),
                    "dedicatedVideoBytes":vram.and_then(|v|v.dedicated),"sharedVideoBytes":vram.and_then(|v|v.shared)}),
                );
            }
            _ => (),
        }
        let to = a["to"].as_i64().unwrap_or(f.time).min(f.time);
        let from = a["from"].as_i64().unwrap_or(to.saturating_sub(600));
        let rows: Vec<_> = self
            .history
            .range(f.time, Span::ThirtyDays)
            .into_iter()
            .filter(|r| method == "get_history_moment" || (r.at >= from && r.at <= to))
            .collect();
        if method == "list_history_metrics" {
            let available = FIELDS
                .into_iter()
                .filter(|field| rows.iter().any(|r| sampled(r, field).is_some()))
                .map(|k| json!({"metric":k,"unit":unit(k)}))
                .collect::<Vec<_>>();
            return Ok(
                json!({"from":rows.first().map(|r|r.at),"to":rows.last().map(|r|r.at),"samples":rows.len(),"metrics":available}),
            );
        }
        if method == "get_history_moment" {
            let when = a["at"].as_i64().unwrap();
            let r = Timeline::nearest(&rows, when)
                .ok_or_else(|| anyhow::anyhow!("No sample within a minute of this timestamp"))?;
            let mut info = metrics(r.at, &r.metrics);
            info["batteryPct"] = json!(r.battery);
            if self.names {
                info["processes"] = json!(r.ranked(Metric::Cpu))
            }
            return Ok(info);
        }
        if method == "get_history_series" {
            let fields = a["metrics"]
                .as_array()
                .map(|vs| vs.iter().filter_map(Value::as_str).collect::<Vec<_>>())
                .unwrap_or_else(|| FIELDS.to_vec());
            let points = a["points"].as_i64().unwrap_or(80);
            let width = to
                .saturating_sub(from)
                .saturating_add(points)
                .div_euclid(points)
                .max(1);
            let mut bins = BTreeMap::<i64, BTreeMap<&str, Aggregate>>::new();
            for r in rows {
                let k = from + ((r.at - from) / width) * width;
                for name in &fields {
                    if let Some(x) = sampled(r, name) {
                        bins.entry(k).or_default().entry(name).or_default().add(x)
                    }
                }
            }
            let series = bins
                .into_iter()
                .map(|(start, stats)| {
                    let values = stats
                        .into_iter()
                        .map(|(n, v)| (n, v.stats()))
                        .collect::<BTreeMap<_, _>>();
                    json!({"time":start,"values":values})
                })
                .collect::<Vec<_>>();
            return Ok(json!({"stepSeconds":width,"buckets":series}));
        }
        if method == "find_history_events" {
            let name = a["metric"].as_str().unwrap_or("cpu");
            let threshold = a["threshold"].as_f64().unwrap_or(f64::NEG_INFINITY);
            let mut peaks = rows
                .into_iter()
                .filter_map(|r| Some((sampled(r, name)?, r)))
                .filter(|(x, _)| *x >= threshold)
                .collect::<Vec<_>>();
            peaks.sort_by(|l, r| r.0.total_cmp(&l.0).then(r.1.at.cmp(&l.1.at)));
            let events = peaks
                .into_iter()
                .take(max)
                .map(|(value, r)| {
                    let mut line = json!({"time":r.at,"value":value});
                    if self.names {
                        let m = match name {
                            "memory" => Some(Metric::Memory),
                            "gpu" => Some(Metric::Gpu),
                            "disk" => Some(Metric::Disk),
                            "cpu" => Some(Metric::Cpu),
                            _ => None,
                        };
                        if let Some(m) = m {
                            line["busy"] =
                                json!(r.ranked(m).into_iter().take(4).collect::<Vec<_>>())
                        }
                    }
                    line
                })
                .collect::<Vec<_>>();
            return Ok(json!({"metric":name,"unit":unit(name),"events":events}));
        }
        ensure!(
            method == "get_history_processes" && self.names,
            "Process names in history are disabled"
        );
        let mut apps = BTreeMap::<&str, [Aggregate; 4]>::new();
        for r in rows {
            for t in &r.top {
                if !has(&t.name) {
                    continue;
                }
                let entry = apps.entry(&t.name).or_default();
                entry[0].add(t.cpu as f64);
                entry[1].add(t.memory as f64);
                if let Some(n) = t.gpu {
                    entry[2].add(n as f64)
                }
                entry[3].add(t.io as f64)
            }
        }
        let by = SORTS.iter().position(|&n| n == sort).unwrap_or_default();
        let mut apps = apps.into_iter().collect::<Vec<_>>();
        apps.sort_by(|x, y| y.1[by].max.total_cmp(&x.1[by].max));
        Ok(
            json!({"retainedSamplesOnly":true,"processes":apps.into_iter().take(max).map(|(n,stats)|json!({"name":n,"cpuPct":stats[0].stats(),"residentBytes":stats[1].stats(),"gpuPct":stats[2].stats(),"ioBytesPerSec":stats[3].stats()})).collect::<Vec<_>>()}),
        )
    }
}

// Query work runs outside the GPUI event loop. Recheck approval after
// processing since a service enumeration may outlast the settings sheet.
#[derive(Default)]
pub(super) struct Access {
    pub(super) in_flight: u8,
    pub(super) last: Option<(i64, String)>,
    pub(super) epoch: u64,
}
fn denied() -> Vec<u8> {
    br#"{"error":"Local queries are disabled or unavailable"}"#.to_vec()
}
pub(super) fn serve(req: Query, call: instance::Call, h: WindowHandle<Monitor>, cx: &mut AsyncApp) {
    if !req.validate() {
        call.answer(denied());
        return;
    }
    let Ok(Some((view, epoch))) = h.update(cx, |s, _, _| {
        if !s.prefs.stdio || s.access.in_flight >= 3 {
            return None;
        }
        s.access.in_flight += 1;
        Some((Data::from_monitor(s, &req), s.access.epoch))
    }) else {
        call.answer(denied());
        return;
    };
    let name = req.tool.clone();
    cx.spawn(async move |cx| {
        let response = cx
            .background_spawn(async move {
                #[cfg(all(test, feature = "visual-tests"))]
                crate::live::gate_query();
                let outcome = match view.run(&req) {
                    Ok(value) => json!({"value":value}),
                    Err(e) => json!({"error":e.to_string()}),
                };
                serde_json::to_vec(&outcome)
                    .ok()
                    .filter(|b| b.len() <= 2 * 1024 * 1024)
                    .unwrap_or_else(denied)
            })
            .await;
        let allowed = h
            .update(cx, |s, _, cx| {
                s.access.in_flight = s.access.in_flight.saturating_sub(1);
                if s.access.epoch != epoch || !s.prefs.stdio || call.expired() {
                    return false;
                }
                s.access.last = Some((chrono::Local::now().timestamp(), name));
                if s.page == Page::Settings {
                    cx.notify();
                }
                true
            })
            .unwrap_or(false);
        call.answer(if allowed { response } else { denied() });
    })
    .detach()
}
pub(super) fn request(query: Query) -> Value {
    let Ok(bytes) = serde_json::to_vec(&query) else {
        return json!({"error":"Could not encode query"});
    };
    instance::request(ID, &bytes, false)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_else(|| json!({"error":"Open Activity and enable local read-only access first"}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn q(method: &str, args: Value) -> Query {
        Query {
            tool: method.into(),
            arguments: args,
        }
    }
    fn fixture() -> Data {
        let mut f = Snapshot {
            time: 1_750_000_000,
            ..Default::default()
        };
        let mut history = Timeline::default();
        for t in 0..3u32 {
            let mut proc = Process {
                id: Identity {
                    pid: t + 18,
                    created: 99,
                },
                name: if t < 2 {
                    "笔记.exe".into()
                } else {
                    "Helper.exe".into()
                },
                parent: if t < 2 { 100 } else { 18 },
                ..Default::default()
            };
            proc.path = Some(PathBuf::from(r"C:\Confidential\Private\Apps").join(&proc.name));
            proc.usage.cpu = t as f32 + 1.;
            proc.usage.resident = 100 * (t + 1) as u64;
            f.tasks.push(proc)
        }
        for t in 0..601i64 {
            f.time += 1;
            f.metrics.cpu = (t % 100) as f32;
            f.metrics.gpu = if t % 3 == 0 { Some(2.) } else { None };
            history.update(Arc::new(Reading::sample(&f, true, &HashSet::new())));
        }
        Data {
            frame: Arc::new(f),
            history,
            elevated: false,
            names: true,
        }
    }

    #[::core::prelude::v1::test]
    fn all_advertised_tools_are_strictly_bounded() {
        let public = tools();
        for tool in public["tools"].as_array().unwrap() {
            let name = tool["name"].as_str().unwrap();
            let args = match name {
                "get_process" => json!({"pid":5}),
                "get_history_moment" => json!({"at":123}),
                _ => json!({}),
            };
            assert!(q(name, args).validate());
            assert!(!q(name, json!({"write":"none"})).validate());
            assert_eq!(tool["annotations"]["readOnlyHint"], true)
        }
        for args in [
            json!({"metrics":[]}),
            json!({"points":0}),
            json!({"points":201}),
            json!({"from":6,"to":5}),
            json!({"metrics":["cpu","cpu"]}),
            json!({"metrics":["addresses"]}),
            json!({"from":-1}),
            json!(null),
        ] {
            assert!(!q("get_history_series", args).validate())
        }
        assert!(!q("get_process", json!({})).validate());
        assert!(!q("get_process", json!({"pid":0})).validate());
        assert!(!q("end", json!({"pid":100})).validate())
    }
    #[::core::prelude::v1::test]
    fn projections_group_without_disclosing_paths() {
        let data = fixture();
        let grouped = data
            .run(&q("list_processes", json!({"group":true,"filter":"笔记"})))
            .unwrap();
        assert_eq!(grouped["total"], 1);
        assert_eq!(grouped["processes"][0]["usage"]["resident"], 300);
        let detail = data.run(&q("get_process", json!({"pid":18}))).unwrap();
        assert_eq!(detail["children"], json!([20]));
        assert!(!grouped.to_string().contains("Confidential"));
        assert!(!detail.to_string().contains("Confidential"));
        assert!(data.run(&q("get_process", json!({"pid":17}))).is_err())
    }
    #[::core::prelude::v1::test]
    fn recorded_points_are_aggregated_without_filling_pause_gaps() {
        let mut data = fixture();
        let hist = data
            .run(&q(
                "get_history_series",
                json!({"metrics":["cpu","gpu","degrees"],"points":20}),
            ))
            .unwrap();
        let bins = hist["buckets"].as_array().unwrap();
        assert_eq!(bins.len(), 20);
        let total = |m: &str| {
            bins.iter()
                .map(|b| b["values"][m]["samples"].as_u64().unwrap_or(0))
                .sum::<u64>()
        };
        assert_eq!(total("cpu"), 601);
        assert_eq!(total("gpu"), 201);
        assert_eq!(total("degrees"), 0);
        let spikes = data
            .run(&q(
                "find_history_events",
                json!({"metric":"cpu","threshold":99}),
            ))
            .unwrap();
        assert_eq!(spikes["events"].as_array().unwrap().len(), 6);
        let q_at = q("get_history_moment", json!({"at":data.frame.time}));
        assert_eq!(
            data.run(&q_at).unwrap()["processes"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        data.names = false;
        assert!(data.run(&q_at).unwrap().get("processes").is_none());
        assert!(data.run(&q("get_history_processes", json!({}))).is_err());
        assert!(
            data.run(&q("find_history_events", json!({}))).unwrap()["events"][0]
                .get("busy")
                .is_none()
        )
    }
}
