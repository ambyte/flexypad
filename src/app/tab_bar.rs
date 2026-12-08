//! Rendering of the tab strip: one scrolling row or several wrapped rows, drag and drop,
//! and the tab context menu.

mod panes;

use crate::i18n::{UiLanguage, t, tr};
use std::cell::RefCell;
use std::ops::Range;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::dock::{AnyDrag, DragPanel, TabGroupContext};
use gpui_kit::component::{
    ActiveTheme as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    menu::{ContextMenuExt as _, PopupMenuItem},
    tab::{Tab, TabBar},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::FlexyPad;
use super::region::{Snapshot, Unchanged};
use crate::document::DocumentId;
use crate::tab_groups::{GroupColor, GroupId, TabItem};

/// How far one press of a scroll button moves the single-row strip: about two tabs.
const TAB_SCROLL_STEP: f32 = 240.0;

/// Height of a default-size tab.
const TAB_HEIGHT: f32 = 32.0;
/// Height of the close button or pin at the end of a tab.
const SUFFIX_HEIGHT: f32 = 20.0;
/// Size of the dirty dot, which the tab centers vertically.
const DIRTY_DOT_SIZE: f32 = 8.0;
/// Height of the stripe along the bottom edge of the active tab and of grouped tabs.
const ACTIVE_STRIPE_HEIGHT: f32 = 2.0;
/// A grouped tab's stripe has the group's color, so the active one is told apart by height.
const ACTIVE_GROUP_STRIPE_HEIGHT: f32 = 4.0;
/// Width of a tab besides its title: 12px padding on each side of the title, the 8px
/// dirty dot with its 4px left margin, the 20px close button or pin with its 2px right
/// margin, two 4px gaps and the 1px side borders.
const TAB_CHROME_WIDTH: f32 = 68.0;
/// Right margin that nudges the close button away from the tab's edge.
const CLOSE_BUTTON_MARGIN: f32 = 2.0;
/// What the last row adds after its tabs: 12px of empty space to double-click
/// and the new tab button (4px margin, 24px button).
const NEW_TAB_SLOT_WIDTH: f32 = 40.0;
/// A row never gets narrower than this, so a tiny window still shows whole tabs.
const TAB_MIN_ROW_WIDTH: f32 = 200.0;

/// Everything the tab strip shows; it re-renders only when this changes.
#[derive(PartialEq)]
pub(super) struct TabStrip {
    items: Vec<StripItem>,
    /// Position of the active tab in `items`; `None` while its group is collapsed.
    selected: Option<usize>,
    /// Every group, offered by a tab's "Add to group" menu.
    groups: Vec<GroupInfo>,
    multiline: bool,
    /// The sidebar narrows the rows of the multi-row strip.
    width: Pixels,
    pane: Unchanged<Option<TabGroupContext>>,
    pane_ids: Vec<DocumentId>,
    multiple_panes: bool,
    /// Labels come from `tr`.
    language: UiLanguage,
    /// The scroll buttons move the single-row strip without changing anything else.
    scroll_x: u32,
    scroll: Unchanged<ScrollHandle>,
    /// Rows of the multi-row strip for the width they were packed at: packing measures
    /// every title, and the window size is not part of the snapshot.
    rows: Unchanged<RefCell<Option<PackedRows>>>,
}

#[derive(PartialEq)]
enum StripItem {
    Tab(TabInfo),
    Group(GroupInfo),
}

#[derive(PartialEq)]
struct TabInfo {
    id: DocumentId,
    title: SharedString,
    tooltip: SharedString,
    has_path: bool,
    active: bool,
    dirty: bool,
    pinned: bool,
    group: Option<(GroupId, GroupColor)>,
}

#[derive(Clone, PartialEq)]
struct GroupInfo {
    id: GroupId,
    name: SharedString,
    color: GroupColor,
    collapsed: bool,
    /// Tabs in the group, for the header's tooltip.
    count: usize,
}

/// What the rows of the multi-row strip were packed for.
#[derive(PartialEq)]
struct RowsLayout {
    width: Pixels,
    rem: Pixels,
    font: SharedString,
}

struct PackedRows {
    layout: RowsLayout,
    rows: Vec<Range<usize>>,
}

/// What a click on a strip item acts on; captured by the bar's click listener.
#[derive(Clone, Copy)]
enum StripTarget {
    Tab(DocumentId),
    Group(GroupId),
}

impl StripItem {
    fn title(&self) -> SharedString {
        match self {
            StripItem::Tab(tab) => tab.title.clone(),
            StripItem::Group(group) => group.name.clone(),
        }
    }

    fn target(&self) -> StripTarget {
        match self {
            StripItem::Tab(tab) => StripTarget::Tab(tab.id),
            StripItem::Group(group) => StripTarget::Group(group.id),
        }
    }
}

/// Payload of a tab drag; also the view that follows the cursor.
#[derive(Clone)]
struct DraggedTab {
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_preview(self.title.clone(), cx)
    }
}

