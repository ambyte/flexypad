//! JSON-only MCP settings. Disk I/O and legacy credential migration run off the UI thread.

use std::collections::HashMap;
use std::time::Duration;

use crate::i18n::{t, tr};
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{InputEvent, Textarea, TextareaState},
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::agent_settings::{SettingsForm, error_text, note};
use crate::ai::agent;
use crate::ai::config;

#[derive(Clone)]
enum McpStatus {
    Connecting,
    Connected(usize),
    Failed(SharedString),
}

pub(super) struct McpForm {
    json: Entity<TextareaState>,
    loading: bool,
    saving: bool,
    saved: bool,
    error: Option<SharedString>,
    statuses: HashMap<String, McpStatus>,
    _check_task: Option<Task<()>>,
    _subscription: Subscription,
}

impl McpForm {
    pub(super) fn new(window: &mut Window, cx: &mut Context<SettingsForm>) -> Self {
        let json = cx.new(|cx| TextareaState::new(window, cx).auto_grow(10, 20));
        let subscription =
            cx.subscribe_in(&json, window, |this, _, event: &InputEvent, window, cx| {
                if matches!(event, InputEvent::Change) {
                    this.mcp.saved = false;
                    if this.mcp.json.read(cx).value().trim().is_empty() {
                        this.mcp.json.update(cx, |input, cx| {
                            input.set_value(config::MCP_TEMPLATE, window, cx)
                        });
                    }
                    cx.notify();
                }
            });
        Self {
            json,
            loading: true,
            saving: false,
            saved: false,
            error: None,
            statuses: HashMap::new(),
            _check_task: None,
            _subscription: subscription,
        }
    }
}

