//! Searchable pickers of the status bar: the highlighting language (about 200 of them) and the
//! save encoding. Typing filters the list and highlights the matched part of each name.

use std::rc::Rc;

use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _,
    command::{Command, CommandItem, CommandState},
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::SetLanguage;
use crate::document::SaveOption;
use crate::encoding::TextEncoding;
use crate::i18n::tr;
use crate::language::Language;

const PICKER_WIDTH: f32 = 380.0;

/// Applies the item at a row of the picker list to the view.
type OnPick = dyn Fn(&mut FlexyPad, usize, &mut Window, &mut Context<FlexyPad>);

impl FlexyPad {
    pub(super) fn pick_language(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.active_document().language;
        let items = Language::all()
            .iter()
            .map(|language| {
                CommandItem::new()
                    .label(language.label())
                    .keywords([language.id()])
                    .checked(*language == current)
            })
            .collect();
        self.open_picker(
            self.language_picker.clone(),
            tr("pickers.type_a_language_name"),
            items,
            Rc::new(|this, row, window, cx| {
                if let Some(language) = Language::all().get(row) {
                    this.on_set_language(&SetLanguage(language.id().into()), window, cx);
                }
            }),
            window,
            cx,
        );
    }

    pub(super) fn pick_encoding(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.active_document().encoding;
        let items = TextEncoding::ALL
            .into_iter()
            .map(|encoding| {
                CommandItem::new()
                    .label(encoding.menu_label())
                    .keywords([encoding.short_label()])
                    .checked(encoding == current)
            })
            .collect();
        self.open_picker(
            self.encoding_picker.clone(),
            tr("pickers.type_an_encoding_name"),
            items,
            Rc::new(|this, row, _, cx| {
                if let Some(&encoding) = TextEncoding::ALL.get(row) {
                    this.change_option(SaveOption::Encoding(encoding), cx);
                }
            }),
            window,
            cx,
        );
    }

    fn open_picker(
        &mut self,
        state: Entity<CommandState>,
        placeholder: &'static str,
        items: Rc<[CommandItem]>,
        on_pick: Rc<OnPick>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        state.update(cx, |state, cx| state.set_query("", window, cx));
        let view = cx.entity().downgrade();
        let palette = state.clone();
        window.open_dialog(cx, move |dialog, _, _| {
            let (state, items, on_pick, view) = (
                palette.clone(),
                items.clone(),
                on_pick.clone(),
                view.clone(),
            );
            dialog
                .close_button(false)
                .p_0()
                .w(px(PICKER_WIDTH))
                .content(move |content, _, _| {
                    let (on_pick, view) = (on_pick.clone(), view.clone());
                    content.child(
                        Command::new(&state)
                            .bordered(false)
                            .highlight_matches(true)
                            .placeholder(placeholder)
                            .items(items.iter().cloned())
                            .empty(|_, _, cx| {
                                div()
                                    .p_3()
                                    .text_sm()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tr("pickers.nothing_found"))
                            })
                            .on_confirm(move |index, window, cx| {
                                window.close_dialog(cx);
                                view.update(cx, |this, cx| {
                                    on_pick(this, index.row, window, cx);
                                    this.focus_editor(window, cx);
                                })
                                .ok();
                            }),
                    )
                })
        });
        state.update(cx, |state, cx| state.focus(window, cx));
    }
}
