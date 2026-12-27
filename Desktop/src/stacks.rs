use super::*;
mod fan;
use controls::{cmd, sub};
use workspace::Action as A;
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy, PartialEq, Debug)]
pub enum View {
    #[default]
    Auto,
    Grid,
    Fan,
    List,
}
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy, PartialEq, Debug)]
pub enum Sort {
    #[default]
    Name,
    Kind,
    Modified,
    Created,
}
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy, Debug)]
#[serde(default)]
pub struct Options {
    pub view: View,
    pub sort: Sort,
    pub plain: bool,
}
impl Options {
    pub fn mode(self, count: usize) -> View {
        match self.view {
            View::Auto if (1..=6).contains(&count) => View::Fan,
            View::Auto => View::Grid,
            v => v,
        }
    }
}
#[derive(Default)]
pub struct Stack {
    pub root: String,
    pub parents: Vec<String>,
    pub anchor: Option<f32>,
    pub search: bool,
    pub unavailable: bool,
    pub previews: HashMap<String, Vec<(Entry, bool)>>,
    pub(crate) directories: HashSet<String>,
    loading: bool,
    preview_revision: usize,
    pub revision: usize,
    fan: fan::Fan,
}
fn sorted(p: &str, by: Sort) -> Vec<Entry> {
    let mut files = shell::entries(Path::new(p));
    let meta = |e: &Entry| Path::new(&e.path).metadata().ok();
    files.sort_by_cached_key(|e| {
        let path = Path::new(&e.path);
        let kind = if by == Sort::Kind && !path.is_dir() {
            path.extension()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        } else {
            String::new()
        };
        let date = match by {
            Sort::Modified => meta(e).and_then(|m| m.modified().ok()),
            Sort::Created => meta(e).and_then(|m| m.created().ok()),
            _ => None,
        };
        let directory = matches!(by, Sort::Name | Sort::Kind) && path.is_dir();
        (
            !directory,
            std::cmp::Reverse(date),
            kind,
            e.name.to_lowercase(),
        )
    });
    files
}
impl Desktop {
    pub fn refresh_stacks(&mut self, cx: &mut Context<Self>) {
        self.stack.preview_revision += 1;
        let revision = self.stack.preview_revision;
        let folders = self.layout.pinned.clone();
        let options = self.layout.stacks.clone();
        cx.spawn(async move |weak, cx| {
            let icons = cx
                .background_spawn(async move {
                    folders
                        .into_iter()
                        .filter(|p| options.contains_key(p))
                        .map(|p| {
                            let option = options.get(&p).copied().unwrap_or_default();
                            let mut entries = if option.plain {
                                vec![]
                            } else {
                                sorted(&p, option.sort)
                            };
                            entries.truncate(3);
                            (
                                p,
                                entries
                                    .into_iter()
                                    .map(|entry| {
                                        let dir = Path::new(&entry.path).is_dir();
                                        (entry, dir)
                                    })
                                    .collect(),
                            )
                        })
                        .collect()
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.stack.preview_revision == revision && d.stack.previews != icons {
                    d.stack.previews = icons;
                    cx.notify()
                }
            });
        })
        .detach();
    }
    pub fn stack_icon(&mut self, path: &str, s: f32) -> AnyElement {
        let entries = self.stack.previews.get(path).cloned().unwrap_or_default();
        let mut surface = div()
            .relative()
            .size(px(s))
            .rounded(px(s * 0.235))
            .bg(linear_gradient(
                180.,
                linear_color_stop(rgb(0xf9fcff), 0.),
                linear_color_stop(rgb(0xdce8f5), 1.),
            ));
        if entries.is_empty() {
            surface = surface.child(
                div()
                    .absolute()
                    .top(px(s * 0.09))
                    .left(px(s * 0.09))
                    .child(picture(self.layout.folder_image(path), s * 0.82)),
            );
        }
        for (i, (e, dir)) in entries.iter().enumerate().rev() {
            let (x, y, k) = if entries.len() == 1 {
                (0.09, 0.09, 0.82)
            } else {
                [(0.13, 0.23, 0.74), (0.08, 0.12, 0.68), (0.28, 0.04, 0.64)][i]
            };
            let image = if *dir {
                picture(self.layout.folder_image(&e.path), s * k)
            } else {
                self.art(&e.path, s * k)
            };
            surface = surface.child(
                div()
                    .absolute()
                    .left(px(x * s))
                    .top(px(y * s))
                    .opacity(1. - 0.12 * i as f32)
                    .child(image),
            );
        }
        surface.into_any_element()
    }
    pub fn open_stack(&mut self, path: String, root: bool, w: &mut Window, cx: &mut Context<Self>) {
        if root {
            self.stack.parents.clear();
            self.stack.root = path.clone();
        }
        self.stack.revision += 1;
        self.stack.search = false;
        self.stack.loading = true;
        self.stack.fan = fan::Fan::default();
        self.stack.unavailable = false;
        self.folder.clear();
        self.stack.directories.clear();
        let revision = self.stack.revision;
        let options = self
            .layout
            .stacks
            .get(&self.stack.root)
            .copied()
            .unwrap_or_default();
        self.folder_name = shell::label(&path);
        self.folder_path = path.clone();
        self.show(Panel::Folder, w, cx);
        cx.spawn(async move |weak, cx| {
            let result = cx
                .background_spawn(async move {
                    fs::read_dir(&path).ok()?;
                    let files = sorted(&path, options.sort);
                    let directories: HashSet<_> = files
                        .iter()
                        .filter(|e| Path::new(&e.path).is_dir())
                        .map(|e| e.path.clone())
                        .collect();
                    Some((files, directories))
                })
                .await;
            let _ = weak.update(cx, |d, cx| {
                if d.stack.revision != revision || d.panel != Panel::Folder {
                    return;
                }
                d.stack.loading = false;
                d.stack.fan.open();
                d.stack.unavailable = result.is_none();
                (d.folder, d.stack.directories) = result.unwrap_or_default();
                if root && d.layout.stacks.contains_key(&d.folder_path) && !options.plain {
                    let entries = d
                        .folder
                        .iter()
                        .take(3)
                        .map(|e| (e.clone(), d.stack.directories.contains(&e.path)))
                        .collect();
                    d.stack.previews.insert(d.folder_path.clone(), entries);
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn stack_menu(&mut self, path: String, p: Point<Pixels>, cx: &mut Context<Self>) {
        let o = self.layout.stacks.get(&path).copied().unwrap_or_default();
        let mut items = vec![
            (
                format!(
                    "在{}中打开「{}」",
                    self.layout.manager_name(),
                    shell::label(&path)
                ),
                A::Open(path.clone()),
            ),
            ("复制映射路径".into(), A::CopyPath(path.clone())),
            ("属性".into(), A::Properties(path.clone())),
            ("取消文件夹映射".into(), A::Unpin(path.clone())),
        ];
        let mark = |yes: bool, name: &str| format!("{}   {name}", if yes { "✓" } else { "　" });
        for (mode, name) in [
            (View::Auto, "自动"),
            (View::Fan, "扇形"),
            (View::Grid, "网格"),
            (View::List, "列表"),
        ] {
            items.push((
                mark(o.view == mode, name),
                A::StackOptions(path.clone(), Options { view: mode, ..o }),
            ));
        }
        for (sort, name) in [
            (Sort::Name, "按名称排序"),
            (Sort::Kind, "按种类排序"),
            (Sort::Modified, "按修改日期排序"),
            (Sort::Created, "按创建日期排序"),
        ] {
            items.push((
                mark(o.sort == sort, name),
                A::StackOptions(path.clone(), Options { sort, ..o }),
            ));
        }
        for (plain, name) in [(false, "显示为堆栈"), (true, "显示为文件夹")] {
            items.push((
                mark(o.plain == plain, name),
                A::StackOptions(path.clone(), Options { plain, ..o }),
            ));
        }
        items.push(("更换映射文件夹…".into(), A::MapFolder(Some(path))));
        if !self.preview {
            native::popup(self.main_handle, true)
        }
        self.menu = Some(Menu {
            pos: [p.x.into(), p.y.into()],
            items,
        });
        cx.notify()
    }
    pub fn folder_view(&mut self, w: &mut Window, cx: &Context<Self>) -> AnyElement {
        let [sw, sh] = self.screen;
        let mapped = !self.folder_path.is_empty();
        let o = self
            .layout
            .stacks
            .get(&self.stack.root)
            .copied()
            .unwrap_or_default();
        let mode = if mapped {
            o.mode(self.folder.len())
        } else {
            View::Grid
        };
        let fan = mode == View::Fan;
        let grid = mode == View::Grid;
        let width: f32 = if mode == View::List { 318. } else { 524. };
        let x = if mapped {
            self.stack.anchor.unwrap_or(sw * 0.5)
        } else {
            sw * 0.5
        };
        let left = (x - width * 0.5).clamp(12., sw - width - 12.);
        let bottom = self.layout.dock_size as f32
            + 36.
            + if self.preview {
                0.
            } else {
                native::dock_offset(w)
            };
        if fan {
            return self.fan_view(x, bottom - 12., w, cx);
        }
        let mut body = glass::panel(if grid {
            glass::sheet_radius()
        } else {
            glass::MENU_RADIUS
        });
        body = body
            .absolute()
            .left(px(left))
            .bottom(px(bottom))
            .w(px(width))
            .max_h(px((sh - bottom - 42.).min(590.)))
            .p(px(if grid { 14. } else { 6. }))
            .flex()
            .flex_col()
            .gap(px(10.));
        let mut header = div()
            .flex()
            .items_center()
            .gap(px(7.))
            .px(px(5.))
            .min_h(px(30.));
        if mapped && !self.stack.parents.is_empty() {
            header = header.child(cmd("‹", A::StackBack, cx))
        }
        header = header.child(
            div()
                .flex_1()
                .truncate()
                .font_weight(FontWeight::SEMIBOLD)
                .child(self.folder_name.clone()),
        );
        if mapped {
            header = header.child(
                div()
                    .id("stack-search")
                    .cursor_pointer()
                    .p(px(7.))
                    .child(glyph(Icon::Search, 16., theme::text()))
                    .on_click(cx.listener(|d, _, w, cx| d.stack_find(w, cx))),
            );
            if grid {
                header = header.child(cmd(self.layout.open_manager_label(), A::CurrentFolder, cx))
            }
        }
        body = body.child(header);
        if mapped && self.stack.search {
            body = body.child(self.search_field(w, cx))
        }
        let query = self.query(cx).to_lowercase();
        let entries: Vec<_> = self
            .folder
            .iter()
            .filter(|e| e.name.to_lowercase().contains(&query))
            .cloned()
            .collect();
        let mut list = div()
            .id(("stack-scroll", self.stack.revision))
            .min_h_0()
            .max_h(px(if grid { 388. } else { 504. }))
            .overflow_y_scroll();
        if entries.is_empty() {
            list = list.child(
                sub(if mapped && self.stack.loading {
                    "正在读取文件夹…"
                } else if mapped && self.stack.unavailable {
                    "无法访问这个文件夹"
                } else if !query.is_empty() {
                    "没有匹配的项目"
                } else {
                    "此处还没有项目"
                })
                .p(px(17.)),
            )
        }
        let mut rows = Vec::new();
        for (i, e) in entries.into_iter().enumerate() {
            let path = e.path.clone();
            let target = path.clone();
            let dir = if mapped {
                self.stack.directories.contains(&path)
            } else {
                self.board_directory(&path)
            };
            let action = if mapped && dir {
                A::StackEnter(path)
            } else {
                A::Open(path)
            };
            let size = if grid { 46. } else { 23. };
            let art = if dir {
                picture(self.layout.folder_image(&target), size)
            } else {
                self.art(&e.path, size)
            };
            let mut cell = div()
                .id(("stack-file", i))
                .flex()
                .items_center()
                .rounded(px(11.))
                .gap(px(6.))
                .cursor_pointer()
                .on_click(cx.listener(move |d, _, w, cx| d.dispatch(action.clone(), w, cx)))
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |d, e: &MouseDownEvent, _, cx| {
                        d.item_menu(&target, e.position, cx)
                    }),
                );
            if grid {
                cell = cell
                    .w(px(98.))
                    .h(px(92.))
                    .pt(px(5.))
                    .flex_col()
                    .hover(|d| d.bg(theme::wash_strong()))
                    .child(art)
                    .child(
                        div()
                            .max_w(px(92.))
                            .text_center()
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .h(px(32.))
                            .overflow_hidden()
                            .child(text_clip(&e.name, 22)),
                    );
            } else {
                cell = cell
                    .w_full()
                    .h(px(35.))
                    .px(px(9.))
                    .hover(|d| d.bg(theme::wash_strong()))
                    .child(art)
                    .child(div().flex_1().truncate().child(e.name))
                    .when(dir, |d| {
                        d.child(glyph(Icon::ChevronRight, 13., theme::text_muted()))
                    });
            }
            rows.push(cell.into_any_element());
        }
        if !grid {
            let open = div().flex().w(px(width - 14.)).child(cmd(
                format!("{}  ↗", self.layout.open_manager_label()),
                A::CurrentFolder,
                cx,
            ));
            rows.push(open.into_any_element());
        }
        if grid {
            let mut line = div().flex();
            for (i, row) in rows.into_iter().enumerate() {
                if i > 0 && i % 5 == 0 {
                    list = list.child(line);
                    line = div().flex()
                }
                line = line.child(row);
            }
            list = list.child(line);
        } else {
            list = list.children(rows)
        }
        body.child(list)
            .map(|d| {
                let t = motion::enter(("stack", self.stack.revision), 280, w, cx);
                let k = motion::curve(t, 0.2, 0.82, 0.26, 1.);
                d.opacity((k * 1.5).min(1.))
                    .bottom(px(bottom - 38. * (1. - k)))
            })
            .into_any_element()
    }
    pub fn stack_find(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.stack.search = true;
        w.focus(&self.input.focus_handle(cx), cx);
        cx.notify()
    }
}
#[cfg(test)]
mod tests {
    use super::{Options, View};
    #[test]
    fn automatic_view() {
        let o = Options::default();
        assert_eq!(o.mode(0), View::Grid);
        assert_eq!(o.mode(6), View::Fan);
        assert_eq!(o.mode(7), View::Grid);
        assert_eq!(
            Options {
                view: View::List,
                ..o
            }
            .mode(3),
            View::List
        );
    }
}
