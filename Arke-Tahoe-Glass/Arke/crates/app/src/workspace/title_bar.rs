// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The window's title row when the tab strip is placed in the title bar (tabs on top,
//! `Settings::tab_strip_place`).
//!
//! Tabs in the title bar, the row reads, left to right: the Workspaces button, the tabs, "All tabs" once they don't fit, "+" right after them, the
//! empty drag area (what the tabs at their own widths leave, never narrower than
//! [`tabstrip::drag_min`]), the button that moves the tabs to the sidebar, the operations button
//! and the window buttons. The tab strip's own row goes away, and the search moves into each
//! pane's path box (`explorer/top_bar.rs`). The command palette (Ctrl+Shift+P) is in a tab's menu
//! instead of on the row.
//!
//! - Too narrow for the tabs: they shrink to their icon ([`tabstrip::TITLE_TAB_MIN_W`]), then
//!   the "All tabs" button lists them all. Narrower still, the Workspaces button and then "+"
//!   go into that list too ([`tabstrip::title_fold`]), so the drag area keeps its room.
//! - Every empty part of the row drags the window, and a double click there maximizes it (the
//!   system's title bar, through the drag areas); right click opens the window menu.
//!
//! The navigation group (back, forward, refresh) stays in the sidebar's top row or the panes'
//! bars (`Settings::nav_place`): in the title bar it would take the tabs' room.

use gpui::{AnyElement, App, ClickEvent, Context, Window, div, prelude::*};
use rust_i18n::t;

use super::sidebar::SidebarAction;
use super::{DraggedTab, Workspace, drag_area, tabstrip};
use crate::assets::Icon;
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

impl Workspace {
    /// The tab strip is in the title bar (tabs on top, placed there).
    pub(super) fn tabs_in_title(cx: &App) -> bool {
        crate::explorer::tabs_in_title_bar(cx)
    }

    /// The tabs are on top in a row of their own, under the title row: the default with tabs on
    /// top.
    pub(super) fn strip_own_row(cx: &App) -> bool {
        Self::horizontal_tabs(cx) && !Self::tabs_in_title(cx)
    }

    /// How tall the rows above the panes (or the page) are: the title row, and the tab strip's
    /// own row under it.
    pub(super) fn top_rows_height(cx: &App) -> gpui::Pixels {
        if Self::strip_own_row(cx) {
            theme::h_bar() * 2.
        } else {
            theme::h_bar()
        }
    }

    /// The end of a page's own title row: the operations button while there are jobs, as a
    /// folder tab's title row has it (#2821), and the window buttons; none with the tabs in the
    /// title bar, whose row has them.
    pub(super) fn page_caption(&self, window: &Window, cx: &mut App) -> Vec<AnyElement> {
        if Self::tabs_in_title(cx) {
            return Vec::new();
        }
        let ops = self
            .active_view()
            .clone()
            .update(cx, |e, cx| e.render_title_ops(window, cx));
        ops.into_iter().collect()
    }

    /// A single leading region for every document and full-page view.
    pub(super) fn page_lead(
        &self,
        window: &Window,
        ws: gpui::WeakEntity<Self>,
        cx: &App,
    ) -> Option<AnyElement> {
        if Self::tabs_in_title(cx) {
            None
        } else if crate::caption::in_title() {
            Some(div().flex().items_center().child(crate::explorer::caption_buttons(window)).when(theme::sidebar_gone(), |d| d.child(Self::window_lead_of(ws, cx))).into_any_element())
        } else {
            self.sidebar.read(cx).title_navigation(cx)
        }
    }

    /// Pages and folders measure the same trailing field against their own window.
    /// This also works when the first page is Settings, or another window just resized.
    pub(super) fn page_title_middle(
        name: String,
        icon: Icon,
        search: Option<AnyElement>,
        drag: [&'static str; 2],
        ws: &gpui::WeakEntity<Self>,
        window: &Window,
        _cx: &App,
    ) -> Vec<AnyElement> {
        let label = div()
            .flex()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_8())
            .child(
                gpui::svg()
                    .path(icon.path())
                    .size(theme::icon())
                    .text_color(theme::text_muted()),
            )
            .child(div().min_w_0().truncate().font_weight(theme::FW_STRONG).child(name))
            .into_any_element();
        let lead = super::drag_area_of(drag[0], ws.clone()).h_full().flex_1();
        let mut children = vec![label, lead.into_any_element()];
        if let Some(search) = search {
            children.push(crate::components::tahoe::search_slot(window, search).into_any_element());
        }
        children
    }