/// Payload of a group header drag; the group's tabs are collapsed while it moves.
#[derive(Clone)]
pub(super) struct DraggedGroup {
    pub(super) id: GroupId,
    title: SharedString,
}

impl Render for DraggedGroup {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        drag_preview(self.title.clone(), cx)
    }
}

fn drag_preview(title: SharedString, cx: &App) -> Div {
    let theme = cx.theme();
    div()
        .px_3()
        .py_1()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.border)
        .bg(theme.tab_active)
        .text_color(theme.tab_active_foreground)
        .text_sm()
        .child(title)
}

/// A tab command run from the context menu for the tab's document.
type TabCommand = fn(&mut FlexyPad, DocumentId, &mut Window, &mut Context<FlexyPad>);
/// A command run from the context menu of a group's header tab.
type GroupCommand = fn(&mut FlexyPad, GroupId, &mut Window, &mut Context<FlexyPad>);

impl Snapshot for TabStrip {
    fn take(app: &FlexyPad, cx: &App) -> Self {
        let scroll = app
            .documents
            .get(app.active)
            .and_then(|document| app.pane_of(document.id, cx))
            .and_then(|node| app.pane_scrolls.get(&node))
            .cloned()
            .unwrap_or_default();
        let groups: Vec<GroupInfo> = app
            .groups
            .iter()
            .map(|group| GroupInfo {
                id: group.id,
                name: group.name.clone().into(),
                color: group.color,
                collapsed: group.collapsed,
                count: app
                    .documents
                    .iter()
                    .filter(|document| document.group == Some(group.id))
                    .count(),
            })
            .collect();
        let items: Vec<StripItem> = app
            .strip_items()
            .into_iter()
            .filter_map(|item| match item {
                TabItem::Document(index) => {
                    let document = &app.documents[index];
                    Some(StripItem::Tab(TabInfo {
                        id: document.id,
                        title: document.title(),
                        tooltip: match &document.path {
                            Some(path) => path.display().to_string().into(),
                            None => document.title(),
                        },
                        has_path: document.path.is_some(),
                        active: index == app.active,
                        dirty: document.dirty,
                        pinned: document.pinned,
                        group: document
                            .group
                            .and_then(|group| app.group(group))
                            .map(|group| (group.id, group.color)),
                    }))
                }
                TabItem::Group(id) => groups
                    .iter()
                    .find(|group| group.id == id)
                    .cloned()
                    .map(StripItem::Group),
            })
            .collect();
        let selected = items
            .iter()
            .position(|item| matches!(item, StripItem::Tab(tab) if tab.active));
        Self {
            items,
            selected,
            groups,
            multiline: app.settings.multiline_tabs,
            width: px(0.),
            pane: Unchanged(None),
            pane_ids: Vec::new(),
            multiple_panes: app.pane_nodes(cx).len() > 1,
            language: app.settings.ui_language,
            scroll_x: f32::from(scroll.offset().x).to_bits(),
            scroll: Unchanged(scroll),
            rows: Unchanged(RefCell::new(None)),
        }
    }

