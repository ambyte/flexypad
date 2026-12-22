//! Actual editor entities, DockArea and application actions in a headless window.
use crate::app::tools::tests::fixture;
use gpui_kit::test::TestAppContextExt as _;
use gpui_kit::test::TestWindowExt as _;
use gpui_kit::{AppContext as _, TestAppContext};
use std::time::Duration;

#[gpui_kit::test]
async fn opening_file_replaces_pristine_tab_and_its_panel(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    let original = cx.update(|cx| view.read(cx).active_document().id);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let path = std::env::temp_dir().join(format!("flexypad-open-pane-{nonce}.txt"));
    std::fs::write(&path, "opened text").unwrap();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |root, cx| {
            root.open_paths(vec![path.clone()], window, cx)
        });
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(2), |_, cx| {
        view.read(cx).active_document().path.as_ref() == Some(&path)
    })
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |root, cx| {
            let document = root.active_document();
            assert_eq!(root.documents.len(), 1);
            assert_eq!(root.panels.len(), 1);
            assert!(root.panel_id(original).is_none());
            assert_eq!(root.pane_nodes(cx).len(), 1);
            assert_eq!(root.pane_documents(document.id, cx), vec![document.id]);
            assert_eq!(root.visible_documents(cx), vec![document.id]);
            assert_eq!(document.editor.read(cx).value().as_ref(), "opened text");
            root.session_task = None;
        });
        window.press("ctrl-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.documents.len(), 1);
            assert_eq!(root.panels.len(), 1);
            assert!(root.active_document().path.is_none());
            assert_eq!(root.visible_documents(cx), vec![root.active_document().id]);
            root.session_task = None;
        });
    });
    std::fs::remove_file(path).unwrap();
}

#[gpui_kit::test]
fn moving_dirty_document_preserves_entity_undo_and_pane_selection(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    let (first, editor) = cx.update(|cx| {
        let root = view.read(cx);
        (
            root.active_document().id,
            root.active_document().editor.clone(),
        )
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("unsaved first", cx);
        window.press("ctrl-n", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("second", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        view.update(cx, |root, cx| {
            assert_eq!(root.pane_nodes(cx).len(), 2);
            assert_eq!(root.visible_documents(cx).len(), 2);
            let ix = root.index_of(first).unwrap();
            assert_eq!(root.documents[ix].editor, editor);
            assert!(root.documents[ix].dirty);
            root.session_task = None;
        });
        window.press("f6", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).active_document().id, first);
        window.press("ctrl-z", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.active_document().editor, editor);
            assert_eq!(editor.read(cx).value().as_ref(), "");
            root.session_task = None;
        })
    });
}

#[gpui_kit::test]
fn cancel_close_keeps_dirty_pane_and_merge_does_not_copy_editors(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-n", cx);
        window.input("keep me", cx);
        window.press("ctrl-alt-down", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let editor = cx.update(|cx| view.read(cx).active_document().editor.clone());
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.click("cancel-close", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.pane_nodes(cx).len(), 2);
            assert_eq!(root.active_document().editor, editor);
            assert_eq!(editor.read(cx).value().as_ref(), "keep me");
            root.session_task = None;
            root.focus_editor(window, cx);
        });
        window.render_frame(cx);
        window.press("ctrl-alt-shift-m", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.pane_nodes(cx).len(), 1);
            assert_eq!(root.documents.len(), 2);
            assert_eq!(root.active_document().editor, editor);
            root.session_task = None;
        })
    });
}

#[gpui_kit::test]
fn closing_empty_source_pane_and_last_document_keeps_one_untitled(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-n", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(view.read(cx).pane_nodes(cx).len(), 1);
        window.press("ctrl-w", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.documents.len(), 1);
            assert_eq!(root.pane_nodes(cx).len(), 1);
            assert!(!root.active_document().dirty);
            assert!(root.active_document().path.is_none());
            root.session_task = None;
        })
    });
}