    /// Which of the title row's buttons stay on the part of it `part` has, from where the row was
    /// laid out last.
    fn title_fold(&self, part: &tabstrip::StripPart) -> tabstrip::TitleFold {
        let (row, tail) = self.title_part(part);
        tabstrip::title_fold(
            row,
            tail + tabstrip::title_chrome() + Self::lead_workspaces_w(part),
            theme::h_ctl(),
            theme::h_ctl(),
            tabstrip::drag_min(),
        )
    }

    /// The room of the Workspaces button at the start of `part`, which only stands there while
    /// the sidebar's column isn't drawn ([`Self::window_lead`]).
    fn lead_workspaces_w(part: &tabstrip::StripPart) -> gpui::Pixels {
        if !part.is_right() && crate::caption::in_title() {
            crate::caption::width() + if theme::sidebar_gone() { theme::h_ctl_xs() + theme::s_4() } else {gpui::Pixels::ZERO}
        } else {
            gpui::Pixels::ZERO
        }
    }

    /// How wide `part`'s share of the title row is, and what of it the window's own buttons at
    /// the row's end take. Two sides meet over the divider between the panes, or further left
    /// where the right one would have no room for a tab beside those buttons.
    fn title_part(&self, part: &tabstrip::StripPart) -> (gpui::Pixels, gpui::Pixels) {
        let cells = &self.title_cells;
        let (row, tail) = (cells.row.get(), cells.tail.get());
        if !part.two {
            return (row, tail);
        }
        let least = tail
            + tabstrip::title_chrome()
            + theme::h_ctl() * 2.
            + tabstrip::drag_min()
            + theme::scaled_px(tabstrip::TITLE_TAB_MIN_W);
        let left = self.divider_at().min(row - least).max(gpui::Pixels::ZERO);
        if part.is_right() {
            (row - left, tail)
        } else {
            (left, gpui::Pixels::ZERO)
        }
    }

    /// How wide the tab strip `part` is drawn in the title bar: the tabs at their own widths and no
    /// more, or what the row leaves them once its other parts and the drag area's minimum have
    /// theirs, whichever is less. So the tabs take their normal width first and shrink only when
    /// the row is full, and the drag area is what is left over. `None` before the row was laid
    /// out (the strip then takes its content's width).
    pub(super) fn title_strip_width(&self, part: &tabstrip::StripPart) -> Option<gpui::Pixels> {
        if self.title_cells.row.get() <= gpui::Pixels::ZERO {
            return None;
        }
        let (row, tail) = self.title_part(part);
        let fold = self.title_fold(part);
        let gap = theme::s_4();
        // The row's other parts, as `title_fold` counts them: the list button is always counted.
        let mut other = tail
            + tabstrip::title_chrome()
            + Self::lead_workspaces_w(part)
            + theme::h_ctl()
            + tabstrip::drag_min();
        if fold.new_tab {
            other += theme::h_ctl();
        }
        // The tabs and the gaps between them, with a gap of slack for the strip's own first child
        // (the line between two sides' tabs is inside the tab after it).
        let natural = self.tabs[part.tabs.clone()]
            .iter()
            .map(|tab| {
                if tab.pinned {
                    theme::scaled_px(tabstrip::PINNED_TAB_W)
                } else {
                    self.unpinned_tab_width(part.side)
                }
            })
            .fold(gap, |sum, w| sum + w + gap);
        Some(natural.min((row - other).max(gpui::Pixels::ZERO)))
    }

