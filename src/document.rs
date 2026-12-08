//! One open text document: file metadata plus the editor that owns its text.

use crate::i18n::{t, tr};
use std::ops::Range;
use std::path::PathBuf;
use std::time::SystemTime;

use gpui_kit::component::diff::{DiffMode, DiffState};
use gpui_kit::component::input::{
    EditorState, OverviewRulerDecorationCollection, RangeDecorationCollection,
};
use gpui_kit::{Entity, SharedString, Subscription};

use crate::encoding::{LineEnding, TextEncoding};
use crate::files;
use crate::language::Language;
use crate::tab_groups::GroupId;

/// Stable identity of a document; the source of every element id and async task key.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DocumentId(pub u64);

/// Inputs of the marks computation, compared to skip redundant rescans.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MarksKey {
    pub selection: Range<usize>,
    /// Active search: query, case-insensitivity, match count.
    pub search: Option<(String, bool, usize)>,
}

/// How a Markdown document is shown: editor only, editor beside the rendered view, or rendered view only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
pub enum PreviewMode {
    #[default]
    Source,
    Split,
    Preview,
}

impl PreviewMode {
    pub const ALL: [PreviewMode; 3] = [
        PreviewMode::Source,
        PreviewMode::Split,
        PreviewMode::Preview,
    ];

    pub fn label(self) -> &'static str {
        match self {
            PreviewMode::Source => tr("document.source"),
            PreviewMode::Split => tr("document.split"),
            PreviewMode::Preview => tr("document.preview"),
        }
    }

    pub fn shows_preview(self) -> bool {
        self != PreviewMode::Source
    }

    /// Next mode for the cycling shortcut.
    pub fn next(self) -> Self {
        match self {
            PreviewMode::Source => PreviewMode::Split,
            PreviewMode::Split => PreviewMode::Preview,
            PreviewMode::Preview => PreviewMode::Source,
        }
    }
}

/// The document as last saved or loaded; returning to it (by undo or by picking the same
/// options again) clears `dirty`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CleanState {
    /// Length and hash of the text, see [`Document::snapshot`].
    pub text: (usize, u64),
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
}

/// A save option that lives outside the editor text, changed from the status bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOption {
    Encoding(TextEncoding),
    LineEnding(LineEnding),
}

/// One entry of a document's option undo/redo stack.
#[derive(Clone, Copy, Debug)]
pub struct OptionEdit {
    /// The value to restore.
    pub option: SaveOption,
    /// Text snapshot when the change was made: the entry is replayed only while the text
    /// is in that state, which keeps it in order with the editor's own undo history.
    pub text: (usize, u64),
}

/// What the right document of a comparison is compared with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DiffBase {
    /// Another open document.
    Document(DocumentId),
    /// The right document's own file as it is on disk.
    Saved,
}

/// A comparison tab: a snapshot diff of two texts, never saved or restored.
pub struct DiffTab {
    pub state: Entity<DiffState>,
    /// The left side and the right document; a repeated comparison of the pair reuses the tab.
    pub left: DiffBase,
    pub right: DocumentId,
    pub title: SharedString,
    pub mode: DiffMode,
    /// All unchanged lines are shown instead of a few around each change.
    pub expanded: bool,
    pub additions: usize,
    pub deletions: usize,
}

