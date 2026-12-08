//! The toolbar under the title bar: file and editing commands, and the Markdown view switch.

use crate::i18n::tr;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    Size as ComponentSize,
    button::{Button, ButtonVariants as _},
    diff::DiffMode,
    h_flex, input,
    separator::Separator,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::{FlexyPad, dispatch_on_click};
use crate::actions::*;
use crate::comment;
use crate::document::PreviewMode;
use crate::format;

impl FlexyPad {
    pub(super) fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let document = self.active_document();
        let focus = self.action_focus(cx);
        let can_format = format::supports(document.language.id());
        let can_comment = comment::supports(document.language.id());
        let (sidebar, wrap) = (self.settings.show_sidebar, self.settings.word_wrap);
        let preview_mode = (document.language.id() == "markdown").then_some(document.preview);
        let can_compare = self.compare_source(cx).is_some();
        let can_compare_saved = self.can_compare_with_saved();
        let diff_view = document
            .diff
            .as_ref()
            .map(|diff| (diff.mode, diff.expanded));

        let separator = || div().h_4().child(Separator::vertical());
        let tool =
            |id: &'static str, icon: Icon, tooltip: &'static str, action: Box<dyn Action>| {
                Button::new(id)
                    .ghost()
                    .icon(icon.with_size(ComponentSize::Large))
                    .tooltip(tooltip)
                    .on_click(dispatch_on_click(&focus, action))
            };

        h_flex()
            .flex_shrink_0()
            .gap_1()
            .px_2()
            .py_1()
            .items_center()
            .border_b_1()
            .border_color(cx.theme().border)
            .child(
                tool(
                    "tool-sidebar",
                    Icon::new(IconName::PanelLeft),
                    tr("toolbar.sidebar_ctrl_b"),
                    Box::new(ToggleSidebar),
                )
                .selected(sidebar),
            )
            .child(separator())
            .child(tool(
                "tool-new",
                Icon::new(Lucide::FilePlus),
                tr("common.new_ctrl_n"),
                Box::new(NewFile),
            ))
            .child(tool(
                "tool-open",
                Icon::new(IconName::FolderOpen),
                tr("toolbar.open_ctrl_o"),
                Box::new(OpenFile),
            ))
            .child(tool(
                "tool-save",
                Icon::new(Lucide::Save),
                tr("toolbar.save_ctrl_s"),
                Box::new(Save),
            ))
            .child(tool(
                "tool-save-all",
                Icon::new(Lucide::SaveAll),
                tr("toolbar.save_all_ctrl_alt_s"),
                Box::new(SaveAll),
            ))
            .child(separator())
            .child(tool(
                "tool-undo",
                Icon::new(IconName::Undo2),
                tr("toolbar.undo_ctrl_z"),
                Box::new(input::Undo),
            ))
            .child(tool(
                "tool-redo",
                Icon::new(IconName::Redo2),
                tr("toolbar.redo_ctrl_y"),
                Box::new(input::Redo),
            ))
            .child(separator())
            .child(
                tool(
                    "tool-comment",
                    Icon::new(Lucide::MessageSquareCode),
                    if can_comment {
                        tr("toolbar.toggle_comment_ctrl")
                    } else {
                        tr("toolbar.comments_are_not_supported_for_this")
                    },
                    Box::new(ToggleComment),
                )
                .disabled(!can_comment),
            )
            .child(
                tool(
                    "tool-wrap",
                    Icon::new(Lucide::TextWrap),
                    tr("toolbar.word_wrap_alt_z"),
                    Box::new(ToggleWordWrap),
                )
                .selected(wrap),
            )
            .child(
                tool(
                    "tool-format",
                    Icon::new(Lucide::WandSparkles),
                    if can_format {
                        tr("toolbar.format_ctrl_alt_l")
                    } else {
                        tr("toolbar.formatting_is_not_available")
                    },
                    Box::new(FormatDocument),
                )
                .disabled(!can_format),
            )
            .child(separator())
            .child(
                tool(
                    "tool-compare",
                    Icon::new(Lucide::GitCompare),
                    if can_compare {
                        tr("toolbar.compare_with_left_tab_ctrl_alt_d")
                    } else {
                        tr("toolbar.comparison_needs_a_regular_file_tab")
                    },
                    Box::new(CompareWithLeft),
                )
                .disabled(!can_compare),
            )
            .when(can_compare_saved, |this| {
                this.child(tool(
                    "tool-compare-saved",
                    Icon::new(Lucide::FileDiff),
                    tr("toolbar.compare_with_saved_ctrl_shift_d"),
                    Box::new(CompareWithSaved),
                ))
            })
            .child(tool(
                "tool-find",
                Icon::new(IconName::Search),
                tr("toolbar.find_ctrl_f"),
                Box::new(input::Search),
            ))
            .map(|this| {
                #[cfg(feature = "ai")]
                let this = this.child(
                    tool(
                        "tool-agent",
                        Icon::new(IconName::Bot),
                        tr("toolbar.agent_ctrl_i"),
                        Box::new(ToggleAgentPanel),
                    )
                    .selected(self.agent_panel_open())
                    .disabled(document.diff.is_some()),
                );
                this
            })
            .when_some(diff_view, |this, (mode, expanded)| {
                let button = |id: &'static str, label: &'static str, tooltip: &'static str| {
                    Button::new(id)
                        .ghost()
                        .small()
                        .label(label)
                        .tooltip(tooltip)
                };
                this.child(div().flex_1())
                    .child(
                        Button::new("diff-prev")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowUp)
                            .tooltip(tr("toolbar.previous_difference"))
                            .on_click(cx.listener(|this, _, _, cx| this.step_diff(false, cx))),
                    )
                    .child(
                        Button::new("diff-next")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowDown)
                            .tooltip(tr("toolbar.next_difference"))
                            .on_click(cx.listener(|this, _, _, cx| this.step_diff(true, cx))),
                    )
                    .child(separator())
                    .child(
                        button(
                            "diff-split",
                            tr("toolbar.side_by_side"),
                            tr("toolbar.two_files_side_by_side"),
                        )
                        .selected(mode == DiffMode::Split)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.set_diff_mode(DiffMode::Split, cx)),
                        ),
                    )
                    .child(
                        button(
                            "diff-unified",
                            tr("toolbar.unified"),
                            tr("toolbar.one_column_with_changes"),
                        )
                        .selected(mode == DiffMode::Unified)
                        .on_click(
                            cx.listener(|this, _, _, cx| this.set_diff_mode(DiffMode::Unified, cx)),
                        ),
                    )
                    .child(separator())
                    .child(
                        button(
                            "diff-expand",
                            tr("toolbar.whole_file"),
                            tr("toolbar.show_all_lines_or_only_the"),
                        )
                        .selected(expanded)
                        .on_click(cx.listener(|this, _, _, cx| this.toggle_diff_expanded(cx))),
                    )
            })
            .when_some(preview_mode, |this, current| {
                let tooltips = [
                    tr("toolbar.markdown_source_only_ctrl_shift_v"),
                    tr("toolbar.markdown_source_and_preview_side_by"),
                    tr("toolbar.markdown_preview_only"),
                ];
                PreviewMode::ALL.into_iter().zip(tooltips).fold(
                    // The spacer pushes the mode switch to the right edge.
                    this.child(div().flex_1()),
                    |this, (mode, tooltip)| {
                        this.child(
                            Button::new(("tool-preview", mode as usize))
                                .ghost()
                                .small()
                                .label(mode.label())
                                .tooltip(tooltip)
                                .selected(current == mode)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.set_preview_mode(mode, window, cx)
                                })),
                        )
                    },
                )
            })
    }
}