    /// The window's title row with the tab strip in it (see the module docs), over the panes or
    /// the page the active tab shows. With two sides each has its tabs over it, the window's own
    /// buttons after the right one's.
    pub(super) fn render_title_tabs(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let cells = self.title_cells.clone();
        let (left, right) = self.strip_parts();
        let ops = self
            .active_view()
            .clone()
            .update(cx, |e, cx| e.render_title_ops(window, cx));
        // The window buttons and the space after them, which the bands above and below the
        // controls leave alone (maximized, the buttons reach up to the screen edge).
        let caption_w = theme::h_ctl() * 3. + theme::s_2() * 2. + theme::s_8() * 2.;
        div()
            .id("title-row")
            .debug_selector(|| "title-row".to_owned())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(theme::h_bar())
            .child(tabstrip::measure_width(&cells.row))
            .children(Self::title_bands(caption_w, cx))
            .child(self.render_title_part(&left, window, cx))
            .children(right.map(|right| self.render_title_part(&right, window, cx)))
            .child(
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .h_full()
                    .child(tabstrip::measure_width(&cells.tail))
                    // Back to the sidebar, as at the end of the strip's own row.
                    .child(super::sidebar::tab_layout_button(true))
                    .children(ops)
                    .child(
                        drag_area("title-end", cx)
                            .debug_selector(|| "title-end".to_owned())
                            .w(theme::s_8())
                            .h_full(),
                    ),
            )
            .into_any_element()
    }

