//! Cancellable ChatGPT sign-in in the settings sheet. This child module shares
//! SettingsForm's private state; no authentication or secret I/O runs on GPUI.

use futures::StreamExt as _;

use super::*;
use crate::ai::{chatgpt, runtime};

pub(super) struct SignIn {
    prompt: Option<(String, Option<String>)>,
    _task: Task<()>,
}

impl SettingsForm {
    pub(super) fn start_sign_in(
        &mut self,
        existing: Option<ProviderEntry>,
        device: bool,
        cx: &mut Context<Self>,
    ) {
        if self.adding_provider {
            return;
        }
        self.vendor = "chatgpt";
        let replacing = existing.is_some();
        let mut entry = existing.unwrap_or_else(|| ProviderEntry {
            id: self.allocate_id("p", cx),
            vendor: "chatgpt".into(),
            base_url: None,
            key: KeySource::OAuth,
        });
        entry.base_url = None;
        entry.key = KeySource::OAuth;
        self.adding_provider = true;
        self.provider_error = None;
        let (abort, mut events) = chatgpt::sign_in(device);
        let task = cx.spawn(async move |this, cx| {
            let _abort = abort;
            while let Some(event) = events.next().await {
                let finished = matches!(event, chatgpt::SignInEvent::Finished(_));
                if this
                    .update(cx, |this, cx| {
                        match event {
                            chatgpt::SignInEvent::Browser(url) => {
                                if let Some(state) = &mut this.sign_in {
                                    state.prompt = Some((url, None));
                                }
                            }
                            chatgpt::SignInEvent::Device { url, code } => {
                                if let Some(state) = &mut this.sign_in {
                                    state.prompt = Some((url, Some(code)));
                                }
                            }
                            chatgpt::SignInEvent::Finished(result) => {
                                match result {
                                    Ok(record) => {
                                        this.commit_sign_in(entry.clone(), record, replacing, cx)
                                    }
                                    Err(error) => {
                                        this.adding_provider = false;
                                        this.provider_error = Some(
                                            t!("agent_settings.sign_in_failed", error = error)
                                                .into(),
                                        );
                                    }
                                }
                                this.sign_in = None;
                            }
                        }
                        cx.notify();
                    })
                    .is_err()
                    || finished
                {
                    break;
                }
            }
        });
        self.sign_in = Some(SignIn {
            prompt: None,
            _task: task,
        });
        cx.notify();
    }