    fn render(&self, window: &mut Window, cx: &mut Context<FlexyPad>) -> AnyElement {
        let targets: Vec<StripTarget> = self.items.iter().map(StripItem::target).collect();
        if !self.multiline {
            let bar = TabBar::new("tabs")
                .menu(true)
                .prefix(
                    h_flex()
                        .child(self.scroll_button(
                            "tabs-scroll-left",
                            IconName::ChevronLeft,
                            tr("tab_bar.scroll_tabs_left"),
                            -1.0,
                            cx,
                        ))
                        .child(self.scroll_button(
                            "tabs-scroll-right",
                            IconName::ChevronRight,
                            tr("tab_bar.scroll_tabs_right"),
                            1.0,
                            cx,
                        )),
                )
                .last_empty_space(empty_tab_space(
                    "tabs-empty-space",
                    self.pane_ids.first().copied(),
                    window,
                    cx,
                ))
                // The suffix sits outside the scrolling area, so the button stays visible.
                .suffix(
                    div()
                        .ml_1()
                        .child(new_tab_button(self.pane_ids.first().copied(), cx)),
                )
                .track_scroll(&self.scroll.0)
                .on_click(cx.listener(move |this, index: &usize, window, cx| {
                    this.click_strip_item(targets.get(*index).copied(), window, cx)
                }));
            let bar = match self.selected {
                Some(index) => bar.selected_index(index),
                None => bar,
            };
            return v_flex()
                .size_full()
                .child(bar.children(self.items.iter().map(|item| self.build_item(item, cx))))
                .into_any_element();
        }

        let rows = self.rows(window, cx);
        let last_row = rows.len() - 1;
        v_flex()
            .size_full()
            .children(rows.into_iter().enumerate().map(|(row, range)| {
                let offset = range.start;
                let bar = TabBar::new(("tabs", row))
                    .last_empty_space(empty_tab_space(
                        ("tabs-empty-space", row),
                        self.pane_ids.first().copied(),
                        window,
                        cx,
                    ))
                    .on_click(cx.listener({
                        let targets = targets.clone();
                        move |this, index: &usize, window, cx| {
                            this.click_strip_item(targets.get(offset + *index).copied(), window, cx)
                        }
                    }));
                let bar = match self.selected {
                    Some(index) if range.contains(&index) => bar.selected_index(index - offset),
                    _ => bar,
                };
                // `TabBar` renders the empty space only when it has a suffix.
                let bar = if row == last_row {
                    bar.suffix(
                        div()
                            .ml_1()
                            .child(new_tab_button(self.pane_ids.first().copied(), cx)),
                    )
                } else {
                    bar.suffix(div())
                };
                bar.children(
                    self.items[range]
                        .iter()
                        .map(|item| self.build_item(item, cx)),
                )
            }))
            .into_any_element()
    }
}

impl TabStrip {
    /// Height of the strip: one row, or as many as the multi-row strip packs. A cached
    /// view is not measured from its contents, so the root view lays it out at this size.
    pub(super) fn height(&self, window: &Window, cx: &App) -> Pixels {
        if !self.multiline {
            return px(TAB_HEIGHT);
        }
        px(TAB_HEIGHT * self.rows(window, cx).len() as f32)
    }

