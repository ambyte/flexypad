//! Tab commands: switching, reordering, pinning and closing tabs.

use crate::i18n::{t, tr};
use gpui_kit::component::{
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{CloseOtherTabs, CloseTab, NextTab, PreviousTab};
use crate::document::DocumentId;
use crate::files;
use crate::session;

impl FlexyPad {
    /// Explicit close of one tab; a pinned tab asks for confirmation first.
    pub(super) fn request_close(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if !self.documents[index].pinned {
            self.close_checked(id, window, cx);
            return;
        }
        let name = self.documents[index].title();
        self.activate(index, window, cx);
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let view = view.clone();
            dialog
                .title(tr("tabs.close_pinned_tab"))
                .child(t!("tabs.the_tab_is_pinned_close_it_anyway", name = name))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-close-pinned")
                                .label(tr("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-close-pinned")
                                .primary()
                                .label(tr("tabs.close"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    view.update(cx, |this, cx| this.close_checked(id, window, cx));
                                }),
                        ),
                )
        });
    }

    /// Close a tab, asking about unsaved changes (pinned state is not considered).
    fn close_checked(&mut self, id: DocumentId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        if !self.documents[index].dirty {
            self.remove_document(id, window, cx);
            return;
        }
        let name = self.documents[index].title();
        self.activate(index, window, cx);
        let view = cx.entity();
        window.open_dialog(cx, move |dialog, _, _| {
            let (save_view, discard_view) = (view.clone(), view.clone());
            dialog
                .title(tr("tabs.save_changes"))
                .child(t!("tabs.changes_to_will_be_lost_if_you_don", name = name))
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-close")
                                .label(tr("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("discard-close")
                                .label(tr("tabs.don_t_save"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    discard_view.update(cx, |this, cx| {
                                        this.remove_document(id, window, cx)
                                    });
                                }),
                        )
                        .child(
                            Button::new("save-close")
                                .primary()
                                .label(tr("common.save"))
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    save_view.update(cx, |this, cx| {
                                        this.save_document(id, false, true, window, cx)
                                    });
                                }),
                        ),
                )
        });
    }

    /// Drop the document without asking; the last tab is replaced by a new untitled one.
    pub(super) fn remove_document(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let pane = self.pane_documents(id, cx);
        let replacement = pane.iter().position(|held| *held == id).and_then(|ix| {
            pane.get(ix + 1)
                .or_else(|| ix.checked_sub(1).and_then(|ix| pane.get(ix)))
                .copied()
        });
        if let Some(panel) = self.panels.remove(&id) {
            self.dock
                .update(cx, |area, cx| area.remove_panel(panel, window, cx));
        }
        self.documents.remove(index);
        self.forget_empty_groups();
        session::remove_backup(id.0);
        if self.documents.is_empty() {
            self.new_untitled(window, cx);
            return;
        }
        let next = if index < self.active || self.active >= self.documents.len() {
            self.active.saturating_sub(1)
        } else {
            self.active
        };
        let next = replacement
            .and_then(|id| self.index_of(id))
            .unwrap_or(next)
            .min(self.documents.len() - 1);
        // Closing a tab does not open a collapsed group.
        let next = self.nearest_visible(next).unwrap_or(next);
        self.activate(next, window, cx);
    }

    /// Close every unpinned tab for which `close` returns true, given its position and id.
    pub(super) fn close_where(
        &mut self,
        close: impl Fn(usize, DocumentId) -> bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let targets: Vec<DocumentId> = self
            .documents
            .iter()
            .enumerate()
            .filter(|(index, document)| !document.pinned && close(*index, document.id))
            .map(|(_, document)| document.id)
            .collect();
        for id in targets {
            self.close_checked(id, window, cx);
        }
    }

    /// Pinned tabs survive bulk closing.
    pub(super) fn close_all(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.close_where(|_, _| true, window, cx);
    }

    pub(super) fn close_all_but(
        &mut self,
        keep: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane_documents(keep, cx);
        self.close_where(|_, id| id != keep && pane.contains(&id), window, cx);
    }

    /// Close every tab on one side of `id` (`left == true` for tabs before it).
    pub(super) fn close_side(
        &mut self,
        id: DocumentId,
        left: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pane = self.pane_documents(id, cx);
        let Some(pivot) = pane.iter().position(|held| *held == id) else {
            return;
        };
        self.close_where(
            |_, id| {
                pane.iter()
                    .position(|held| *held == id)
                    .is_some_and(|index| if left { index < pivot } else { index > pivot })
            },
            window,
            cx,
        );
    }

    /// Pinned tabs lead the bar, or their group when they are in one.
    pub(super) fn toggle_pin(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        // The stable reorder puts a newly pinned tab after the pinned ones and an unpinned
        // tab right after them.
        self.documents[index].pinned = !self.documents[index].pinned;
        self.tabs_regrouped(cx);
    }

    /// Open the file manager with the document's file selected.
    pub(super) fn reveal_in_folder(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(path) = self
            .index_of(id)
            .and_then(|index| self.documents[index].path.clone())
        else {
            return;
        };
        if let Err(error) = files::reveal_path(&path) {
            window.push_notification(t!("tabs.could_not_open_the_folder", error = error), cx);
        }
    }

    pub(super) fn copy_full_path(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if let Some(path) = self
            .index_of(id)
            .and_then(|index| self.documents[index].path.clone())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(path.display().to_string()));
        }
    }

    pub(super) fn on_close_tab(
        &mut self,
        _: &CloseTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = self.active_document().id;
        self.request_close(id, window, cx);
    }

    pub(super) fn on_close_others(
        &mut self,
        _: &CloseOtherTabs,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let keep = self.active_document().id;
        self.close_all_but(keep, window, cx);
    }

    pub(super) fn on_next_tab(&mut self, _: &NextTab, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.step_pane_tab(true, cx);
        self.activate(next, window, cx);
    }

    pub(super) fn on_previous_tab(
        &mut self,
        _: &PreviousTab,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let previous = self.step_pane_tab(false, cx);
        self.activate(previous, window, cx);
    }

    fn step_pane_tab(&self, forward: bool, cx: &App) -> usize {
        let ids: Vec<_> = self
            .pane_documents(self.active_document().id, cx)
            .into_iter()
            .filter_map(|id| self.index_of(id))
            .filter(|ix| !self.is_hidden(*ix))
            .collect();
        if ids.is_empty() {
            return self.active;
        }
        let current = ids.iter().position(|ix| *ix == self.active).unwrap_or(0);
        ids[(current + if forward { 1 } else { ids.len() - 1 }) % ids.len()]
    }
}
