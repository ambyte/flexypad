//! Help commands and background update feedback; no document text is retained here.

use gpui_kit::base::{Link, TestSupportExt as _};
use gpui_kit::component::{
    ActiveTheme as _, WindowExt as _, button::Button, dialog::DialogFooter, h_flex, input,
    kbd::Kbd, notification::Notification, v_flex,
};
use gpui_kit::*;

use super::FlexyPad;
use crate::actions::*;
use crate::i18n::{t, tr};
use crate::updates;

const LICENSE_URL: &str = "https://github.com/ambyte/flexypad/blob/main/LICENSE";

impl FlexyPad {
    pub(super) fn on_open_website(
        &mut self,
        _: &OpenWebsite,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.open_url(updates::WEBSITE);
    }

    pub(super) fn on_check_for_updates(
        &mut self,
        _: &CheckForUpdates,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.check_for_updates(true, window, cx);
    }

    pub(super) fn check_for_updates(
        &mut self,
        manual: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.update_requested |= manual;
        if manual {
            window.push_notification(tr("help.checking"), cx);
        }
        if self.update_task.is_some() {
            return;
        }
        let task = cx.background_spawn(async { updates::prepare() });
        self.update_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.update_task = None;
                let manual = std::mem::take(&mut this.update_requested);
                match result {
                    Ok(Some(updates::AvailableUpdate::Browser(update))) => {
                        notify_update(update, window, cx)
                    }
                    Ok(Some(updates::AvailableUpdate::Ready(manager, asset))) => {
                        notify_ready(manager, asset, cx.entity().downgrade(), window, cx);
                    }
                    Ok(None) if manual => window.push_notification(
                        t!("help.up_to_date", version = updates::CURRENT_VERSION),
                        cx,
                    ),
                    Err(error) if manual => window.push_notification(
                        t!("help.update_failed", reason = error.to_string()),
                        cx,
                    ),
                    _ => {}
                }
            })
            .ok();
        }));
    }

    pub(super) fn on_show_shortcuts(
        &mut self,
        _: &ShowShortcuts,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Resolve against the editor's focus path even while the dialog owns focus.
        let focus = self.action_focus(cx);
        window.open_dialog(cx, move |dialog, window, _| {
            let rows = shortcut_commands()
                .into_iter()
                .filter_map(|(label, action)| {
                    Kbd::binding_for_action_in(action.as_ref(), &focus, window).map(|kbd| {
                        h_flex()
                            .w_full()
                            .justify_between()
                            .gap_4()
                            .child(tr(label))
                            .child(kbd)
                    })
                });
            dialog
                .title(tr("help.shortcuts_title"))
                .child(v_flex().gap_2().children(rows))
                .footer(close_footer())
        });
    }

    pub(super) fn on_show_about(
        &mut self,
        _: &ShowAbout,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        open_about(window, cx);
    }
}