    /// Rows of the multi-row strip, packed greedily from the measured tab widths:
    /// `TabBar` has no wrapping mode.
    fn rows(&self, window: &Window, cx: &App) -> Vec<Range<usize>> {
        let theme = cx.theme();
        let layout = RowsLayout {
            width: self.width,
            rem: window.rem_size(),
            font: theme.font_family.clone(),
        };
        if let Some(packed) = &*self.rows.0.borrow()
            && packed.layout == layout
        {
            return packed.rows.clone();
        }

        let available = f32::from(layout.width).max(TAB_MIN_ROW_WIDTH);
        let font_size = layout.rem * 0.875;
        let font = font(layout.font.clone());
        let widths: Vec<f32> = self
            .items
            .iter()
            .map(|item| {
                let title = item.title();
                let run = TextRun {
                    len: title.len(),
                    font: font.clone(),
                    color: theme.foreground,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let text = window
                    .text_system()
                    .shape_line(title, font_size, &[run], None)
                    .width();
                f32::from(text).ceil() + TAB_CHROME_WIDTH
            })
            .collect();
        let rows = pack_rows(&widths, available, NEW_TAB_SLOT_WIDTH);
        *self.rows.0.borrow_mut() = Some(PackedRows {
            layout,
            rows: rows.clone(),
        });
        rows
    }

    /// A button that scrolls the single-row tab strip.
    fn scroll_button(
        &self,
        id: &'static str,
        icon: IconName,
        tooltip: &'static str,
        direction: f32,
        cx: &mut Context<FlexyPad>,
    ) -> Button {
        let handle = self.scroll.0.clone();
        Button::new(id)
            .ghost()
            .xsmall()
            .icon(icon)
            .tooltip(tooltip)
            .on_click(cx.listener(move |_, _, _, cx| {
                let offset = handle.offset();
                let max = handle.max_offset().x;
                let x = (offset.x - px(TAB_SCROLL_STEP * direction))
                    .min(px(0.0))
                    .max(-max);
                handle.set_offset(point(x, offset.y));
                cx.notify();
            }))
    }

    fn build_item(&self, item: &StripItem, cx: &mut Context<FlexyPad>) -> Tab {
        match item {
            StripItem::Tab(tab) => self.build_tab(tab, cx),
            StripItem::Group(group) => build_group_tab(group, cx),
        }
    }

    fn build_tab(&self, tab: &TabInfo, cx: &mut Context<FlexyPad>) -> Tab {
        let id = tab.id;
        let (has_path, pinned, in_group) = (tab.has_path, tab.pinned, tab.group.is_some());
        let tooltip_text = tab.tooltip.clone();
        let group_color = tab.group.map(|(_, color)| color.resolve(cx));
        // Other groups the tab can join, for the context menu.
        let groups: Vec<(GroupId, SharedString, Hsla)> = self
            .groups
            .iter()
            .filter(|group| Some(group.id) != tab.group.map(|(id, _)| id))
            .map(|group| (group.id, group.name.clone(), group.color.resolve(cx)))
            .collect();
        let view = cx.entity();
        let pane = self.pane.0.clone();
        let drag = pane
            .as_ref()
            .filter(|pane| pane.is_draggable())
            .and_then(|pane| {
                self.pane_ids
                    .iter()
                    .position(|item| *item == id)
                    .and_then(|ix| pane.drag_panel(ix, cx))
            });
        let title = tab.title.clone();
        let can_split = self.pane_ids.len() > 1;
        let multiple_panes = self.multiple_panes;
        let theme = cx.theme();
        let divider = theme.border;
        let (accent, pin_color, hover_bg, radius, dirty_color) = (
            theme.primary,
            theme.info,
            theme.list_hover,
            theme.radius,
            theme.muted_foreground,
        );
        let stripe = match group_color {
            Some(color) if tab.active => Some((color, ACTIVE_GROUP_STRIPE_HEIGHT)),
            Some(color) => Some((color, ACTIVE_STRIPE_HEIGHT)),
            None => tab.active.then_some((accent, ACTIVE_STRIPE_HEIGHT)),
        };

        // A pinned tab shows a pin instead of the close button; clicking it unpins.
        let suffix = if pinned {
            div()
                .id(("unpin-tab", id.0))
                .size_5()
                .flex()
                .items_center()
                .justify_center()
                .rounded(radius)
                .cursor_pointer()
                .hover(|pin| pin.bg(hover_bg))
                .child(Icon::new(Lucide::Pin).size_3().text_color(pin_color))
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_pin(id, cx)
                }))
                .into_any_element()
        } else {
            div()
                .mr(px(CLOSE_BUTTON_MARGIN))
                .child(
                    Button::new(("close-tab", id.0))
                        .ghost()
                        .xsmall()
                        .icon(IconName::Close)
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.request_close(id, window, cx)
                        })),
                )
                .into_any_element()
        };

        Tab::new()
            .label(tab.title.clone())
            .child(
                // Overlay instead of a title child: the overflow menu reads `Tab::label`.
                // It also paints the drop target highlight.
                div()
                    .id(("tab-title", id.0))
                    .test_support()
                    .absolute()
                    .inset_0()
                    .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                    .when_some(drag, |this, drag| {
                        this.on_drag(drag, move |drag, offset, _, cx| {
                            drag.set_drag_offset(offset);
                            cx.new(|_| DraggedTab {
                                title: title.clone(),
                            })
                        })
                    })
                    .drag_over::<DragPanel>(move |style, _, _, _| style.bg(hover_bg))
                    .drag_over::<AnyDrag>(move |style, _, _, _| style.bg(hover_bg))
                    .on_drop(cx.listener(move |this, dragged: &DragPanel, window, cx| {
                        this.drop_document_on_tab(dragged, id, window, cx);
                    }))
                    .on_drop(cx.listener(move |this, dragged: &AnyDrag, window, cx| {
                        if let Some(group) = dragged.value().downcast_ref::<DraggedGroup>() {
                            this.drop_group_on_tab(group.id, id, window, cx);
                        }
                    }))
                    .context_menu(move |menu, window, cx| {
                        let run = move |view: &Entity<FlexyPad>, command: TabCommand| {
                            let view = view.clone();
                            move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                                view.update(cx, |this, cx| command(this, id, window, cx))
                            }
                        };
                        let submenu_view = view.clone();
                        let menu = menu.item(
                            PopupMenuItem::new(if pinned {
                                tr("tab_bar.unpin_tab")
                            } else {
                                tr("tab_bar.pin_tab")
                            })
                            .on_click(run(&view, |this, id, _, cx| this.toggle_pin(id, cx))),
                        );
                        let menu = if in_group {
                            menu.item(
                                PopupMenuItem::new(tr("tab_groups.remove_from_group")).on_click(
                                    run(&view, |this, id, _, cx| this.remove_from_group(id, cx)),
                                ),
                            )
                        } else {
                            menu.item(
                                PopupMenuItem::new(tr("tab_groups.create_tab_group"))
                                    .on_click(run(&view, FlexyPad::open_new_group_dialog)),
                            )
                        };
                        let menu = if groups.is_empty() {
                            menu
                        } else {
                            let (view, groups) = (view.clone(), groups.clone());
                            menu.submenu(
                                tr("tab_groups.add_to_group"),
                                window,
                                cx,
                                move |menu, _, _| {
                                    groups.iter().fold(menu, |menu, (group, name, color)| {
                                        let (view, group, name, color) =
                                            (view.clone(), *group, name.clone(), *color);
                                        menu.item(
                                            PopupMenuItem::element(move |_, _| {
                                                h_flex()
                                                    .gap_2()
                                                    .items_center()
                                                    .child(div().size_2().rounded_full().bg(color))
                                                    .child(name.clone())
                                            })
                                            .on_click(move |_, _, cx| {
                                                view.update(cx, |this, cx| {
                                                    this.add_to_group(id, group, cx)
                                                })
                                            }),
                                        )
                                    })
                                },
                            )
                        };
                        let menu = menu
                            .separator()
                            .item(
                                PopupMenuItem::new(tr("common.close_tab"))
                                    .on_click(run(&view, FlexyPad::request_close)),
                            )
                            .item(
                                PopupMenuItem::new(tr("tab_bar.close_all_but_this"))
                                    .on_click(run(&view, FlexyPad::close_all_but)),
                            )
                            .submenu(tr("tab_bar.close_tabs"), window, cx, move |menu, _, _| {
                                menu.item(PopupMenuItem::new(tr("tab_bar.close_all")).on_click(
                                    run(&submenu_view, |this, _, window, cx| {
                                        this.close_all(window, cx)
                                    }),
                                ))
                                .item(
                                    PopupMenuItem::new(tr("tab_bar.close_all_to_the_left"))
                                        .on_click(run(&submenu_view, |this, id, window, cx| {
                                            this.close_side(id, true, window, cx)
                                        })),
                                )
                                .item(
                                    PopupMenuItem::new(tr("tab_bar.close_all_to_the_right"))
                                        .on_click(run(&submenu_view, |this, id, window, cx| {
                                            this.close_side(id, false, window, cx)
                                        })),
                                )
                            });
                        #[cfg(feature = "ai")]
                        let menu = menu.separator().item(
                            PopupMenuItem::new(tr("menus.agent"))
                                .on_click(run(&view, FlexyPad::toggle_agent_for)),
                        );
                        let menu = menu
                            .separator()
                            .item(
                                PopupMenuItem::new(tr("panes.move_right"))
                                    .disabled(!can_split)
                                    .on_click(run(&view, |this, id, window, cx| {
                                        this.move_to_new_pane(id, false, window, cx)
                                    })),
                            )
                            .item(
                                PopupMenuItem::new(tr("panes.move_down"))
                                    .disabled(!can_split)
                                    .on_click(run(&view, |this, id, window, cx| {
                                        this.move_to_new_pane(id, true, window, cx)
                                    })),
                            )
                            .item(
                                PopupMenuItem::new(tr("panes.move_next"))
                                    .disabled(!multiple_panes)
                                    .on_click(run(&view, FlexyPad::move_to_next_pane)),
                            )
                            .item(
                                PopupMenuItem::new(tr("panes.merge"))
                                    .disabled(!multiple_panes)
                                    .on_click(run(&view, |this, _, window, cx| {
                                        this.on_merge_panes(&crate::actions::MergePanes, window, cx)
                                    })),
                            );
                        menu.separator()
                            .item(
                                PopupMenuItem::new(tr("tab_bar.reload_from_disk"))
                                    .disabled(!has_path)
                                    .on_click(run(&view, FlexyPad::reload_tab)),
                            )
                            .item(
                                PopupMenuItem::new(tr("tab_bar.open_containing_folder"))
                                    .disabled(!has_path)
                                    .on_click(run(&view, FlexyPad::reveal_in_folder)),
                            )
                            .item(
                                PopupMenuItem::new(tr("tab_bar.copy_full_path"))
                                    .disabled(!has_path)
                                    .on_click(run(&view, |this, id, _, cx| {
                                        this.copy_full_path(id, cx)
                                    })),
                            )
                    }),
            )
            .prefix(
                tab_prefix(stripe).child(
                    div()
                        .size_full()
                        .rounded_full()
                        .when(tab.dirty, |dot| dot.bg(dirty_color)),
                ),
            )
            .suffix(with_divider(suffix, divider))
    }
}