impl SettingsForm {
    pub(super) fn load_mcp_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let servers = self.store.read(cx).settings().mcp_servers.clone();
        let task = cx.background_spawn(async move { config::read_or_migrate_mcp(&servers) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            this.update_in(cx, |this, window, cx| {
                this.mcp.loading = false;
                match result {
                    Ok(text) => this.mcp.json.update(cx, |input, cx| {
                        input.set_value(config::mcp_editor_text(&text), window, cx)
                    }),
                    Err(error) => {
                        this.mcp.error =
                            Some(t!("agent_settings.mcp_load_failed", error = error).into())
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn save_mcp_json(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.mcp.loading || self.mcp.saving {
            return;
        }
        let text = self.mcp.json.read(cx).value().to_string();
        let settings = self.store.read(cx).settings().clone();
        self.mcp.saving = true;
        self.mcp.saved = false;
        self.mcp.error = None;
        cx.notify();
        let store = self.store.clone();
        let task = cx.background_spawn(async move { config::save_mcp_json(&text, settings) });
        cx.spawn_in(window, async move |this, cx| {
            let result = task.await;
            // Applying a successful save must not depend on the sheet staying open.
            let result = result.map(|(text, settings)| {
                store.update(cx, |store, cx| {
                    store.update(cx, |s| {
                        s.mcp_servers = settings.mcp_servers;
                        s.next_id = s.next_id.max(settings.next_id);
                    })
                });
                text
            });
            this.update_in(cx, |this, window, cx| {
                this.mcp.saving = false;
                match result {
                    Ok(text) => {
                        this.mcp
                            .json
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        this.mcp.saved = true;
                        this.refresh_mcp_status(cx);
                    }
                    Err(error) => {
                        this.mcp.error =
                            Some(t!("agent_settings.mcp_save_failed", error = error).into())
                    }
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub(super) fn refresh_mcp_status(&mut self, cx: &mut Context<Self>) {
        self.mcp.statuses.clear();
        self.mcp._check_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let Ok(servers) = this.update(cx, |this, cx| {
                    let servers = this.store.read(cx).settings().mcp_servers.clone();
                    this.mcp
                        .statuses
                        .retain(|id, _| servers.iter().any(|s| s.id == *id));
                    for server in servers.iter().filter(|s| s.enabled) {
                        this.mcp
                            .statuses
                            .entry(server.id.clone())
                            .or_insert(McpStatus::Connecting);
                    }
                    cx.notify();
                    servers
                }) else {
                    break;
                };
                let requests = servers
                    .into_iter()
                    .filter(|s| s.enabled)
                    .map(|server| (server.id.clone(), agent::check_mcp(server)))
                    .collect::<Vec<_>>();
                for (id, receiver) in requests {
                    let result = receiver
                        .await
                        .unwrap_or_else(|_| Err(tr("agent_settings.cancelled").to_string()));
                    if this
                        .update(cx, |this, cx| {
                            this.mcp.statuses.insert(
                                id,
                                match result {
                                    Ok(count) => McpStatus::Connected(count),
                                    Err(error) => McpStatus::Failed(error.into()),
                                },
                            );
                            cx.notify();
                        })
                        .is_err()
                    {
                        return;
                    }
                }
                cx.background_executor()
                    .timer(Duration::from_secs(15))
                    .await;
            }
        }));
    }

    fn render_mcp_servers(&self, cx: &mut Context<Self>) -> Div {
        let servers = &self.store.read(cx).settings().mcp_servers;
        v_flex().gap_2().children(servers.iter().map(|server| {
            let status = self.mcp.statuses.get(&server.id);
            let (label, color, icon) = if !server.enabled {
                (
                    tr("agent_settings.mcp_disabled").to_string(),
                    cx.theme().muted_foreground,
                    IconName::CircleX,
                )
            } else {
                match status {
                    Some(McpStatus::Connected(count)) => (
                        t!("agent_settings.mcp_connected", count = count),
                        cx.theme().success,
                        IconName::CircleCheck,
                    ),
                    Some(McpStatus::Failed(error)) => (
                        t!("agent_settings.mcp_disconnected", error = error),
                        cx.theme().danger,
                        IconName::CircleX,
                    ),
                    _ => (
                        tr("agent_settings.mcp_connecting").to_string(),
                        cx.theme().muted_foreground,
                        IconName::CircleX,
                    ),
                }
            };
            let tooltip = label.clone();
            h_flex()
                .gap_2()
                .py_1()
                .items_center()
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .text_sm()
                        .truncate()
                        .child(server.name.clone()),
                )
                .child(
                    div()
                        .id(SharedString::from(format!("mcp-status-{}", server.id)))
                        .role(Role::Status)
                        .aria_label(label)
                        .p_1()
                        .tooltip(move |window, cx| Tooltip::new(tooltip.clone()).build(window, cx))
                        .child(
                            if server.enabled
                                && matches!(status, None | Some(McpStatus::Connecting))
                            {
                                Spinner::new().small().into_any_element()
                            } else {
                                Icon::new(icon).small().text_color(color).into_any_element()
                            },
                        ),
                )
        }))
    }

    pub(super) fn render_add_mcp(&self, cx: &mut Context<Self>) -> Div {
        let busy = self.mcp.loading || self.mcp.saving;
        v_flex()
            .gap_2()
            .child(self.render_mcp_servers(cx))
            .child(note(tr("agent_settings.mcp_json_hint"), cx))
            .child(Textarea::new(&self.mcp.json).disabled(busy))
            .when_some(self.mcp.error.clone(), |this, error| {
                this.child(error_text(error, cx))
            })
            .when(self.mcp.saved, |this| {
                this.child(note(tr("agent_settings.mcp_saved"), cx))
            })
            .child(
                h_flex().child(
                    Button::new("agent-save-mcp")
                        .small()
                        .primary()
                        .label(tr("agent_settings.mcp_save"))
                        .loading(busy)
                        .disabled(busy)
                        .on_click(
                            cx.listener(|this, _, window, cx| this.save_mcp_json(window, cx)),
                        ),
                ),
            )
    }
}
