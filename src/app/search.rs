//! The document find/replace surface owns only its inputs, bounded ranges and transient workers.

use super::FlexyPad;
use crate::{
    i18n::{t, tr},
    search::{self, Matches, Options},
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, Icon, IconName, Selectable as _, Sizable as _,
    button::{Button, ButtonVariants as _},
    h_flex,
    input::{
        self, EditorState, Input, InputEvent, InputState, OverviewRulerDecoration,
        OverviewRulerDecorationCollection, RangeDecoration, RangeDecorationCollection,
        RangeDecorationStyle,
    },
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use std::{ops::Range, time::Duration};

pub(super) struct SearchPanel {
    owner: WeakEntity<FlexyPad>,
    editor: WeakEntity<EditorState>,
    query: Entity<InputState>,
    replacement: Entity<InputState>,
    options: Options,
    replace_mode: bool,
    ranges: Vec<Range<usize>>,
    current: usize,
    limited: bool,
    error: Option<SharedString>,
    busy: bool,
    generation: u64,
    task: Option<Task<()>>,
    fills: RangeDecorationCollection,
    active_fill: RangeDecorationCollection,
    ruler: OverviewRulerDecorationCollection,
    _subscriptions: Vec<Subscription>,
}

impl FlexyPad {
    pub(super) fn on_find(
        &mut self,
        _: &input::Search,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_find(false, window, cx);
    }

    pub(super) fn on_replace(
        &mut self,
        _: &input::Replace,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_find(true, window, cx);
    }

    fn open_find(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_document().diff.is_some() {
            return;
        }
        if self.active_document().effective_preview() == crate::document::PreviewMode::Preview {
            self.set_preview_mode(crate::document::PreviewMode::Source, window, cx);
        }
        let editor = self.active_document().editor.read(cx);
        let selection = editor.selected_range();
        let selected = (!selection.is_empty()).then(|| editor.text().slice(selection).to_string());
        if self.search_panel.is_none() {
            let owner = cx.entity().downgrade();
            let editor = self.active_document().editor.clone();
            self.search_panel = Some(cx.new(|cx| SearchPanel::new(owner, editor, window, cx)));
        }
        self.search_panel.as_ref().unwrap().update(cx, |panel, cx| {
            panel.replace_mode |= replace;
            let query_changed = selected
                .as_ref()
                .is_some_and(|selected| panel.query.read(cx).value().as_ref() != selected);
            panel.query.update(cx, |input, cx| {
                if query_changed && let Some(selected) = selected {
                    input.set_value(selected, window, cx);
                }
                input.focus(window, cx);
                input.select_all(window, cx);
            });
            // Programmatic value changes do not emit InputEvent::Change.
            if query_changed {
                panel.schedule(cx);
            }
            cx.notify();
        });
        cx.notify();
    }

    pub(super) fn close_find(&mut self, cx: &mut Context<Self>) {
        if let Some(panel) = self.search_panel.take() {
            panel.update(cx, |panel, cx| {
                panel.task = None;
                panel.fills.dispose(cx);
                panel.active_fill.dispose(cx);
                panel.ruler.dispose(cx);
            });
            cx.notify();
        }
    }
}

impl SearchPanel {
    fn new(
        owner: WeakEntity<FlexyPad>,
        editor: Entity<EditorState>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("search.find")));
        let replacement =
            cx.new(|cx| InputState::new(window, cx).placeholder(tr("search.replace_with")));
        let (fills, active_fill, ruler) = editor.update(cx, |editor, cx| {
            (
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_range_decorations_collection(Vec::new(), cx),
                editor.create_overview_ruler_decorations_collection(Vec::new(), cx),
            )
        });
        let subscriptions = vec![
            cx.subscribe(&query, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule(cx);
                }
            }),
            cx.subscribe(&editor, |this, _, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    this.schedule(cx);
                }
            }),
            cx.observe_global::<gpui_kit::component::Theme>(|this, cx| this.paint(cx)),
        ];
        let mut this = Self {
            owner,
            editor: editor.downgrade(),
            query,
            replacement,
            options: Options::default(),
            replace_mode: false,
            ranges: Vec::new(),
            current: 0,
            limited: false,
            error: None,
            busy: false,
            generation: 0,
            task: None,
            fills,
            active_fill,
            ruler,
            _subscriptions: subscriptions,
        };
        this.schedule(cx);
        this
    }

    fn schedule(&mut self, cx: &mut Context<Self>) {
        self.generation += 1;
        let generation = self.generation;
        self.ranges.clear();
        self.fills.clear(cx);
        self.active_fill.clear(cx);
        self.ruler.clear(cx);
        self.error = None;
        self.limited = false;
        let query = self.query.read(cx).value().to_string();
        self.busy = !query.is_empty();
        self.task = None;
        if query.is_empty() {
            cx.notify();
            return;
        }
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let rope = editor.read(cx).text().clone();
        let anchor = editor.read(cx).selected_range().start;
        let options = self.options;
        self.task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(120))
                .await;
            let result = cx
                .background_spawn(async move { search::find(&rope.to_string(), &query, options) })
                .await;
            this.update(cx, |this, cx| {
                if generation != this.generation {
                    return;
                }
                this.busy = false;
                this.task = None;
                match result {
                    Ok(Matches { ranges, limited }) => {
                        this.current = ranges.partition_point(|range| range.start < anchor);
                        if this.current >= ranges.len() {
                            this.current = 0;
                        }
                        this.ranges = ranges;
                        this.limited = limited;
                        this.paint(cx);
                    }
                    Err(error) => {
                        this.error =
                            Some(t!("search.invalid_regex", reason = error.to_string()).into())
                    }
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn paint(&self, cx: &mut Context<Self>) {
        let color = cx.theme().warning;
        self.fills.set(
            self.ranges
                .iter()
                .filter(|r| !r.is_empty())
                .map(|range| {
                    RangeDecoration::new(range.clone())
                        .with_style(RangeDecorationStyle::Fill)
                        .with_color(color.opacity(0.2))
                })
                .collect(),
            cx,
        );
        self.ruler.set(
            self.ranges
                .iter()
                .map(|range| OverviewRulerDecoration::new(range.clone()).with_color(color))
                .collect(),
            cx,
        );
        self.paint_current(cx);
    }

    fn paint_current(&self, cx: &mut Context<Self>) {
        self.active_fill.set(
            self.ranges
                .get(self.current)
                .filter(|range| !range.is_empty())
                .map(|range| {
                    vec![RangeDecoration::new(range.clone()).with_color(cx.theme().warning)]
                })
                .unwrap_or_default(),
            cx,
        );
    }

    fn navigate(&mut self, previous: bool, cx: &mut Context<Self>) {
        if self.busy || self.ranges.is_empty() {
            return;
        }
        let selection = self
            .editor
            .upgrade()
            .map(|editor| editor.read(cx).selected_range());
        if selection.as_ref() == self.ranges.get(self.current) {
            self.current = if previous {
                (self.current + self.ranges.len() - 1) % self.ranges.len()
            } else {
                (self.current + 1) % self.ranges.len()
            };
        }
        let range = self.ranges[self.current].clone();
        let _ = self
            .editor
            .update(cx, |editor, cx| editor.set_selected_range(range, cx));
        self.paint_current(cx);
        cx.notify();
    }

    fn replace(&mut self, all: bool, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy || self.ranges.is_empty() || (all && self.limited) {
            return;
        }
        let Some(editor) = self.editor.upgrade() else {
            return;
        };
        let only = if all {
            None
        } else {
            Some(self.ranges[self.current].clone())
        };
        let replaced_range = only.clone();
        let rope = editor.read(cx).text().clone();
        let query = self.query.read(cx).value().to_string();
        let replacement = self.replacement.read(cx).value().to_string();
        let options = self.options;
        self.busy = true;
        let generation = self.generation;
        let worker = cx.background_spawn(async move {
            let source = rope.to_string();
            let changed = search::replace(&source, &query, options, &replacement, only);
            let changed = changed.map(|changed| {
                let mut caret = replaced_range.as_ref().map_or(0, |range| {
                    range.start + changed.len() - (source.len() - range.len())
                });
                // A zero-width match must make progress even when the replacement is empty.
                if replaced_range.as_ref().is_some_and(Range::is_empty) {
                    caret += changed[caret..].chars().next().map_or(0, char::len_utf8);
                }
                (changed, caret)
            });
            (source, changed)
        });
        self.task = Some(cx.spawn_in(window, async move |this, cx| {
            let (source, changed) = worker.await;
            this.update_in(cx, |this, window, cx| {
                if this.generation != generation {
                    return;
                }
                this.task = None;
                this.busy = false;
                let Some(editor) = this.editor.upgrade() else {
                    return;
                };
                if editor.read(cx).value().as_ref() != source {
                    this.schedule(cx);
                    return;
                }
                if let Some((changed, caret)) = changed {
                    editor.update(cx, |editor, cx| {
                        if changed != source {
                            editor.replace_all(changed, window, cx);
                        }
                        editor.set_selected_range(caret..caret, cx);
                    });
                    this.schedule(cx);
                } else {
                    this.error = Some(tr("search.replace_limit").into());
                }
                cx.notify();
            })
            .ok();
        }));
        cx.notify();
    }

    fn close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Defer: the owner must not update the panel while it is already borrowed by a listener.
        let owner = self.owner.clone();
        window.defer(cx, move |window, cx| {
            let _ = owner.update(cx, |owner, cx| {
                owner.close_find(cx);
                owner.focus_editor(window, cx);
            });
        });
    }
}

impl Render for SearchPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ready = !self.busy && !self.ranges.is_empty();
        let status = if self.busy {
            tr("search.searching").to_owned()
        } else if self.limited {
            t!("search.limited", count = self.ranges.len())
        } else {
            t!(
                "search.count",
                current = if self.ranges.is_empty() {
                    0
                } else {
                    self.current + 1
                },
                total = self.ranges.len()
            )
        };
        v_flex()
            .id("document-search")
            .flex_shrink_0()
            .min_w_0()
            .p_2()
            .gap_2()
            .border_b_1()
            .border_color(cx.theme().border)
            .bg(cx.theme().background)
            .capture_action(cx.listener(|this, action: &input::Enter, _, cx| {
                cx.stop_propagation();
                this.navigate(action.secondary, cx);
            }))
            .capture_action(cx.listener(|this, _: &input::Escape, window, cx| {
                cx.stop_propagation();
                this.close(window, cx);
            }))
            .child(
                h_flex()
                    .gap_2()
                    .min_w_0()
                    .child(
                        div().flex_1().min_w_0().child(
                            Input::new(&self.query)
                                .id("search-query")
                                .small()
                                .aria_label(tr("search.find")),
                        ),
                    )
                    .child(
                        Button::new("search-replace-mode")
                            .small()
                            .ghost()
                            .icon(Icon::new(Lucide::Replace))
                            .selected(self.replace_mode)
                            .tooltip(tr("search.replace"))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.replace_mode = !this.replace_mode;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("search-previous")
                            .small()
                            .ghost()
                            .icon(IconName::ChevronUp)
                            .disabled(!ready)
                            .tooltip(tr("search.previous"))
                            .on_click(cx.listener(|this, _, _, cx| this.navigate(true, cx))),
                    )
                    .child(
                        Button::new("search-next")
                            .small()
                            .ghost()
                            .icon(IconName::ChevronDown)
                            .disabled(!ready)
                            .tooltip(tr("search.next"))
                            .on_click(cx.listener(|this, _, _, cx| this.navigate(false, cx))),
                    )
                    .child(
                        Button::new("search-close")
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .tooltip(tr("search.close"))
                            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx))),
                    ),
            )
            .child(
                h_flex()
                    .gap_2()
                    .flex_wrap()
                    .child(
                        Button::new("search-case")
                            .small()
                            .ghost()
                            .icon(Icon::new(Lucide::CaseSensitive))
                            .label(tr("search.match_case"))
                            .selected(self.options.match_case)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.options.match_case = !this.options.match_case;
                                this.schedule(cx);
                            })),
                    )
                    .child(
                        Button::new("search-word")
                            .small()
                            .ghost()
                            .icon(Icon::new(Lucide::WholeWord))
                            .label(tr("search.whole_word"))
                            .selected(self.options.whole_word)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.options.whole_word = !this.options.whole_word;
                                this.schedule(cx);
                            })),
                    )
                    .child(
                        Button::new("search-regex")
                            .small()
                            .ghost()
                            .icon(Icon::new(Lucide::Regex))
                            .label(tr("search.regex"))
                            .selected(self.options.regex)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.options.regex = !this.options.regex;
                                this.schedule(cx);
                            })),
                    )
                    .child(
                        div()
                            .text_sm()
                            .text_color(cx.theme().muted_foreground)
                            .child(status),
                    ),
            )
            .when(self.replace_mode, |panel| {
                panel.child(
                    h_flex()
                        .gap_2()
                        .flex_wrap()
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&self.replacement)
                                    .id("search-replacement")
                                    .small()
                                    .aria_label(tr("search.replace_with")),
                            ),
                        )
                        .child(
                            Button::new("search-replace-one")
                                .small()
                                .label(tr("search.replace"))
                                .disabled(!ready)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.replace(false, window, cx)
                                })),
                        )
                        .child(
                            Button::new("search-replace-all")
                                .small()
                                .label(tr("search.replace_all"))
                                .disabled(!ready || self.limited)
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.replace(true, window, cx)
                                })),
                        ),
                )
            })
            .when_some(self.error.clone(), |panel, error| {
                panel.child(div().text_sm().text_color(cx.theme().danger).child(error))
            })
    }
}
