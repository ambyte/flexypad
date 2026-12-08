//! Agent settings: the shared store of `ai.json` and the sheet that edits it (providers and
//! their keys, the models offered in chats, the default mode; MCP servers are in
//! `agent_mcp_settings`). Changes apply at once; secrets go to the system credential store on
//! a background thread.

use crate::i18n::{t, tr};
use gpui_kit::base::{ScrollBounce, TestSupportExt as _};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Selectable as _, Sizable as _, WindowExt as _,
    button::{Button, ButtonVariants as _},
    checkbox::Checkbox,
    h_flex,
    input::{Input, InputEvent, InputState},
    menu::{DropdownMenu as _, PopupMenuItem},
    scroll::{Scrollbar, ScrollbarMode},
    spinner::Spinner,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent_mcp_settings::McpForm;
use crate::ai::config::{self, AgentMode, AiSettings, KeySource, ModelEntry, ProviderEntry};
use crate::ai::secrets::{self, Backend};
use crate::ai::{agent, providers};

#[path = "agent_sign_in.rs"]
mod sign_in;

/// Width of the settings sheet.
const SHEET_WIDTH: f32 = 560.0;
/// Height of the scrolling list of a provider's models.
const MODEL_LIST_HEIGHT: f32 = 240.0;

/// `ai.json`, shared by the settings sheet and every chat.
pub(crate) struct AiStore {
    settings: AiSettings,
    version: u64,
}

impl AiStore {
    pub(crate) fn new(cx: &mut Context<Self>) -> Self {
        let settings = AiSettings::load();
        let servers = settings.mcp_servers.clone();
        cx.background_spawn(async move {
            if let Err(error) = config::read_or_migrate_mcp(&servers) {
                eprintln!("flexypad: cannot migrate MCP configuration: {error}");
            }
        })
        .detach();
        Self::from_settings(settings)
    }

    pub(crate) fn from_settings(settings: AiSettings) -> Self {
        Self {
            settings,
            version: 0,
        }
    }

    pub(crate) fn settings(&self) -> &AiSettings {
        &self.settings
    }

    /// Change the settings and write them in the background.
    pub(crate) fn update(&mut self, cx: &mut Context<Self>, change: impl FnOnce(&mut AiSettings)) {
        change(&mut self.settings);
        secrets::allow_file(self.settings.file_secrets);
        self.version += 1;
        if let Some(bytes) = self.settings.to_bytes() {
            let version = self.version;
            cx.background_spawn(async move { AiSettings::write(version, &bytes) })
                .detach();
        }
        cx.notify();
    }
}

/// Store or delete secrets off the UI thread; the system store may show a prompt.
pub(super) fn write_secrets(
    pairs: Vec<(String, String)>,
    cx: &mut App,
) -> Task<Result<(), String>> {
    cx.background_spawn(async move {
        for (key, value) in pairs {
            secrets::set(&key, &value)?;
        }
        Ok(())
    })
}

pub(super) fn delete_secrets(keys: Vec<String>, cx: &mut App) {
    cx.background_spawn(async move {
        for key in keys {
            if let Err(error) = secrets::delete(&key) {
                eprintln!("flexypad: cannot delete secret {key}: {error}");
            }
        }
    })
    .detach();
}

/// Open the agent settings in a sheet on the right.
pub(crate) fn open(store: &Entity<AiStore>, window: &mut Window, cx: &mut App) {
    let form = cx.new(|cx| SettingsForm::new(store.clone(), window, cx));
    window.open_sheet(cx, move |sheet, _, _| {
        sheet
            .title(tr("agent_settings.title"))
            .size(px(SHEET_WIDTH))
            .child(form.clone())
            .footer(
                h_flex().w_full().justify_end().child(
                    Button::new("agent-settings-done")
                        .primary()
                        .label(tr("agent_settings.done"))
                        .on_click(|_, window, cx| window.close_sheet(cx)),
                ),
            )
    });
}

enum Catalog {
    Loading,
    Loaded(Vec<String>),
    Failed(SharedString),
}

