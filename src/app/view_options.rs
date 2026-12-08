//! View options persisted in the settings: theme, zoom, wrapping, line numbers, whitespace,
//! sidebar and tab layout.

use gpui_kit::component::{ActiveTheme as _, Theme, ThemeMode, WindowExt as _};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::{
    ResetZoom, SetColorTheme, SetTheme, SetUiLanguage, ToggleLineNumbers, ToggleMultilineTabs,
    ToggleSidebar, ToggleTheme, ToggleWhitespace, ToggleWordWrap, ZoomIn, ZoomOut,
};
use crate::i18n::{self, t};
use crate::settings::{self, ThemeChoice};
use crate::themes;

impl FlexyPad {
    fn set_theme(&mut self, choice: ThemeChoice, window: &mut Window, cx: &mut Context<Self>) {
        self.settings.theme = choice;
        self.settings.color_theme = None;
        self.settings.save();
        themes::reset_to_defaults(cx);
        apply_theme(choice, window, cx);
        cx.notify();
    }

    fn set_color_theme(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !themes::apply(name, cx) {
            window.push_notification(t!("view_options.theme_was_not_found", name = name), cx);
            return;
        }
        // The theme fixes the mode, so the explicit light/dark choice follows it.
        self.settings.theme = if cx.theme().is_dark() {
            ThemeChoice::Dark
        } else {
            ThemeChoice::Light
        };
        self.settings.color_theme = Some(name.to_string());
        self.settings.save();
        cx.notify();
    }

    fn set_font_size(&mut self, size: f32, cx: &mut Context<Self>) {
        self.settings.set_font_size(size);
        self.settings.save();
        cx.notify();
    }

    /// Push the editor options from the settings to every open editor and persist them.
    fn apply_editor_options(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (wrap, numbers, whitespace) = (
            self.settings.word_wrap,
            self.settings.line_numbers,
            self.settings.show_whitespace,
        );
        for document in &self.documents {
            document.editor.update(cx, |editor, cx| {
                editor.set_soft_wrap(wrap, window, cx);
                editor.set_line_number(numbers, window, cx);
                editor.set_show_whitespaces(whitespace, window, cx);
            });
        }
        self.settings.save();
        cx.notify();
    }

    pub(super) fn on_toggle_wrap(
        &mut self,
        _: &ToggleWordWrap,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.word_wrap = !self.settings.word_wrap;
        self.apply_editor_options(window, cx);
    }

    pub(super) fn on_toggle_line_numbers(
        &mut self,
        _: &ToggleLineNumbers,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.line_numbers = !self.settings.line_numbers;
        self.apply_editor_options(window, cx);
    }

    pub(super) fn on_toggle_whitespace(
        &mut self,
        _: &ToggleWhitespace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.show_whitespace = !self.settings.show_whitespace;
        self.apply_editor_options(window, cx);
    }

    pub(super) fn on_toggle_sidebar(
        &mut self,
        _: &ToggleSidebar,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.show_sidebar = !self.settings.show_sidebar;
        self.settings.save();
        cx.notify();
    }

    pub(super) fn on_toggle_multiline_tabs(
        &mut self,
        _: &ToggleMultilineTabs,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.multiline_tabs = !self.settings.multiline_tabs;
        self.settings.save();
        cx.notify();
    }

    pub(super) fn on_toggle_theme(
        &mut self,
        _: &ToggleTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let next = if cx.theme().is_dark() {
            ThemeChoice::Light
        } else {
            ThemeChoice::Dark
        };
        self.set_theme(next, window, cx);
    }

    pub(super) fn on_set_theme(
        &mut self,
        action: &SetTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_theme(action.0, window, cx);
    }

    pub(super) fn on_set_ui_language(
        &mut self,
        action: &SetUiLanguage,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings.ui_language = action.0;
        self.settings.save();
        i18n::apply(action.0);
        cx.notify();
    }

    pub(super) fn on_set_color_theme(
        &mut self,
        action: &SetColorTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.set_color_theme(&action.0, window, cx);
    }

    pub(super) fn on_zoom_in(&mut self, _: &ZoomIn, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.settings.font_size + 1.0, cx);
    }

    pub(super) fn on_zoom_out(&mut self, _: &ZoomOut, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(self.settings.font_size - 1.0, cx);
    }

    pub(super) fn on_reset_zoom(&mut self, _: &ResetZoom, _: &mut Window, cx: &mut Context<Self>) {
        self.set_font_size(settings::DEFAULT_FONT_SIZE, cx);
    }
}

pub(super) fn apply_theme(choice: ThemeChoice, window: &mut Window, cx: &mut App) {
    match choice {
        ThemeChoice::System => Theme::sync_system_appearance(Some(window), cx),
        ThemeChoice::Light => Theme::change(ThemeMode::Light, Some(window), cx),
        ThemeChoice::Dark => Theme::change(ThemeMode::Dark, Some(window), cx),
    }
}
