//! The root view: owns the open documents and composes the window.
//!
//! Behavior is split by capability into child modules, each adding an `impl FlexyPad` block:
//! opening and reloading files, saving, tabs, hot exit, editing commands, view options,
//! scroll-bar marks, and the rendered regions (menus, toolbar, sidebar, content, status bar).

#[cfg(feature = "ai")]
mod agent_chat;
#[cfg(feature = "ai")]
mod agent_mcp_settings;
#[cfg(feature = "ai")]
mod agent_panel;
#[cfg(feature = "ai")]
mod agent_settings;
mod compare;
mod content;
mod decorations;
mod dock;
mod editing;
mod help;
mod hot_exit;
mod line_changes;
mod menus;
mod opening;
mod pickers;
mod region;
mod saving;
mod search;
mod sidebar;
mod status_bar;
mod tab_bar;
mod tab_groups;
mod tabs;
mod toolbar;
mod tools;
mod view_options;

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::{Duration, SystemTime};

use gpui_kit::component::{
    ActiveTheme as _,
    command::CommandState,
    h_flex,
    input::{EditorState, InputEditsEvent, InputEvent, InputState, RopeExt as _, TabSize},
    v_flex,
};
use gpui_kit::*;

use crate::document::{Document, DocumentId, PreviewMode};
use crate::encoding::{LineEnding, TextEncoding};
use crate::indent;
use crate::language::Language;
use crate::settings::{Settings, ThemeChoice};
use crate::tab_groups::TabGroup;
use crate::themes;
pub(crate) use line_changes::LineChanges;
use region::Region;
use sidebar::{SIDEBAR_WIDTH, SidebarContent};

#[cfg(feature = "ai")]
pub(crate) use agent_panel::AgentSlot;

const EXTERNAL_POLL: Duration = Duration::from_secs(1);
/// Longer selections show their byte length instead of counting characters.
const MAX_SELECTION_COUNT: usize = 2_000_000;

/// What the status bar shows about the caret and the text; compared to skip redundant re-renders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct CaretInfo {
    line: u32,
    column: u32,
    selected: usize,
    chars: usize,
    lines: usize,
}

pub struct FlexyPad {
    documents: Vec<Document>,
    dock: Entity<gpui_kit::component::dock::DockArea>,
    panels: HashMap<DocumentId, Entity<dock::DocumentPanel>>,
    panel_panes: HashMap<DocumentId, gpui_kit::component::dock::NodeId>,
    pane_scrolls: HashMap<gpui_kit::component::dock::NodeId, ScrollHandle>,
    active: usize,
    next_id: u64,
    /// Tab groups that have at least one tab.
    groups: Vec<TabGroup>,
    next_group_id: u64,
    settings: Settings,
    focus_handle: FocusHandle,
    sidebar: Entity<Region<SidebarContent>>,
    go_to_line_input: Entity<InputState>,
    language_picker: Entity<CommandState>,
    encoding_picker: Entity<CommandState>,
    search_panel: Option<Entity<search::SearchPanel>>,
    caret: CaretInfo,
    session_task: Option<Task<()>>,
    session_write: Option<Task<()>>,
    marks_task: Option<Task<()>>,
    preview_task: Option<Task<()>>,
    update_task: Option<Task<()>>,
    /// A bounded tools workflow; another heavy operation cannot start until it finishes.
    tools_task: Option<Task<()>>,
    /// A manual request during the startup check must receive feedback too.
    update_requested: bool,
    /// Polls the active file for external changes while the window is focused.
    _external_task: Option<Task<()>>,
    /// Saves running in the background; our own writes must not look like external changes.
    saves_in_flight: usize,
    /// Agent settings shared by every chat and the settings sheet.
    #[cfg(feature = "ai")]
    ai: Entity<agent_settings::AiStore>,
    _subscriptions: Vec<Subscription>,
}