#[gpui_kit::test]
async fn clicking_a_visible_editor_routes_save_to_that_document(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    let first = cx.update(|cx| view.read(cx).active_document().id);
    let nonce = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let first_path = std::env::temp_dir().join(format!("flexypad-save-pane-{nonce}-a.txt"));
    let second_path = std::env::temp_dir().join(format!("flexypad-save-pane-{nonce}-b.txt"));
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("first pane", cx);
        window.press("ctrl-n", cx);
        window.input("second pane", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, _| {
            root.documents[0].path = Some(first_path.clone());
            root.documents[1].path = Some(second_path.clone());
            root.session_task = None;
        });
        window.render_frame(cx);
        window.click(("document-pane", first.0), cx);
        window.press("ctrl-s", cx);
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(2), |_, cx| {
        view.read(cx).saves_in_flight == 0
    })
    .await;
    cx.update(|cx| {
        view.update(cx, |root, _| {
            assert_eq!(root.active_document().id, first);
            assert!(!root.active_document().dirty);
            assert!(root.documents[1].dirty);
            root.session_task = None;
        })
    });
    assert_eq!(std::fs::read_to_string(&first_path).unwrap(), "first pane");
    assert!(!second_path.exists());
    std::fs::remove_file(first_path).unwrap();
}

#[gpui_kit::test]
fn pane_local_navigation_pins_and_group_transfer_use_dock_order(cx: &mut TestAppContext) {
    use crate::tab_groups::{GroupColor, GroupId, TabGroup};
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-n", cx);
        window.press("ctrl-n", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, cx| {
            let ids: Vec<_> = root.documents.iter().map(|document| document.id).collect();
            root.groups.push(TabGroup {
                id: GroupId(991),
                name: "Documents".into(),
                color: GroupColor::Green,
                collapsed: false,
            });
            for id in &ids[..2] {
                let ix = root.index_of(*id).unwrap();
                root.documents[ix].group = Some(GroupId(991));
            }
            root.toggle_pin(ids[1], cx);
            root.session_task = None;
        });
        window.render_frame(cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, cx| {
            let first = root
                .documents
                .iter()
                .find(|document| document.group == Some(GroupId(991)) && !document.pinned)
                .unwrap()
                .id;
            let pinned = root
                .documents
                .iter()
                .find(|document| document.pinned)
                .unwrap()
                .id;
            assert_eq!(root.pane_documents(first, cx), vec![pinned, first]);
            let target = root.active_document().id;
            root.drop_group_on_tab(GroupId(991), target, window, cx);
            assert_eq!(root.pane_nodes(cx).len(), 1);
            assert!(
                root.documents
                    .iter()
                    .filter(|document| document.group == Some(GroupId(991)))
                    .count()
                    == 2
            );
            root.session_task = None;
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |root, _| root.session_task = None));
}

#[gpui_kit::test]
fn restoring_layout_links_existing_editors_without_recreating_them(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("ctrl-n", cx);
        window.press("ctrl-alt-down", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |root, cx| {
            let editors: Vec<_> = root
                .documents
                .iter()
                .map(|document| document.editor.clone())
                .collect();
            let focused = root.active_document().id;
            let (_, snapshot) = root.collect_pending(cx);
            let json = serde_json::to_string(&snapshot).unwrap();
            let snapshot = serde_json::from_str(&json).unwrap();
            root.restore_dock(&snapshot, window, cx);
            assert_eq!(root.pane_nodes(cx).len(), 2);
            assert_eq!(root.active_document().id, focused);
            assert_eq!(
                root.documents
                    .iter()
                    .map(|document| document.editor.clone())
                    .collect::<Vec<_>>(),
                editors
            );
            root.session_task = None;
        });
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| view.update(cx, |root, _| root.session_task = None));
}

#[gpui_kit::test]
fn native_dock_drag_moves_a_dirty_editor_and_collapses_empty_source(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("left", cx);
        window.press("ctrl-n", cx);
        window.input("right", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    let (id, editor) = cx.update(|cx| {
        let document = view.read(cx).active_document();
        (document.id, document.editor.clone())
    });
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        let first = view
            .read(cx)
            .documents
            .iter()
            .find(|document| document.id != id)
            .unwrap()
            .id;
        let from = window.find(("tab-title", id.0)).bounds().center();
        let to = window.find(("document-pane", first.0)).bounds().center();
        window.drag(from, to, cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            assert_eq!(root.pane_nodes(cx).len(), 1);
            assert_eq!(root.active_document().id, id);
            assert_eq!(root.active_document().editor, editor);
            assert_eq!(editor.read(cx).value().as_ref(), "right");
            assert!(root.active_document().dirty);
            root.session_task = None;
        })
    });
}

