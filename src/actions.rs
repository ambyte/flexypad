//! Every user command is an action; menus, buttons and shortcuts all dispatch the same ones.

use std::collections::HashSet;

#[cfg(not(target_os = "macos"))]
use gpui_kit::component::input;
use gpui_kit::*;
use serde::Deserialize;

use crate::document::PreviewMode;
use crate::encoding::{LineEnding, TextEncoding};
use crate::i18n::UiLanguage;
use crate::settings::ThemeChoice;

actions!(
    flexypad,
    [
        NewFile,
        OpenFile,
        Save,
        SaveAs,
        SaveAll,
        CloseTab,
        CloseOtherTabs,
        Quit,
        GoToLine,
        NextTab,
        PreviousTab,
        MoveToPaneRight,
        MoveToPaneDown,
        MoveToNextPane,
        NextPane,
        PreviousPane,
        MergePanes,
        ToggleWordWrap,
        ToggleLineNumbers,
        ToggleWhitespace,
        ToggleTheme,
        ZoomIn,
        ZoomOut,
        ResetZoom,
        ToggleSidebar,
        ToggleMultilineTabs,
        FormatDocument,
        ToggleComment,
        CyclePreviewMode,
        CompareWithLeft,
        CompareWithSaved,
        SelectAllOccurrences,
        OpenWebsite,
        ShowShortcuts,
        CheckForUpdates,
        ShowAbout,
        ShowDocumentProperties,
    ]
);

#[cfg(feature = "ai")]
actions!(flexypad, [ToggleAgentPanel, OpenAgentSettings]);

/// Open a link or a file path found in the text; relative paths start at the document folder.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct OpenLink(pub SharedString);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct TransformText(pub crate::text_tools::Transform);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum FileTool {
    Terminal,
    Reveal,
    CopyPath,
    CopyName,
    CopyFolder,
    CopyUnc,
    OpenDefault,
    Run,
}

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct UseFileTool(pub FileTool);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct ComputeHash {
    pub algorithm: crate::hashes::Algorithm,
    pub from_file: bool,
}

/// Switch the Markdown view between source, split and preview.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetPreviewMode(pub PreviewMode);

/// Change the encoding used on the next save.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SaveWithEncoding(pub TextEncoding);

/// Re-read the file from disk as this encoding.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct ReopenWithEncoding(pub TextEncoding);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetLineEnding(pub LineEnding);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetLanguage(pub SharedString);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetTheme(pub ThemeChoice);

/// Change the interface language.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetUiLanguage(pub UiLanguage);

/// Apply a color theme from the downloaded collection by its name.
#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct SetColorTheme(pub SharedString);

#[derive(Action, Clone, PartialEq, Eq, Deserialize)]
#[action(namespace = flexypad, no_json)]
pub struct OpenRecent(pub usize);

/// Key context of gpui-kit text inputs (`CONTEXT` in gpui-base `input/base/state.rs`, not exported).
#[cfg(not(target_os = "macos"))]
const EDITOR_CONTEXT: &str = "Input";

/// `ctrl-<key>` on Windows and Linux, `cmd-<key>` on macOS.
macro_rules! primary {
    ($keys:literal) => {
        if cfg!(target_os = "macos") {
            concat!("cmd-", $keys)
        } else {
            concat!("ctrl-", $keys)
        }
    };
}

