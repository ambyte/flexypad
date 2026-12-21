//! Headless integration coverage of the production view, menu and async handlers.

use super::{file_size, text_counts};
use crate::actions::{ComputeHash, ShowDocumentProperties, TransformText};
use crate::app::{CaretInfo, FlexyPad, region::Region};
use crate::hashes::Algorithm;
use crate::i18n::{t, tr};
use crate::settings::Settings;
use crate::text_tools::{CASE_TRANSFORMS, LINE_TRANSFORMS, Transform};
use gpui_kit::component::{Theme, ThemeMode, command::CommandState, input::InputState};
use gpui_kit::test::{
    TestAppContextExt as _, TestEventExt as _, TestQueryExt as _, TestWindowExt as _,
};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Bounds, ClipboardItem, Context, Entity, KeyBinding,
    MouseButton, TestAppContext, Window, WindowBounds, WindowOptions, px, size,
};

/// Deliberately do not call FlexyPad::new: it restores the user's session, polls
/// files, migrates AI configuration and starts a network update request.
pub(in crate::app) fn fixture(cx: &mut TestAppContext) -> (AnyWindowHandle, Entity<FlexyPad>) {
    let opening = cx.update(|cx| {
        gpui_kit::init(cx);
        cx.set_reduce_motion(true);
        crate::actions::bind_keys(cx);
        cx.bind_keys([
            KeyBinding::new("ctrl-alt-u", TransformText(Transform::Upper), None),
            KeyBinding::new("ctrl-alt-p", ShowDocumentProperties, None),
            KeyBinding::new(
                "ctrl-alt-h",
                ComputeHash {
                    algorithm: Algorithm::Sha256,
                    from_file: false,
                },
                None,
            ),
        ]);
        gpui_kit::open_window(
            WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                    Default::default(),
                    size(px(1100.), px(850.)),
                ))),
                ..Default::default()
            },
            cx,
            |window, cx| cx.new(|cx| isolated_app(window, cx)),
        )
    });
    crate::app::finish_opening_test_window(cx, opening).expect("open tools test window")
}

fn isolated_app(window: &mut Window, cx: &mut Context<FlexyPad>) -> FlexyPad {
    let app = cx.entity();
    let mut view = FlexyPad {
        documents: Vec::new(),
        dock: crate::app::dock::new_area(app.downgrade(), window, cx),
        panels: std::collections::HashMap::new(),
        panel_panes: std::collections::HashMap::new(),
        pane_scrolls: std::collections::HashMap::new(),
        active: 0,
        next_id: 1,
        groups: Vec::new(),
        next_group_id: 1,
        settings: Settings::default(),
        focus_handle: cx.focus_handle(),
        sidebar: cx.new(|cx| Region::new(&app, cx)),
        go_to_line_input: cx.new(|cx| InputState::new(window, cx)),
        language_picker: cx.new(|cx| CommandState::new(window, cx)),
        encoding_picker: cx.new(|cx| CommandState::new(window, cx)),
        search_panel: None,
        caret: CaretInfo::default(),
        session_task: None,
        session_write: None,
        marks_task: None,
        preview_task: None,
        update_task: None,
        tools_task: None,
        update_requested: false,
        _external_task: None,
        saves_in_flight: 0,
        #[cfg(feature = "ai")]
        ai: cx.new(|_| crate::app::agent_settings::AiStore::from_settings(Default::default())),
        _subscriptions: Vec::new(),
    };
    let subscription = cx.subscribe_in(&view.dock, window, |this, _, event, window, cx| {
        this.dock_event(event, window, cx)
    });
    view._subscriptions.push(subscription);
    view.new_untitled(window, cx);
    view.session_task = None;
    view
}

/// Only drain runnable work, never advance test time: the normal 800 ms session
/// debounce must not fire. Cancel it after editor events and async completion.
fn settle(cx: &mut TestAppContext, view: &Entity<FlexyPad>) {
    cx.run_until_parked();
    cx.update(|cx| {
        view.update(cx, |view, _| {
            view.session_task = None;
            assert!(view.tools_task.is_none(), "tools worker must finish");
            assert!(view.update_task.is_none());
            assert!(view._external_task.is_none());
        })
    });
}