pub(super) struct SettingsForm {
    pub(super) store: Entity<AiStore>,
    backend: Option<Backend>,
    vendor: &'static str,
    base_url: Entity<InputState>,
    api_key: Entity<InputState>,
    adding_provider: bool,
    provider_error: Option<SharedString>,
    sign_in: Option<sign_in::SignIn>,
    /// The provider whose model list is shown, and that list.
    catalog: Option<(String, Catalog)>,
    model_filter: Entity<InputState>,
    manual_model: Entity<InputState>,
    model_scroll: UniformListScrollHandle,
    pub(super) mcp: McpForm,
    _subscriptions: Vec<Subscription>,
}

impl SettingsForm {
    fn new(store: Entity<AiStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut this = Self::fields(store, window, cx);
        this.refresh_backend(cx);
        this.load_mcp_json(window, cx);
        this.refresh_mcp_status(cx);
        this
    }

    /// Build retained controls separately from startup side effects.
    fn fields(store: Entity<AiStore>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
        };
        let base_url = input(tr("agent_settings.base_url_placeholder"), window, cx);
        let api_key = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(tr("agent_settings.api_key_placeholder"))
        });
        let model_filter = input(tr("agent_settings.filter_models"), window, cx);
        let manual_model = input(tr("agent_settings.model_id_placeholder"), window, cx);
        let mcp = McpForm::new(window, cx);
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            cx.subscribe(&model_filter, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.model_scroll = UniformListScrollHandle::new();
                    cx.notify();
                }
            }),
        ];
        Self {
            store,
            backend: None,
            vendor: providers::vendors().first().copied().unwrap_or("openai"),
            base_url,
            api_key,
            adding_provider: false,
            provider_error: None,
            sign_in: None,
            catalog: None,
            model_filter,
            manual_model,
            model_scroll: UniformListScrollHandle::new(),
            mcp,
            _subscriptions: subscriptions,
        }
    }

    /// A new id for a provider (`p`) or an MCP server (`m`).
    pub(super) fn allocate_id(&mut self, prefix: &str, cx: &mut Context<Self>) -> String {
        self.store.update(cx, |store, cx| {
            let mut id = String::new();
            store.update(cx, |s| id = s.allocate_id(prefix));
            id
        })
    }

    fn refresh_backend(&mut self, cx: &mut Context<Self>) {
        let task = cx.background_spawn(async { secrets::backend() });
        cx.spawn(async move |this, cx| {
            let backend = task.await;
            this.update(cx, |this, cx| {
                this.backend = Some(backend);
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn set_file_secrets(&mut self, allowed: bool, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.update(cx, |s| s.file_secrets = allowed)
        });
        self.refresh_backend(cx);
    }

    fn add_provider(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.adding_provider {
            return;
        }
        if self.vendor == "chatgpt" {
            self.start_sign_in(None, false, cx);
            return;
        }
        let vendor = self.vendor.to_string();
        let base_url = self.base_url.read(cx).value().trim().to_string();
        let typed_key = self.api_key.read(cx).value().trim().to_string();
        if vendor == config::CUSTOM_VENDOR && base_url.is_empty() {
            self.provider_error = Some(tr("agent_settings.custom_needs_url").into());
            cx.notify();
            return;
        }
        let key = if let Some(name) = KeySource::env_reference(&typed_key) {
            KeySource::Env(name)
        } else if !typed_key.is_empty() {
            KeySource::Stored
        } else if providers::key_optional(&vendor) {
            KeySource::None
        } else {
            self.provider_error = Some(tr("agent_settings.key_required").into());
            cx.notify();
            return;
        };
        let id = self.allocate_id("p", cx);
        let entry = ProviderEntry {
            id,
            vendor,
            base_url: (!base_url.is_empty()).then_some(base_url),
            key: key.clone(),
        };
        let pairs = match key {
            KeySource::Stored => vec![(entry.secret_key(), typed_key)],
            _ => Vec::new(),
        };
        self.adding_provider = true;
        self.provider_error = None;
        cx.notify();
        let task = write_secrets(pairs, cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.adding_provider = false;
                match result {
                    Ok(()) => {
                        let provider = entry.id.clone();
                        this.store.update(cx, |store, cx| {
                            store.update(cx, |s| s.providers.push(entry))
                        });
                        this.base_url
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        this.api_key
                            .update(cx, |input, cx| input.set_value("", window, cx));
                        this.load_models(provider, cx);
                    }
                    Err(error) => {
                        this.provider_error =
                            Some(t!("agent_settings.could_not_store_key", error = error).into());
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn remove_provider(&mut self, id: String, cx: &mut Context<Self>) {
        if self.adding_provider {
            return;
        }
        if let Some(entry) = self.store.read(cx).settings().provider(&id).cloned()
            && entry.key == KeySource::OAuth
        {
            self.remove_signed_in_provider(entry, cx);
            return;
        }
        let mut removed = None;
        self.store.update(cx, |store, cx| {
            store.update(cx, |s| removed = s.remove_provider(&id))
        });
        if let Some(provider) = removed
            && provider.key == KeySource::Stored
        {
            delete_secrets(vec![provider.secret_key()], cx);
        }
        if self.catalog.as_ref().is_some_and(|(shown, _)| *shown == id) {
            self.catalog = None;
        }
        cx.notify();
    }

    fn load_models(&mut self, provider: String, cx: &mut Context<Self>) {
        let Some(entry) = self.store.read(cx).settings().provider(&provider).cloned() else {
            return;
        };
        self.catalog = Some((provider.clone(), Catalog::Loading));
        self.model_scroll = UniformListScrollHandle::new();
        cx.notify();
        let receiver = agent::list_models(entry);
        cx.spawn(async move |this, cx| {
            let result = receiver
                .await
                .unwrap_or_else(|_| Err(tr("agent_settings.cancelled").to_string()));
            this.update(cx, |this, cx| {
                if this
                    .catalog
                    .as_ref()
                    .is_some_and(|(shown, _)| *shown == provider)
                {
                    this.catalog = Some((
                        provider,
                        match result {
                            Ok(models) => Catalog::Loaded(models),
                            Err(error) => Catalog::Failed(error.into()),
                        },
                    ));
                    cx.notify();
                }
            })
            .ok();
        })
        .detach();
    }

    fn toggle_model(&mut self, model: ModelEntry, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.update(cx, |s| s.toggle_model(model)));
    }

    fn add_manual_model(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some((provider, _)) = &self.catalog else {
            return;
        };
        let model = self.manual_model.read(cx).value().trim().to_string();
        if model.is_empty() {
            return;
        }
        let entry = ModelEntry {
            provider: provider.clone(),
            model,
        };
        if !self.store.read(cx).settings().models.contains(&entry) {
            self.toggle_model(entry, cx);
        }
        self.manual_model
            .update(cx, |input, cx| input.set_value("", window, cx));
    }

    fn set_default_model(&mut self, model: ModelEntry, cx: &mut Context<Self>) {
        self.store.update(cx, |store, cx| {
            store.update(cx, |s| s.default_model = Some(model))
        });
    }

    fn set_default_mode(&mut self, mode: AgentMode, cx: &mut Context<Self>) {
        self.store
            .update(cx, |store, cx| store.update(cx, |s| s.default_mode = mode));
    }
}

fn section(title: impl Into<SharedString>, cx: &App) -> Div {
    v_flex()
        .w_full()
        .min_w_0()
        .flex_shrink_0()
        .p_3()
        .gap_3()
        .rounded(cx.theme().radius)
        .border_1()
        .border_color(cx.theme().border)
        .child(
            div()
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(title.into()),
        )
}

pub(super) fn note(text: impl Into<SharedString>, cx: &App) -> Div {
    div()
        .text_xs()
        .text_color(cx.theme().muted_foreground)
        .child(text.into())
}

pub(super) fn error_text(text: SharedString, cx: &App) -> Div {
    div().text_xs().text_color(cx.theme().danger).child(text)
}

impl Render for SettingsForm {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = self.store.read(cx).settings().clone();
        v_flex()
            .w_full()
            .flex_shrink_0()
            .gap_4()
            .pb_4()
            .children(self.render_secrets_notice(&settings, cx))
            .child(
                section(tr("agent_settings.add_provider_section"), cx)
                    .child(self.render_add_provider(cx)),
            )
            .child(
                section(tr("agent_settings.providers"), cx)
                    .children(self.render_providers(&settings, cx)),
            )
            .children(self.render_catalog(&settings, cx))
            .child(
                section(tr("agent_settings.models"), cx).child(self.render_models(&settings, cx)),
            )
            .child(
                section(tr("agent_settings.default_mode"), cx)
                    .child(self.render_mode(&settings, cx)),
            )
            .child(section(tr("agent_settings.mcp_servers"), cx).child(self.render_add_mcp(cx)))
    }
}

impl SettingsForm {
    fn render_secrets_notice(&self, settings: &AiSettings, cx: &mut Context<Self>) -> Option<Div> {
        let reason = match &self.backend {
            None | Some(Backend::System) => return None,
            Some(Backend::File) => None,
            Some(Backend::Unavailable(reason)) => Some(reason.clone()),
        };
        Some(
            v_flex()
                .mt_2()
                .p_3()
                .gap_2()
                .rounded(cx.theme().radius)
                .border_1()
                .border_color(cx.theme().warning)
                .child(div().text_sm().child(tr("agent_settings.no_system_store")))
                .when_some(reason, |this, reason| this.child(note(reason, cx)))
                .child(
                    Checkbox::new("agent-file-secrets")
                        .label(tr("agent_settings.allow_file_secrets"))
                        .checked(settings.file_secrets)
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.set_file_secrets(*checked, cx)
                        })),
                )
                .child(note(tr("agent_settings.env_hint"), cx)),
        )
    }

    fn render_providers(&self, settings: &AiSettings, cx: &mut Context<Self>) -> Vec<AnyElement> {
        if settings.providers.is_empty() {
            return vec![note(tr("agent_settings.no_providers"), cx).into_any_element()];
        }
        settings
            .providers
            .iter()
            .map(|provider| {
                let key = match &provider.key {
                    KeySource::None => tr("agent_settings.key_none").to_string(),
                    KeySource::Stored => tr("agent_settings.key_stored").to_string(),
                    KeySource::OAuth => tr("agent_settings.oauth_stored").to_string(),
                    KeySource::Env(name) => t!("agent_settings.key_env", name = name),
                };
                let (models_id, remove_id) = (provider.id.clone(), provider.id.clone());
                let signed_in = provider.clone();
                let shown = self
                    .catalog
                    .as_ref()
                    .is_some_and(|(id, _)| *id == provider.id);
                h_flex()
                    .id(SharedString::from(format!("provider-{}", provider.id)))
                    .gap_2()
                    .py_1()
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().text_sm().truncate().child(provider.label()))
                            .child(note(key, cx)),
                    )
                    .child(
                        Button::new(SharedString::from(format!(
                            "provider-models-{}",
                            provider.id
                        )))
                        .small()
                        .outline()
                        .label(tr("agent_settings.choose_models"))
                        .selected(shown)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if shown {
                                this.catalog = None;
                                cx.notify();
                            } else {
                                this.load_models(models_id.clone(), cx);
                            }
                        })),
                    )
                    .when(provider.vendor == "chatgpt", |row| {
                        row.child(
                            Button::new(SharedString::from(format!(
                                "provider-sign-in-{}",
                                provider.id
                            )))
                            .small()
                            .outline()
                            .label(tr("agent_settings.sign_in_again"))
                            .disabled(self.adding_provider)
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.start_sign_in(Some(signed_in.clone()), false, cx)
                                },
                            )),
                        )
                    })
                    .child(
                        Button::new(SharedString::from(format!(
                            "provider-remove-{}",
                            provider.id
                        )))
                        .small()
                        .ghost()
                        .icon(IconName::Delete)
                        .tooltip(tr("agent_settings.remove_provider"))
                        .disabled(self.adding_provider)
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.remove_provider(remove_id.clone(), cx)
                        })),
                    )
                    .into_any_element()
            })
            .collect()
    }

    fn render_add_provider(&self, cx: &mut Context<Self>) -> Div {
        let current = self.vendor;
        let form = cx.entity().downgrade();
        let vendor_button = Button::new("agent-vendor")
            .outline()
            .small()
            .disabled(self.adding_provider)
            .label(vendor_label(current))
            .dropdown_caret(true)
            .dropdown_menu(move |menu, _, _| {
                providers::vendors().into_iter().fold(
                    menu.scrollable(true).max_h(px(320.0)),
                    |menu, vendor| {
                        let form = form.clone();
                        menu.item(
                            PopupMenuItem::new(vendor_label(vendor))
                                .checked(vendor == current)
                                .on_click(move |_, _, cx| {
                                    form.update(cx, |this, cx| {
                                        this.vendor = vendor;
                                        this.provider_error = None;
                                        cx.notify();
                                    })
                                    .ok();
                                }),
                        )
                    },
                )
            });
        v_flex()
            .gap_2()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_sm().child(tr("agent_settings.provider")))
                    .child(vendor_button),
            )
            .when(self.vendor != "chatgpt", |form| {
                form.child(Input::new(&self.base_url).small())
                    .child(Input::new(&self.api_key).small().mask_toggle())
                    .child(note(tr("agent_settings.env_hint"), cx))
            })
            .when(self.vendor == "chatgpt", |form| {
                form.child(self.render_sign_in(cx))
            })
            .when_some(self.provider_error.clone(), |this, error| {
                this.child(error_text(error, cx))
            })
            .child(
                h_flex().child(
                    Button::new("agent-add-provider")
                        .small()
                        .primary()
                        .label(if self.vendor == "chatgpt" {
                            tr("agent_settings.sign_in")
                        } else {
                            tr("agent_settings.add_provider")
                        })
                        .loading(self.adding_provider)
                        .disabled(self.adding_provider)
                        .on_click(cx.listener(|this, _, window, cx| this.add_provider(window, cx))),
                ),
            )
    }

    fn render_models(&self, settings: &AiSettings, cx: &mut Context<Self>) -> Div {
        if settings.models.is_empty() {
            return note(tr("agent_settings.no_models"), cx);
        }
        let default = settings.initial_model();
        v_flex().children(settings.models.iter().map(|model| {
            let provider = settings
                .provider(&model.provider)
                .map(ProviderEntry::label)
                .unwrap_or_default();
            let is_default = default.as_ref() == Some(model);
            let (star, remove) = (model.clone(), model.clone());
            h_flex()
                .gap_2()
                .py_0p5()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .child(format!("{} · {provider}", model.model)),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "model-default-{}-{}",
                        model.provider, model.model
                    )))
                    .xsmall()
                    .ghost()
                    .icon(IconName::Star)
                    .selected(is_default)
                    .tooltip(tr("agent_settings.make_default"))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.set_default_model(star.clone(), cx)),
                    ),
                )
                .child(
                    Button::new(SharedString::from(format!(
                        "model-remove-{}-{}",
                        model.provider, model.model
                    )))
                    .xsmall()
                    .ghost()
                    .icon(IconName::Close)
                    .tooltip(tr("agent_settings.remove_model"))
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.toggle_model(remove.clone(), cx)),
                    ),
                )
        }))
    }

    fn render_catalog(&self, settings: &AiSettings, cx: &mut Context<Self>) -> Option<Div> {
        let (provider_id, catalog) = self.catalog.as_ref()?;
        let provider = settings.provider(provider_id)?;
        let body = match catalog {
            Catalog::Loading => h_flex()
                .gap_2()
                .child(Spinner::new().small())
                .child(note(tr("agent_settings.loading_models"), cx)),
            Catalog::Failed(error) => v_flex()
                .gap_1()
                .child(error_text(
                    t!("agent_settings.could_not_load_models", error = error).into(),
                    cx,
                ))
                .child(note(tr("agent_settings.enter_model_manually"), cx)),
            Catalog::Loaded(models) => {
                let filter = self.model_filter.read(cx).value().to_lowercase();
                let matching: Vec<ModelEntry> = models
                    .iter()
                    .filter(|model| filter.is_empty() || model.to_lowercase().contains(&filter))
                    .map(|model| ModelEntry {
                        provider: provider_id.clone(),
                        model: model.clone(),
                    })
                    .collect();
                let list = uniform_list(
                    "agent-model-list",
                    matching.len(),
                    cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                        let settings = this.store.read(cx).settings();
                        range
                            .map(|index| {
                                let entry = matching[index].clone();
                                let checked = settings.models.contains(&entry);
                                h_flex().h_8().px_2().items_center().child(
                                    Checkbox::new(SharedString::from(format!(
                                        "catalog-model-{}-{}",
                                        entry.provider, entry.model
                                    )))
                                    .label(entry.model.clone())
                                    .checked(checked)
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        this.toggle_model(entry.clone(), cx)
                                    })),
                                )
                            })
                            .collect()
                    }),
                )
                .size_full()
                .track_scroll(&self.model_scroll);
                v_flex()
                    .gap_2()
                    .child(Input::new(&self.model_filter).small().cleanable(true))
                    .child(
                        h_flex()
                            .id("agent-model-viewport")
                            .test_support()
                            .relative()
                            .w_full()
                            .h(px(MODEL_LIST_HEIGHT))
                            .flex_shrink_0()
                            .overflow_hidden()
                            .rounded(cx.theme().radius)
                            .border_1()
                            .border_color(cx.theme().border)
                            .child(div().flex_1().min_w_0().h_full().child(
                                // Claim nested wheel gestures before the sheet's scroll owner.
                                ScrollBounce::new(
                                    SharedString::from(format!("agent-model-scroll-{provider_id}")),
                                    &self.model_scroll,
                                    list,
                                ),
                            ))
                            .child(
                                div()
                                    .id("agent-model-scrollbar")
                                    .test_support()
                                    .relative()
                                    .w(Scrollbar::width())
                                    .h_full()
                                    .flex_shrink_0()
                                    .child(
                                        Scrollbar::vertical(&self.model_scroll)
                                            .id("agent-model-scrollbar-control")
                                            .mode(ScrollbarMode::Always)
                                            .viewport_from_layout(),
                                    ),
                            ),
                    )
            }
        };
        Some(
            section(t!("agent_settings.models_of", name = provider.label()), cx)
                .child(body)
                .child(
                    h_flex()
                        .gap_2()
                        .child(div().flex_1().child(Input::new(&self.manual_model).small()))
                        .child(
                            Button::new("agent-add-model")
                                .small()
                                .outline()
                                .label(tr("agent_settings.add_model"))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.add_manual_model(window, cx)
                                })),
                        ),
                ),
        )
    }

    fn render_mode(&self, settings: &AiSettings, cx: &mut Context<Self>) -> Div {
        let current = settings.default_mode;
        h_flex()
            .gap_1()
            .children([AgentMode::Ask, AgentMode::Agent].map(|mode| {
                Button::new(("default-mode", mode as usize))
                    .small()
                    .outline()
                    .label(mode_label(mode))
                    .selected(current == mode)
                    .on_click(cx.listener(move |this, _, _, cx| this.set_default_mode(mode, cx)))
            }))
    }
}