impl FlexyPad {
    fn click_strip_item(
        &mut self,
        target: Option<StripTarget>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            Some(StripTarget::Group(group)) => self.toggle_group_collapsed(group, window, cx),
            Some(StripTarget::Tab(id)) => {
                if let Some(index) = self.index_of(id) {
                    self.activate(index, window, cx)
                }
            }
            None => {}
        }
    }
}

/// The free space after the tabs; a double click on it creates a new tab.
///
/// `TabBar` wraps this in a box sized to its content, so the clickable area hangs off
/// it to the right, a window wide: the strip clips it at its edge, and an absolute child
/// does not widen the scrolled content.
fn empty_tab_space(
    id: impl Into<ElementId>,
    anchor: Option<DocumentId>,
    window: &Window,
    cx: &mut Context<FlexyPad>,
) -> Div {
    div().relative().w_3().h(px(TAB_HEIGHT)).child(
        div()
            .id(id)
            .absolute()
            .top_0()
            .left_0()
            .h_full()
            .w(window.viewport_size().width)
            .on_click(cx.listener(move |this, event: &ClickEvent, window, cx| {
                if event.click_count() == 2 {
                    if let Some(id) = anchor {
                        this.command_document(id, window, cx);
                    }
                    this.new_untitled(window, cx)
                }
            })),
    )
}