    /// The tabs of `part` in the title row, with the buttons beside them and the empty drag area.
    fn render_title_part(
        &self,
        part: &tabstrip::StripPart,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let fold = self.title_fold(part);
        let edges = tabstrip::StripEdges::of(&self.strips[part.side].scroll);
        // The list shows the tabs that don't fit, and what the row had no room for.
        let list = edges.overflow || !fold.new_tab;
        let first = !part.is_right();
        let side = part.two.then_some(part.is_right());
        div()
            .id(("title-side", part.side))
            .flex()
            .items_center()
            .h_full()
            .min_w_0()
            .map(|d| {
                if part.ends_row() {
                    d.flex_1()
                } else {
                    d.flex_none().w(self.title_part(part).0)
                }
            })
            // Dropping a tab on the row past the tabs moves it to the end, as on the strip.
            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                this.drop_tab_on_strip(side, true, dragged, window, cx);
            }))
            // Without the sidebar's column, what it had: the mark, Settings and the workspaces.
            .when(first && crate::caption::in_title(), |d| d.child(crate::explorer::caption_buttons(window)))
            .when(first && theme::sidebar_gone(), |d| {
                d.child(Self::window_lead(cx))
            })
            .child(drag_area("title-start", cx).flex_none().w(theme::s_8()).h_full())

            .child(self.render_tab_strip(part, true, window, cx))
            .when(list, |d| d.child(Self::all_tabs_list(part, fold, cx)))
            .when(fold.new_tab, |d| d.child(Self::title_new_tab(part, cx)))
            // The empty title bar: the window's drag area, never narrower than its minimum.
            .child(
                drag_area("title-drag", cx)
                    .debug_selector(|| part.selector("title-drag"))
                    .flex_1()
                    .min_w(tabstrip::drag_min())
                    .h_full(),
            )
            .into_any_element()
    }

    /// Empty title bar above and below the controls (they're shorter than the row), as drag
    /// areas, stopping `right` short of the row's end where the window buttons sit. First in the
    /// row, so the controls are on top of them.
    fn title_bands(right: gpui::Pixels, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let band = (theme::h_bar() - theme::h_ctl()) / 2.;
        [
            drag_area("title-band-top", cx)
                .absolute()
                .top_0()
                .left_0()
                .right(right)
                .h(band)
                .into_any_element(),
            drag_area("title-band-bottom", cx)
                .absolute()
                .bottom_0()
                .left_0()
                .right(right)
                .h(band)
                .into_any_element(),
        ]
    }

    /// The start of the title row while the sidebar's column isn't drawn (`theme::sidebar_gone`,
    /// every section hidden with the tabs on top): the Arke mark and Settings, which its top row
    /// and its foot had.
    pub(super) fn window_lead(cx: &mut Context<Self>) -> AnyElement {
        Self::window_lead_of(cx.entity().downgrade(), cx)
    }

    /// [`Self::window_lead`] for a view of the window other than the workspace (Settings).
    pub(super) fn window_lead_of(ws: gpui::WeakEntity<Self>, cx: &gpui::App) -> AnyElement {
        let workspaces = Self::workspaces_button(ws.clone());
        div()
            .debug_selector(|| "window-lead".to_owned())
            .flex()
            .flex_none()
            .items_center()
            .gap(theme::s_4())
            // After the window's gap before the paper (`theme::sidebar_width`).
            .pl(theme::s_8())
            .child(crate::brand::sidebar_mark())
            .child(
                crate::components::IconButton::new(
                    "title-settings",
                    Icon::Settings,
                    t!("settings.title"),
                )
                .into_div()
                .when_some(crate::commands::key_now("open_settings", cx), |d, key| {
                    d.aria_keyshortcuts(key)
                })
                .tooltip_below(t!("settings.title").into_owned())
                .on_click(move |_: &ClickEvent, window, cx| {
                    let _ = ws.update(cx, |this, cx| {
                        this.open_settings(&super::OpenSettings, window, cx);
                    });
                }),
            )
            .child(workspaces)
            .into_any_element()
    }

    /// "+" right after the last tab: a new tab, as Ctrl+T.
    fn title_new_tab(part: &tabstrip::StripPart, cx: &mut Context<Self>) -> AnyElement {
        let side = part.two.then_some(part.is_right());
        let (name, command) = super::palette_overlay::new_tab_button_hint(cx);
        let tip = crate::commands::with_key(&name, command, cx);
        crate::components::IconButton::new("strip-new-tab", Icon::Plus, name)
            .into_div()
            .when_some(crate::commands::key_now(command, cx), |d, key| {
                d.aria_keyshortcuts(key)
            })
            .tooltip_below(tip)
            .on_click(cx.listener(move |this, _: &ClickEvent, window, cx| {
                this.new_tab_on(side, window, cx);
            }))
            .into_any_element()
    }

    /// "All tabs": lists every tab of the strip `part` to switch to, with what the row had no
    /// room for (`fold`).
    pub(super) fn all_tabs_list(
        part: &tabstrip::StripPart,
        fold: tabstrip::TitleFold,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let right = part.is_right();
        let two = part.two;
        crate::components::IconButton::new("all-tabs", Icon::ChevronRight, t!("tabs.all"))
            .turn(std::f32::consts::FRAC_PI_2)
            .into_div()
            .tooltip_below(t!("tabs.all").into_owned())
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                let tabs = if two {
                    this.side_range(right)
                } else {
                    0..this.tabs.len()
                };
                let items = this.all_tabs_menu(tabs, fold, cx);
                this.open_sidebar_menu(e.position(), items, cx);
            }))
            .into_any_element()
    }

    /// The rows of the "All tabs" list: each of `tabs` by its title, then a new tab and the
    /// workspaces when the row had no room for their buttons.
    pub(super) fn all_tabs_menu(
        &self,
        tabs: std::ops::Range<usize>,
        fold: tabstrip::TitleFold,
        cx: &App,
    ) -> Vec<(gpui::SharedString, SidebarAction)> {
        let rows = &self.sidebar.read(cx).props.tabs.rows;
        let mut items: Vec<(gpui::SharedString, SidebarAction)> = rows
            .iter()
            .enumerate()
            .filter(|(ix, _)| tabs.contains(ix))
            .map(|(ix, row)| {
                // Both sides of a split tab, as its drag card names them.
                let titles: Vec<&str> = row.titles.iter().map(gpui::SharedString::as_ref).collect();
                (titles.join(" | ").into(), SidebarAction::SwitchToTab(ix))
            })
            .collect();
        if !fold.new_tab {
            let name = super::palette_overlay::new_tab_button_hint(cx).0;
            items.push((name, SidebarAction::NewTab));
        }

        items
    }
}