#[gpui_kit::test]
fn dirty_backups_recover_before_new_or_broken_layout_is_applied(cx: &mut TestAppContext) {
    use crate::session::{self, SessionEntry, SessionSnapshot};
    use gpui_kit::component::dock::{DockAreaState, DockLayout, PanelInfo, PanelState};
    let (handle, view) = fixture(cx);
    let entries: Vec<SessionEntry> = [90101, 90102].into_iter().map(|id| serde_json::from_value(serde_json::json!({
        "id":id,"path":null,"untitled_number":id,"encoding":"Utf8","line_ending":"Lf","language":"text","dirty":true,"caret":3
    })).unwrap()).collect();
    let tabs = |id| PanelState {
        panel_name: "TabPanel".into(),
        children: vec![PanelState {
            info: PanelInfo::panel(serde_json::json!({"document":id})),
            ..PanelState::new(session::dock::DOCUMENT_PANEL)
        }],
        info: PanelInfo::tabs(0),
    };
    let layout = serde_json::to_value(DockAreaState {
        version: Some(1),
        center: PanelState {
            panel_name: "StackPanel".into(),
            children: vec![tabs(90101), tabs(90102)],
            info: PanelInfo::Stack {
                sizes: vec![],
                axis: 0,
            },
        },
        ..Default::default()
    })
    .unwrap();
    for (layout, count) in [
        (Some(layout), 2),
        (Some(serde_json::json!({"broken":true})), 1),
        (None, 1),
    ] {
        session::write_backup(90101, "recovered left");
        session::write_backup(90102, "recovered right");
        cx.update_window(handle, |_, window, cx| {
            view.update(cx, |root, cx| {
                root.documents.clear();
                root.panels.clear();
                root.panel_panes.clear();
                root.active = 0;
                root.dock.update(cx, |area, cx| {
                    area.set_center(DockLayout::tabs(), window, cx)
                });
                root.restore_snapshot(
                    SessionSnapshot {
                        entries: entries.clone(),
                        active: 1,
                        next_id: 90103,
                        focused_document: Some(90102),
                        dock_layout: layout,
                        ..Default::default()
                    },
                    window,
                    cx,
                );
                assert_eq!(root.documents.len(), 2);
                assert_eq!(root.panels.len(), 2);
                assert_eq!(root.pane_nodes(cx).len(), count);
                assert!(root.documents.iter().all(|document| document.dirty));
                assert_eq!(root.active_document().id.0, 90102);
                assert_eq!(
                    root.active_document().editor.read(cx).value().as_ref(),
                    "recovered right"
                );
                root.session_task = None;
            });
        })
        .unwrap();
        cx.run_until_parked();
        cx.update(|cx| view.update(cx, |root, _| root.session_task = None));
    }
    session::remove_backup(90101);
    session::remove_backup(90102);
}

#[gpui_kit::test]
async fn comparisons_stay_with_their_source_pane_and_are_not_restored(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("left", cx);
        window.press("ctrl-n", cx);
        window.input("right", cx);
        window.press("ctrl-n", cx);
        window.press("ctrl-alt-right", cx);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.press("f6", cx);
        window.press("ctrl-alt-d", cx);
        window.press("f6", cx);
    })
    .unwrap();
    cx.wait_for(handle, Duration::from_secs(2), |_, cx| {
        view.read(cx)
            .documents
            .iter()
            .any(|document| document.diff.is_some())
    })
    .await;
    cx.update(|cx| {
        view.update(cx, |root, cx| {
            let diff = root
                .documents
                .iter()
                .find(|document| document.diff.is_some())
                .unwrap();
            let id = diff.id;
            assert_eq!(
                root.pane_of(id, cx),
                root.pane_of(diff.diff.as_ref().unwrap().right, cx)
            );
            let (_, snapshot) = root.collect_pending(cx);
            assert_eq!(snapshot.entries.len(), 3);
            assert!(!snapshot.entries.iter().any(|entry| entry.id == id.0));
            let layout = crate::session::dock::sanitize(
                snapshot.dock_layout.as_ref(),
                &snapshot
                    .entries
                    .iter()
                    .map(|entry| entry.id)
                    .collect::<Vec<_>>(),
            )
            .unwrap();
            fn ids(state: &gpui_kit::component::dock::PanelState, result: &mut Vec<u64>) {
                if let Some(id) = crate::session::dock::document_id(state) {
                    result.push(id);
                }
                for child in &state.children {
                    ids(child, result);
                }
            }
            let mut restored = Vec::new();
            ids(&layout.center, &mut restored);
            assert_eq!(restored.len(), 3);
            assert!(!restored.contains(&id.0));
            root.session_task = None;
        })
    });
}