fn click_label(window: &mut Window, label: &str, cx: &mut App) {
    // An open submenu shares its accessible name with the item that opens it.
    let mut items = window
        .find_all_by_label(label)
        .into_iter()
        .filter(|element| element.role() != Some(gpui_kit::Role::Menu));
    let target = items.next().expect("menu target exists");
    assert!(items.next().is_none(), "ambiguous menu target: {label}");
    assert!(target.visible(), "menu target is visible: {label}");
    let position = target.bounds().center();
    window.pointer_down(position, MouseButton::Left, cx);
    window.pointer_up(position, MouseButton::Left, cx);
}

fn text(view: &Entity<FlexyPad>, cx: &App) -> String {
    view.read(cx)
        .active_document()
        .editor
        .read(cx)
        .value()
        .to_string()
}

#[gpui_kit::test]
fn find_always_uses_document_selection_from_shortcut_and_toolbar(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    let select = |range: std::ops::Range<usize>, window: &mut Window, cx: &mut App| {
        view.update(cx, |view, cx| {
            view.active_document().editor.update(cx, |editor, cx| {
                editor.set_selected_range(range, cx);
            });
            view.focus_editor(window, cx);
        });
    };
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("Первое Второе", cx);
        select(0..12, window, cx);
        window.press("ctrl-f", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-query").value(), Some("Первое"));
        select(13..25, window, cx);
        window.click("tool-find", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-query").value(), Some("Второе"));
        select(0..12, window, cx);
        window.press("ctrl-f", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-query").value(), Some("Первое"));
        select(0..0, window, cx);
        window.press("ctrl-f", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(window.find("search-query").value(), Some("Первое"));
    })
    .unwrap();
}

#[gpui_kit::test]
async fn unicode_find_replace_through_panel_and_undo(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("Кот КОТ кот котик", cx);
        window.press("ctrl-f", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert!(window.find("search-query").visible());
        window.input("кот", cx);
        window.click("search-word", cx);
    })
    .unwrap();
    cx.wait_for(handle, std::time::Duration::from_secs(2), |window, _| {
        window.find("search-next").disabled() != Some(true)
    })
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.click("search-query", cx);
        window.press("enter", cx);
        let editor = view.read(cx).active_document().editor.read(cx);
        assert_eq!(
            editor.text().slice(editor.selected_range()).to_string(),
            "Кот"
        );
        window.press("enter", cx);
        let editor = view.read(cx).active_document().editor.read(cx);
        assert_eq!(
            editor.text().slice(editor.selected_range()).to_string(),
            "КОТ"
        );
        window.click("search-case", cx);
    })
    .unwrap();
    cx.wait_for(handle, std::time::Duration::from_secs(2), |window, _| {
        window.find("search-next").disabled() != Some(true)
    })
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.click("search-next", cx);
        let editor = view.read(cx).active_document().editor.read(cx);
        assert_eq!(
            editor.text().slice(editor.selected_range()).to_string(),
            "кот"
        );
        window.click("search-case", cx);
        window.press("ctrl-h", cx);
    })
    .unwrap();
    cx.wait_for(handle, std::time::Duration::from_secs(2), |window, _| {
        window.try_find("search-replacement").is_some()
            && window.find("search-replace-all").disabled() != Some(true)
    })
    .await;
    cx.update_window(handle, |_, window, cx| {
        window.click("search-replacement", cx);
        window.input("пёс", cx);
        window.click("search-replace-all", cx);
    })
    .unwrap();
    cx.wait_for(handle, std::time::Duration::from_secs(2), |_, cx| {
        text(&view, cx) == "пёс пёс пёс котик"
    })
    .await;
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        assert!(view.read(cx).active_document().dirty);
        window.click("search-query", cx);
        window.press("escape", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        assert!(view.read(cx).search_panel.is_none());
        window.press("ctrl-z", cx);
        assert_eq!(text(&view, cx), "Кот КОТ кот котик");
    })
    .unwrap();
    settle(cx, &view);
}

