//! Defensive conversion of optional Dock metadata. Document recovery never depends on it.
use gpui_kit::component::dock::{DockAreaState, PanelInfo, PanelState};
use gpui_kit::px;
use std::collections::HashSet;

pub const DOCUMENT_PANEL: &str = "FlexyPadDocument";

pub fn document_id(state: &PanelState) -> Option<u64> {
    if state.panel_name != DOCUMENT_PANEL {
        return None;
    }
    match &state.info {
        PanelInfo::Panel(value) => value.get("document")?.as_u64(),
        _ => None,
    }
}

fn leaf(id: u64) -> PanelState {
    PanelState {
        info: PanelInfo::panel(serde_json::json!({"document": id})),
        ..PanelState::new(DOCUMENT_PANEL)
    }
}

fn clean(
    state: PanelState,
    valid: &HashSet<u64>,
    seen: &mut HashSet<u64>,
    depth: usize,
    budget: &mut usize,
) -> Option<PanelState> {
    if depth > 48 || *budget == 0 {
        return None;
    }
    *budget -= 1;
    if let Some(id) = document_id(&state) {
        return (valid.contains(&id) && seen.insert(id)).then(|| leaf(id));
    }
    if !matches!(
        state.info,
        PanelInfo::Tabs { .. } | PanelInfo::Stack { axis: 0..=1, .. }
    ) {
        return None;
    }
    let selected = match state.info {
        PanelInfo::Tabs { active_index } => state.children.get(active_index).and_then(document_id),
        _ => None,
    };
    let tabs = matches!(state.info, PanelInfo::Tabs { .. });
    let mut children: Vec<_> = state
        .children
        .into_iter()
        .filter(|child| {
            if tabs {
                document_id(child).is_some()
            } else {
                matches!(child.info, PanelInfo::Tabs { .. } | PanelInfo::Stack { .. })
            }
        })
        .filter_map(|child| clean(child, valid, seen, depth + 1, budget))
        .collect();
    if children.is_empty() {
        return None;
    }
    match state.info {
        PanelInfo::Tabs { active_index } => {
            children.retain(|child| document_id(child).is_some());
            if children.is_empty() {
                return None;
            }
            let active_index = selected
                .and_then(|id| {
                    children
                        .iter()
                        .position(|child| document_id(child) == Some(id))
                })
                .unwrap_or(active_index.min(children.len() - 1));
            Some(PanelState {
                panel_name: "TabPanel".into(),
                children,
                info: PanelInfo::tabs(active_index),
            })
        }
        PanelInfo::Stack { sizes, axis } if axis <= 1 => {
            // Removed slots change size coordinates; use balanced defaults rather than assign
            // a removed child's size to another recovered document.
            let sizes = if sizes.len() == children.len() {
                sizes
                    .into_iter()
                    .map(|size| {
                        let value = f32::from(size);
                        px(if value.is_finite() {
                            value.clamp(80., 16000.)
                        } else {
                            400.
                        })
                    })
                    .collect()
            } else {
                vec![]
            };
            Some(PanelState {
                panel_name: "StackPanel".into(),
                children,
                info: PanelInfo::Stack { sizes, axis },
            })
        }
        _ => None,
    }
}

fn append_first(state: &mut PanelState, orphans: &mut Vec<PanelState>) -> bool {
    if matches!(state.info, PanelInfo::Tabs { .. }) {
        state.children.append(orphans);
        return true;
    }
    state
        .children
        .iter_mut()
        .any(|child| append_first(child, orphans))
}

pub fn sanitize(value: Option<&serde_json::Value>, recovered: &[u64]) -> Option<DockAreaState> {
    let state: DockAreaState = serde_json::from_value(value?.clone()).ok()?;
    if state.version != Some(1) {
        return None;
    }
    let valid = recovered.iter().copied().collect();
    let mut seen = HashSet::new();
    let mut center = clean(state.center, &valid, &mut seen, 0, &mut 4096)?;
    let mut orphans = recovered
        .iter()
        .filter(|id| !seen.contains(id))
        .map(|id| leaf(*id))
        .collect();
    if !append_first(&mut center, &mut orphans) {
        return None;
    }
    Some(DockAreaState {
        version: Some(1),
        center,
        ..Default::default()
    })
}

pub fn snapshot(state: DockAreaState, restored: &[u64]) -> Option<serde_json::Value> {
    let value = serde_json::to_value(state).ok()?;
    serde_json::to_value(sanitize(Some(&value), restored)?).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn state(ids: &[u64], active: usize) -> serde_json::Value {
        serde_json::to_value(DockAreaState {
            version: Some(1),
            center: PanelState {
                panel_name: "TabPanel".into(),
                children: ids.iter().map(|id| leaf(*id)).collect(),
                info: PanelInfo::tabs(active),
            },
            ..Default::default()
        })
        .unwrap()
    }
    #[test]
    fn missing_duplicate_and_transient_panels_are_removed_orphans_appended() {
        let value = state(&[99, 2, 2, 3, 77], 3);
        let clean = sanitize(Some(&value), &[1, 2, 3]).unwrap();
        assert_eq!(
            clean
                .center
                .children
                .iter()
                .filter_map(document_id)
                .collect::<Vec<_>>(),
            vec![2, 3, 1]
        );
        assert_eq!(clean.center.info.active_index(), Some(1));
    }
    #[test]
    fn broken_and_future_layouts_are_ignored() {
        assert!(sanitize(Some(&serde_json::json!({"center": false})), &[1]).is_none());
        let mut value = state(&[1], 0);
        value["version"] = 2.into();
        assert!(sanitize(Some(&value), &[1]).is_none());
    }
    #[test]
    fn opaque_bad_layout_does_not_break_document_session() {
        let session: super::super::SessionSnapshot =
            serde_json::from_str(r#"{"dock_layout":{"bad":true},"next_id":15}"#).unwrap();
        assert_eq!(session.next_id, 15);
        assert!(sanitize(session.dock_layout.as_ref(), &[]).is_none());
    }
}
