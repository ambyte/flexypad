//! The sidebar: open documents and recent files.

use crate::i18n::{UiLanguage, tr};
use std::path::PathBuf;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::region::Snapshot;
use super::{FlexyPad, dispatch_on_click};
use crate::actions::ToggleSidebar;
use crate::document::DocumentId;
use crate::files::file_name;

pub(super) const SIDEBAR_WIDTH: f32 = 240.0;

/// Everything the sidebar shows; it re-renders only when this changes.
#[derive(PartialEq)]
pub(super) struct SidebarContent {
    open: Vec<OpenRow>,
    /// Recent files that are not open, with their place in the recent list.
    recent: Vec<(usize, PathBuf)>,
    /// The recent section stays while the list has entries, even when all are open.
    show_recent: bool,
    /// Where the hide button dispatches: the editor, or the root view when it is hidden.
    focus: FocusHandle,
    /// Labels come from `tr`.
    language: UiLanguage,
}

#[derive(PartialEq)]
struct OpenRow {
    id: DocumentId,
    title: SharedString,
    tooltip: SharedString,
    active: bool,
    pinned: bool,
    dirty: bool,
}

impl Snapshot for SidebarContent {
    fn take(app: &FlexyPad, cx: &App) -> Self {
        let open = app
            .documents
            .iter()
            .enumerate()
            .map(|(index, document)| OpenRow {
                id: document.id,
                title: document.title(),
                tooltip: match &document.path {
                    Some(path) => path.display().to_string().into(),
                    None => document.title(),
                },
                active: index == app.active,
                pinned: document.pinned,
                dirty: document.dirty,
            })
            .collect();
        let recent = app
            .settings
            .recent_files
            .iter()
            .enumerate()
            .filter(|(_, path)| {
                !app.documents
                    .iter()
                    .any(|document| document.path.as_ref() == Some(*path))
            })
            .map(|(index, path)| (index, path.clone()))
            .collect();
        Self {
            open,
            recent,
            show_recent: !app.settings.recent_files.is_empty(),
            focus: app.action_focus(cx),
            language: app.settings.ui_language,
        }
    }

    fn render(&self, _: &mut Window, cx: &mut Context<FlexyPad>) -> AnyElement {
        let theme = cx.theme().clone();

        let section = |label: &'static str| {
            div()
                .px_3()
                .pt_3()
                .pb_1()
                .text_xs()
                .text_color(theme.muted_foreground)
                .child(label)
        };

        let open_rows = self.open.iter().map(|row| {
            let id = row.id;
            let tooltip_text = row.tooltip.clone();
            h_flex()
                .id(("sidebar-doc", id.0))
                .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                .h_7()
                .mx_1()
                .px_2()
                .gap_2()
                .items_center()
                .rounded(theme.radius)
                .cursor_pointer()
                .text_sm()
                .when(row.active, |row| {
                    row.bg(theme.sidebar_accent)
                        .text_color(theme.sidebar_accent_foreground)
                })
                .when(!row.active, |row| row.hover(|row| row.bg(theme.list_hover)))
                .on_click(cx.listener(move |this, _, window, cx| {
                    if let Some(index) = this.index_of(id) {
                        this.activate(index, window, cx);
                    }
                }))
                .child(Icon::new(IconName::FileText).small())
                .child(div().flex_1().min_w_0().truncate().child(row.title.clone()))
                .when(row.pinned, |row| {
                    row.child(
                        Icon::new(Lucide::Pin)
                            .size_3()
                            .flex_shrink_0()
                            .text_color(theme.info),
                    )
                })
                .child(
                    div()
                        .size_2()
                        .flex_shrink_0()
                        .rounded_full()
                        .when(row.dirty, |dot| dot.bg(theme.muted_foreground)),
                )
                .child(
                    Button::new(("sidebar-close", id.0))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.request_close(id, window, cx)
                        })),
                )
        });
        let open_rows: Vec<_> = open_rows.collect();

        let recent_rows: Vec<_> = self
            .recent
            .iter()
            .map(|(index, path)| {
                let name = file_name(path);
                let tooltip_text: SharedString = path.display().to_string().into();
                let path = path.clone();
                h_flex()
                    .id(("sidebar-recent", *index))
                    .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                    .h_7()
                    .mx_1()
                    .px_2()
                    .gap_2()
                    .items_center()
                    .rounded(theme.radius)
                    .cursor_pointer()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .hover(|row| row.bg(theme.list_hover))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_path(path.clone(), false, window, cx)
                    }))
                    .child(Icon::new(IconName::File).small())
                    .child(div().flex_1().min_w_0().truncate().child(name))
            })
            .collect();

        v_flex()
            .size_full()
            .bg(theme.sidebar)
            .text_color(theme.sidebar_foreground)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .child(
                h_flex()
                    .flex_shrink_0()
                    .h_8()
                    .pl_3()
                    .pr_1()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(tr("sidebar.files")),
                    )
                    .child(
                        Button::new("sidebar-hide")
                            .ghost()
                            .xsmall()
                            .icon(IconName::PanelLeftClose)
                            .tooltip(tr("sidebar.hide_panel_ctrl_b"))
                            .on_click(dispatch_on_click(&self.focus, Box::new(ToggleSidebar))),
                    ),
            )
            .child(
                v_flex()
                    .id("sidebar-list")
                    .flex_1()
                    .min_h_0()
                    .gap_0p5()
                    .pb_2()
                    .overflow_y_scroll()
                    .child(section(tr("sidebar.open")))
                    .children(open_rows)
                    .when(self.show_recent, |list| {
                        list.child(section(tr("sidebar.recent")))
                            .children(recent_rows)
                    }),
            )
            .into_any_element()
    }
}