pub struct Document {
    pub id: DocumentId,
    /// Set for a comparison tab; its `editor` is then an unused empty one.
    pub diff: Option<DiffTab>,
    /// `None` for a document that was never saved.
    pub path: Option<PathBuf>,
    /// Encoding used to read the disk version, distinct from the next save option.
    pub disk_encoding: Option<TextEncoding>,
    /// Number shown in the title of an untitled document ("Untitled N").
    pub untitled_number: u32,
    pub encoding: TextEncoding,
    pub line_ending: LineEnding,
    pub language: Language,
    pub dirty: bool,
    /// Pinned tabs stay put when other tabs are closed in bulk and ask before closing.
    pub pinned: bool,
    /// The tab group the tab belongs to; a group's tabs always sit next to each other.
    pub group: Option<GroupId>,
    /// `None` when there is no state to return to (the file changed or vanished on disk).
    pub clean: Option<CleanState>,
    /// Encoding and line-ending changes, undone and redone together with text edits.
    pub option_undo: Vec<OptionEdit>,
    pub option_redo: Vec<OptionEdit>,
    /// Snapshot of a file's text restored from a backup at startup: the editor has no undo
    /// history before it, so Undo there offers to return to the file on disk instead.
    pub restored: Option<(usize, u64)>,
    /// The text changed since its backup was written.
    pub backup_stale: bool,
    /// Modification time of the file when it was last read or written by FlexyPad.
    pub disk_modified: Option<SystemTime>,
    /// Disk modification time the user was already asked about; prevents repeated prompts.
    pub prompted_modified: Option<SystemTime>,
    pub editor: Entity<EditorState>,
    /// Scroll-bar marks: search matches (center lane) and repeats of the word under the caret.
    pub ruler: OverviewRulerDecorationCollection,
    /// In-text fill for repeats of the word under the caret.
    pub word_fill: RangeDecorationCollection,
    /// Frame around the bracket at the caret and the bracket that balances it.
    pub bracket_marks: RangeDecorationCollection,
    pub line_changes: crate::app::LineChanges,
    /// What the marks were last computed for; `None` forces a refresh.
    pub marks_key: Option<MarksKey>,
    /// Markdown view mode; ignored for other languages.
    pub preview: PreviewMode,
    /// Text rendered by the preview; kept only while the preview is visible.
    pub preview_text: Option<SharedString>,
    /// The agent chat of the document; it goes away with the document, history included.
    #[cfg(feature = "ai")]
    pub agent: Option<crate::app::AgentSlot>,
    pub _subscriptions: Vec<Subscription>,
}

/// Hash of a text, used to recognise a return to the saved state.
pub fn text_hash(text: &str) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    text.hash(&mut hasher);
    hasher.finish()
}

impl Document {
    /// Length and hash of the editor's current text.
    pub fn snapshot(&self, cx: &gpui_kit::App) -> (usize, u64) {
        let editor = self.editor.read(cx);
        (editor.text().len(), text_hash(editor.value().as_ref()))
    }

    /// Whether the text matches a snapshot; hashes only when the length matches, which keeps
    /// typing cheap in large files.
    pub fn text_matches(&self, (len, hash): (usize, u64), cx: &gpui_kit::App) -> bool {
        self.editor.read(cx).text().len() == len && self.snapshot(cx).1 == hash
    }

    /// The current text and save options, to be stored as `clean` after a load or save.
    pub fn clean_state(&self, cx: &gpui_kit::App) -> CleanState {
        CleanState {
            text: self.snapshot(cx),
            encoding: self.encoding,
            line_ending: self.line_ending,
        }
    }

    /// Whether the document differs from its last saved or loaded state.
    pub fn differs_from_clean(&self, cx: &gpui_kit::App) -> bool {
        match self.clean {
            Some(clean) => {
                clean.encoding != self.encoding
                    || clean.line_ending != self.line_ending
                    || !self.text_matches(clean.text, cx)
            }
            None => true,
        }
    }

    /// Set a save option; returns the value it replaced, or `None` when it was already set.
    pub fn set_option(&mut self, option: SaveOption) -> Option<SaveOption> {
        match option {
            SaveOption::Encoding(encoding) if encoding != self.encoding => Some(
                SaveOption::Encoding(std::mem::replace(&mut self.encoding, encoding)),
            ),
            SaveOption::LineEnding(line_ending) if line_ending != self.line_ending => Some(
                SaveOption::LineEnding(std::mem::replace(&mut self.line_ending, line_ending)),
            ),
            _ => None,
        }
    }

    /// The mode actually in effect: only Markdown documents have a preview.
    pub fn effective_preview(&self) -> PreviewMode {
        if self.language.id() == "markdown" {
            self.preview
        } else {
            PreviewMode::Source
        }
    }

    pub fn title(&self) -> SharedString {
        if let Some(diff) = &self.diff {
            return diff.title.clone();
        }
        match &self.path {
            Some(path) => files::file_name(path).into(),
            None => t!("document.untitled", untitled_number = self.untitled_number).into(),
        }
    }
}
