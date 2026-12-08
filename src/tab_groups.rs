//! Tab groups: named, colored runs of tabs, and the order rule that keeps each group together.

use std::collections::HashSet;

use gpui_kit::component::ActiveTheme as _;
use gpui_kit::{App, Hsla};
use serde::{Deserialize, Serialize};

use crate::i18n::tr;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GroupId(pub u64);

/// A group color is a role resolved against the current theme, so it follows light and dark modes.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum GroupColor {
    #[default]
    Blue,
    Cyan,
    Green,
    Yellow,
    Red,
    Magenta,
    Gray,
}

impl GroupColor {
    pub const ALL: [GroupColor; 7] = [
        GroupColor::Blue,
        GroupColor::Cyan,
        GroupColor::Green,
        GroupColor::Yellow,
        GroupColor::Red,
        GroupColor::Magenta,
        GroupColor::Gray,
    ];

    pub fn label(self) -> &'static str {
        match self {
            GroupColor::Blue => tr("tab_groups.color_blue"),
            GroupColor::Cyan => tr("tab_groups.color_cyan"),
            GroupColor::Green => tr("tab_groups.color_green"),
            GroupColor::Yellow => tr("tab_groups.color_yellow"),
            GroupColor::Red => tr("tab_groups.color_red"),
            GroupColor::Magenta => tr("tab_groups.color_magenta"),
            GroupColor::Gray => tr("tab_groups.color_gray"),
        }
    }

    pub fn resolve(self, cx: &App) -> Hsla {
        let theme = cx.theme();
        match self {
            GroupColor::Blue => theme.blue,
            GroupColor::Cyan => theme.cyan,
            GroupColor::Green => theme.green,
            GroupColor::Yellow => theme.yellow,
            GroupColor::Red => theme.red,
            GroupColor::Magenta => theme.magenta,
            GroupColor::Gray => theme.muted_foreground,
        }
    }

    /// The first color of the palette no group uses yet, so new groups differ.
    pub fn next_unused(used: impl IntoIterator<Item = GroupColor>) -> GroupColor {
        let used: Vec<GroupColor> = used.into_iter().collect();
        GroupColor::ALL
            .into_iter()
            .find(|color| !used.contains(color))
            .unwrap_or_default()
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TabGroup {
    pub id: GroupId,
    pub name: String,
    pub color: GroupColor,
    /// The group's tabs are hidden from the tab strip (the sidebar still lists them).
    #[serde(default)]
    pub collapsed: bool,
}

/// One element of the tab strip.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TabItem {
    /// The header tab in front of a group's tabs.
    Group(GroupId),
    /// A document tab, by its index in the document list.
    Document(usize),
}

/// The order that keeps every group together, given each tab's group and pinned flag:
/// pinned tabs outside groups come first, then the other tabs, where each group is one run
/// at the place of its first tab and its pinned tabs lead the run. Returns the old indices in
/// their new order; tabs keep their relative order otherwise.
pub fn normalized_order(tabs: &[(Option<GroupId>, bool)]) -> Vec<usize> {
    let mut order: Vec<usize> = (0..tabs.len())
        .filter(|&index| tabs[index] == (None, true))
        .collect();
    let mut placed = HashSet::new();
    for (index, &(group, pinned)) in tabs.iter().enumerate() {
        match group {
            None if !pinned => order.push(index),
            Some(group) if placed.insert(group) => {
                let members =
                    || (0..tabs.len()).filter(move |&member| tabs[member].0 == Some(group));
                order.extend(members().filter(|&member| tabs[member].1));
                order.extend(members().filter(|&member| !tabs[member].1));
            }
            _ => {}
        }
    }
    order
}

/// The tab strip for tabs in normalized order: a header before the first tab of each group,
/// and no tabs of collapsed groups.
pub fn strip_items(
    groups: &[Option<GroupId>],
    collapsed: impl Fn(GroupId) -> bool,
) -> Vec<TabItem> {
    let mut items = Vec::with_capacity(groups.len());
    let mut previous = None;
    for (index, &group) in groups.iter().enumerate() {
        if let Some(group) = group
            && previous != Some(group)
        {
            items.push(TabItem::Group(group));
        }
        previous = group;
        if group.is_none_or(|group| !collapsed(group)) {
            items.push(TabItem::Document(index));
        }
    }
    items
}

#[cfg(test)]
mod tests {
    use super::*;

    const A: Option<GroupId> = Some(GroupId(1));
    const B: Option<GroupId> = Some(GroupId(2));

    #[core::prelude::v1::test]
    fn pinned_tabs_outside_groups_lead_the_strip() {
        let order = normalized_order(&[(None, false), (None, true), (A, true), (None, true)]);
        assert_eq!(order, vec![1, 3, 0, 2]);
    }

    #[core::prelude::v1::test]
    fn a_group_gathers_at_its_first_tab_with_pinned_tabs_first() {
        let order = normalized_order(&[(A, false), (None, false), (A, true), (B, false)]);
        assert_eq!(order, vec![2, 0, 1, 3]);
    }

    #[core::prelude::v1::test]
    fn normalized_order_is_stable() {
        let tabs = [
            (None, true),
            (A, true),
            (A, false),
            (None, false),
            (B, false),
        ];
        assert_eq!(normalized_order(&tabs), vec![0, 1, 2, 3, 4]);
    }

    #[core::prelude::v1::test]
    fn a_tab_leaving_the_middle_of_a_group_lands_after_it() {
        let order = normalized_order(&[(A, false), (None, false), (A, false)]);
        assert_eq!(order, vec![0, 2, 1]);
    }

    #[core::prelude::v1::test]
    fn strip_puts_a_header_before_each_group() {
        let items = strip_items(&[None, A, A, B], |_| false);
        assert_eq!(
            items,
            vec![
                TabItem::Document(0),
                TabItem::Group(GroupId(1)),
                TabItem::Document(1),
                TabItem::Document(2),
                TabItem::Group(GroupId(2)),
                TabItem::Document(3),
            ]
        );
    }

    #[core::prelude::v1::test]
    fn collapsed_group_keeps_only_its_header() {
        let items = strip_items(&[A, A, None], |group| group == GroupId(1));
        assert_eq!(
            items,
            vec![TabItem::Group(GroupId(1)), TabItem::Document(2)]
        );
    }

    #[core::prelude::v1::test]
    fn new_groups_take_unused_colors() {
        assert_eq!(GroupColor::next_unused([]), GroupColor::Blue);
        assert_eq!(
            GroupColor::next_unused([GroupColor::Blue, GroupColor::Cyan]),
            GroupColor::Green
        );
        assert_eq!(GroupColor::next_unused(GroupColor::ALL), GroupColor::Blue);
    }
}
