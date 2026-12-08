//! Tab groups: creating, joining and leaving groups, hiding a group's tabs, and the group dialog.

use std::cell::Cell;
use std::rc::Rc;

use crate::i18n::{t, tr};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::DialogFooter,
    h_flex,
    input::{Input, InputState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::document::{Document, DocumentId};
use crate::tab_groups::{self, GroupColor, GroupId, TabGroup, TabItem};

/// What confirming the group dialog does.
#[derive(Clone, Copy)]
enum GroupTarget {
    /// Create a group that holds this tab.
    NewFor(DocumentId),
    Edit(GroupId),
}

/// Applies the group dialog; shared by the confirm button and the Enter key.
type DialogConfirm = Rc<dyn Fn(&mut Window, &mut App)>;

/// Content of the group dialog: the name field and the color swatches.
struct GroupForm {
    name: Entity<InputState>,
    color: GroupColor,
}

impl Render for GroupForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let (ring, transparent) = (cx.theme().foreground, cx.theme().transparent);
        let swatches: Vec<_> = GroupColor::ALL
            .into_iter()
            .enumerate()
            .map(|(index, color)| {
                let label = color.label();
                div()
                    .id(("group-color", index))
                    .size_7()
                    .p_0p5()
                    .rounded_full()
                    .border_2()
                    .border_color(if color == self.color {
                        ring
                    } else {
                        transparent
                    })
                    .cursor_pointer()
                    .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.color = color;
                        cx.notify();
                    }))
                    .child(div().size_full().rounded_full().bg(color.resolve(cx)))
            })
            .collect();
        v_flex()
            .gap_3()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(div().text_sm().child(tr("tab_groups.name")))
                    .child(Input::new(&self.name)),
            )
            .child(
                v_flex()
                    .gap_1p5()
                    .child(div().text_sm().child(tr("tab_groups.color")))
                    .child(h_flex().gap_1().children(swatches)),
            )
    }
}

impl FlexyPad {
    pub(super) fn group(&self, id: GroupId) -> Option<&TabGroup> {
        self.groups.iter().find(|group| group.id == id)
    }

    /// The tab is in a collapsed group, so the tab strip does not show it.
    pub(super) fn is_hidden(&self, index: usize) -> bool {
        self.documents[index]
            .group
            .and_then(|group| self.group(group))
            .is_some_and(|group| group.collapsed)
    }

    pub(super) fn strip_items(&self) -> Vec<TabItem> {
        let groups: Vec<Option<GroupId>> = self.documents.iter().map(|d| d.group).collect();
        tab_groups::strip_items(&groups, |id| {
            self.group(id).is_some_and(|group| group.collapsed)
        })
    }