pub(crate) fn mode_label(mode: AgentMode) -> &'static str {
    match mode {
        AgentMode::Ask => tr("agent.mode_ask"),
        AgentMode::Agent => tr("agent.mode_agent"),
    }
}

fn vendor_label(vendor: &str) -> SharedString {
    if vendor == config::CUSTOM_VENDOR {
        tr("agent_settings.custom_vendor").into()
    } else if vendor == "chatgpt" {
        "ChatGPT (Codex)".into()
    } else {
        SharedString::from(vendor.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::{AiStore, Catalog, SHEET_WIDTH, SettingsForm};
    use crate::ai::config::{AiSettings, KeySource, ProviderEntry};
    use gpui_kit::component::WindowExt as _;
    use gpui_kit::test::TestWindowExt as _;
    use gpui_kit::{
        AppContext as _, Bounds, Context, Entity, IntoElement, ParentElement as _, Render,
        ScrollDelta, Styled as _, TestAppContext, Window, WindowBounds, WindowOptions, div, point,
        px, size,
    };

    struct SettingsHost {
        form: Entity<SettingsForm>,
    }

    impl Render for SettingsHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    #[gpui_kit::test]
    fn model_catalog_scrolls_inside_the_real_settings_sheet(cx: &mut TestAppContext) {
        cx.update(gpui_kit::init);
        let (handle, host) = cx.update(|cx| {
            gpui_kit::open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(Bounds::new(
                        Default::default(),
                        size(px(900.), px(900.)),
                    ))),
                    ..Default::default()
                },
                cx,
                |window, cx| {
                    let store = cx.new(|_| AiStore {
                        settings: AiSettings {
                            providers: vec![ProviderEntry {
                                id: "test-provider".into(),
                                vendor: "openai".into(),
                                base_url: None,
                                key: KeySource::None,
                            }],
                            ..Default::default()
                        },
                        version: 0,
                    });
                    let form = cx.new(|cx| SettingsForm::fields(store, window, cx));
                    form.update(cx, |form, _| {
                        form.catalog = Some((
                            "test-provider".into(),
                            Catalog::Loaded((0..500).map(|i| format!("model-{i:03}")).collect()),
                        ));
                    });
                    cx.new(|_| SettingsHost { form })
                },
            )
            .unwrap()
        });
        cx.update_window(handle, |_, window, cx| {
            let form = host.read(cx).form.clone();
            window.open_sheet(cx, move |sheet, _, _| {
                sheet.size(px(SHEET_WIDTH)).child(form.clone())
            });
            window.render_frame(cx);
        })
        .unwrap();
        // Mount the deferred sheet before starting and advancing its opening animation.
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| window.render_frame(cx))
            .unwrap();
        cx.background_executor
            .advance_clock(std::time::Duration::from_millis(200));
        cx.run_until_parked();
        cx.update_window(handle, |_, window, cx| {
            window.render_frame(cx);
            let first_id = "catalog-model-test-provider-model-000";
            assert!(window.find(first_id).visible());
            let viewport_before = window.find("agent-model-viewport").bounds();
            let before = host
                .read(cx)
                .form
                .read(cx)
                .model_scroll
                .0
                .borrow()
                .base_handle
                .offset()
                .y;
            window.scroll(
                "agent-model-viewport",
                ScrollDelta::Lines(point(0., -8.)),
                cx,
            );
            let after = host
                .read(cx)
                .form
                .read(cx)
                .model_scroll
                .0
                .borrow()
                .base_handle
                .offset()
                .y;
            assert!(
                after < before,
                "the model list must consume the wheel, not the sheet"
            );
            assert_eq!(
                window.find("agent-model-viewport").bounds(),
                viewport_before,
                "scrolling the catalog must not move the surrounding settings sheet"
            );
            assert!(!window.try_find(first_id).is_some_and(|row| row.visible()));
            // Beyond the former 100-row cap: all models remain reachable by wheel alone.
            for _ in 0..100 {
                if window
                    .try_find("catalog-model-test-provider-model-499")
                    .is_some_and(|row| row.visible())
                {
                    break;
                }
                window.scroll(
                    "agent-model-viewport",
                    ScrollDelta::Lines(point(0., -20.)),
                    cx,
                );
            }
            assert!(
                window
                    .find("catalog-model-test-provider-model-499")
                    .visible()
            );
            window.scroll(
                "agent-model-viewport",
                ScrollDelta::Lines(point(0., -20.)),
                cx,
            );
            assert_eq!(
                window.find("agent-model-viewport").bounds(),
                viewport_before,
                "the catalog must keep wheel gestures at its bottom edge too"
            );
            let rail = window.find("agent-model-scrollbar");
            assert!(
                rail.visible(),
                "rail: {:?}; viewport: {:?}",
                rail.bounds(),
                window.find("agent-model-viewport").bounds()
            );
            let bounds = rail.bounds();
            assert!(bounds.size.width > px(0.) && bounds.size.height > px(0.));
            // The scrollbar itself, not only wheel events, must move the virtual list.
            window.drag(
                point(bounds.center().x, bounds.bottom() - px(8.)),
                point(bounds.center().x, bounds.top()),
                cx,
            );
            assert!(
                window.find(first_id).visible(),
                "dragging the thumb to the top must reveal the first model"
            );
            window.scroll("agent-vendor", ScrollDelta::Lines(point(0., -2.)), cx);
            assert!(
                window.find("agent-model-viewport").bounds().top() < viewport_before.top(),
                "the settings sheet must still scroll outside the catalog"
            );
            window.click("provider-models-test-provider", cx);
            assert!(host.read(cx).form.read(cx).catalog.is_none());
            assert!(window.try_find("agent-model-viewport").is_none());
            assert!(window.find("provider-models-test-provider").visible());
        })
        .unwrap();
    }
}
