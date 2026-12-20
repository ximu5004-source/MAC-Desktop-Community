//! The window's title row when the tab strip is placed in the title bar (tabs on top,
//! `Settings::tab_strip_place`).
//!
//! Tabs in the title bar, the row reads, left to right: the Workspaces button, the tabs, "All tabs" once they don't fit, "+" right after them, the
//! empty drag area (what the tabs at their own widths leave, never narrower than
//! [`tabstrip::drag_min`]), the button that moves the tabs to the sidebar, the operations button
//! and the end drag area. The tab strip's own row goes away, and the search moves into each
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
use super::{OpenPalette, Workspace, drag_area, tabstrip};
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
            Some(Self::window_lead_of(window, ws, cx))
        } else {
            self.sidebar.read(cx).title_navigation(cx)
        }
    }

    /// The title is a draggable, truncating label. The search field stays anchored
    /// to the trailing edge when the user switches pages or resizes the window.
    pub(super) fn page_title_middle(
        name: String,
        icon: Icon,
        search: Option<AnyElement>,
        drag: &'static str,
        ws: &gpui::WeakEntity<Self>,
        window: &Window,
    ) -> Vec<AnyElement> {
        let label = super::drag_area_of(drag, ws.clone())
            .debug_selector(|| "page-title".to_owned())
            .h_full()
            .flex()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_12())
            .child(
                gpui::svg()
                    .path(icon.path())
                    .flex_none()
                    .size(theme::icon())
                    .text_color(theme::signal()),
            )
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(theme::fs_15())
                    .font_weight(theme::FW_STRONG)
                    .child(name),
            )
            .into_any_element();
        let mut items = vec![label];
        if let Some(search) = search {
            items.push(crate::components::tahoe::search_slot(window, search).into_any_element());
        }
        items
    }

    /// Which of the title row's buttons stay on it, from where the row was laid out last.
    fn title_fold(&self) -> tabstrip::TitleFold {
        let cells = &self.strip.title;
        tabstrip::title_fold(
            cells.row.get(),
            cells.tail.get() + Self::leading_width() + tabstrip::title_chrome(),
            theme::h_ctl_xs(),
            theme::h_ctl(),
            theme::h_ctl(),
            tabstrip::drag_min(),
        )
    }

    /// How wide the tab strip is drawn in the title bar: the tabs at their own widths and no
    /// more, or what the row leaves them once its other parts and the drag area's minimum have
    /// theirs, whichever is less. So the tabs take their normal width first and shrink only when
    /// the row is full, and the drag area is what is left over. `None` before the row was laid
    /// out (the strip then takes its content's width).
    pub(super) fn title_strip_width(&self) -> Option<gpui::Pixels> {
        let cells = &self.strip.title;
        let row = cells.row.get();
        if row <= gpui::Pixels::ZERO {
            return None;
        }
        let fold = self.title_fold();
        let gap = theme::s_4();
        // The row's other parts, as `title_fold` counts them: the list button is always counted.
        let mut other = cells.tail.get()
            + Self::leading_width()
            + tabstrip::title_chrome()
            + theme::h_ctl()
            + tabstrip::drag_min();
        if fold.workspaces {
            other += theme::h_ctl_xs();
        }
        if fold.new_tab {
            other += theme::h_ctl();
        }
        // The tabs and the gaps between them, with a gap of slack for the strip's own first child.
        let natural = self
            .tabs
            .iter()
            .map(|tab| {
                if tab.pinned {
                    theme::scaled_px(tabstrip::PINNED_TAB_W)
                } else {
                    self.unpinned_tab_width()
                }
            })
            .fold(gap, |sum, w| sum + w + gap);
        Some(natural.min((row - other).max(gpui::Pixels::ZERO)))
    }

    /// The window's title row with the tab strip in it (see the module docs), over the panes or
    /// the page the active tab shows.
    pub(super) fn render_title_tabs(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let cells = self.strip.title.clone();
        let fold = self.title_fold();
        let edges = tabstrip::StripEdges::of(&self.strip.scroll);
        // The list shows the tabs that don't fit, and what the row had no room for.
        let list = edges.overflow || !fold.workspaces || !fold.new_tab;
        let ops = self
            .active_view()
            .clone()
            .update(cx, |e, cx| e.render_title_ops(window, cx));
        let leading = Self::leading_width();
        div()
            .id("title-row")
            .debug_selector(|| "title-row".to_owned())
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .h(theme::h_bar())
            .child(tabstrip::measure_width(&cells.row))
            .children(Self::title_bands(leading, cx))
            // Dropping a tab on the row past the tabs moves it to the end, as on the strip.
            .on_drop(cx.listener(Self::drop_tab_at_end))
            .when(crate::caption::in_title(), |d| {
                d.child(Self::window_lead_of(window, cx.entity().downgrade(), cx))
            })
            .child(drag_area("title-start", cx).flex_none().w(theme::s_8()).h_full())
            .when(fold.workspaces, |d| {
                d.child(Self::workspaces_button(cx.entity().downgrade()))
                    .child(drag_area("title-ws-end", cx).flex_none().w(theme::s_4()).h_full())
            })
            .child(self.render_tab_strip(true, window, cx))
            .when(list, |d| d.child(Self::all_tabs_list(fold, cx)))
            .when(fold.new_tab, |d| d.child(Self::title_new_tab(cx)))
            // The empty title bar: the window's drag area, never narrower than its minimum.
            .child(
                drag_area("title-drag", cx)
                    .debug_selector(|| "title-drag".to_owned())
                    .flex_1()
                    .min_w(tabstrip::drag_min())
                    .h_full(),
            )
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

    /// Empty title bar above and below the controls (they're shorter than the row), as drag
    /// areas, leaving the leading window controls clear. First in the
    /// row, so the controls are on top of them.
    fn title_bands(left: gpui::Pixels, cx: &mut Context<Self>) -> [AnyElement; 2] {
        let band = (theme::h_bar() - theme::h_ctl()) / 2.;
        [
            drag_area("title-band-top", cx)
                .absolute()
                .top_0()
                .left(left)
                .right_0()
                .h(band)
                .into_any_element(),
            drag_area("title-band-bottom", cx)
                .absolute()
                .bottom_0()
                .left(left)
                .right_0()
                .h(band)
                .into_any_element(),
        ]
    }

    fn leading_width() -> gpui::Pixels {
        if !crate::caption::in_title() {
            return gpui::Pixels::ZERO;
        }
        let mut width = crate::caption::width();
        if theme::sidebar_gone() {
            width += theme::s_4() + theme::h_ctl();
        }
        width
    }

    /// Settings stays available when all sidebar sections have been hidden.
    fn window_lead_of(window: &Window, ws: gpui::WeakEntity<Self>, cx: &App) -> AnyElement {
        div()
            .debug_selector(|| "window-lead".to_owned())
            .flex()
            .flex_none()
            .items_center()
            .child(crate::explorer::caption_buttons(window))
            .when(theme::sidebar_gone(), |d| {
                d.child(
                    crate::components::IconButton::new(
                        "title-settings",
                        Icon::Settings,
                        t!("settings.title"),
                    )
                    .into_div()
                    .ml(theme::s_4())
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
            })
            .into_any_element()
    }

    /// "+" right after the last tab: a new tab, as Ctrl+T.
    fn title_new_tab(cx: &mut Context<Self>) -> AnyElement {
        crate::components::IconButton::new("strip-new-tab", Icon::Plus, t!("sidebar.new_tab"))
            .into_div()
            .when_some(crate::commands::key_now("go_to_folder", cx), |d, key| {
                d.aria_keyshortcuts(key)
            })
            .tooltip_below(t!("sidebar.new_tab").into_owned())
            .on_click(cx.listener(|this, _: &ClickEvent, window, cx| {
                this.open_palette(&OpenPalette, window, cx);
            }))
            .into_any_element()
    }

    /// "All tabs": lists every tab to switch to, with what the row had no room for (`fold`).
    pub(super) fn all_tabs_list(fold: tabstrip::TitleFold, cx: &mut Context<Self>) -> AnyElement {
        crate::components::IconButton::new("all-tabs", Icon::ChevronRight, t!("tabs.all"))
            .turn(std::f32::consts::FRAC_PI_2)
            .into_div()
            .tooltip_below(t!("tabs.all").into_owned())
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                let items = this.all_tabs_menu(fold, cx);
                this.open_sidebar_menu(e.position(), items, cx);
            }))
            .into_any_element()
    }

    /// The rows of the "All tabs" list: each tab by its title, then a new tab and the workspaces
    /// when the row had no room for their buttons.
    pub(super) fn all_tabs_menu(
        &self,
        fold: tabstrip::TitleFold,
        cx: &App,
    ) -> Vec<(gpui::SharedString, SidebarAction)> {
        let rows = &self.sidebar.read(cx).props.tabs.rows;
        let mut items: Vec<(gpui::SharedString, SidebarAction)> = rows
            .iter()
            .enumerate()
            .map(|(ix, row)| {
                // Both sides of a split tab, as its drag card names them.
                let titles: Vec<&str> = row.titles.iter().map(gpui::SharedString::as_ref).collect();
                (titles.join(" | ").into(), SidebarAction::SwitchToTab(ix))
            })
            .collect();
        if !fold.new_tab {
            items.push((
                t!("sidebar.new_tab").into_owned().into(),
                SidebarAction::NewTab,
            ));
        }
        if !fold.workspaces {
            items.push((
                t!("workspaces.title").into_owned().into(),
                SidebarAction::OpenWorkspaces,
            ));
        }
        items
    }
}
