//! Pane-local tab-strip snapshot, keyed by Dock membership and measured width.
use super::*;

impl TabStrip {
    pub(in crate::app) fn for_pane(
        app: &FlexyPad,
        pane: TabGroupContext,
        width: Pixels,
        scroll: ScrollHandle,
        cx: &App,
    ) -> Self {
        let ids = app.documents_in_pane(pane.node(), cx);
        let selected = ids.get(pane.active_ix()).copied();
        let mut items = Vec::new();
        let mut groups = Vec::new();
        let mut seen = std::collections::HashSet::new();
        for id in &ids {
            let Some(index) = app.index_of(*id) else {
                continue;
            };
            let document = &app.documents[index];
            if let Some(group) = document.group {
                if seen.insert(group)
                    && let Some(info) = app.group(group)
                {
                    let info = GroupInfo {
                        id: info.id,
                        name: info.name.clone().into(),
                        color: info.color,
                        collapsed: info.collapsed,
                        count: ids
                            .iter()
                            .filter(|id| {
                                app.index_of(**id)
                                    .is_some_and(|ix| app.documents[ix].group == Some(group))
                            })
                            .count(),
                    };
                    items.push(StripItem::Group(info.clone()));
                    groups.push(info);
                }
                if app.group(group).is_some_and(|group| group.collapsed) {
                    continue;
                }
            }
            items.push(StripItem::Tab(TabInfo {
                id: *id,
                title: document.title(),
                tooltip: document
                    .path
                    .as_ref()
                    .map(|path| path.display().to_string().into())
                    .unwrap_or_else(|| document.title()),
                has_path: document.path.is_some(),
                active: selected == Some(*id),
                dirty: document.dirty,
                pinned: document.pinned,
                group: document
                    .group
                    .and_then(|group| app.group(group))
                    .map(|group| (group.id, group.color)),
            }));
        }
        let selected = items
            .iter()
            .position(|item| matches!(item, StripItem::Tab(tab) if tab.active));
        Self {
            items,
            selected,
            groups,
            multiline: app.settings.multiline_tabs,
            width,
            pane: Unchanged(Some(pane)),
            pane_ids: ids,
            multiple_panes: app.pane_nodes(cx).len() > 1,
            language: app.settings.ui_language,
            scroll_x: f32::from(scroll.offset().x).to_bits(),
            scroll: Unchanged(scroll),
            rows: Unchanged(RefCell::new(None)),
        }
    }
}
