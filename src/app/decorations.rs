//! Editor decorations of the active document: scroll-bar marks for search matches and
//! for repeats of the word under the caret, plus the in-text fill of those repeats and the
//! frame around the bracket at the caret and its partner.

use std::ops::Range;
use std::time::Duration;

use gpui_kit::component::{
    ActiveTheme as _,
    input::{
        OverviewRulerDecoration, OverviewRulerLane, RangeDecoration, RangeDecorationStyle, Rope,
    },
};
use gpui_kit::*;

use super::FlexyPad;
use crate::document::{DocumentId, MarksKey};
use crate::{brackets, marks};

const MARKS_DEBOUNCE: Duration = Duration::from_millis(150);

impl FlexyPad {
    /// Debounced refresh of the decorations of the active document. Setting decorations
    /// notifies the editor again, so unchanged inputs (`MarksKey`) end the loop.
    pub(super) fn schedule_marks(&mut self, force: bool, cx: &mut Context<Self>) {
        self.schedule_marks_for(self.active, force, cx);
    }

    pub(super) fn schedule_marks_for(&mut self, index: usize, force: bool, cx: &mut Context<Self>) {
        let Some(document) = self.documents.get_mut(index) else {
            return;
        };
        let state = document.editor.read(cx);
        let session = state.search_session();
        let key = MarksKey {
            selection: state.selected_range(),
            search: session.is_active().then(|| {
                (
                    session.query.clone(),
                    session.case_insensitive,
                    session.matcher.len(),
                )
            }),
        };
        if !force && document.marks_key.as_ref() == Some(&key) {
            return;
        }
        let brackets = matching_brackets(state.text(), key.selection.clone());
        document.marks_key = Some(key);
        let color = cx.theme().ring.opacity(0.9);
        document.bracket_marks.set(
            brackets
                .into_iter()
                .flatten()
                .map(|range| {
                    RangeDecoration::new(range)
                        .with_style(RangeDecorationStyle::Frame)
                        .with_color(color)
                })
                .collect(),
            cx,
        );
        self.marks_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(MARKS_DEBOUNCE).await;
            this.update(cx, |this, cx| {
                for id in this.visible_documents(cx) {
                    this.apply_marks(id, cx);
                }
            })
            .ok();
        }));
    }

    fn apply_marks(&mut self, id: DocumentId, cx: &mut Context<Self>) {
        let Some(index) = self.index_of(id) else {
            return;
        };
        let document = &self.documents[index];
        let (ruler, word_fill) = (document.ruler.clone(), document.word_fill.clone());
        let theme = cx.theme();
        let search_color = theme.warning.opacity(0.9);
        let word_color = theme.primary;

        let state = document.editor.read(cx);
        let mut marks = Vec::new();
        let session = state.search_session();
        if session.is_active() {
            for range in session
                .matcher
                .matched_ranges()
                .iter()
                .take(marks::MAX_MARKS)
            {
                marks.push(
                    OverviewRulerDecoration::new(range.clone())
                        .with_lane(OverviewRulerLane::Center)
                        .with_color(search_color),
                );
            }
        }
        let mut fills = Vec::new();
        if state.text().len() <= marks::MAX_SCAN_BYTES {
            // Transient copy for the scan only; dropped at the end of this function.
            let text = state.text().to_string();
            if let Some(target) = marks::target_range(&text, state.selected_range()) {
                for range in marks::occurrences(&text, target) {
                    marks.push(
                        OverviewRulerDecoration::new(range.clone())
                            .with_lane(OverviewRulerLane::Right)
                            .with_color(word_color.opacity(0.8)),
                    );
                    fills.push(
                        RangeDecoration::new(range)
                            .with_style(RangeDecorationStyle::Fill)
                            .with_color(word_color.opacity(0.22)),
                    );
                }
            }
        }
        ruler.set(marks, cx);
        word_fill.set(fills, cx);
    }
}

/// The bracket next to an empty selection and its partner, as one-byte ranges. The bracket
/// after the caret wins over the one before it, as in other editors.
fn matching_brackets(text: &Rope, selection: Range<usize>) -> Option<[Range<usize>; 2]> {
    if !selection.is_empty() || selection.end > text.len() {
        return None;
    }
    let caret = selection.start;
    let candidates = [(caret < text.len()).then_some(caret), caret.checked_sub(1)];
    candidates.into_iter().flatten().find_map(|at| {
        let bracket = text.byte(at);
        let partner = if brackets::bracket_direction(bracket)? {
            at + 1 + brackets::find_partner(bracket, text.bytes_at(at + 1))?
        } else {
            let mut before = text.bytes_at(at);
            at - 1 - brackets::find_partner(bracket, std::iter::from_fn(move || before.prev()))?
        };
        Some([at..at + 1, partner..partner + 1])
    })
}
