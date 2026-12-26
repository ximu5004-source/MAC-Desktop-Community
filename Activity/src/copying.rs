//! Selectable, local clipboard output. Paths are opt-in, the default table
//! mirrors display formatting and contains no document or window names.
use super::*;
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Field {
    Name,
    Image,
    Pid,
    Path,
    Table,
}
fn safe_cell(value: &str) -> String {
    let mut output = value.replace(['\r', '\n', '\t'], " ");
    if output.trim_start().starts_with(['+', '-', '=', '@']) {
        output.insert(0, '\'')
    }
    output
}
fn lines(frame: &Snapshot, ids: &[Identity], field: Field, columns: &[Sort]) -> (String, usize) {
    let tasks = frame.by_pid();
    let mut rows = Vec::new();
    let mut seen = HashSet::new();
    let mut cols = vec![Sort::Pid];
    for &column in columns {
        if column != Sort::Name && !cols.contains(&column) {
            cols.push(column);
        }
    }
    for id in ids {
        let Some(t) = tasks.get(&id.pid).filter(|p| p.id == *id) else {
            continue;
        };
        if !seen.insert(id) {
            continue;
        }
        rows.push(match field {
            Field::Pid => id.pid.to_string(),
            Field::Image => safe_cell(&t.name),
            Field::Name => safe_cell(t.app_name()),
            Field::Path => {
                if let Some(path) = &t.path {
                    safe_cell(&path.to_string_lossy())
                } else {
                    continue;
                }
            }
            Field::Table => {
                let mut line = safe_cell(&t.name);
                for &column in &cols {
                    line.push('\t');
                    line.push_str(&processes::display_cell(*id, &t.usage, 1, column));
                }
                line
            }
        });
    }
    let written = rows.len();
    if field == Field::Table && written != 0 {
        let mut head = String::from("进程");
        for c in cols {
            head.push('\t');
            head.push_str(c.title());
        }
        rows.insert(0, head)
    }
    (rows.join("\r\n"), written)
}
impl Monitor {
    pub(super) fn copy_processes(
        &mut self,
        ids: &[Identity],
        field: Field,
        w: &mut Window,
        cx: &mut Cx,
    ) {
        let (text, n) = lines(&self.frame, ids, field, &self.prefs.columns);
        if matches!(self.panel, Some(Panel::Copy(_))) {
            self.escape(w, cx)
        }
        if n == 0 {
            self.toast("没有可复制的内容", true, cx);
            return;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        let status = if n < ids.len() {
            format!("已复制 {n} 项，跳过 {} 项没有可读数据的进程", ids.len() - n)
        } else {
            format!("已复制 {n} 个进程")
        };
        self.toast(status, false, cx)
    }
    pub(super) fn copy_card(&self, ids: &[Identity], cx: &mut Cx) -> Div {
        let mut options = group();
        for (i, (text, icon, field)) in [
            ("名称", Icon::ViewList, Field::Name),
            ("映像名称", Icon::FtApp, Field::Image),
            ("进程号", Icon::Info, Field::Pid),
            ("可执行文件路径", Icon::Folder, Field::Path),
            ("表格 · 含 PID 和已启用的列", Icon::Columns, Field::Table),
        ]
        .into_iter()
        .enumerate()
        {
            let selected = ids.to_owned();
            if i > 0 {
                options = options.child(rule())
            }
            options = options.child(
                cell(("copy-field", i), text, Some(icon), false)
                    .h(px(39.))
                    .on_click(
                        cx.listener(move |s, _, w, cx| s.copy_processes(&selected, field, w, cx)),
                    ),
            )
        }
        column()
            .gap(px(12.))
            .child(left_title(format!("已选择 {} 个进程", ids.len())))
            .child(options)
            .child(quiet("每个进程占一行。表格可以直接粘贴到电子表格中。"))
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[::core::prelude::v1::test]
    fn table_is_snapshot_scoped_and_does_not_share_paths() {
        let a = Identity {
            pid: 88,
            created: 1,
        };
        let b = Identity {
            pid: 40,
            created: 6,
        };
        let old = Identity {
            pid: 88,
            created: 2,
        };
        let snap = Snapshot {
            tasks: vec![
                Process {
                    id: a,
                    name: "=test\tvalue.exe".into(),
                    path: Some("D:/Private/one.exe".into()),
                    ..Default::default()
                },
                Process {
                    id: b,
                    name: "中文.EXE".into(),
                    ..Default::default()
                },
            ],
            ..Default::default()
        };
        let select = [old, b, a, b];
        let (t, n) = lines(&snap, &select, Field::Table, &[Sort::Pid, Sort::Threads]);
        assert_eq!(n, 2);
        assert_eq!(
            t,
            "进程\tPID\t线程\r\n中文.EXE\t40\t0\r\n'=test value.exe\t88\t0"
        );
        assert_eq!(
            lines(&snap, &select, Field::Path, &[]),
            ("D:/Private/one.exe".into(), 1)
        );
        assert_eq!(lines(&snap, &[old], Field::Table, &[]), ("".into(), 0));
    }
}