#[gpui_kit::test]
async fn find_single_replacement_progress_and_invalid_regex_in_both_themes(
    cx: &mut TestAppContext,
) {
    let (handle, view) = fixture(cx);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(handle, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            view.update(cx, |view, cx| {
                view.active_document().editor.update(cx, |editor, cx| {
                    editor.set_value("Кот кот КОТ", window, cx);
                    editor.set_selected_range(0..0, cx);
                });
                view.focus_editor(window, cx);
            });
            window.render_frame(cx);
            window.press("ctrl-h", cx);
        })
        .unwrap();
        settle(cx, &view);
        cx.update_window(handle, |_, window, cx| {
            window.input("кот", cx);
            window.click("search-replacement", cx);
            window.input("я", cx);
        })
        .unwrap();
        for expected in ["я кот КОТ", "я я КОТ"] {
            cx.wait_for(handle, std::time::Duration::from_secs(2), |window, _| {
                window.find("search-replace-one").disabled() != Some(true)
            })
            .await;
            cx.update_window(handle, |_, window, cx| {
                window.click("search-replace-one", cx)
            })
            .unwrap();
            cx.wait_for(handle, std::time::Duration::from_secs(2), |_, cx| {
                text(&view, cx) == expected
            })
            .await;
        }
        cx.update_window(handle, |_, window, cx| {
            window.click("search-query", cx);
            window.press("ctrl-a", cx);
            window.input("[", cx);
            window.click("search-regex", cx);
        })
        .unwrap();
        // Invalid regex cannot replace text. Switching tabs releases the old panel and worker.
        cx.update_window(handle, |_, window, cx| {
            window.click("search-replace-all", cx);
            assert_eq!(text(&view, cx), "я я КОТ");
            window.press("ctrl-n", cx);
        })
        .unwrap();
        settle(cx, &view);
        cx.update(|cx| {
            assert!(view.read(cx).search_panel.is_none());
            assert_eq!(text(&view, cx), "");
        });
    }
}

#[gpui_kit::test]
fn selection_transform_via_menu_is_undoable_and_preserves_surroundings(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("Keep mixed tail", cx);
        // Select "mixed" with real keyboard navigation.
        window.press("home", cx);
        for _ in 0..5 {
            window.press("right", cx);
        }
        for _ in 0..5 {
            window.press("shift-right", cx);
        }
        assert_eq!(
            view.read(cx)
                .active_document()
                .editor
                .read(cx)
                .selected_range(),
            5..10
        );
        window.click("menu-tools", cx);
        click_label(window, tr("tools.case"), cx);
        click_label(window, tr("tools.upper"), cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(text(&view, cx), "Keep MIXED tail");
        assert!(view.read(cx).active_document().dirty);
        assert_eq!(
            view.read(cx)
                .active_document()
                .editor
                .read(cx)
                .selected_range(),
            5..10
        );
        window.press("ctrl-z", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update(|cx| assert_eq!(text(&view, cx), "Keep mixed tail"));
}

#[gpui_kit::test]
fn no_selection_transform_uses_whole_document_through_keyboard(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("one\ntwo", cx);
        assert!(
            view.read(cx)
                .active_document()
                .editor
                .read(cx)
                .selected_range()
                .is_empty()
        );
        window.press("ctrl-alt-u", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        assert_eq!(text(&view, cx), "ONE\nTWO");
        window.press("ctrl-z", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update(|cx| assert_eq!(text(&view, cx), "one\ntwo"));
}

#[gpui_kit::test]
fn pending_transform_does_not_overwrite_changed_text_or_selection(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    for change_text in [false, true] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("mixed", cx);
            window.press("ctrl-a", cx);
            // Synchronous dispatch through the rendered window focus path lets
            // us mutate the input before yielding to the background executor.
            // Calling the handler directly would bypass action routing.
            view.read(cx).action_focus(cx).dispatch_action(
                &TransformText(Transform::Upper),
                window,
                cx,
            );
            assert!(view.read(cx).tools_task.is_some());
            if change_text {
                window.input("newer", cx);
            } else {
                window.press("right", cx);
            }
        })
        .unwrap();
        settle(cx, &view);
        cx.update(|cx| {
            assert_eq!(text(&view, cx), if change_text { "newer" } else { "mixed" });
            assert!(
                view.read(cx)
                    .active_document()
                    .editor
                    .read(cx)
                    .selected_range()
                    .is_empty()
            );
        });
    }
}

#[gpui_kit::test]
fn selection_hash_copy_and_escape_restore_editor_in_both_themes(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update_window(handle, |_, window, cx| {
            Theme::change(mode, Some(window), cx);
            window.render_frame(cx);
            window.press("ctrl-a", cx);
            window.input("abc", cx);
            window.press("ctrl-a", cx);
            window.press("ctrl-alt-h", cx);
        })
        .unwrap();
        settle(cx, &view);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("copy-hash").visible());
            window.click("copy-hash", cx);
            assert_eq!(
                cx.read_from_clipboard().and_then(|item| item.text()),
                Some("ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad".into())
            );
            assert_eq!(text(&view, cx), "abc");
            window.press("escape", cx);
        })
        .unwrap();
        settle(cx, &view);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("copy-hash").is_none());
            assert!(view.read(cx).action_focus(cx).is_focused(window));
            window.input("z", cx);
            assert_eq!(
                text(&view, cx),
                "z",
                "typing returns to the selected editor text"
            );
        })
        .unwrap();
        settle(cx, &view);
    }
}

