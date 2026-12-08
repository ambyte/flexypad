//! The title bar with the main menus, and menu lists shared with the status bar.

use crate::i18n::tr;
use gpui_kit::component::{
    Sizable as _, ThemeMode, TitleBar,
    button::{Button, ButtonVariants as _},
    h_flex, input,
    menu::{DropdownMenu as _, PopupMenu},
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::*;
use crate::document::PreviewMode;
use crate::encoding::TextEncoding;
use crate::i18n::UiLanguage;
use crate::language::Language;
use crate::settings::ThemeChoice;
use crate::themes;

/// Height of the scrollable language list.
const LONG_MENU_HEIGHT: f32 = 420.0;

impl FlexyPad {
    pub(super) fn render_title_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let focus = self.action_focus(cx);
        TitleBar::new().child(
            h_flex()
                .gap_0p5()
                .child(self.file_menu(focus.clone()))
                .child(edit_menu(focus.clone()))
                .child(self.view_menu(focus.clone(), cx))
                .child(self.encoding_menu(focus.clone()))
                .child(self.language_menu(focus.clone()))
                .child(self.tools_menu(focus.clone(), cx))
                .child(help_menu(focus)),
        )
    }

    fn file_menu(&self, focus: FocusHandle) -> impl IntoElement {
        let recents: Vec<SharedString> = self
            .settings
            .recent_files
            .iter()
            .map(|path| path.to_string_lossy().into_owned().into())
            .collect();
        menu_button("menu-file", tr("menus.file")).dropdown_menu(move |menu, window, cx| {
            let recents = recents.clone();
            menu.action_context(focus.clone())
                .menu(tr("menus.new"), Box::new(NewFile))
                .menu(tr("menus.open"), Box::new(OpenFile))
                .submenu(tr("menus.recent_files"), window, cx, move |menu, _, _| {
                    if recents.is_empty() {
                        return menu.label(tr("menus.no_recent_files"));
                    }
                    recents
                        .iter()
                        .enumerate()
                        .fold(menu, |menu, (index, path)| {
                            menu.menu(path.clone(), Box::new(OpenRecent(index)))
                        })
                })
                .separator()
                .menu(tr("common.save"), Box::new(Save))
                .menu(tr("menus.save_as"), Box::new(SaveAs))
                .menu(tr("menus.save_all"), Box::new(SaveAll))
                .separator()
                .menu(tr("common.close_tab"), Box::new(CloseTab))
                .menu(tr("menus.close_other_tabs"), Box::new(CloseOtherTabs))
                .separator()
                .menu(tr("menus.exit"), Box::new(Quit))
        })
    }

    fn view_menu(&self, focus: FocusHandle, cx: &App) -> impl IntoElement {
        let settings = &self.settings;
        let (sidebar, multiline_tabs, wrap, numbers, whitespace, theme) = (
            settings.show_sidebar,
            settings.multiline_tabs,
            settings.word_wrap,
            settings.line_numbers,
            settings.show_whitespace,
            settings.theme,
        );
        let color_theme = settings.color_theme.clone();
        let ui_language = settings.ui_language;
        let document = self.active_document();
        let can_split = self.pane_documents(document.id, cx).len() > 1;
        let multiple_panes = self.pane_nodes(cx).len() > 1;
        let preview_mode = (document.language.id() == "markdown").then_some(document.preview);
        #[cfg(feature = "ai")]
        let agent_open = self.agent_panel_open();

        menu_button("menu-view", tr("menus.view")).dropdown_menu(move |menu, window, cx| {
            menu.action_context(focus.clone())
                .menu_with_disabled(
                    tr("panes.move_right"),
                    Box::new(MoveToPaneRight),
                    !can_split,
                )
                .menu_with_disabled(tr("panes.move_down"), Box::new(MoveToPaneDown), !can_split)
                .menu_with_disabled(
                    tr("panes.move_next"),
                    Box::new(MoveToNextPane),
                    !multiple_panes,
                )
                .menu_with_disabled(tr("panes.next"), Box::new(NextPane), !multiple_panes)
                .menu_with_disabled(
                    tr("panes.previous"),
                    Box::new(PreviousPane),
                    !multiple_panes,
                )
                .menu_with_disabled(tr("panes.merge"), Box::new(MergePanes), !multiple_panes)
                .separator()
                .menu_with_check(tr("menus.sidebar"), sidebar, Box::new(ToggleSidebar))
                .map(|menu| {
                    #[cfg(feature = "ai")]
                    let menu = menu
                        .menu_with_check(tr("menus.agent"), agent_open, Box::new(ToggleAgentPanel))
                        .menu(tr("menus.agent_settings"), Box::new(OpenAgentSettings));
                    menu
                })
                .menu_with_check(
                    tr("menus.multi_row_tabs"),
                    multiline_tabs,
                    Box::new(ToggleMultilineTabs),
                )
                .separator()
                .when_some(preview_mode, |menu, current| {
                    PreviewMode::ALL
                        .into_iter()
                        .fold(menu, |menu, mode| {
                            menu.menu_with_check(
                                format!("Markdown: {}", mode.label()),
                                current == mode,
                                Box::new(SetPreviewMode(mode)),
                            )
                        })
                        .separator()
                })
                .menu_with_check(tr("menus.word_wrap"), wrap, Box::new(ToggleWordWrap))
                .menu_with_check(
                    tr("menus.line_numbers"),
                    numbers,
                    Box::new(ToggleLineNumbers),
                )
                .menu_with_check(
                    tr("menus.show_whitespace"),
                    whitespace,
                    Box::new(ToggleWhitespace),
                )
                .separator()
                .menu(tr("menus.zoom_in"), Box::new(ZoomIn))
                .menu(tr("menus.zoom_out"), Box::new(ZoomOut))
                .menu(tr("menus.reset_zoom"), Box::new(ResetZoom))
                .separator()
                .submenu(tr("menus.theme"), window, cx, {
                    let color_theme = color_theme.clone();
                    move |menu, window, cx| {
                        theme_items(menu, theme, color_theme.clone(), window, cx)
                    }
                })
                .submenu(
                    tr("menus.interface_language"),
                    window,
                    cx,
                    move |menu, _, _| {
                        UiLanguage::ALL.into_iter().fold(menu, |menu, choice| {
                            menu.menu_with_check(
                                choice.label(),
                                choice == ui_language,
                                Box::new(SetUiLanguage(choice)),
                            )
                        })
                    },
                )
        })
    }

    fn encoding_menu(&self, focus: FocusHandle) -> impl IntoElement {
        let encoding = self.active_document().encoding;
        menu_button("menu-encoding", tr("menus.encoding")).dropdown_menu(move |menu, window, cx| {
            menu.action_context(focus.clone())
                .submenu(tr("menus.reopen_as"), window, cx, |menu, _, _| {
                    TextEncoding::ALL.into_iter().fold(menu, |menu, encoding| {
                        menu.menu(
                            encoding.menu_label(),
                            Box::new(ReopenWithEncoding(encoding)),
                        )
                    })
                })
                .submenu(tr("menus.save_as_2"), window, cx, move |menu, _, _| {
                    save_encoding_items(menu, encoding)
                })
        })
    }

    fn language_menu(&self, focus: FocusHandle) -> impl IntoElement {
        let language = self.active_document().language;
        menu_button("menu-language", tr("menus.language"))
            .dropdown_menu(move |menu, _, _| language_items(menu, focus.clone(), language))
    }
}

