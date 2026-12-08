//! The content area: the editor, the Markdown preview, or both side by side.

use std::path::Path;
use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, h_flex,
    input::{self, Editor, EditorState, RopeExt as _},
    native_menu::NativeMenu,
    text::{TextView, TextViewStyle},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{CyclePreviewMode, OpenLink, SelectAllOccurrences, SetPreviewMode};
use crate::document::PreviewMode;
use crate::i18n::tr;
use crate::{links, markdown};

const PREVIEW_DEBOUNCE: Duration = Duration::from_millis(200);

impl FlexyPad {
    pub(super) fn sync_preview_visibility(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_documents(cx);
        for document in &mut self.documents {
            if !visible.contains(&document.id) || !document.effective_preview().shows_preview() {
                document.preview_text = None;
            } else if document.preview_text.is_none() {
                document.preview_text = Some(document.editor.read(cx).value().to_string().into());
            }
        }
    }
    /// Copy the active document's text for the Markdown preview, or drop it when not shown.
    pub(super) fn refresh_preview(&mut self, cx: &mut Context<Self>) {
        let visible = self.visible_documents(cx);
        for document in &mut self.documents {
            document.preview_text = (visible.contains(&document.id)
                && document.effective_preview().shows_preview())
            .then(|| document.editor.read(cx).value().to_string().into());
        }
    }

    /// Debounced `refresh_preview`; typing in a large file must not re-parse Markdown per key.
    pub(super) fn schedule_preview(&mut self, cx: &mut Context<Self>) {
        self.preview_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(PREVIEW_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                this.refresh_preview(cx);
                cx.notify();
            })
            .ok();
        }));
    }

    pub(super) fn set_preview_mode(
        &mut self,
        mode: PreviewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let document = &mut self.documents[self.active];
        if document.language.id() != "markdown" {
            return;
        }
        document.preview = mode;
        self.refresh_preview(cx);
        self.focus_editor(window, cx);
        cx.notify();
    }

    pub(super) fn on_set_preview_mode(
        &mut self,
        action: &SetPreviewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_preview_mode(action.0, window, cx);
    }

    pub(super) fn on_cycle_preview_mode(
        &mut self,
        _: &CyclePreviewMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = self.active_document().preview.next();
        self.set_preview_mode(next, window, cx);
    }

    pub(super) fn render_content_for(
        &self,
        index: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let document = &self.documents[index];
        if let Some(diff) = &document.diff {
            return self.render_diff(diff, cx).into_any_element();
        }
        #[cfg(feature = "ai")]
        if let Some(review) = self.render_agent_review(document, cx) {
            return review;
        }
        let mode = document.effective_preview();
        let state = document.editor.clone();
        let has_path = document.path.is_some();
        let editor = Editor::new(&document.editor)
            .context_menu(move |menu, _, cx| editor_context_menu(menu, &state, has_path, cx))
            .bordered(false)
            .text_size(px(self.settings.font_size))
            .size_full();
        let preview = mode.shows_preview().then(|| {
            let text = document
                .preview_text
                .clone()
                .unwrap_or_else(|| document.editor.read(cx).value().to_string().into());
            // Wide tables scroll horizontally on their own; the rest of the text wraps.
            let mut table = StyleRefinement::default();
            table.overflow.x = Some(Overflow::Scroll);
            let base = document
                .path
                .as_deref()
                .and_then(Path::parent)
                .map(Path::to_path_buf);
            let link_base = base.clone();
            let view = cx.entity().downgrade();
            div()
                .id(("md-preview", document.id.0))
                .min_w_0()
                .h_full()
                .pl_4()
                .py_2()
                .bg(cx.theme().background)
                .child(
                    TextView::markdown(("md-preview-text", document.id.0), text)
                        .style(TextViewStyle::default().table(table))
                        .image_source(move |url| markdown::image_source(url, base.as_deref()))
                        .on_link_click(move |url, event, window, cx| {
                            if !opens_link(event) {
                                return;
                            }
                            let target = links::resolve(url, link_base.as_deref());
                            if target.is_none() && link_base.is_none() && links::is_relative(url) {
                                window.push_notification(
                                    tr("opening.save_the_document_to_follow_relative_links"),
                                    cx,
                                );
                            }
                            if let Some(target) = target {
                                view.update(cx, |this, cx| this.open_link(target, window, cx))
                                    .ok();
                            }
                        })
                        .scrollable(true)
                        .selectable(true)
                        .size_full()
                        .pr_4(),
                )
        });

        h_flex()
            .flex_1()
            .min_h_0()
            .min_w_0()
            .items_stretch()
            .when(mode != PreviewMode::Preview, |this| {
                this.child(div().flex_1().min_w_0().h_full().child(editor))
            })
            .when_some(preview, |this, preview| {
                this.child(match mode {
                    PreviewMode::Split => preview
                        .flex_1()
                        .border_l_1()
                        .border_color(cx.theme().border)
                        .into_any_element(),
                    _ => preview.flex_1().into_any_element(),
                })
            })
            .into_any_element()
    }
}

/// The built-in menu of a code editor leads with LSP items (Go to Definition, Code Actions)
/// that stay disabled forever without a language server.
fn editor_context_menu(
    menu: NativeMenu,
    state: &Entity<EditorState>,
    has_path: bool,
    cx: &App,
) -> NativeMenu {
    let state = state.read(cx);
    let no_selection = state.selected_range().is_empty();
    // A right-click inside the selection keeps the caret, so the pointer offset is what was clicked.
    let offset = state
        .context_menu_offset()
        .unwrap_or_else(|| state.cursor());
    let point = state.text().offset_to_point(offset);
    let line = state.text().slice_line(point.row).to_string();
    let link = links::link_at(&line, point.column)
        .filter(|link| has_path || !links::is_relative(link))
        .map(|link| SharedString::from(link.to_string()));
    menu.menu_with_disabled(tr("menus.cut"), no_selection, Box::new(input::Cut))
        .menu_with_disabled(tr("menus.copy"), no_selection, Box::new(input::Copy))
        .menu(tr("menus.paste"), Box::new(input::Paste))
        .separator()
        .menu(tr("menus.select_all"), Box::new(input::SelectAll))
        .menu(
            tr("menus.select_all_occurrences"),
            Box::new(SelectAllOccurrences),
        )
        .separator()
        .menu_with_disabled(
            tr("menus.open_file_or_link"),
            link.is_none(),
            Box::new(OpenLink(link.unwrap_or_default())),
        )
}

/// Left and middle clicks, Enter on a focused link, and a tap open a link, as by default.
fn opens_link(event: &ClickEvent) -> bool {
    match event {
        ClickEvent::Mouse(click) => {
            matches!(click.up.button, MouseButton::Left | MouseButton::Middle)
        }
        ClickEvent::Keyboard(_) => true,
        ClickEvent::Touch(click) => !click.long_press,
    }
}