    /// After authorization, saving and registering the account finish together even
    /// if the sheet closes. Until this point dropping the sheet simply cancels OAuth.
    fn commit_sign_in(
        &mut self,
        entry: ProviderEntry,
        record: String,
        replacing: bool,
        cx: &mut Context<Self>,
    ) {
        let provider = entry.id.clone();
        let save_entry = entry.clone();
        let receiver = runtime::detached(async move { chatgpt::save(&save_entry, &record).await });
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let mut result = receiver
                .await
                .unwrap_or_else(|_| Err(tr("agent_settings.cancelled").into()));
            if result.is_ok() {
                let mut registered = false;
                let cleanup = entry.clone();
                store.update(cx, |store, cx| {
                    store.update(cx, |settings| {
                        if let Some(saved) = settings
                            .providers
                            .iter_mut()
                            .find(|saved| saved.id == entry.id)
                        {
                            *saved = entry;
                            registered = true;
                        } else if !replacing {
                            settings.providers.push(entry);
                            registered = true;
                        }
                    })
                });
                if !registered {
                    // A reopened sheet may remove the provider while a credential
                    // prompt is open. Do not resurrect it or leave new secrets behind.
                    drop(runtime::detached(
                        async move { chatgpt::forget(&cleanup).await },
                    ));
                    result = Err(tr("agent_settings.cancelled").into());
                }
            }
            this.update(cx, |this, cx| {
                this.adding_provider = false;
                match result {
                    Ok(()) => this.load_models(provider, cx),
                    Err(error) => {
                        this.provider_error =
                            Some(t!("agent_settings.could_not_store_key", error = error).into())
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn remove_signed_in_provider(
        &mut self,
        entry: ProviderEntry,
        cx: &mut Context<Self>,
    ) {
        self.adding_provider = true;
        self.provider_error = None;
        let id = entry.id.clone();
        let receiver = runtime::detached(async move { chatgpt::forget(&entry).await });
        let store = self.store.clone();
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(tr("agent_settings.cancelled").into()));
            if result.is_ok() {
                store.update(cx, |store, cx| {
                    store.update(cx, |settings| {
                        settings.remove_provider(&id);
                    })
                });
            }
            this.update(cx, |this, cx| {
                this.adding_provider = false;
                if let Err(error) = result {
                    this.provider_error =
                        Some(t!("agent_settings.disconnect_failed", error = error).into());
                } else if this.catalog.as_ref().is_some_and(|(shown, _)| *shown == id) {
                    this.catalog = None;
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
        cx.notify();
    }

    pub(super) fn render_sign_in(&self, cx: &mut Context<Self>) -> Div {
        v_flex()
            .gap_2()
            .child(note(tr("agent_settings.chatgpt_hint"), cx))
            .when_some(self.sign_in.as_ref(), |form, state| {
                form.child(note(tr("agent_settings.sign_in_waiting"), cx))
                    .when_some(state.prompt.clone(), |form, (url, code)| {
                        form.when_some(code, |form, code| {
                            let copy = code.clone();
                            form.child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .text_sm()
                                            .child(t!("agent_settings.device_code", code = code)),
                                    )
                                    .child(
                                        Button::new("chatgpt-copy-code")
                                            .small()
                                            .outline()
                                            .label(tr("agent_settings.copy_code"))
                                            .on_click(move |_, _, cx| {
                                                cx.write_to_clipboard(ClipboardItem::new_string(
                                                    copy.clone(),
                                                ))
                                            }),
                                    ),
                            )
                        })
                        .child(
                            Button::new("chatgpt-open-sign-in")
                                .small()
                                .outline()
                                .label(tr("agent_settings.open_sign_in"))
                                .on_click(move |_, _, cx| cx.open_url(&url)),
                        )
                    })
                    .child(
                        Button::new("chatgpt-cancel-sign-in")
                            .small()
                            .outline()
                            .label(tr("agent_settings.cancel_sign_in"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sign_in = None;
                                this.adding_provider = false;
                                cx.notify();
                            })),
                    )
            })
            .when(!self.adding_provider, |form| {
                form.child(
                    Button::new("chatgpt-device-sign-in")
                        .small()
                        .outline()
                        .label(tr("agent_settings.sign_in_device"))
                        .on_click(cx.listener(|this, _, _, cx| this.start_sign_in(None, true, cx))),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{AiSettings, AiStore, SettingsForm, SignIn};
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
        Styled as _, TestAppContext, Window, WindowBounds, WindowOptions, div, px, size,
    };

    struct Host(Entity<SettingsForm>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full().child(self.0.clone())
        }
    }

    #[gpui_kit::test]
    fn device_code_can_be_copied_and_sign_in_cancelled_without_adding_a_provider(
        cx: &mut TestAppContext,
    ) {
        cx.update(gpui_kit::init);
        let opening = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(700.), px(1200.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let store = cx.new(|_| AiStore {
                        settings: AiSettings::default(),
                        version: 0,
                    });
                    let form = cx.new(|cx| {
                        let mut form = SettingsForm::fields(store, window, cx);
                        form.vendor = "chatgpt";
                        form.adding_provider = true;
                        form.sign_in = Some(SignIn {
                            prompt: Some((
                                "https://auth.openai.com/codex/device".into(),
                                Some("TEST-CODE".into()),
                            )),
                            _task: cx.spawn(async |_, _| futures::future::pending::<()>().await),
                        });
                        form
                    });
                    cx.new(|_| Host(form))
                },
            )
        });
        let (handle, host) = crate::app::finish_opening_test_window(cx, opening).unwrap();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            assert!(window.find("chatgpt-copy-code").visible());
            assert_eq!(window.find("agent-add-provider").disabled(), Some(true));
            assert_eq!(window.find("agent-vendor").disabled(), Some(true));
            window.click("chatgpt-copy-code", cx);
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().as_deref(),
                Some("TEST-CODE")
            );
            window.click("chatgpt-cancel-sign-in", cx);
            let form = host.read(cx).0.read(cx);
            assert!(form.sign_in.is_none());
            assert!(!form.adding_provider);
            assert!(form.store.read(cx).settings().providers.is_empty());
            assert!(window.try_find("chatgpt-cancel-sign-in").is_none());
            assert!(window.find("chatgpt-device-sign-in").visible());
        })
        .unwrap();
    }
}
