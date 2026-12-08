//! Restore only after the original document/editor entities have been recovered.
use super::super::FlexyPad;
use crate::{document::DocumentId, session};
use gpui_kit::component::dock::*;
use gpui_kit::*;

impl FlexyPad {
    pub(in crate::app) fn restore_dock(
        &mut self,
        snapshot: &session::SessionSnapshot,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ids: Vec<_> = self
            .documents
            .iter()
            .map(|document| document.id.0)
            .collect();
        let layout = session::dock::sanitize(snapshot.dock_layout.as_ref(), &ids)
            .and_then(|state| self.layout_from_state(&state.center, cx))
            .unwrap_or_else(|| {
                self.documents
                    .iter()
                    .fold(DockLayout::tabs(), |layout, document| {
                        let panel = self
                            .panels
                            .get(&document.id)
                            .expect("recovered panel")
                            .clone();
                        layout.panel_view(panel_handle(panel), cx)
                    })
            });
        self.dock
            .update(cx, |area, cx| area.set_center(layout, window, cx));
        // A damaged layout must not spread one colored group across independent panes.
        let mut owners = std::collections::HashMap::new();
        for node in self.pane_nodes(cx) {
            for id in self.documents_in_pane(node, cx) {
                if let Some(index) = self.index_of(id)
                    && let Some(group) = self.documents[index].group
                    && *owners.entry(group).or_insert(node) != node
                {
                    self.documents[index].group = None;
                }
            }
        }
        self.forget_empty_groups();
        self.sync_pane_membership(true, cx);
        if let Some(index) = snapshot
            .focused_document
            .and_then(|id| self.index_of(DocumentId(id)))
        {
            self.active = index;
        }
        if let Some(document) = self.documents.get(self.active)
            && let Some(panel) = self.panel_id(document.id)
        {
            self.dock
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        }
        self.normalize_pane_order(cx);
    }

    fn layout_from_state(&self, state: &PanelState, cx: &App) -> Option<DockLayout> {
        match &state.info {
            PanelInfo::Tabs { active_index } => {
                let mut layout = DockLayout::tabs().active_index(*active_index);
                for child in &state.children {
                    let id = DocumentId(session::dock::document_id(child)?);
                    layout = layout.panel_view(panel_handle(self.panels.get(&id)?.clone()), cx);
                }
                Some(layout)
            }
            PanelInfo::Stack { sizes, axis } => {
                let mut layout = if *axis == 0 {
                    DockLayout::h_split()
                } else {
                    DockLayout::v_split()
                };
                for (ix, child) in state.children.iter().enumerate() {
                    if let Some(child) = self.layout_from_state(child, cx) {
                        layout = layout.child(child, sizes.get(ix).copied());
                    }
                }
                Some(layout)
            }
            _ => None,
        }
    }
}
