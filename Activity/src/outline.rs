//! Stable, snapshot-local projections. Selection uses identities rather than
//! row indices so that sorting or a vanished process cannot retarget an action.
use crate::*;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Layout {
    #[default]
    Applications,
    Tree,
    Flat,
}
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Sort {
    Name,
    Pid,
    #[default]
    Cpu,
    Memory,
    Private,
    Disk,
    Gpu,
    Threads,
    Handles,
    Start,
}
impl Sort {
    pub fn title(self) -> &'static str {
        match self {
            Self::Name => "名称",
            Self::Pid => "PID",
            Self::Cpu => "CPU",
            Self::Memory => "内存",
            Self::Private => "专用内存",
            Self::Disk => "I/O",
            Self::Gpu => "GPU",
            Self::Threads => "线程",
            Self::Handles => "句柄",
            Self::Start => "启动时间",
        }
    }
    pub const ALL: [Self; 10] = [
        Self::Name,
        Self::Pid,
        Self::Cpu,
        Self::Memory,
        Self::Private,
        Self::Disk,
        Self::Gpu,
        Self::Threads,
        Self::Handles,
        Self::Start,
    ];
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Outline {
    pub layout: Layout,
    pub sort: Sort,
    pub descending: bool,
    pub hide_system: bool,
    pub watched: HashSet<String>,
    #[serde(skip)]
    pub watched_only: bool,
    #[serde(skip)]
    pub folded: HashSet<Identity>,
    #[serde(skip)]
    pub expanded: HashSet<String>,
}
impl Default for Outline {
    fn default() -> Self {
        Self {
            layout: Layout::default(),
            sort: Sort::default(),
            descending: true,
            hide_system: false,
            watched: Default::default(),
            watched_only: false,
            folded: Default::default(),
            expanded: Default::default(),
        }
    }
}
#[derive(Clone, Debug)]
pub struct Row {
    pub id: Identity,
    pub usage: Usage,
    pub members: Vec<Identity>,
    pub depth: usize,
    pub expanded: Option<bool>,
    pub watched: bool,
}
impl Row {
    fn single(t: &Task, watched: bool) -> Self {
        Self {
            id: t.id,
            usage: t.usage,
            members: vec![t.id],
            depth: 0,
            expanded: None,
            watched,
        }
    }
}
struct Families {
    parent: HashMap<Identity, Identity>,
    children: HashMap<Identity, Vec<Identity>>,
}
impl Families {
    fn from(frame: &Snapshot) -> Self {
        let mut parent = HashMap::new();
        let mut children = HashMap::<_, Vec<_>>::new();
        let tasks = frame.by_pid();
        for t in &frame.tasks {
            // Some system entries report a parent PID of zero. The same
            // numeric PID with a newer creation stamp is also not a parent.
            if t.parent == 0 || t.parent == t.id.pid {
                continue;
            }
            let Some(p) = tasks.get(&t.parent) else {
                continue;
            };
            if p.id.created > t.id.created && t.id.created > 0 {
                continue;
            }
            parent.insert(t.id, p.id);
            children.entry(p.id).or_default().push(t.id);
        }
        Self { parent, children }
    }
}
/// Capture descendants at confirmation time. Post-order, once per instance.
/// Never infer ancestry for an operation from an unreadable creation stamp.
pub fn descendants(frame: &Snapshot, roots: &[Identity]) -> Vec<Identity> {
    let families = Families::from(frame);
    let ids: HashSet<_> = frame.tasks.iter().map(|t| t.id).collect();
    let mut stack: Vec<_> = roots.iter().copied().map(|id| (id, false)).collect();
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    while let Some((id, pop)) = stack.pop() {
        if pop {
            out.push(id);
            continue;
        }
        if !id.can_address() || !ids.contains(&id) || !seen.insert(id) {
            continue;
        }
        stack.push((id, true));
        if let Some(kids) = families.children.get(&id) {
            stack.extend(kids.iter().map(|&k| (k, false)))
        }
    }
    out
}
impl Outline {
    pub fn click(&mut self, sort: Sort) {
        self.descending = if self.sort == sort {
            !self.descending
        } else {
            !matches!(sort, Sort::Name | Sort::Pid)
        };
        self.sort = sort;
    }
    pub fn toggle_fold(&mut self, t: &Task) {
        match self.layout {
            Layout::Applications => {
                let k = t.key();
                if !self.expanded.remove(&k) {
                    self.expanded.insert(k);
                }
            }
            Layout::Tree if !self.folded.remove(&t.id) => {
                self.folded.insert(t.id);
            }
            _ => {}
        }
    }
    fn order(&self, frame: &HashMap<u32, &Task>, a: &Row, b: &Row) -> std::cmp::Ordering {
        let x = &a.usage;
        let y = &b.usage;
        let cmp = match self.sort {
            Sort::Name => frame[&a.id.pid]
                .name
                .to_lowercase()
                .cmp(&frame[&b.id.pid].name.to_lowercase()),
            Sort::Pid => a.id.pid.cmp(&b.id.pid),
            Sort::Start => a.id.created.cmp(&b.id.created),
            Sort::Cpu => x.cpu.total_cmp(&y.cpu),
            Sort::Memory => x.resident.cmp(&y.resident),
            Sort::Private => x.private.cmp(&y.private),
            Sort::Disk => x.io.total().cmp(&y.io.total()),
            Sort::Gpu => x.gpu.unwrap_or(-1.).total_cmp(&y.gpu.unwrap_or(-1.)),
            Sort::Threads => x.threads.cmp(&y.threads),
            Sort::Handles => x.handles.cmp(&y.handles),
        };
        b.watched
            .cmp(&a.watched)
            .then(if self.descending { cmp.reverse() } else { cmp })
            .then(a.id.cmp(&b.id))
    }
    /// Direct navigation is bound to the original creation stamp. Keep
    /// persistent filters intact and let explicit edits resume ordinary search.
    pub fn target(&self, snap: &Snapshot, id: Identity) -> Option<Row> {
        let t = snap.task(id)?;
        Some(Row::single(
            t,
            !self.watched.is_empty() && self.watched.contains(&t.key()),
        ))
    }
    pub fn rows(&self, snap: &Snapshot, query: &str) -> Vec<Row> {
        let q = query.trim().to_lowercase();
        let exact_pid = q
            .strip_prefix("pid:")
            .and_then(|v| v.trim().parse::<u32>().ok());
        let tasks = snap.by_pid();
        let accepts = |t: &&Task| {
            (!self.hide_system || !t.system())
                && (!self.watched_only || self.watched.contains(&t.key()))
        };
        let matched = |t: &&Task| {
            if let Some(id) = exact_pid {
                return t.id.pid == id;
            }
            q.is_empty()
                || t.name.to_lowercase().contains(&q)
                || t.id.pid.to_string().contains(&q)
                || t.key().contains(&q)
        };
        let single = |t: &Task| {
            Row::single(
                t,
                !self.watched.is_empty() && self.watched.contains(&t.key()),
            )
        };
        let order = |a: &Row, b: &Row| self.order(&tasks, a, b);
        let mut out = Vec::new();
        match if exact_pid.is_some() {
            Layout::Flat
        } else {
            self.layout
        } {
            Layout::Flat => {
                out.extend(
                    snap.tasks
                        .iter()
                        .filter(accepts)
                        .filter(matched)
                        .map(single),
                );
                out.sort_by(order)
            }
            Layout::Applications => {
                let mut groups: HashMap<String, Vec<&Task>> = HashMap::new();
                for t in snap.tasks.iter().filter(accepts) {
                    groups.entry(t.key()).or_default().push(t);
                }
                let mut children = HashMap::new();
                for (key, mut group) in groups {
                    if !group.iter().any(matched) {
                        continue;
                    }
                    group.sort_by_key(|t| (t.window.is_none(), t.id.created, t.id.pid));
                    let mut row = single(group[0]);
                    if group.len() > 1 {
                        let shown = self.expanded.contains(&key)
                            || (!q.is_empty() && q.parse::<u32>().is_ok());
                        row.expanded = Some(shown);
                        for t in group.iter().skip(1) {
                            row.usage += t.usage;
                            row.members.push(t.id)
                        }
                        if shown {
                            let mut subs: Vec<Row> = group
                                .into_iter()
                                .map(|t| Row {
                                    depth: 1,
                                    ..single(t)
                                })
                                .collect();
                            subs.sort_by(order);
                            children.insert(row.id, subs);
                        }
                    }
                    out.push(row)
                }
                out.sort_by(order);
                if !children.is_empty() {
                    return out
                        .into_iter()
                        .flat_map(|row| {
                            let subs = children.remove(&row.id).unwrap_or_default();
                            std::iter::once(row).chain(subs)
                        })
                        .collect();
                }
            }
            Layout::Tree => {
                let families = Families::from(snap);
                let allowed: HashSet<_> = snap.tasks.iter().filter(accepts).map(|t| t.id).collect();
                let mut show = HashSet::new();
                let mut todo: Vec<_> = snap
                    .tasks
                    .iter()
                    .filter(accepts)
                    .filter(matched)
                    .map(|t| t.id)
                    .collect();
                while let Some(id) = todo.pop() {
                    if show.insert(id) {
                        todo.extend(
                            families
                                .children
                                .get(&id)
                                .into_iter()
                                .flatten()
                                .filter(|k| allowed.contains(k))
                                .copied(),
                        )
                    }
                }
                let mut roots = Vec::new();
                let mut kids: HashMap<_, Vec<_>> = HashMap::new();
                for id in &show {
                    let row = single(tasks[&id.pid]);
                    if let Some(p) = families.parent.get(id).filter(|p| show.contains(p)) {
                        kids.entry(*p).or_default().push(row)
                    } else {
                        roots.push(row)
                    }
                }
                roots.sort_by(order);
                let mut stack: Vec<_> = roots.into_iter().rev().map(|row| (row, true)).collect();
                let mut seen = HashSet::new();
                let mut remaining = show.into_iter().collect::<Vec<_>>();
                remaining.sort_unstable();
                let mut unvisited = remaining.into_iter();
                loop {
                    let (mut row, visible) = if let Some(r) = stack.pop() {
                        r
                    } else if let Some(id) = unvisited.find(|id| !seen.contains(id)) {
                        (single(tasks[&id.pid]), true)
                    } else {
                        break;
                    };
                    if !seen.insert(row.id) {
                        continue;
                    }
                    if let Some(mut batch) = kids.remove(&row.id) {
                        batch.sort_by(order);
                        let open = !self.folded.contains(&row.id) || !q.is_empty();
                        row.expanded = Some(open);
                        stack.extend(batch.into_iter().rev().map(|r| {
                            (
                                Row {
                                    depth: row.depth + 1,
                                    ..r
                                },
                                open && visible,
                            )
                        }))
                    }
                    if visible {
                        out.push(row)
                    }
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn task(pid: u32, parent: u32, name: &str) -> Task {
        Task {
            id: Identity {
                pid,
                created: pid as u64,
            },
            name: name.into(),
            parent,
            session: Some(1),
            usage: Usage {
                resident: pid as u64,
                ..Default::default()
            },
            ..Default::default()
        }
    }
    #[test]
    fn exact_pid_excludes_other_members_and_ancestors() {
        let frame = Snapshot {
            tasks: vec![
                task(10, 0, "x.exe"),
                task(11, 10, "x.exe"),
                task(110, 11, "y.exe"),
                task(15, 0, "11.exe"),
            ],
            ..Default::default()
        };
        for layout in [Layout::Applications, Layout::Tree, Layout::Flat] {
            let o = Outline {
                layout,
                ..Default::default()
            };
            let rows = o.rows(&frame, " PID:11 ");
            assert_eq!(rows.len(), 1);
            assert_eq!(rows[0].members, vec![frame.tasks[1].id]);
            assert!(o.rows(&frame, "pid:1").is_empty());
            assert!(o.rows(&frame, "11").len() > 1);
            let restricted = Outline {
                watched_only: true,
                hide_system: true,
                ..o
            };
            assert!(restricted.rows(&frame, "").is_empty());
            let id = frame.tasks[1].id;
            assert_eq!(restricted.target(&frame, id).unwrap().id, id);
            assert!(
                restricted
                    .target(
                        &frame,
                        Identity {
                            created: id.created + 1,
                            ..id
                        }
                    )
                    .is_none()
            );
            assert!(restricted.rows(&frame, "pid:11").is_empty());
        }
    }
    #[test]
    fn identity_and_group_sort_are_stable() {
        let mut snap = Snapshot {
            tasks: vec![
                task(11, 10, "x.exe"),
                task(10, 0, "X.EXE"),
                task(12, 11, "app"),
            ],
            ..Default::default()
        };
        let mut view = Outline::default();
        view.click(Sort::Memory);
        let r = view.rows(&snap, "");
        assert_eq!(r.len(), 2);
        assert_eq!(r[0].usage.resident, 21);
        snap.tasks.reverse();
        assert_eq!(view.rows(&snap, "")[0].id.pid, 10);
        view.toggle_fold(&snap.tasks[1]);
        assert_eq!(view.rows(&snap, "x").len(), 3);
        view.layout = Layout::Tree;
        let root = snap.tasks[1].id;
        assert_eq!(view.rows(&snap, "")[2].depth, 2);
        view.toggle_fold(&snap.tasks[1]);
        assert_eq!(view.rows(&snap, "").len(), 1);
        assert_eq!(view.rows(&snap, "11").len(), 2);
        assert_eq!(
            descendants(&snap, &[root, snap.tasks[2].id])
                .iter()
                .map(|t| t.pid)
                .collect::<Vec<_>>(),
            [12, 11, 10]
        );
        snap.tasks[1].id.created = 99;
        assert_eq!(descendants(&snap, &[root]).len(), 0);
        assert_eq!(descendants(&snap, &[snap.tasks[1].id]).len(), 1);
    }
    #[test]
    fn malformed_parent_graph_does_not_loop_or_hide_orphans() {
        let mut frame = Snapshot {
            tasks: vec![task(10, 11, "aa"), task(11, 10, "bb")],
            ..Default::default()
        };
        frame.tasks[0].id.created = 11;
        let mut view = Outline {
            layout: Layout::Tree,
            ..Default::default()
        };
        assert_eq!(view.rows(&frame, "aa").len(), 2);
        assert_eq!(descendants(&frame, &[frame.tasks[0].id]).len(), 2);
        view.watched.insert(frame.tasks[1].key());
        view.watched_only = true;
        assert_eq!(view.rows(&frame, "")[0].id.pid, 11);
    }
    #[test]
    fn deep_tree_is_iterative() {
        let snap = Snapshot {
            tasks: (20..10020).map(|i| task(i, i - 1, "Example")).collect(),
            ..Default::default()
        };
        let view = Outline {
            layout: Layout::Tree,
            ..Default::default()
        };
        assert_eq!(view.rows(&snap, "").last().unwrap().depth, 9999);
    }
}