fn menu_button(id: &'static str, label: &'static str) -> Button {
    Button::new(id).ghost().small().label(label)
}

fn help_menu(focus: FocusHandle) -> impl IntoElement {
    menu_button("menu-help", tr("help.menu")).dropdown_menu(move |menu, _, _| {
        menu.action_context(focus.clone())
            .menu(tr("help.website"), Box::new(OpenWebsite))
            .menu(tr("help.shortcuts"), Box::new(ShowShortcuts))
            .separator()
            .menu(tr("help.check_updates"), Box::new(CheckForUpdates))
            .separator()
            .menu(tr("help.about"), Box::new(ShowAbout))
    })
}

fn edit_menu(focus: FocusHandle) -> impl IntoElement {
    menu_button("menu-edit", tr("menus.edit")).dropdown_menu(move |menu, _, _| {
        menu.action_context(focus.clone())
            .menu(tr("menus.undo"), Box::new(input::Undo))
            .menu(tr("menus.redo"), Box::new(input::Redo))
            .separator()
            .menu(tr("menus.cut"), Box::new(input::Cut))
            .menu(tr("menus.copy"), Box::new(input::Copy))
            .menu(tr("menus.paste"), Box::new(input::Paste))
            .menu(tr("menus.select_all"), Box::new(input::SelectAll))
            .menu(
                tr("menus.select_all_occurrences"),
                Box::new(SelectAllOccurrences),
            )
            .separator()
            .menu(tr("menus.find"), Box::new(input::Search))
            .menu(tr("search.replace"), Box::new(input::Replace))
            .menu(tr("menus.go_to_line"), Box::new(GoToLine))
            .menu(tr("menus.compare_with_left_tab"), Box::new(CompareWithLeft))
            .menu(tr("menus.compare_with_saved"), Box::new(CompareWithSaved))
            .separator()
            .menu(tr("menus.toggle_comment"), Box::new(ToggleComment))
            .menu(tr("menus.format"), Box::new(FormatDocument))
    })
}

/// The light/dark choice, then the downloaded color themes grouped by mode.
fn theme_items(
    menu: PopupMenu,
    current: ThemeChoice,
    color_theme: Option<String>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let menu = [ThemeChoice::System, ThemeChoice::Light, ThemeChoice::Dark]
        .into_iter()
        .fold(menu, |menu, choice| {
            menu.menu_with_check(
                choice.label(),
                choice == current && color_theme.is_none(),
                Box::new(SetTheme(choice)),
            )
        })
        .separator();
    [
        (tr("menus.light_schemes"), ThemeMode::Light),
        (tr("menus.dark_schemes"), ThemeMode::Dark),
    ]
    .into_iter()
    .fold(menu, |menu, (label, mode)| {
        let names = themes::names(mode, cx);
        if names.is_empty() {
            return menu;
        }
        let color_theme = color_theme.clone();
        menu.submenu(label, window, cx, move |menu, _, _| {
            names.iter().fold(menu, |menu, name| {
                menu.menu_with_check(
                    name.clone(),
                    color_theme.as_deref() == Some(name.as_ref()),
                    Box::new(SetColorTheme(name.clone())),
                )
            })
        })
    })
}

/// Every encoding as a save target, with `current` checked.
fn save_encoding_items(menu: PopupMenu, current: TextEncoding) -> PopupMenu {
    TextEncoding::ALL.into_iter().fold(menu, |menu, item| {
        menu.menu_with_check(
            item.menu_label(),
            item == current,
            Box::new(SaveWithEncoding(item)),
        )
    })
}

/// Every highlighting language in a scrollable list, with `current` checked.
fn language_items(menu: PopupMenu, focus: FocusHandle, current: Language) -> PopupMenu {
    Language::all().iter().fold(
        menu.action_context(focus)
            .scrollable(true)
            .max_h(px(LONG_MENU_HEIGHT)),
        |menu, item| {
            menu.menu_with_check(
                item.label(),
                *item == current,
                Box::new(SetLanguage(item.id().into())),
            )
        },
    )
}
