//! The status bar: caret position, text length, selection size, file path, encoding, line endings
//! and language.

use crate::i18n::{t, tr};
use gpui_kit::component::{
    Sizable as _,
    button::{Button, ButtonVariants as _},
    menu::DropdownMenu as _,
    separator::Separator,
    status_bar::StatusBar,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::SetLineEnding;
use crate::encoding::LineEnding;

impl FlexyPad {
    pub(super) fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.active_document();
        if let Some(diff) = &document.diff {
            return StatusBar::new().left(t!(
                "status_bar.comparison_lines_added_removed",
                additions = diff.additions,
                deletions = diff.deletions
            ));
        }
        let focus = self.action_focus(cx);
        let (encoding, line_ending, language) =
            (document.encoding, document.line_ending, document.language);
        let file_name: SharedString = match &document.path {
            Some(path) => path.display().to_string().into(),
            None => document.title(),
        };
        let caret = self.caret;

        StatusBar::new()
            .left(
                Button::new("caret")
                    .ghost()
                    .xsmall()
                    .label(t!(
                        "status_bar.ln_col",
                        line = caret.line + 1,
                        column = caret.column + 1
                    ))
                    .tooltip(tr("status_bar.go_to_line_ctrl_g"))
                    .on_click(cx.listener(|this, _, window, cx| this.go_to_line(window, cx))),
            )
            .left(t!(
                "status_bar.chars_lines",
                chars = caret.chars,
                lines = caret.lines
            ))
            .left(if caret.selected > 0 {
                t!("status_bar.selected", selected = caret.selected)
            } else {
                String::new()
            })
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis_start()
                    .child(file_name),
            )
            .right(
                Button::new("status-encoding")
                    .ghost()
                    .xsmall()
                    .label(encoding.short_label())
                    .tooltip(tr("status_bar.encoding_used_on_save"))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_encoding(window, cx))),
            )
            .right(Separator::vertical())
            .right(
                Button::new("status-eol")
                    .ghost()
                    .xsmall()
                    .label(line_ending.label())
                    .tooltip(tr("status_bar.line_endings"))
                    .dropdown_menu_with_anchor(Anchor::BottomRight, move |menu, _, _| {
                        LineEnding::ALL.into_iter().fold(
                            menu.action_context(focus.clone()),
                            |menu, item| {
                                menu.menu_with_check(
                                    item.menu_label(),
                                    item == line_ending,
                                    Box::new(SetLineEnding(item)),
                                )
                            },
                        )
                    }),
            )
            .right(Separator::vertical())
            .right(
                Button::new("status-language")
                    .ghost()
                    .xsmall()
                    .label(language.label())
                    .tooltip(tr("status_bar.highlighting_language"))
                    .on_click(cx.listener(|this, _, window, cx| this.pick_language(window, cx))),
            )
    }
}