pub fn bind_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new(primary!("n"), NewFile, None),
        KeyBinding::new(primary!("o"), OpenFile, None),
        KeyBinding::new(primary!("s"), Save, None),
        KeyBinding::new(primary!("shift-s"), SaveAs, None),
        KeyBinding::new(primary!("alt-s"), SaveAll, None),
        KeyBinding::new(primary!("w"), CloseTab, None),
        KeyBinding::new(primary!("g"), GoToLine, None),
        KeyBinding::new(primary!("f"), input::Search, None),
        KeyBinding::new(primary!("h"), input::Replace, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("ctrl-pagedown", NextTab, None),
        KeyBinding::new("ctrl-pageup", PreviousTab, None),
        KeyBinding::new(primary!("alt-right"), MoveToPaneRight, None),
        KeyBinding::new(primary!("alt-down"), MoveToPaneDown, None),
        KeyBinding::new(primary!("alt-m"), MoveToNextPane, None),
        KeyBinding::new("f6", NextPane, Some("FlexyPad")),
        KeyBinding::new("shift-f6", PreviousPane, Some("FlexyPad")),
        KeyBinding::new(primary!("alt-shift-m"), MergePanes, None),
        KeyBinding::new("alt-z", ToggleWordWrap, None),
        KeyBinding::new(primary!("alt-t"), ToggleTheme, None),
        KeyBinding::new(primary!("0"), ResetZoom, None),
        KeyBinding::new(primary!("b"), ToggleSidebar, None),
        KeyBinding::new(primary!("alt-l"), FormatDocument, None),
        KeyBinding::new(primary!("shift-v"), CyclePreviewMode, None),
        KeyBinding::new(primary!("alt-d"), CompareWithLeft, None),
        KeyBinding::new(primary!("shift-d"), CompareWithSaved, None),
        KeyBinding::new(primary!("shift-l"), SelectAllOccurrences, None),
    ]);

    #[cfg(feature = "ai")]
    cx.bind_keys([KeyBinding::new(primary!("i"), ToggleAgentPanel, None)]);

    // Classic Windows/Linux clipboard shortcuts; Macs have no Insert key.
    #[cfg(not(target_os = "macos"))]
    cx.bind_keys([
        KeyBinding::new("ctrl-insert", input::Copy, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-insert", input::Paste, Some(EDITOR_CONTEXT)),
        KeyBinding::new("shift-delete", input::Cut, Some(EDITOR_CONTEXT)),
    ]);

    // Bound last so menus show the primary shortcuts: later bindings take precedence.
    cx.bind_keys([
        KeyBinding::new(primary!("x"), input::Cut, Some(EDITOR_CONTEXT)),
        KeyBinding::new(primary!("c"), input::Copy, Some(EDITOR_CONTEXT)),
        KeyBinding::new(primary!("v"), input::Paste, Some(EDITOR_CONTEXT)),
    ]);

    bind_punctuation_keys(cx);
    cx.on_keyboard_layout_change(bind_punctuation_keys).detach();
}

/// Layouts whose punctuation bindings are already in the keymap.
#[derive(Default)]
struct BoundLayouts(HashSet<String>);

impl Global for BoundLayouts {}

/// Windows names punctuation keys by the character of the active layout (the US `/` key is `.`
/// in the Russian one), so these bindings are resolved to physical keys for each layout in use.
/// The keymap cannot drop bindings, so each layout is bound once.
fn bind_punctuation_keys(cx: &mut App) {
    let layout = cx.keyboard_layout().id().to_string();
    if !cx.default_global::<BoundLayouts>().0.insert(layout) {
        return;
    }
    let bindings = vec![
        physical_key(primary!("="), ZoomIn, None, cx),
        physical_key(primary!("+"), ZoomIn, None, cx),
        physical_key(primary!("-"), ZoomOut, None, cx),
        physical_key(primary!("/"), ToggleComment, None, cx),
        // gpui-kit binds `ctrl-.` in text inputs, which is the `/` key in some layouts.
        #[cfg(not(target_os = "macos"))]
        physical_key(primary!("/"), ToggleComment, Some(EDITOR_CONTEXT), cx),
    ];
    cx.bind_keys(bindings);
}

/// A binding on the key that sits where `keystroke` is on the US layout.
fn physical_key(
    keystroke: &str,
    action: impl Action,
    context: Option<&str>,
    cx: &App,
) -> KeyBinding {
    let context = context.map(|context| {
        KeyBindingContextPredicate::parse(context)
            .expect("valid key context")
            .into()
    });
    KeyBinding::load(keystroke, Box::new(action), context, true, None, cx).expect("valid keystroke")
}