    pub(super) fn expand_group_of(&mut self, index: usize) {
        let Some(id) = self
            .documents
            .get(index)
            .and_then(|document| document.group)
        else {
            return;
        };
        if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
            group.collapsed = false;
        }
    }

    /// The shown tab closest to `index`, preferring the right side.
    pub(super) fn nearest_visible(&self, index: usize) -> Option<usize> {
        let count = self.documents.len();
        (0..count)
            .flat_map(|distance| [Some(index + distance), index.checked_sub(distance)])
            .flatten()
            .filter(|&candidate| candidate < count)
            .find(|&candidate| !self.is_hidden(candidate))
    }

    pub(super) fn forget_empty_groups(&mut self) {
        let documents = &self.documents;
        self.groups
            .retain(|group| documents.iter().any(|d| d.group == Some(group.id)));
    }

    /// Reorders the tabs so that every group is one run, keeping the active document.
    pub(super) fn normalize_tabs(&mut self) {
        let active_id = self.documents.get(self.active).map(|document| document.id);
        let keys: Vec<_> = self.documents.iter().map(|d| (d.group, d.pinned)).collect();
        let mut slots: Vec<Option<Document>> = self.documents.drain(..).map(Some).collect();
        self.documents = tab_groups::normalized_order(&keys)
            .into_iter()
            .filter_map(|index| slots[index].take())
            .collect();
        self.forget_empty_groups();
        if let Some(id) = active_id {
            self.active = self.index_of(id).unwrap_or(0);
        }
    }

    /// Restores the group rules after tabs changed groups, places or pinning.
    pub(super) fn tabs_regrouped(&mut self, cx: &mut Context<Self>) {
        self.normalize_tabs();
        self.normalize_pane_order(cx);
        if self.is_hidden(self.active) {
            self.expand_group_of(self.active);
        }
        self.scroll_active_tab(cx);
        self.schedule_session(cx);
        cx.notify();
    }

    /// A new group without tabs; it is forgotten unless a tab joins it before the next regrouping.
    fn create_group(&mut self, name: String, color: GroupColor) -> GroupId {
        let id = GroupId(self.next_group_id);
        self.next_group_id += 1;
        self.groups.push(TabGroup {
            id,
            name,
            color,
            collapsed: false,
        });
        id
    }

    /// A group for the files opened from a dropped folder, in a color no group uses yet.
    pub(super) fn create_folder_group(&mut self, name: String) -> GroupId {
        let color = GroupColor::next_unused(self.groups.iter().map(|group| group.color));
        self.create_group(name, color)
    }

    pub(super) fn add_to_group(&mut self, id: DocumentId, group: GroupId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.documents[index].group = Some(group);
        self.tabs_regrouped(cx);
    }

    pub(super) fn remove_from_group(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        self.documents[index].group = None;
        self.tabs_regrouped(cx);
    }

    pub(super) fn ungroup(&mut self, group: GroupId, cx: &mut Context<Self>) {
        for document in &mut self.documents {
            if document.group == Some(group) {
                document.group = None;
            }
        }
        self.tabs_regrouped(cx);
    }

    /// Closes the group's tabs. Pinned tabs survive, as with other bulk closing: they leave
    /// the group and join the pinned tabs at the start of the bar.
    pub(super) fn close_group(
        &mut self,
        group: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut members = Vec::new();
        for document in &mut self.documents {
            if document.group == Some(group) {
                if document.pinned {
                    document.group = None;
                } else {
                    members.push(document.id);
                }
            }
        }
        self.tabs_regrouped(cx);
        self.close_where(|_, id| members.contains(&id), window, cx);
    }

    pub(super) fn toggle_group_collapsed(
        &mut self,
        id: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let collapsed = self.group(id).is_some_and(|group| !group.collapsed);
        self.set_group_collapsed(id, collapsed, window, cx);
    }

    pub(super) fn set_group_collapsed(
        &mut self,
        id: GroupId,
        collapsed: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(group) = self.groups.iter_mut().find(|group| group.id == id) else {
            return;
        };
        if group.collapsed == collapsed {
            return;
        }
        group.collapsed = collapsed;
        self.schedule_session(cx);
        cx.notify();
        for selected in self.visible_documents(cx) {
            let Some(index) = self.index_of(selected) else {
                continue;
            };
            if !self.is_hidden(index) {
                continue;
            }
            let next = self
                .pane_documents(selected, cx)
                .into_iter()
                .filter_map(|id| self.index_of(id))
                .find(|ix| !self.is_hidden(*ix));
            match next {
                Some(index) => self.activate(index, window, cx),
                None => {
                    self.active = index;
                    self.new_untitled(window, cx);
                }
            }
        }
    }

    pub(super) fn open_new_group_dialog(
        &mut self,
        id: DocumentId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_group_dialog(GroupTarget::NewFor(id), window, cx);
    }

    pub(super) fn open_edit_group_dialog(
        &mut self,
        group: GroupId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_group_dialog(GroupTarget::Edit(group), window, cx);
    }

    fn open_group_dialog(
        &mut self,
        target: GroupTarget,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let default_name = t!("tab_groups.default_name", number = self.groups.len() + 1);
        let (title, confirm, name, color) = match target {
            GroupTarget::NewFor(_) => (
                tr("tab_groups.new_group"),
                tr("tab_groups.create"),
                String::new(),
                GroupColor::next_unused(self.groups.iter().map(|group| group.color)),
            ),
            GroupTarget::Edit(id) => {
                let Some(group) = self.group(id) else {
                    return;
                };
                (
                    tr("tab_groups.edit_group"),
                    tr("common.save"),
                    group.name.clone(),
                    group.color,
                )
            }
        };
        let name_input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder(default_name.clone())
                .default_value(name)
        });
        let form = cx.new(|_| GroupForm {
            name: name_input.clone(),
            color,
        });
        let view = cx.entity();
        let apply: DialogConfirm = Rc::new({
            let form = form.clone();
            move |window, cx| {
                let form = form.read(cx);
                let typed = form.name.read(cx).value().trim().to_string();
                let name = if typed.is_empty() {
                    default_name.clone()
                } else {
                    typed
                };
                let color = form.color;
                view.update(cx, |this, cx| {
                    this.apply_group_dialog(target, name, color, window, cx)
                });
            }
        });
        let first_render = Cell::new(true);
        window.open_dialog(cx, move |dialog, window, cx| {
            if first_render.replace(false) {
                name_input.update(cx, |state, cx| {
                    state.focus(window, cx);
                    state.select_all(window, cx);
                });
            }
            let (on_enter, on_button) = (apply.clone(), apply.clone());
            dialog
                .title(title)
                .child(form.clone())
                .on_ok(move |_, window, cx| {
                    on_enter(window, cx);
                    true
                })
                .footer(
                    DialogFooter::new()
                        .child(
                            Button::new("cancel-group")
                                .label(tr("common.cancel"))
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(
                            Button::new("confirm-group")
                                .primary()
                                .label(confirm)
                                .on_click(move |_, window, cx| {
                                    window.close_dialog(cx);
                                    on_button(window, cx);
                                }),
                        ),
                )
        });
    }

    fn apply_group_dialog(
        &mut self,
        target: GroupTarget,
        name: String,
        color: GroupColor,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match target {
            GroupTarget::NewFor(id) => {
                let Some(index) = self.index_of(id) else {
                    return;
                };
                let group = self.create_group(name, color);
                self.documents[index].group = Some(group);
            }
            GroupTarget::Edit(id) => {
                if let Some(group) = self.groups.iter_mut().find(|group| group.id == id) {
                    group.name = name;
                    group.color = color;
                }
            }
        }
        self.tabs_regrouped(cx);
        self.focus_editor(window, cx);
    }
}