#[gpui_kit::test]
fn properties_distinguish_untitled_and_saved_disk_metadata(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        window.input("Hello мир\n", cx);
        window.click("menu-tools", cx);
        click_label(window, tr("tools.file_system"), cx);
        cx.write_to_clipboard(ClipboardItem::new_string("untouched".into()));
        for key in [
            "tools.terminal",
            "tab_bar.open_containing_folder",
            "tab_bar.copy_full_path",
            "tools.copy_name",
            "tools.copy_folder",
            "tools.copy_unc",
            "tools.open_default",
            "tools.run",
        ] {
            click_label(window, tr(key), cx);
            assert!(
                window.find_by_label(tr(key)).visible(),
                "disabled item must not dismiss menu: {key}"
            );
            assert!(view.read(cx).tools_task.is_none());
            assert_eq!(
                cx.read_from_clipboard()
                    .and_then(|item| item.text())
                    .as_deref(),
                Some("untouched")
            );
        }
        // A disabled file command must not copy or launch anything.
        click_label(window, tr("tools.copy_name"), cx);
        assert!(view.read(cx).tools_task.is_none());
        click_label(window, tr("tools.properties"), cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("tools.size").label(),
            Some(tr("tools.unavailable"))
        );
        assert_eq!(window.find("tools.line_count").label(), Some("2"));
        assert_eq!(window.find("tools.word_count").label(), Some("2"));
        assert_eq!(window.find("tools.char_count").label(), Some("10"));
        window.press("escape", cx);
    })
    .unwrap();
    settle(cx, &view);

    let path = std::env::temp_dir().join(format!("flexypad-tools-ui-{}.txt", std::process::id()));
    std::fs::write(&path, vec![b'x'; 1536]).expect("write isolated metadata fixture");
    cx.update_window(handle, |_, window, cx| {
        view.update(cx, |view, cx| {
            view.documents[0].path = Some(path.clone());
            cx.notify();
        });
        window.render_frame(cx);
        window.press("ctrl-alt-p", cx);
    })
    .unwrap();
    settle(cx, &view);
    cx.update_window(handle, |_, window, cx| {
        window.render_frame(cx);
        assert_eq!(
            window.find("tools.size").label(),
            Some(t!("tools.kilobytes", count = "1.50").as_str())
        );
        assert_ne!(
            window.find("tools.modified").label(),
            Some(tr("tools.unavailable"))
        );
        assert_eq!(
            window.find("tools.char_count").label(),
            Some("10"),
            "counts use unsaved editor text"
        );
        window.click("close-tools-dialog", cx);
    })
    .unwrap();
    settle(cx, &view);
    std::fs::remove_file(path).expect("remove metadata fixture");
}

