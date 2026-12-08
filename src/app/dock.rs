//! Document panes. Dock owns layout, order and selection; FlexyPad owns document lifetime.

mod ordering;
mod persistence;
mod skin;
#[cfg(test)]
mod tests;

use std::rc::Rc;

use gpui_kit::base::TestSupportExt as _;
use gpui_kit::component::{dock::*, v_flex};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::*;
use crate::document::DocumentId;

pub(super) struct DocumentPanel {
    id: DocumentId,
    root: WeakEntity<FlexyPad>,
    focus: FocusHandle,
    _subscription: Subscription,
}

impl EventEmitter<PanelEvent> for DocumentPanel {}
impl Focusable for DocumentPanel {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}
impl BasePanel for DocumentPanel {
    fn panel_name(&self) -> &'static str {
        "FlexyPadDocument"
    }
    // Dock's synchronous close cannot ask Save/Discard/Cancel. Only request_close may remove us.
    fn closable(&self, _: &App) -> bool {
        false
    }
    fn dump(&self, _: &App) -> PanelState {
        PanelState {
            info: PanelInfo::panel(serde_json::json!({"document": self.id.0})),
            ..PanelState::new("FlexyPadDocument")
        }
    }
}
impl Panel for DocumentPanel {}
impl Render for DocumentPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id;
        // This only builds elements/listeners. It never mutates Dock, reads this panel, or
        // focuses anything, so there is no panel -> root -> panel update cycle.
        let content = self
            .root
            .update(cx, |root, cx| {
                let Some(index) = root.index_of(id) else {
                    return Empty.into_any_element();
                };
                let content = root.render_content_for(index, cx).into_any_element();
                #[cfg(feature = "ai")]
                let content = root.render_agent_content_for(index, content);
                v_flex()
                    .size_full()
                    .min_w_0()
                    .min_h_0()
                    .children(
                        (root.active_document().id == id)
                            .then(|| root.search_panel.clone())
                            .flatten(),
                    )
                    .child(content)
                    .into_any_element()
            })
            .unwrap_or_else(|_| Empty.into_any_element());
        let root = self.root.clone();
        v_flex()
            .id(("document-pane", id.0))
            .test_support()
            .size_full()
            .min_w_0()
            .min_h_0()
            .track_focus(&self.focus)
            .on_mouse_down(MouseButton::Left, {
                let root = root.clone();
                move |_, window, cx| {
                    _ = root.update(cx, |root, cx| root.command_document(id, window, cx));
                }
            })
            .on_mouse_down(MouseButton::Right, move |_, window, cx| {
                _ = root.update(cx, |root, cx| root.command_document(id, window, cx));
            })
            .child(content)
    }
}

pub(super) fn new_area(
    root: WeakEntity<FlexyPad>,
    window: &mut Window,
    cx: &mut App,
) -> Entity<DockArea> {
    cx.new(|cx| {
        let skin = DockSkin::new(cx);
        let renderer = Rc::new(skin::DocumentDockSkin::new(root, skin));
        DockArea::new("documents", Some(1), window, cx).with_renderer(renderer)
    })
}