fn new_tab_button(anchor: Option<DocumentId>, cx: &mut Context<FlexyPad>) -> Button {
    Button::new("new-tab")
        .ghost()
        .small()
        .icon(IconName::Plus)
        .tooltip(tr("common.new_ctrl_n"))
        .on_click(cx.listener(move |this, _, window, cx| {
            cx.stop_propagation();
            if let Some(id) = anchor {
                this.command_document(id, window, cx);
            }
            this.new_untitled(window, cx)
        }))
}

/// The header tab of a group: a click hides or shows the group's tabs, a tab dropped
/// on it joins the group.
fn build_group_tab(group: &GroupInfo, cx: &mut Context<FlexyPad>) -> Tab {
    let id = group.id;
    let color = group.color.resolve(cx);
    let tooltip_text: SharedString = t!("tab_groups.tabs_in_group", count = group.count).into();
    let chevron = if group.collapsed {
        IconName::ChevronRight
    } else {
        IconName::ChevronDown
    };
    let view = cx.entity();
    let theme = cx.theme();
    let (divider, hover_bg, chevron_color) =
        (theme.border, theme.list_hover, theme.muted_foreground);

    Tab::new()
        .label(group.name.clone())
        .child(
            div()
                .id(("group-title", id.0))
                .absolute()
                .inset_0()
                .tooltip(move |window, cx| Tooltip::new(tooltip_text.clone()).build(window, cx))
                .on_drag(
                    AnyDrag::new(DraggedGroup {
                        id,
                        title: group.name.clone(),
                    }),
                    {
                        let view = view.clone();
                        move |dragged, _, window, cx| {
                            let group = dragged
                                .value()
                                .downcast_ref::<DraggedGroup>()
                                .expect("group payload")
                                .clone();
                            view.update(cx, |this, cx| {
                                this.set_group_collapsed(group.id, true, window, cx)
                            });
                            cx.new(|_| group)
                        }
                    },
                )
                .drag_over::<DragPanel>(move |style, _, _, _| style.bg(hover_bg))
                .drag_over::<AnyDrag>(move |style, _, _, _| style.bg(hover_bg))
                .on_drop(cx.listener(move |this, dragged: &DragPanel, window, cx| {
                    if let Some(target) = this
                        .documents
                        .iter()
                        .find(|document| document.group == Some(id))
                        .map(|document| document.id)
                    {
                        this.drop_document_on_tab(dragged, target, window, cx);
                    }
                }))
                .on_drop(cx.listener(move |this, dragged: &AnyDrag, window, cx| {
                    if let Some(group) = dragged.value().downcast_ref::<DraggedGroup>()
                        && let Some(target) = this
                            .documents
                            .iter()
                            .find(|document| document.group == Some(id))
                            .map(|document| document.id)
                    {
                        this.drop_group_on_tab(group.id, target, window, cx);
                    }
                }))
                .context_menu(move |menu, _, _| {
                    let run = move |view: &Entity<FlexyPad>, command: GroupCommand| {
                        let view = view.clone();
                        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                            view.update(cx, |this, cx| command(this, id, window, cx))
                        }
                    };
                    menu.item(
                        PopupMenuItem::new(tr("tab_groups.edit_group_menu"))
                            .on_click(run(&view, FlexyPad::open_edit_group_dialog)),
                    )
                    .item(
                        PopupMenuItem::new(tr("tab_groups.ungroup"))
                            .on_click(run(&view, |this, id, _, cx| this.ungroup(id, cx))),
                    )
                    .separator()
                    .item(
                        PopupMenuItem::new(tr("tab_groups.close_group"))
                            .on_click(run(&view, FlexyPad::close_group)),
                    )
                }),
        )
        .prefix(
            tab_prefix(Some((color, ACTIVE_STRIPE_HEIGHT)))
                .child(div().size_full().rounded_full().bg(color)),
        )
        .suffix(with_divider(
            div()
                .mr(px(CLOSE_BUTTON_MARGIN))
                .size_5()
                .flex()
                .items_center()
                .justify_center()
                .child(Icon::new(chevron).size_3().text_color(chevron_color)),
            divider,
        ))
}

