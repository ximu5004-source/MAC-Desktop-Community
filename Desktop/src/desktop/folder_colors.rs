//! Folder colours belong to this desktop profile. In particular we must not write
//! desktop.ini, change NTFS attributes, or enumerate network folders in a menu.
use super::*;

fn key(path: &str) -> String {
    path.replace('/', r"\").to_lowercase()
}

impl Layout {
    fn folder_override(&self, path: &str) -> Option<u8> {
        if self.folder_tones.is_empty() {
            return None;
        }
        self.folder_tones
            .get(&key(path))
            .copied()
            .filter(|&tone| art::folder::index(tone) == usize::from(tone))
    }

    pub(crate) fn folder_image(&self, path: &str) -> Picture {
        art::folder::image(self.folder_override(path).unwrap_or(self.folder_tone))
    }

    fn set_folder_override(&mut self, path: &str, tone: Option<u8>) -> bool {
        match tone {
            Some(n) if art::folder::index(n) == usize::from(n) => {
                self.folder_tones.insert(key(path), n) != Some(n)
            }
            Some(_) => false,
            None => self.folder_tones.remove(&key(path)).is_some(),
        }
    }
}

impl Desktop {
    fn color_targets(&self, path: &str) -> Vec<String> {
        self.selection
            .batch(path)
            .into_iter()
            .filter(|p| self.board_directory(p))
            .collect()
    }

    pub(crate) fn assign_folder_color(
        &mut self,
        path: &str,
        tone: Option<u8>,
        cx: &mut Context<Self>,
    ) {
        let mut changed = false;
        for target in self.color_targets(path) {
            changed |= self.layout.set_folder_override(&target, tone);
        }
        if changed {
            self.refresh_folder_art(cx);
        }
    }

    pub(crate) fn refresh_folder_art(&mut self, cx: &mut Context<Self>) {
        self.save();
        self.refresh_board(cx);
        // Refresh after the layout borrow ends, including any already open index sheet.
        cx.defer(move |cx| {
            if let Some(look) = crate::quick_look::viewer(cx) {
                let _ = look.update(cx, |_, _, cx| cx.notify());
            }
        });
    }

    pub(crate) fn folder_palette(&self, path: &str, cx: &Context<Self>) -> Div {
        let targets = self.color_targets(path);
        let choices = art::folder::choices()
            .map(|(n, name)| (Some(n), name))
            .chain([(None, "跟随外观")]);
        let mut active = targets.iter().map(|p| self.layout.folder_override(p));
        let common = active.next().filter(|first| active.all(|v| v == *first));
        div()
            .flex_none()
            .h(px(33.))
            .px(px(3.))
            .flex()
            .items_center()
            .justify_between()
            .children(choices.enumerate().map(|(i, (tone, name))| {
                let tooltip = if targets.len() > 1 {
                    format!("{} 个文件夹 · {name}", targets.len())
                } else {
                    format!("文件夹颜色 · {name}")
                };
                let selected = common == Some(tone);
                let path = path.to_owned();
                let pick = div()
                    .id(("folder-color", i))
                    .relative()
                    .size(px(24.))
                    .flex_none()
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(7.))
                    .border_1()
                    .border_color(if selected { theme::signal() } else { rgba(0) })
                    .when(selected, |b| b.bg(theme::wash_strong()))
                    .hover(|b| b.bg(theme::wash_strong()))
                    .cursor_pointer()
                    .tooltip(move |_, cx| cx.new(|_| glass::Tip(tooltip.clone())).into())
                    .child(if let Some(n) = tone {
                        picture(art::folder::image(n), 19.).into_any_element()
                    } else {
                        glyph(Icon::Refresh, 14., theme::text()).into_any_element()
                    })
                    .on_click(cx.listener(move |d, _, w, cx| {
                        d.dispatch(A::FolderColor(path.clone(), tone), w, cx);
                    }));
                #[cfg(test)]
                let pick = pick.when(matches!(tone, Some(4) | None), |p| {
                    p.child(
                        canvas(
                            move |bounds, _, _| {
                                COLOR_POINT.with_borrow_mut(|points| {
                                    points[usize::from(tone.is_none())] = Some(bounds.center())
                                })
                            },
                            |_, _, _, _| {},
                        )
                        .absolute()
                        .inset_0(),
                    )
                });
                pick
            }))
    }
}

#[cfg(test)]
thread_local! {
    pub(crate) static COLOR_POINT: std::cell::RefCell<[Option<Point<Pixels>>;2]> =
        const { std::cell::RefCell::new([None;2]) };
}

#[cfg(test)]
mod tests {
    use super::{Layout, art};
    use std::sync::Arc;

    #[test]
    fn folder_override_survives_theme_changes_and_resets_to_the_current_default() {
        let mut layout: Layout = serde_json::from_str("{}").unwrap();
        let path = r"C:\照片\Assets";
        assert!(layout.set_folder_override(path, Some(4)));
        assert!(!layout.set_folder_override("c:/照片/assets", Some(4)));
        assert!(!layout.set_folder_override(path, Some(u8::MAX)));
        layout.folder_tone = 6;
        let saved = serde_json::to_string(&layout).unwrap();
        let mut restored: Layout = serde_json::from_str(&saved).unwrap();
        assert!(Arc::ptr_eq(
            &restored.folder_image(path),
            &art::folder::image(4)
        ));
        assert!(Arc::ptr_eq(
            &restored.folder_image(r"C:\其他\Assets"),
            &art::folder::image(6)
        ));
        assert!(restored.set_folder_override("C:/照片/Assets", None));
        assert!(Arc::ptr_eq(
            &restored.folder_image(path),
            &art::folder::image(6)
        ));
        assert!(
            !serde_json::to_string(&restored)
                .unwrap()
                .contains("folder_tones")
        );
    }
}