impl FlexyPad {
    pub(super) fn dock_event(
        &mut self,
        event: &DockEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            DockEvent::LayoutChanged => {
                let moved = self.sync_pane_membership(false, cx);
                self.normalize_pane_order(cx);
                self.sync_preview_visibility(cx);
                self.schedule_session(cx);
                cx.notify();
                if let Some(index) = moved.last().and_then(|id| self.index_of(*id)) {
                    self.activate(index, window, cx);
                } else if !self
                    .visible_documents(cx)
                    .contains(&self.active_document().id)
                {
                    let pane = self.pane_of(self.active_document().id, cx);
                    if let Some(index) = self
                        .visible_documents(cx)
                        .into_iter()
                        .find(|id| self.pane_of(*id, cx) == pane)
                        .and_then(|id| self.index_of(id))
                    {
                        self.activate(index, window, cx);
                    }
                }
            }
            DockEvent::DragDrop { item, target } => {
                if let Some(group) = item.value().downcast_ref::<super::tab_bar::DraggedGroup>() {
                    let destination = match target.placement() {
                        Some(placement) => InsertTarget::Split {
                            node: target.node(),
                            placement,
                            size: None,
                        },
                        None => InsertTarget::Tabs {
                            node: target.node(),
                            ix: None,
                            activate: false,
                        },
                    };
                    self.transfer_group(group.id, destination, window, cx);
                }
            }
        }
    }
    pub(super) fn panel_id(&self, id: DocumentId) -> Option<PanelId> {
        self.panels
            .get(&id)
            .map(|panel| PanelId::from(panel.entity_id()))
    }

    /// A colored group belongs to one pane. Native single-panel Dock moves leave it;
    /// explicit whole-group operations seed membership after their atomic batch.
    pub(super) fn sync_pane_membership(
        &mut self,
        preserve_groups: bool,
        cx: &App,
    ) -> Vec<DocumentId> {
        let next: std::collections::HashMap<_, _> = self
            .documents
            .iter()
            .filter_map(|document| {
                self.pane_of(document.id, cx)
                    .map(|node| (document.id, node))
            })
            .collect();
        let moved: Vec<_> = self
            .documents
            .iter()
            .filter_map(|document| {
                let node = next.get(&document.id)?;
                self.panel_panes
                    .get(&document.id)
                    .is_some_and(|previous| previous != node)
                    .then_some(document.id)
            })
            .collect();
        if !preserve_groups {
            for document in &mut self.documents {
                if moved.contains(&document.id) {
                    document.group = None;
                }
            }
            self.forget_empty_groups();
        }
        self.panel_panes = next;
        let nodes = self.pane_nodes(cx);
        self.pane_scrolls.retain(|node, _| nodes.contains(node));
        for node in nodes {
            self.pane_scrolls.entry(node).or_default();
        }
        moved
    }

    pub(super) fn scroll_active_tab(&self, cx: &App) {
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let Some(node) = self.pane_of(document.id, cx) else {
            return;
        };
        let Some(scroll) = self.pane_scrolls.get(&node) else {
            return;
        };
        let mut groups = std::collections::HashSet::new();
        let mut position = 0;
        for id in self.documents_in_pane(node, cx) {
            let Some(index) = self.index_of(id) else {
                continue;
            };
            let item = &self.documents[index];
            if let Some(group) = item.group {
                if groups.insert(group) {
                    position += 1;
                }
                if self.is_hidden(index) {
                    continue;
                }
            }
            if id == document.id {
                scroll.scroll_to_item(position);
                break;
            }
            position += 1;
        }
    }

    pub(super) fn document_for_panel(&self, id: PanelId) -> Option<DocumentId> {
        self.panels.iter().find_map(|(document, panel)| {
            (PanelId::from(panel.entity_id()) == id).then_some(*document)
        })
    }

    pub(super) fn pane_of(&self, id: DocumentId, cx: &App) -> Option<NodeId> {
        self.dock
            .read(cx)
            .layout(DockPlacement::Center)?
            .find_panel_node(self.panel_id(id)?)
    }

    pub(super) fn pane_documents(&self, id: DocumentId, cx: &App) -> Vec<DocumentId> {
        let Some(node) = self.pane_of(id, cx) else {
            return vec![];
        };
        self.documents_in_pane(node, cx)
    }

    pub(super) fn documents_in_pane(&self, node: NodeId, cx: &App) -> Vec<DocumentId> {
        self.dock
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|tree| tree.find_node(node))
            .map(|node| match node.kind() {
                PaneRef::Tabs { panels, .. } => panels
                    .iter()
                    .filter_map(|id| self.document_for_panel(*id))
                    .collect(),
                _ => vec![],
            })
            .unwrap_or_default()
    }

    pub(super) fn pane_nodes(&self, cx: &App) -> Vec<NodeId> {
        let mut nodes = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if matches!(node.kind(), PaneRef::Tabs { .. }) {
                    nodes.push(node.id());
                }
            });
        }
        nodes
    }

    pub(super) fn visible_documents(&self, cx: &App) -> Vec<DocumentId> {
        let mut ids = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, active_ix } = node.kind()
                    && let Some(id) = panels
                        .get(active_ix)
                        .and_then(|panel| self.document_for_panel(*panel))
                {
                    ids.push(id);
                }
            });
        }
        ids
    }

    pub(super) fn install_document_panel(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target = self
            .documents
            .get(self.active)
            .and_then(|document| self.pane_of(document.id, cx));
        let root = cx.entity();
        let panel = cx.new(|cx| DocumentPanel {
            id,
            root: root.downgrade(),
            focus: cx.focus_handle(),
            _subscription: cx.observe(&root, |_, _, cx| cx.notify()),
        });
        let panel_id = PanelId::from(panel.entity_id());
        self.panels.insert(id, panel.clone());
        let focus = panel.read(cx).focus.clone();
        let subscription = cx.on_focus_in(&focus, window, move |this, window, cx| {
            this.command_document(id, window, cx)
        });
        if let Some(index) = self.index_of(id) {
            self.documents[index]._subscriptions.push(subscription);
        }
        self.dock.update(cx, |area, cx| {
            area.add_panel_view(panel_handle(panel), DockPlacement::Center, None, window, cx);
            if let Some(node) = target {
                area.move_panel(
                    panel_id,
                    InsertTarget::Tabs {
                        node,
                        ix: None,
                        activate: true,
                    },
                    window,
                    cx,
                );
            }
        });
        self.sync_pane_membership(true, cx);
    }

    /// Changes command context without taking focus away from an editor, preview or agent input.
    pub(super) fn command_document(
        &mut self,
        id: DocumentId,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if self.active == index {
            return;
        }
        self.close_find(cx);
        self.active = index;
        self.expand_group_of(index);
        self.refresh_preview(cx);
        self.refresh_caret(cx);
        self.schedule_marks(true, cx);
        self.schedule_session(cx);
        cx.notify();
    }

    pub(super) fn move_to_new_pane(
        &mut self,
        id: DocumentId,
        down: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.pane_documents(id, cx).len() < 2 {
            return;
        }
        let (Some(panel), Some(node)) = (self.panel_id(id), self.pane_of(id, cx)) else {
            return;
        };
        if let Some(index) = self.index_of(id) {
            self.documents[index].group = None;
        }
        self.dock.update(cx, |area, cx| {
            area.move_panel(
                panel,
                InsertTarget::Split {
                    node,
                    placement: if down {
                        gpui_kit::base::Placement::Bottom
                    } else {
                        gpui_kit::base::Placement::Right
                    },
                    size: None,
                },
                window,
                cx,
            )
        });
        if let Some(index) = self.index_of(id) {
            self.activate(index, window, cx);
        }
    }

    pub(super) fn move_to_next_pane(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let nodes = self.pane_nodes(cx);
        let Some(current) = self
            .pane_of(id, cx)
            .and_then(|node| nodes.iter().position(|id| *id == node))
        else {
            return;
        };
        if nodes.len() < 2 {
            return;
        }
        let target = nodes[(current + 1) % nodes.len()];
        self.move_document_to(
            id,
            InsertTarget::Tabs {
                node: target,
                ix: None,
                activate: true,
            },
            window,
            cx,
        );
        if let Some(index) = self.index_of(id) {
            self.activate(index, window, cx);
        }
    }

    pub(super) fn move_document_to(
        &mut self,
        id: DocumentId,
        target: InsertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(panel) = self.panel_id(id) else {
            return;
        };
        let old = self.pane_of(id, cx);
        self.dock
            .update(cx, |area, cx| area.move_panel(panel, target, window, cx));
        if old != self.pane_of(id, cx)
            && let Some(index) = self.index_of(id)
        {
            self.documents[index].group = None;
        }
        self.forget_empty_groups();
        self.schedule_session(cx);
        cx.notify();
    }

    fn step_pane(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        let nodes = self.pane_nodes(cx);
        if nodes.is_empty() {
            return;
        }
        let current = self
            .pane_of(self.active_document().id, cx)
            .and_then(|node| nodes.iter().position(|id| *id == node))
            .unwrap_or(0);
        let next = (current + if forward { 1 } else { nodes.len() - 1 }) % nodes.len();
        let selected = self
            .dock
            .read(cx)
            .layout(DockPlacement::Center)
            .and_then(|tree| tree.find_node(nodes[next]))
            .and_then(|node| match node.kind() {
                PaneRef::Tabs { panels, active_ix } => panels.get(active_ix).copied(),
                _ => None,
            })
            .and_then(|panel| self.document_for_panel(panel));
        if let Some(index) = selected.and_then(|id| self.index_of(id)) {
            self.activate(index, window, cx);
        }
    }

    pub(super) fn on_move_pane_right(
        &mut self,
        _: &MoveToPaneRight,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to_new_pane(self.active_document().id, false, window, cx);
    }
    pub(super) fn on_move_pane_down(
        &mut self,
        _: &MoveToPaneDown,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to_new_pane(self.active_document().id, true, window, cx);
    }
    pub(super) fn on_move_next_pane(
        &mut self,
        _: &MoveToNextPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.move_to_next_pane(self.active_document().id, window, cx);
    }
    pub(super) fn on_next_pane(
        &mut self,
        _: &NextPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_pane(true, window, cx);
    }
    pub(super) fn on_previous_pane(
        &mut self,
        _: &PreviousPane,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.step_pane(false, window, cx);
    }
    pub(super) fn on_merge_panes(
        &mut self,
        _: &MergePanes,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(target) = self.pane_nodes(cx).first().copied() else {
            return;
        };
        let focused = self.active_document().id;
        let ids: Vec<_> = self
            .pane_nodes(cx)
            .into_iter()
            .flat_map(|node| self.documents_in_pane(node, cx))
            .collect();
        for id in ids {
            if let Some(panel) = self.panel_id(id) {
                self.dock.update(cx, |area, cx| {
                    area.move_panel(
                        panel,
                        InsertTarget::Tabs {
                            node: target,
                            ix: None,
                            activate: false,
                        },
                        window,
                        cx,
                    )
                });
            }
        }
        self.sync_pane_membership(true, cx);
        self.tabs_regrouped(cx);
        if let Some(index) = self.index_of(focused) {
            self.activate(index, window, cx);
        }
    }
}