/// The box left of a tab's title, the size of the dirty dot, optionally carrying the
/// stripe along the tab's bottom edge. The title box clips its children, so the stripe
/// hangs off this box instead: overshooting on both sides, the tab's own clipping cuts it
/// to exactly the tab width.
fn tab_prefix(stripe: Option<(Hsla, f32)>) -> Div {
    div()
        .relative()
        .ml_1()
        .size(px(DIRTY_DOT_SIZE))
        .when_some(stripe, |dot, (color, height)| {
            dot.child(
                div()
                    .absolute()
                    .left(px(-10_000.0))
                    .w(px(20_000.0))
                    .bottom(px(-(TAB_HEIGHT - DIRTY_DOT_SIZE) / 2.0))
                    .h(px(height))
                    .bg(color),
            )
        })
}

/// The divider hangs off the suffix into the tab's transparent 1px right border, so it
/// sits on the tab's edge, not next to the title.
fn with_divider(suffix: impl IntoElement, divider: Hsla) -> Div {
    div().relative().child(suffix).child(
        div()
            .absolute()
            .right(px(-1.0))
            .top(px(-(TAB_HEIGHT - SUFFIX_HEIGHT) / 2.0))
            .w(px(1.0))
            .h(px(TAB_HEIGHT))
            .bg(divider),
    )
}

/// Splits tabs of the given widths into rows no wider than `available`, greedily.
/// The last row also holds a `trailing` element; a tab that leaves no room for it
/// starts one more row.
fn pack_rows(widths: &[f32], available: f32, trailing: f32) -> Vec<Range<usize>> {
    let mut rows = Vec::new();
    let (mut start, mut used) = (0, 0.0);
    for (index, &width) in widths.iter().enumerate() {
        if index > start && used + width > available {
            rows.push(start..index);
            (start, used) = (index, width);
        } else {
            used += width;
        }
    }
    let last = widths.len().saturating_sub(1);
    if widths.len() - start > 1 && used + trailing > available {
        rows.push(start..last);
        start = last;
    }
    rows.push(start..widths.len());
    rows
}

#[cfg(test)]
mod tests;