impl FlexyPad {
    pub fn new(
        settings: Settings,
        paths: Vec<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        view_options::apply_theme(settings.theme, window, cx);
        if let Some(name) = &settings.color_theme {
            themes::apply(name, cx);
        }

        let go_to_line_input = cx.new(|cx| InputState::new(window, cx));
        let language_picker = cx.new(|cx| CommandState::new(window, cx));
        let encoding_picker = cx.new(|cx| CommandState::new(window, cx));
        let app = cx.entity();
        let dock = dock::new_area(app.downgrade(), window, cx);
        let sidebar = cx.new(|cx| Region::new(&app, cx));
        let subscriptions = vec![
            cx.observe_global::<gpui_kit::component::Theme>(|this, cx| {
                this.recolor_line_changes(cx);
            }),
            cx.subscribe_in(
                &dock,
                window,
                |this, _, event: &gpui_kit::component::dock::DockEvent, window, cx| {
                    this.dock_event(event, window, cx);
                },
            ),
            cx.observe_window_appearance(window, |this, window, cx| {
                if this.settings.theme == ThemeChoice::System {
                    view_options::apply_theme(ThemeChoice::System, window, cx);
                }
            }),
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    this.check_external_change(window, cx);
                }
            }),
            cx.on_app_quit(|this, cx| {
                let previous = this.session_write.take();
                if this.update_task.is_some() {
                    for document in &mut this.documents {
                        document.backup_stale = true;
                    }
                }
                let (backups, snapshot) = this.collect_pending(cx);
                cx.background_executor().spawn(async move {
                    if let Some(previous) = previous {
                        previous.await;
                    }
                    hot_exit::write_session(backups, snapshot);
                })
            }),
        ];
        let external_task = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(EXTERNAL_POLL).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    this.check_external_change(window, cx)
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let mut this = Self {
            documents: Vec::new(),
            dock,
            panels: HashMap::new(),
            panel_panes: HashMap::new(),
            pane_scrolls: HashMap::new(),
            active: 0,
            next_id: 1,
            groups: Vec::new(),
            next_group_id: 1,
            settings,
            focus_handle: cx.focus_handle(),
            sidebar,
            go_to_line_input,
            language_picker,
            encoding_picker,
            search_panel: None,
            caret: CaretInfo::default(),
            session_task: None,
            session_write: None,
            marks_task: None,
            preview_task: None,
            update_task: None,
            tools_task: None,
            update_requested: false,
            _external_task: Some(external_task),
            saves_in_flight: 0,
            #[cfg(feature = "ai")]
            ai: cx.new(agent_settings::AiStore::new),
            _subscriptions: subscriptions,
        };

        this.restore_session(window, cx);
        if this.documents.is_empty() {
            this.new_untitled(window, cx);
        }
        this.open_paths(paths, window, cx);
        this.focus_editor(window, cx);
        this.check_for_updates(false, window, cx);
        this
    }

    fn allocate_id(&mut self) -> DocumentId {
        let id = DocumentId(self.next_id);
        self.next_id += 1;
        id
    }

    fn active_document(&self) -> &Document {
        &self.documents[self.active]
    }

    fn index_of(&self, id: DocumentId) -> Option<usize> {
        self.documents.iter().position(|document| document.id == id)
    }

    fn build_editor(
        &self,
        language: Language,
        text: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorState> {
        let settings = &self.settings;
        let (line_numbers, wrap, whitespace) = (
            settings.line_numbers,
            settings.word_wrap,
            settings.show_whitespace,
        );
        cx.new(|cx| {
            EditorState::new(window, cx)
                .language(language.highlighter())
                .line_number(line_numbers)
                .folding(true)
                .searchable(false)
                .soft_wrap(wrap)
                .show_whitespaces(whitespace)
                .tab_size(TabSize {
                    tab_size: indent::TAB_SIZE,
                    hard_tabs: false,
                })
                .default_value(text)
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn add_document(
        &mut self,
        id: DocumentId,
        path: Option<PathBuf>,
        untitled_number: u32,
        text: String,
        encoding: TextEncoding,
        line_ending: LineEnding,
        language: Language,
        dirty: bool,
        modified: Option<SystemTime>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> usize {
        let editor = self.build_editor(language, text, window, cx);
        let subscriptions = vec![
            cx.subscribe(&editor, move |this, _, event: &InputEditsEvent, cx| {
                this.record_line_edits(id, event, cx);
            }),
            cx.subscribe_in(
                &editor,
                window,
                move |this, _, event: &InputEvent, _, cx| {
                    if matches!(event, InputEvent::Change) {
                        this.editor_changed(id, cx);
                    }
                },
            ),
            cx.observe(&editor, move |this, _, cx| this.editor_notified(id, cx)),
        ];
        let (ruler, word_fill, bracket_marks) = editor.update(cx, |state, cx| {
            (
                state.create_overview_ruler_decorations_collection(Vec::new(), cx),
                state.create_range_decorations_collection(Vec::new(), cx),
                state.create_range_decorations_collection(Vec::new(), cx),
            )
        });
        let line_changes = line_changes::LineChanges::new(&editor, cx);
        let mut document = Document {
            id,
            diff: None,
            disk_encoding: path.as_ref().filter(|_| !dirty).map(|_| encoding),
            path,
            untitled_number,
            encoding,
            line_ending,
            language,
            dirty,
            pinned: false,
            group: None,
            clean: None,
            option_undo: Vec::new(),
            option_redo: Vec::new(),
            restored: None,
            backup_stale: dirty,
            disk_modified: modified,
            prompted_modified: None,
            editor,
            ruler,
            word_fill,
            bracket_marks,
            line_changes,
            marks_key: None,
            preview: PreviewMode::Source,
            preview_text: None,
            #[cfg(feature = "ai")]
            agent: None,
            _subscriptions: subscriptions,
        };
        if !dirty {
            document.clean = Some(document.clean_state(cx));
        }
        self.documents.push(document);
        self.install_document_panel(id, window, cx);
        self.documents.len() - 1
    }

    fn new_untitled(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let id = self.allocate_id();
        let number = self.free_untitled_number();
        let index = self.add_document(
            id,
            None,
            number,
            String::new(),
            TextEncoding::Utf8,
            LineEnding::platform_default(),
            Language::PLAIN,
            false,
            None,
            window,
            cx,
        );
        self.activate(index, window, cx);
    }

    /// The smallest number not taken by an open untitled tab.
    fn free_untitled_number(&self) -> u32 {
        let taken: HashSet<u32> = self
            .documents
            .iter()
            .filter(|document| document.diff.is_none() && document.path.is_none())
            .map(|document| document.untitled_number)
            .collect();
        (1..).find(|number| !taken.contains(number)).unwrap_or(1)
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index >= self.documents.len() {
            return;
        }
        self.expand_group_of(index);
        self.close_find(cx);
        self.active = index;
        if let Some(panel) = self.panel_id(self.documents[index].id) {
            self.dock
                .update(cx, |area, cx| area.select_panel(panel, window, cx));
        }
        self.refresh_preview(cx);
        self.scroll_active_tab(cx);
        self.refresh_caret(cx);
        self.schedule_marks(true, cx);
        self.schedule_session(cx);
        self.focus_editor(window, cx);
        self.check_external_change(window, cx);
        cx.notify();
    }

    /// The document changed in a way that must stay dirty even if the text returns to its saved state.
    fn mark_modified(&mut self, index: usize, cx: &mut Context<Self>) {
        let document = &mut self.documents[index];
        if document.diff.is_some() {
            return;
        }
        document.dirty = true;
        document.backup_stale = true;
        self.schedule_session(cx);
        cx.notify();
    }

    fn focus_editor(&self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(document) = self.documents.get(self.active) {
            if !self.document_editor_visible(document, cx) {
                // The editor is not on screen; keep focus inside the view so shortcuts still work.
                window.focus(&self.focus_handle, cx);
            } else {
                document
                    .editor
                    .update(cx, |editor, cx| editor.focus(window, cx));
            }
        }
    }

    /// Where menu and toolbar actions are dispatched: the editor, or the root view when only
    /// the Markdown preview is shown (an editor that is not rendered cannot take focus).
    fn action_focus(&self, cx: &App) -> FocusHandle {
        let document = self.active_document();
        if !self.document_editor_visible(document, cx) {
            self.focus_handle.clone()
        } else {
            document.editor.read(cx).focus_handle(cx)
        }
    }

    fn document_editor_visible(&self, document: &Document, cx: &App) -> bool {
        let visible =
            document.diff.is_none() && document.effective_preview() != PreviewMode::Preview;
        #[cfg(feature = "ai")]
        let visible = visible && !self.has_agent_review(document, cx);
        #[cfg(not(feature = "ai"))]
        let _ = cx;
        visible
    }

    fn editor_changed(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &mut self.documents[index];
        document.dirty = document.differs_from_clean(cx);
        document.backup_stale = true;
        self.schedule_line_changes(index, cx);
        if self.visible_documents(cx).contains(&id) {
            self.schedule_marks_for(index, true, cx);
            if self.documents[index].effective_preview().shows_preview() {
                self.schedule_preview(cx);
            }
        }
        self.schedule_session(cx);
        cx.notify();
    }

    fn editor_notified(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        if let Some(index) = self.index_of(id) {
            self.line_changes_composition(index, cx);
        }
        if let Some(index) = self.index_of(id)
            && self.visible_documents(cx).contains(&id)
        {
            self.schedule_marks_for(index, false, cx);
        }
        if self
            .documents
            .get(self.active)
            .is_some_and(|document| document.id == id)
        {
            self.refresh_caret(cx);
            self.schedule_marks(false, cx);
        }
    }

    fn refresh_caret(&mut self, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get(self.active) else {
            return;
        };
        let editor = document.editor.read(cx);
        let position = editor.cursor_position();
        let range = editor.selected_range();
        let selected = if range.is_empty() {
            0
        } else if range.len() <= MAX_SELECTION_COUNT {
            editor.text().slice(range.clone()).chars().count()
        } else {
            range.len()
        };
        let text = editor.text();
        let caret = CaretInfo {
            line: position.line,
            column: position.character,
            selected,
            chars: text.len_chars(),
            lines: text.lines_len(),
        };
        if caret != self.caret {
            self.caret = caret;
            cx.notify();
        }
    }
}

impl Render for FlexyPad {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.active_document();
        window.set_window_title(&format!(
            "{}{} — FlexyPad",
            document.title(),
            if document.dirty { "*" } else { "" }
        ));

        // A cached view is not measured from its contents, so both get a definite size.
        let sidebar = self.settings.show_sidebar.then(|| {
            self.sidebar.clone().cached(
                StyleRefinement::default()
                    .w(px(SIDEBAR_WIDTH))
                    .h_full()
                    .flex_shrink_0(),
            )
        });
        let root = v_flex()
            .id("flexypad")
            .size_full()
            .key_context("FlexyPad")
            .track_focus(&self.focus_handle)
            .bg(cx.theme().background)
            .text_color(cx.theme().foreground)
            .capture_action(cx.listener(Self::on_capture_undo))
            .capture_action(cx.listener(Self::on_capture_redo))
            .on_action(cx.listener(Self::on_find))
            .on_action(cx.listener(Self::on_replace))
            .capture_action(cx.listener(Self::on_capture_outdent_inline))
            .capture_action(cx.listener(Self::on_capture_outdent))
            .on_action(cx.listener(Self::on_new))
            .on_action(cx.listener(Self::on_open))
            .on_action(cx.listener(Self::on_open_recent))
            .on_action(cx.listener(Self::on_save))
            .on_action(cx.listener(Self::on_save_as))
            .on_action(cx.listener(Self::on_save_all))
            .on_action(cx.listener(Self::on_close_tab))
            .on_action(cx.listener(Self::on_close_others))
            .on_action(cx.listener(Self::on_quit))
            .on_action(cx.listener(Self::on_go_to_line))
            .on_action(cx.listener(Self::on_next_tab))
            .on_action(cx.listener(Self::on_previous_tab))
            .on_action(cx.listener(Self::on_move_pane_right))
            .on_action(cx.listener(Self::on_move_pane_down))
            .on_action(cx.listener(Self::on_move_next_pane))
            .on_action(cx.listener(Self::on_next_pane))
            .on_action(cx.listener(Self::on_previous_pane))
            .on_action(cx.listener(Self::on_merge_panes))
            .on_action(cx.listener(Self::on_toggle_wrap))
            .on_action(cx.listener(Self::on_toggle_line_numbers))
            .on_action(cx.listener(Self::on_toggle_whitespace))
            .on_action(cx.listener(Self::on_toggle_sidebar))
            .on_action(cx.listener(Self::on_toggle_multiline_tabs))
            .on_action(cx.listener(Self::on_format_document))
            .on_action(cx.listener(Self::on_toggle_comment))
            .on_action(cx.listener(Self::on_compare_with_left))
            .on_action(cx.listener(Self::on_compare_with_saved))
            .on_action(cx.listener(Self::on_set_preview_mode))
            .on_action(cx.listener(Self::on_cycle_preview_mode))
            .on_action(cx.listener(Self::on_toggle_theme))
            .on_action(cx.listener(Self::on_set_theme))
            .on_action(cx.listener(Self::on_set_color_theme))
            .on_action(cx.listener(Self::on_set_ui_language))
            .on_action(cx.listener(Self::on_zoom_in))
            .on_action(cx.listener(Self::on_zoom_out))
            .on_action(cx.listener(Self::on_reset_zoom))
            .on_action(cx.listener(Self::on_save_with_encoding))
            .on_action(cx.listener(Self::on_reopen_with_encoding))
            .on_action(cx.listener(Self::on_set_line_ending))
            .on_action(cx.listener(Self::on_set_language))
            .on_action(cx.listener(Self::on_select_all_occurrences))
            .on_action(cx.listener(Self::on_open_link))
            .on_action(cx.listener(Self::on_open_website))
            .on_action(cx.listener(Self::on_show_shortcuts))
            .on_action(cx.listener(Self::on_check_for_updates))
            .on_action(cx.listener(Self::on_show_about))
            .on_action(cx.listener(Self::on_transform_text))
            .on_action(cx.listener(Self::on_use_file_tool))
            .on_action(cx.listener(Self::on_compute_hash))
            .on_action(cx.listener(Self::on_show_document_properties))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, window, cx| {
                this.open_dropped(paths.paths().to_vec(), window, cx)
            }));
        #[cfg(feature = "ai")]
        let root = root
            .on_action(cx.listener(Self::on_toggle_agent_panel))
            .on_action(cx.listener(Self::on_open_agent_settings));
        root.child(self.render_title_bar(cx)).child(
            h_flex()
                .flex_1()
                .min_h_0()
                .items_stretch()
                .children(sidebar)
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(self.render_toolbar(cx))
                        .child(div().flex_1().min_w_0().min_h_0().child(self.dock.clone()))
                        .child(self.render_status_bar(cx)),
                ),
        )
    }
}

/// Click handler for toolbar buttons: return focus to the editor, then dispatch `action` to it.
fn dispatch_on_click(
    focus: &FocusHandle,
    action: Box<dyn Action>,
) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
    let focus = focus.clone();
    move |_, window, cx| {
        window.focus(&focus, cx);
        window.dispatch_action(action.boxed_clone(), cx);
    }
}

#[cfg(test)]
fn finish_opening_test_window<T: 'static>(
    cx: &gpui_kit::TestAppContext,
    opening: gpui_kit::Task<T>,
) -> T {
    use futures::FutureExt as _;

    cx.run_until_parked();
    opening.now_or_never().expect("test window opening stalled")
}