#[gpui_kit::test]
fn hash_menu_disables_missing_selection_and_missing_file(cx: &mut TestAppContext) {
    let (handle, view) = fixture(cx);
    for key in ["tools.hash_selection", "tools.hash_file"] {
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            window.click("menu-tools", cx);
            click_label(window, tr("tools.hashes"), cx);
            click_label(window, tr(key), cx);
            for algorithm in Algorithm::ALL {
                click_label(window, algorithm.label(), cx);
                assert!(
                    window.find_by_label(algorithm.label()).visible(),
                    "disabled hash must not dismiss menu"
                );
                assert!(view.read(cx).tools_task.is_none());
            }
            assert!(view.read(cx).tools_task.is_none());
            // Dismiss the three nested menu levels with the normal cancel key.
            for _ in 0..3 {
                window.press("escape", cx);
            }
        })
        .unwrap();
        settle(cx, &view);
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.try_find("copy-hash").is_none());
            assert_eq!(text(&view, cx), "");
        })
        .unwrap();
    }
}

#[core::prelude::v1::test]
fn property_size_chooses_bytes_kilobytes_megabytes_and_gigabytes() {
    assert_eq!(file_size(0), t!("tools.bytes", count = 0));
    assert_eq!(file_size(1023), t!("tools.bytes", count = 1023));
    assert_eq!(file_size(1024), t!("tools.kilobytes", count = "1.00"));
    assert_eq!(file_size(1536), t!("tools.kilobytes", count = "1.50"));
    assert_eq!(
        file_size(1024 * 1024 - 1),
        t!("tools.kilobytes", count = "1024.00")
    );
    assert_eq!(
        file_size(1024 * 1024),
        t!("tools.megabytes", count = "1.00")
    );
    assert_eq!(file_size(1_572_864), t!("tools.megabytes", count = "1.50"));
    assert_eq!(
        file_size(1024 * 1024 * 1024),
        t!("tools.gigabytes", count = "1.00")
    );
    assert_eq!(
        file_size(1_610_612_736),
        t!("tools.gigabytes", count = "1.50")
    );
    assert_eq!(
        file_size(5 * 1024 * 1024 * 1024),
        t!("tools.gigabytes", count = "5.00")
    );
}

#[core::prelude::v1::test]
fn property_counts_follow_editor_lines_and_unicode_scalars() {
    assert_eq!(text_counts(""), (1, 0, 0));
    assert_eq!(text_counts("Hello мир\n"), (2, 2, 10));
    assert_eq!(text_counts("你好\t🌍\nlast"), (2, 3, 9));
}

#[core::prelude::v1::test]
fn all_transform_catalog_labels_are_localized_in_every_locale() {
    for locale in [
        include_str!("../../../locales/en.json"),
        include_str!("../../../locales/ru.json"),
        include_str!("../../../locales/de.json"),
        include_str!("../../../locales/es.json"),
        include_str!("../../../locales/fr.json"),
        include_str!("../../../locales/it.json"),
        include_str!("../../../locales/ja.json"),
        include_str!("../../../locales/ko.json"),
        include_str!("../../../locales/pl.json"),
        include_str!("../../../locales/pt-BR.json"),
        include_str!("../../../locales/uk.json"),
        include_str!("../../../locales/zh-CN.json"),
    ] {
        let values: serde_json::Value = serde_json::from_str(locale).unwrap();
        for (_, key) in LINE_TRANSFORMS.iter().chain(CASE_TRANSFORMS) {
            let label = values[*key].as_str().expect(key);
            assert!(!label.trim().is_empty(), "empty catalog label: {key}");
            assert_ne!(label, *key);
        }
    }
}
