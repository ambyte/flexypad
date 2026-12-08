//! Pane-local ordering and atomic colored-group transfers over Dock's layout operations.
use super::super::FlexyPad;
use crate::{
    document::DocumentId,
    tab_groups::{self, GroupId},
};
use gpui_kit::component::dock::*;
use gpui_kit::*;

impl FlexyPad {
    pub(in crate::app) fn normalize_pane_order(&mut self, cx: &mut Context<Self>) {
        let mut orders = Vec::new();
        for node in self.pane_nodes(cx) {
            let ids = self.documents_in_pane(node, cx);
            let keys: Vec<_> = ids
                .iter()
                .filter_map(|id| self.index_of(*id))
                .map(|ix| {
                    let document = &self.documents[ix];
                    (document.group, document.pinned)
                })
                .collect();
            let order = tab_groups::normalized_order(&keys)
                .into_iter()
                .map(|ix| ids[ix])
                .collect::<Vec<_>>();
            if order != ids {
                let selected = self
                    .visible_documents(cx)
                    .into_iter()
                    .find(|id| self.pane_of(*id, cx) == Some(node));
                orders.push((node, order, selected));
            }
        }
        if orders.is_empty() {
            return;
        }
        let area = self.dock.clone();
        let panels = self.panels.clone();
        // No window is retained. Deferred delivery avoids re-entering a Dock/group callback.
        cx.defer(move |cx| {
            let Some(handle) = cx.windows().first().copied() else {
                return;
            };
            _ = cx.update_window(handle, |_, window, cx| {
                area.update(cx, |area, cx| {
                    for (node, ids, selected) in orders {
                        for (ix, id) in ids.into_iter().enumerate() {
                            if let Some(panel) = panels.get(&id) {
                                area.move_panel(
                                    PanelId::from(panel.entity_id()),
                                    InsertTarget::Tabs {
                                        node,
                                        ix: Some(ix),
                                        activate: false,
                                    },
                                    window,
                                    cx,
                                );
                            }
                        }
                        if let Some(panel) = selected.and_then(|id| panels.get(&id)) {
                            area.select_panel(PanelId::from(panel.entity_id()), window, cx);
                        }
                    }
                });
            });
        });
    }

    pub(in crate::app) fn drop_document_on_tab(
        &mut self,
        drag: &DragPanel,
        target: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (Some(id), Some(node)) = (
            self.document_for_panel(drag.panel()),
            self.pane_of(target, cx),
        ) else {
            return;
        };
        if id == target {
            return;
        }
        let ix = self
            .documents_in_pane(node, cx)
            .iter()
            .position(|id| *id == target);
        let same_pane = self.pane_of(id, cx) == Some(node);
        let group = self
            .index_of(target)
            .and_then(|ix| self.documents[ix].group);
        self.move_document_to(
            id,
            InsertTarget::Tabs {
                node,
                ix,
                activate: true,
            },
            window,
            cx,
        );
        // An individual cross-pane transfer always leaves its former colored group.
        // A same-pane drop may join the group under the pointer.
        if same_pane && let Some(ix) = self.index_of(id) {
            self.documents[ix].group = group;
        }
        self.sync_pane_membership(true, cx);
        self.tabs_regrouped(cx);
        if let Some(ix) = self.index_of(id) {
            self.activate(ix, window, cx);
        }
    }

    pub(in crate::app) fn drop_group_on_tab(
        &mut self,
        group: GroupId,
        target: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(node) = self.pane_of(target, cx) else {
            return;
        };
        let ids = self.documents_in_pane(node, cx);
        let ix = ids.iter().position(|id| *id == target);
        self.transfer_group(
            group,
            InsertTarget::Tabs {
                node,
                ix,
                activate: false,
            },
            window,
            cx,
        );
    }

    pub(super) fn transfer_group(
        &mut self,
        group: GroupId,
        target: InsertTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let members: Vec<_> = self
            .pane_nodes(cx)
            .into_iter()
            .flat_map(|node| self.documents_in_pane(node, cx))
            .filter(|id| {
                self.index_of(*id)
                    .is_some_and(|ix| self.documents[ix].group == Some(group))
            })
            .collect();
        let Some(first) = members.first().copied() else {
            return;
        };
        let Some(panel) = self.panel_id(first) else {
            return;
        };
        // All edits finish in one foreground update; no intermediate frame or group ownership sync.
        self.dock
            .update(cx, |area, cx| area.move_panel(panel, target, window, cx));
        let Some(node) = self.pane_of(first, cx) else {
            return;
        };
        let first_ix = self
            .documents_in_pane(node, cx)
            .iter()
            .position(|id| *id == first)
            .unwrap_or(0);
        for (offset, id) in members.into_iter().enumerate().skip(1) {
            if let Some(panel) = self.panel_id(id) {
                self.dock.update(cx, |area, cx| {
                    area.move_panel(
                        panel,
                        InsertTarget::Tabs {
                            node,
                            ix: Some(first_ix + offset),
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
    }
}