fn open_about(window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, |dialog, _, cx| {
        dialog
            .title(tr("help.about_title"))
            .child(
                v_flex()
                    .gap_5()
                    .py_2()
                    .child(
                        v_flex()
                            .items_center()
                            .gap_3()
                            .child(
                                div().id("about-icon").test_support().size_20().child(
                                    img(crate::APP_ICON_PATH)
                                        .size_full()
                                        .object_fit(ObjectFit::Contain),
                                ),
                            )
                            .child(
                                v_flex()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_2xl()
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .child(tr("help.product_name")),
                                    )
                                    .child(
                                        div()
                                            .text_sm()
                                            .text_color(cx.theme().muted_foreground)
                                            .child(t!(
                                                "help.version",
                                                version = updates::CURRENT_VERSION
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_center()
                                    .text_color(cx.theme().muted_foreground)
                                    .child(tr("help.description")),
                            ),
                    )
                    .child(
                        v_flex()
                            .items_center()
                            .gap_2()
                            .pt_4()
                            .border_t_1()
                            .border_color(cx.theme().border)
                            .child(t!("help.author", author = "Sergey Gulyaev"))
                            .child(about_link(
                                "about-license",
                                tr("help.license"),
                                LICENSE_URL,
                                cx,
                            )),
                    ),
            )
            .footer(
                DialogFooter::new()
                    .child(about_link(
                        "about-website",
                        tr("help.website"),
                        updates::WEBSITE,
                        cx,
                    ))
                    .child(
                        Button::new("close-help")
                            .label(tr("help.close"))
                            .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
            )
    });
}

fn about_link(
    id: &'static str,
    label: &'static str,
    url: &'static str,
    cx: &App,
) -> impl IntoElement {
    div().id(id).test_support().child(
        Link::new("external-link")
            .href(url)
            .accessibility_label(label)
            .open_with(|url, _, _, cx| cx.open_url(url))
            .text_sm()
            .text_color(cx.theme().link)
            .underline()
            .cursor_pointer()
            .focus_visible(|style| style.bg(cx.theme().muted))
            .child(label),
    )
}

fn notify_update(update: updates::Update, window: &mut Window, cx: &mut App) {
    window.push_notification(
        Notification::new()
            .id::<updates::Update>()
            .autohide(false)
            .content(move |_, _, _| {
                let url = update.url.clone();
                v_flex()
                    .gap_2()
                    .child(t!(
                        "help.update_available",
                        version = update.version,
                        current = updates::CURRENT_VERSION
                    ))
                    .child(tr("help.update_hint"))
                    .child(
                        Button::new("open-release")
                            .label(tr("help.update"))
                            .on_click(move |_, _, cx| cx.open_url(&url)),
                    )
                    .into_any_element()
            }),
        cx,
    );
}

fn notify_ready(
    manager: velopack::UpdateManager,
    asset: velopack::VelopackAsset,
    app: WeakEntity<FlexyPad>,
    window: &mut Window,
    cx: &mut App,
) {
    window.push_notification(
        Notification::new()
            .id::<updates::Update>()
            .autohide(false)
            .content(move |_, _, _| {
                let manager = manager.clone();
                let asset = asset.clone();
                let app = app.clone();
                v_flex()
                    .gap_2()
                    .child(t!(
                        "help.update_available",
                        version = asset.Version,
                        current = updates::CURRENT_VERSION
                    ))
                    .child(
                        Button::new("install-update")
                            .label(tr("help.restart_update"))
                            .on_click(move |_, window, cx| {
                                app.update(cx, |this, cx| {
                                    this.install_update(manager.clone(), asset.clone(), window, cx);
                                })
                                .ok();
                            }),
                    )
                    .into_any_element()
            }),
        cx,
    );
}

impl FlexyPad {
    fn install_update(
        &mut self,
        manager: velopack::UpdateManager,
        asset: velopack::VelopackAsset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.update_task.is_some() || self.saves_in_flight != 0 {
            window.push_notification(tr("help.update_retry"), cx);
            return;
        }
        self.session_task = None;
        for document in &mut self.documents {
            document.backup_stale = true;
        }
        let (backups, snapshot) = self.collect_pending(cx);
        let previous = self.session_write.take();
        let (sender, receiver) = futures::channel::oneshot::channel();
        self.session_write = Some(cx.background_spawn(async move {
            if let Some(previous) = previous {
                previous.await;
            }
            let result = (|| {
                for (id, text) in backups {
                    crate::session::write_backup_checked(id, &text)?;
                }
                crate::session::save_checked(&snapshot)?;
                Ok::<_, anyhow::Error>(snapshot)
            })();
            sender.send(result).ok();
        }));
        self.update_task = Some(cx.spawn_in(window, async move |this, cx| {
            let result = receiver.await.unwrap_or_else(|error| Err(error.into()));
            this.update_in(cx, |this, window, cx| {
                this.update_task = None;
                this.update_requested = false;
                let result = result.and_then(|snapshot| {
                    if this.session_task.is_some()
                        || this.saves_in_flight != 0
                        || this
                            .documents
                            .iter()
                            .any(|doc| doc.dirty && doc.backup_stale)
                    {
                        return Ok(false);
                    }
                    let (_, current) = this.collect_pending(cx);
                    if serde_json::to_value(current)? != serde_json::to_value(snapshot)? {
                        return Ok(false);
                    }
                    manager.wait_exit_then_apply_updates(
                        &asset,
                        false,
                        true,
                        std::iter::empty::<String>(),
                    )?;
                    Ok(true)
                });
                match result {
                    Ok(true) => cx.quit(),
                    Ok(false) => {
                        this.schedule_session(cx);
                        window.push_notification(tr("help.update_retry"), cx);
                    }
                    Err(error) => {
                        for document in &mut this.documents {
                            document.backup_stale = true;
                        }
                        this.schedule_session(cx);
                        window.push_notification(
                            t!("help.update_failed", reason = error.to_string()),
                            cx,
                        );
                    }
                }
            })
            .ok();
        }));
    }
}

fn close_footer() -> DialogFooter {
    DialogFooter::new().child(
        Button::new("close-help")
            .label(tr("help.close"))
            .on_click(|_, window, cx| window.close_dialog(cx)),
    )
}

fn shortcut_commands() -> Vec<(&'static str, Box<dyn Action>)> {
    let commands: Vec<(&'static str, Box<dyn Action>)> = vec![
        ("menus.new", Box::new(NewFile)),
        ("menus.open", Box::new(OpenFile)),
        ("common.save", Box::new(Save)),
        ("menus.save_as", Box::new(SaveAs)),
        ("menus.save_all", Box::new(SaveAll)),
        ("common.close_tab", Box::new(CloseTab)),
        ("help.next_tab", Box::new(NextTab)),
        ("help.previous_tab", Box::new(PreviousTab)),
        ("panes.move_right", Box::new(MoveToPaneRight)),
        ("panes.move_down", Box::new(MoveToPaneDown)),
        ("panes.move_next", Box::new(MoveToNextPane)),
        ("panes.next", Box::new(NextPane)),
        ("panes.previous", Box::new(PreviousPane)),
        ("panes.merge", Box::new(MergePanes)),
        ("menus.undo", Box::new(input::Undo)),
        ("menus.redo", Box::new(input::Redo)),
        ("menus.cut", Box::new(input::Cut)),
        ("menus.copy", Box::new(input::Copy)),
        ("menus.paste", Box::new(input::Paste)),
        ("menus.select_all", Box::new(input::SelectAll)),
        ("menus.find", Box::new(input::Search)),
        ("search.replace", Box::new(input::Replace)),
        ("menus.go_to_line", Box::new(GoToLine)),
        (
            "menus.select_all_occurrences",
            Box::new(SelectAllOccurrences),
        ),
        ("menus.toggle_comment", Box::new(ToggleComment)),
        ("menus.format", Box::new(FormatDocument)),
        ("menus.compare_with_left_tab", Box::new(CompareWithLeft)),
        ("menus.compare_with_saved", Box::new(CompareWithSaved)),
        ("help.markdown", Box::new(CyclePreviewMode)),
        ("menus.word_wrap", Box::new(ToggleWordWrap)),
        ("menus.sidebar", Box::new(ToggleSidebar)),
        ("help.toggle_theme", Box::new(ToggleTheme)),
        ("menus.zoom_in", Box::new(ZoomIn)),
        ("menus.zoom_out", Box::new(ZoomOut)),
        ("menus.reset_zoom", Box::new(ResetZoom)),
    ];
    #[cfg(feature = "ai")]
    let commands = commands
        .into_iter()
        .chain([("menus.agent", Box::new(ToggleAgentPanel) as Box<dyn Action>)])
        .collect();
    commands
}

#[cfg(test)]
mod tests {
    use gpui_kit::component::{Theme, ThemeMode};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{AppContext as _, AssetSource as _, TestAppContext, WindowOptions};

    use super::{LICENSE_URL, notify_update, open_about, shortcut_commands};
    use crate::updates::Update;

    #[gpui_kit::test]
    fn update_button_opens_the_specific_release(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
        });
        // Deliberate fixture: exercise the production notification without a real network
        // request, session recovery, or unrelated editor services.
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| EmptyView))
        });
        let (handle, _view) = crate::app::finish_opening_test_window(cx, opening).unwrap();
        let url = "https://github.com/ambyte/flexypad/releases/tag/v0.2.0";
        cx.update_window(handle, |_, window, cx| {
            notify_update(
                Update {
                    version: "0.2.0".into(),
                    url: url.into(),
                },
                window,
                cx,
            );
            window.render_frame(cx);
            assert!(window.find("open-release").visible());
            window.click("open-release", cx);
        })
        .unwrap();
        assert_eq!(cx.opened_url().as_deref(), Some(url));
    }

    #[gpui_kit::test]
    fn about_has_icon_license_and_working_links_in_both_themes(cx: &mut TestAppContext) {
        cx.update(|cx| {
            gpui_kit::init(cx);
            cx.set_reduce_motion(true);
            let icon = crate::AppAssets
                .load(crate::APP_ICON_PATH)
                .unwrap()
                .unwrap();
            assert!(cx.svg_renderer().render_single_frame(&icon, 1.0).is_ok());
        });
        let opening = cx.update(|cx| {
            gpui_kit::open_window(WindowOptions::default(), cx, |_, cx| cx.new(|_| EmptyView))
        });
        let (handle, _view) = crate::app::finish_opening_test_window(cx, opening).unwrap();
        for mode in [ThemeMode::Light, ThemeMode::Dark] {
            cx.update_window(handle, |_, window, cx| {
                Theme::change(mode, Some(window), cx);
                open_about(window, cx);
                window.render_frame(cx);
                assert!(window.find("about-icon").visible());
                assert!(window.find("about-license").visible());
                assert!(window.find("about-website").visible());
                assert!(window.find("close-help").visible());
                assert!(
                    window.find("about-icon").bounds().bottom()
                        < window.find("about-license").bounds().top()
                );
                window.click("about-license", cx);
            })
            .unwrap();
            assert_eq!(cx.opened_url().as_deref(), Some(LICENSE_URL));
            cx.update_window(handle, |_, window, cx| {
                window.click("about-website", cx);
            })
            .unwrap();
            assert_eq!(cx.opened_url().as_deref(), Some(crate::updates::WEBSITE));
            cx.update_window(handle, |_, window, cx| {
                window.press("escape", cx);
            })
            .unwrap();
            cx.run_until_parked();
            cx.update_window(handle, |_, window, cx| {
                window.render_frame(cx);
                assert!(window.try_find("close-help").is_none());
            })
            .unwrap();
        }
    }

    #[core::prelude::v1::test]
    fn about_icon_is_embedded_and_listed() {
        let icon = crate::AppAssets
            .load(crate::APP_ICON_PATH)
            .unwrap()
            .unwrap();
        assert_eq!(crate::APP_ICON_PATH, "assets/flexypad.svg");
        assert!(
            std::str::from_utf8(&icon)
                .unwrap()
                .trim_start()
                .starts_with("<svg")
        );
        assert!(
            crate::AppAssets
                .list("assets/")
                .unwrap()
                .iter()
                .any(|path| path.as_ref() == crate::APP_ICON_PATH)
        );
        assert_eq!(env!("CARGO_PKG_LICENSE"), "Apache-2.0");
    }

    struct EmptyView;

    impl gpui_kit::Render for EmptyView {
        fn render(
            &mut self,
            _: &mut gpui_kit::Window,
            _: &mut gpui_kit::Context<Self>,
        ) -> impl gpui_kit::IntoElement {
            gpui_kit::div()
        }
    }

    #[core::prelude::v1::test]
    fn shortcut_labels_are_localized() {
        for (key, _) in shortcut_commands() {
            assert_ne!(crate::i18n::tr(key), key, "missing shortcut label {key}");
        }
    }
}
