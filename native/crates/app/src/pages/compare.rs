//! Two models side by side (`chat/model-comparison.tsx`). Each side keeps its
//! own conversation; nothing is stored until it is saved.

use deni_api::ApiError;
use deni_api::parts::{self, CitationStyle, render_citations};
use deni_api::stream::{AssistantDraft, DraftState};
use deni_api::types::{
    ChatMessage, ChatOptions, ComparisonDetail, ComparisonSettings, ComparisonSummary, Model,
    SaveComparison, SendMessage,
};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, text::TextViewState, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::answer::{Answer, Step};
use crate::chat::composer::{Activity, Composer, ComposerEvent, Controls, Selection, effort_label};
use crate::chat::model_picker::{ModelPicked, ModelPicker};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::store::{self, Route, api, navigate, open_web, request, store, supported_effort};
use crate::ui::{self, ButtonExt as _, Choice, Kind, Scale, Type as _};

/// `max-w-6xl`.
const COLUMN: f32 = 1152.;
/// The server takes 200 messages; the next question and answer need two.
const MESSAGE_LIMIT: usize = 199;

struct Side {
    model: String,
    /// The model's name once the comparison started.
    name: Option<String>,
    settings: ComparisonSettings,
    settings_open: bool,
    picker: Entity<ModelPicker>,
    chat_id: String,
    messages: Vec<ChatMessage>,
    /// The rendered text of each answer, by its place in `messages`.
    bodies: Vec<(usize, Entity<TextViewState>)>,
    answering: Option<Task<()>>,
    error: bool,
    /// The chat this side was saved as with "Continue this chat".
    continued: Option<String>,
}

impl Side {
    /// The last message is an answer with text.
    fn is_answered(&self) -> bool {
        self.messages.last().is_some_and(|message| {
            message.role == "assistant" && !parts::read(message).text().trim().is_empty()
        })
    }
}

enum History {
    Loading,
    Failed,
    Ready(Vec<ComparisonSummary>),
}

pub struct Compare {
    sides: [Side; 2],
    /// The saved comparison on screen.
    id: Option<String>,
    opened: Opened,
    dirty: bool,
    saving: bool,
    history: History,
    history_open: bool,
    composer: Entity<Composer>,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

/// Whether the saved comparison asked for has arrived.
#[derive(PartialEq, Eq)]
enum Opened {
    New,
    Loading,
    Failed,
    Ready,
}

impl Compare {
    pub fn new(id: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.reload_plan(cx));
        let mut picked = {
            let store = store(cx).read(cx);
            let mut ids = store.models.iter().map(|model| model.id.clone());
            [
                ids.next().unwrap_or_default(),
                ids.next().unwrap_or_default(),
            ]
        };
        let mut subscriptions = vec![cx.observe(&store(cx), |this, _, cx| {
            this.sync(cx);
            cx.notify();
        })];
        let sides = [0, 1].map(|index| {
            let model = std::mem::take(&mut picked[index]);
            let label = side_label(index);
            let picker = cx.new(|cx| {
                ModelPicker::new(model.clone(), window, cx)
                    .below()
                    .labelled(label)
            });
            subscriptions.push(
                cx.subscribe(&picker, move |this, _, ModelPicked(model), cx| {
                    this.sides[index].model = model.clone();
                    this.sync(cx);
                    cx.notify();
                }),
            );
            Side {
                model,
                name: None,
                settings: ComparisonSettings::default(),
                settings_open: false,
                picker,
                chat_id: uuid::Uuid::new_v4().to_string(),
                messages: Vec::new(),
                bodies: Vec::new(),
                answering: None,
                error: false,
                continued: None,
            }
        });
        let composer = cx.new(|cx| {
            Composer::new(
                Controls::TEXT,
                tr("Ask both models…"),
                Selection::default(),
                window,
                cx,
            )
        });
        subscriptions.push(
            cx.subscribe_in(
                &composer,
                window,
                |this, _, event, window, cx| match event {
                    ComposerEvent::Submit { text, .. } => this.ask(text, window, cx),
                    ComposerEvent::Stop => this.stop(cx),
                    _ => {}
                },
            ),
        );
        let mut page = Self {
            sides,
            opened: if id.is_some() {
                Opened::Loading
            } else {
                Opened::New
            },
            id,
            dirty: false,
            saving: false,
            history: History::Loading,
            history_open: false,
            composer,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        };
        page.load_history(window, cx);
        if let Some(id) = page.id.clone() {
            let api = api(cx);
            request(
                window,
                cx,
                async move { api.comparison(&id).await },
                |this, result, _, cx| {
                    match result {
                        Ok(detail) => this.show(detail, cx),
                        Err(_) => this.opened = Opened::Failed,
                    }
                    this.sync(cx);
                    cx.notify();
                },
            );
        }
        page.sync(cx);
        page
    }

    fn load_history(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.comparisons().await },
            |this, result, _, cx| {
                this.history = match result {
                    Ok(list) => History::Ready(list.comparisons),
                    Err(_) => History::Failed,
                };
                cx.notify();
            },
        );
    }

    fn show(&mut self, detail: ComparisonDetail, cx: &mut Context<Self>) {
        let sides = [
            (
                detail.left_model,
                detail.left_name,
                detail.left_settings,
                detail.left_messages,
            ),
            (
                detail.right_model,
                detail.right_name,
                detail.right_settings,
                detail.right_messages,
            ),
        ];
        for (side, (model, name, settings, messages)) in self.sides.iter_mut().zip(sides) {
            side.picker
                .update(cx, |picker, cx| picker.select(&model, cx));
            side.model = model;
            side.name = Some(name);
            side.settings = settings;
            side.messages = messages;
            render_bodies(side, cx);
        }
        self.opened = Opened::Ready;
        self.scroll.scroll_to_bottom();
    }

    // ---- State ------------------------------------------------------------------------

    fn is_eligible(cx: &App) -> bool {
        store(cx).read(cx).plan.tier == "pro"
    }

    fn started(&self) -> bool {
        self.sides[0].name.is_some()
    }

    fn running(&self) -> bool {
        self.sides.iter().any(|side| side.answering.is_some())
    }

    fn models_available(&self, cx: &App) -> bool {
        let store = store(cx).read(cx);
        let [left, right] = &self.sides;
        store.model(&left.model).is_some()
            && store.model(&right.model).is_some()
            && (self.started() || left.model != right.model)
    }

    fn at_limit(&self) -> bool {
        self.sides
            .iter()
            .any(|side| side.messages.len() >= MESSAGE_LIMIT)
    }

    fn can_save(&self, cx: &App) -> bool {
        Self::is_eligible(cx) && self.dirty && self.sides.iter().all(Side::is_answered)
    }

    /// Brings the composer and the pickers in line with what may happen now.
    fn sync(&mut self, cx: &mut Context<Self>) {
        let running = self.running();
        let blocked = self.saving || self.at_limit() || !self.models_available(cx);
        let fixed = running || self.saving || self.started();
        self.composer.update(cx, |composer, cx| {
            let activity = if running {
                Activity::Streaming
            } else {
                Activity::Idle
            };
            composer.set_activity(activity, blocked, cx);
        });
        for side in &self.sides {
            side.picker
                .update(cx, |picker, cx| picker.set_disabled(fixed, cx));
        }
    }

    // ---- Asking -------------------------------------------------------------------------

    fn ask(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        if !Self::is_eligible(cx) || self.running() {
            return;
        }
        self.dirty = true;
        let web = store(cx).read(cx).features.web_search;
        for index in 0..2 {
            let model = store(cx).read(cx).model(&self.sides[index].model).cloned();
            let side = &mut self.sides[index];
            if side.name.is_none() {
                side.name = Some(
                    model
                        .as_ref()
                        .map_or_else(|| side.model.clone(), |model| model.name.clone()),
                );
            }
            let settings = normalize(model.as_ref(), &side.settings, web);
            side.messages.push(ChatMessage::user(
                uuid::Uuid::new_v4().to_string(),
                text,
                &[],
            ));
            side.error = false;
            side.continued = None;
            let body = SendMessage {
                id: side.chat_id.clone(),
                messages: side.messages.clone(),
                model: side.model.clone(),
                options: ChatOptions {
                    web_search: settings.web_search,
                    reasoning_effort: Some(settings.reasoning_effort),
                    pro_mode: settings.pro_mode,
                    fast_mode: settings.fast_mode,
                    deep_research: settings.deep_research,
                },
                visual_layout: crate::desktop::settings(cx).visual_layout.as_str(),
                comparison: true,
                enabled_tools: Some(settings.enabled_tools),
                ..SendMessage::default()
            };
            let api = api(cx);
            let mut answer = Answer::start(AssistantDraft::default(), async move {
                api.send_message(&body).await
            });
            let task = cx.spawn_in(window, async move |this, cx| {
                loop {
                    let step = answer.next(cx).await;
                    let more = this
                        .update(cx, |this, cx| this.on_step(index, &answer, step, cx))
                        .unwrap_or(false);
                    if !more {
                        break;
                    }
                }
                _ = this.update(cx, |this, cx| {
                    this.sides[index].answering = None;
                    this.settle(cx);
                });
            });
            self.sides[index].answering = Some(task);
        }
        self.sync(cx);
        self.scroll.scroll_to_bottom();
        cx.notify();
    }

    /// Returns whether to keep reading.
    fn on_step(
        &mut self,
        index: usize,
        answer: &Answer,
        step: Step,
        cx: &mut Context<Self>,
    ) -> bool {
        let side = &mut self.sides[index];
        let draft = &answer.draft;
        if draft.has_content() {
            let mut message = draft.message.clone();
            if message.id.is_empty() {
                message.id = format!("answer-{}", side.messages.len());
            }
            match side.messages.last_mut() {
                Some(last) if last.role == "assistant" => *last = message,
                _ => side.messages.push(message),
            }
            render_bodies(side, cx);
        }
        let more = match step {
            Step::Progress => true,
            Step::Ended => {
                side.error = matches!(draft.state, DraftState::Streaming | DraftState::Failed);
                false
            }
            Step::Failed(ApiError::Unauthorized) => {
                store::expire(cx);
                false
            }
            Step::Failed(_) => {
                side.error = true;
                false
            }
        };
        // Follow the answers while the end is in view.
        let bottom = self.scroll.max_offset().y + self.scroll.offset().y;
        if bottom < px(80.) {
            self.scroll.scroll_to_bottom();
        }
        cx.notify();
        more
    }

    /// Both answers ended (or were stopped).
    fn settle(&mut self, cx: &mut Context<Self>) {
        if !self.running() {
            store(cx).update(cx, |store, cx| store.reload_plan(cx));
        }
        self.sync(cx);
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        // Dropping the readers closes the requests; nothing is stored.
        for side in &mut self.sides {
            side.answering = None;
        }
        self.settle(cx);
    }

    fn reset(&mut self, cx: &mut Context<Self>) {
        // A saved comparison leaves its page as well.
        navigate(Route::Compare(None), cx);
    }

    fn change_settings(
        &mut self,
        index: usize,
        edit: impl FnOnce(&mut ComparisonSettings),
        cx: &mut Context<Self>,
    ) {
        edit(&mut self.sides[index].settings);
        self.dirty = true;
        cx.notify();
    }

    // ---- Saving --------------------------------------------------------------------------

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.saving = true;
        self.sync(cx);
        cx.notify();
        let (settings, api) = {
            let store = store(cx).read(cx);
            let web = store.features.web_search;
            (
                [0, 1].map(|index| {
                    let side = &self.sides[index];
                    normalize(store.model(&side.model), &side.settings, web)
                }),
                api(cx),
            )
        };
        let [left_settings, right_settings] = settings;
        let [left, right] = &self.sides;
        let body = SaveComparison {
            left_model: left.model.clone(),
            right_model: right.model.clone(),
            left_settings,
            right_settings,
            left_messages: left.messages.clone(),
            right_messages: right.messages.clone(),
        };
        let id = self.id.clone();
        let save = async move {
            match api.save_comparison(id.as_deref(), &body).await {
                // Deleted elsewhere: saved as a new comparison.
                Err(ApiError::Server { status: 404, .. }) if id.is_some() => {
                    let saved = api.save_comparison(None, &body).await?;
                    Ok((saved.id, true))
                }
                result => result.map(|saved| (saved.id, false)),
            }
        };
        request(window, cx, save, |this, result, window, cx| {
            this.saving = false;
            match result {
                Ok((id, recreated)) => {
                    this.id = Some(id);
                    this.dirty = false;
                    this.load_history(window, cx);
                    let text = if recreated {
                        tr(
                            "The saved comparison was deleted, so this was saved as a new comparison.",
                        )
                    } else {
                        tr("Comparison saved.")
                    };
                    ui::success(text, window, cx);
                }
                Err(ApiError::Server { status: 413, .. }) => {
                    ui::error(tr("This comparison is too large to save."), window, cx)
                }
                Err(_) => ui::error(
                    tr("Could not save this comparison. Please try again."),
                    window,
                    cx,
                ),
            }
            this.sync(cx);
            cx.notify();
        });
    }

    /// Goes on with one side as an ordinary chat.
    fn continue_chat(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.sides[index].continued.clone() {
            return navigate(Route::Chat(id), cx);
        }
        self.saving = true;
        self.sync(cx);
        cx.notify();
        let (api, messages) = (api(cx), self.sides[index].messages.clone());
        request(
            window,
            cx,
            async move { api.continue_comparison(&messages).await },
            move |this, result, window, cx| {
                this.saving = false;
                match result {
                    Ok(chat) => {
                        this.sides[index].continued = Some(chat.id.clone());
                        store(cx).update(cx, |store, cx| store.reload_chats(cx));
                        navigate(Route::Chat(chat.id), cx);
                    }
                    Err(ApiError::Server { status: 413, .. }) => ui::error(
                        tr("This answer is too large to save as a chat."),
                        window,
                        cx,
                    ),
                    Err(_) => ui::error(
                        tr("Could not save this answer. Please try again."),
                        window,
                        cx,
                    ),
                }
                this.sync(cx);
                cx.notify();
            },
        );
    }

    fn delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        let api = api(cx);
        let gone = id.clone();
        request(
            window,
            cx,
            async move { api.delete_comparison(&id).await },
            move |this, result, window, cx| {
                match &result {
                    Ok(()) => ui::success(tr("Comparison deleted."), window, cx),
                    Err(_) => ui::error(
                        tr("Could not delete this comparison. Please try again."),
                        window,
                        cx,
                    ),
                }
                // Already deleted elsewhere: it is gone either way.
                if matches!(result, Ok(()) | Err(ApiError::Server { status: 404, .. })) {
                    if let History::Ready(list) = &mut this.history {
                        list.retain(|entry| entry.id != gone);
                    }
                    if this.id.as_ref() == Some(&gone) {
                        this.reset(cx);
                    }
                }
                cx.notify();
            },
        );
    }

    // ---- Rendering --------------------------------------------------------------------------

    fn render_history(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let locked = self.running() || self.saving;
        let body = self.history_open.then(|| {
            let list = v_flex()
                .id("comparisons")
                .max_h(px(192.))
                .gap_2()
                .py_2()
                .overflow_y_scroll();
            let entries = match &self.history {
                History::Loading => return list.child(tr("Loading…")),
                History::Failed => {
                    return list.child(tr("Could not load saved comparisons."));
                }
                History::Ready(entries) if entries.is_empty() => {
                    return list.child(tr("No saved comparisons yet."));
                }
                History::Ready(entries) => entries,
            };
            list.children(entries.iter().map(|entry| {
                let (open, id, title) = (entry.id.clone(), entry.id.clone(), entry.title.clone());
                let weak = cx.weak_entity();
                let active = self.id.as_ref() == Some(&entry.id);
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .pr_1()
                    .rounded(p.r_md())
                    .border_1()
                    .border_color(p.border)
                    .when(active, |this| this.bg(p.muted.opacity(0.5)))
                    .hover(|style| style.bg(p.muted))
                    .child(
                        v_flex()
                            .id(ui::id("comparison", &entry.id))
                            .role(Role::Link)
                            .aria_label(entry.title.clone())
                            .tab_stop(true)
                            .flex_1()
                            .min_w_0()
                            .px_3()
                            .py_2()
                            .child(div().truncate().child(entry.title.clone()))
                            .child(
                                div()
                                    .truncate()
                                    .text_12()
                                    .text_color(p.muted_foreground)
                                    .child(format!("{} / {}", entry.left_name, entry.right_name)),
                            )
                            .when(!locked, |this| {
                                this.on_click(move |_, _, cx| {
                                    navigate(Route::Compare(Some(open.clone())), cx)
                                })
                            }),
                    )
                    .child(
                        ui::icon_button(
                            ui::id("delete", &entry.id),
                            Kind::Ghost,
                            Scale::Xs,
                            Lucide::Trash,
                            tr("Delete comparison"),
                            cx,
                        )
                        .text_color(p.muted_foreground)
                        .off(locked)
                        .on_click(move |_, window, cx| {
                            let (weak, id) = (weak.clone(), id.clone());
                            ui::confirm(
                                tr("Delete this comparison?"),
                                trf(
                                    "This will permanently remove “{title}” and both of its conversations. Chats you saved with Continue this chat are kept. This action cannot be undone.",
                                    &[("title", &title)],
                                ),
                                tr("Delete comparison"),
                                move |window, cx| {
                                    _ = weak.update(cx, |this, cx| {
                                        this.delete(id.clone(), window, cx)
                                    });
                                },
                                window,
                                cx,
                            );
                        }),
                    )
            }))
        });
        v_flex()
            .text_14()
            .child(
                disclosure(
                    "saved-comparisons",
                    self.history_open,
                    tr("Saved comparisons"),
                    14.,
                    p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.history_open = !this.history_open;
                    cx.notify();
                })),
            )
            .children(body)
    }

    fn render_side(&self, index: usize, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let side = &self.sides[index];
        let locked = self.running() || self.saving;
        let model = store(cx).read(cx).model(&side.model).cloned();
        let name = match &side.name {
            Some(name) => div()
                .flex_1()
                .min_w_0()
                .truncate()
                .text_14()
                .medium()
                .child(name.clone())
                .into_any_element(),
            None => div()
                .flex_1()
                .min_w_0()
                .flex()
                .child(side.picker.clone())
                .into_any_element(),
        };
        let effort = supported_effort(model.as_ref(), Some(&side.settings.reasoning_effort))
            .map_or_else(|| tr("None"), |effort| effort_label(&effort));
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_1()
            .child(
                h_flex()
                    .min_h_8()
                    .gap_2()
                    .child(name)
                    .when(side.name.is_some(), |this| {
                        this.child(
                            ui::icon_button(
                                ui::id("continue", index),
                                Kind::Ghost,
                                Scale::Xs,
                                Lucide::ArrowUpRight,
                                tr("Continue this chat"),
                                cx,
                            )
                            .off(locked || !side.is_answered())
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.continue_chat(index, window, cx),
                            )),
                        )
                    }),
            )
            .child(
                disclosure(
                    ui::id("settings", index),
                    side.settings_open,
                    format!("{} · {effort}", tr("Generation settings")),
                    12.,
                    p,
                )
                .py_1()
                .on_click(cx.listener(move |this, _, _, cx| {
                    let side = &mut this.sides[index];
                    side.settings_open = !side.settings_open;
                    cx.notify();
                })),
            )
            .when(side.settings_open, |this| {
                this.child(self.render_settings(index, model.as_ref(), p, cx))
            })
    }

    fn render_settings(
        &self,
        index: usize,
        model: Option<&Model>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let web = store(cx).read(cx).features.web_search;
        let disabled = self.running() || self.saving || !Self::is_eligible(cx);
        let current = normalize(model, &self.sides[index].settings, web);
        let search = current.enabled_tools.iter().any(|tool| tool == "search");
        let browse = current.enabled_tools.iter().any(|tool| tool == "browse");
        let hint = |text: SharedString| div().text_12().text_color(p.muted_foreground).child(text);
        let toggle = |name: &'static str,
                      label: SharedString,
                      on: bool,
                      off: bool,
                      set: fn(&mut ComparisonSettings, bool)| {
            let weak = cx.weak_entity();
            h_flex()
                .justify_between()
                .when(disabled || off, |this| this.opacity(0.5))
                .child(div().text_14().medium().child(label.clone()))
                .child(ui::switch(
                    ui::id(name, index),
                    label,
                    on,
                    disabled || off,
                    move |on, _, cx| {
                        _ = weak.update(cx, |this, cx| {
                            this.change_settings(index, |settings| set(settings, on), cx)
                        });
                    },
                    p,
                ))
        };
        let efforts = model.map(|model| model.efforts.clone()).unwrap_or_default();
        let weak = cx.weak_entity();
        let effort = if efforts.is_empty() || disabled {
            div()
                .text_14()
                .text_color(p.muted_foreground)
                .child(if efforts.is_empty() {
                    tr("None")
                } else {
                    effort_label(&current.reasoning_effort)
                })
                .into_any_element()
        } else {
            ui::select(
                ui::id("effort", index),
                tr("Reasoning effort"),
                220.,
                efforts
                    .iter()
                    .map(|effort| Choice::new(effort.clone(), effort_label(effort)))
                    .collect(),
                &current.reasoning_effort,
                move |effort, _, cx| {
                    _ = weak.update(cx, |this, cx| {
                        this.change_settings(
                            index,
                            |settings| settings.reasoning_effort = effort,
                            cx,
                        )
                    });
                },
                cx,
            )
            .into_any_element()
        };
        let pro = model.is_some_and(|model| model.supports_pro_mode);
        let fast = model.is_some_and(|model| model.supports_fast_mode);
        v_flex()
            .id(ui::id("settings-body", index))
            .max_h(px(288.))
            .gap_3()
            .p_3()
            .rounded(p.r_lg())
            .border_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .child(
                v_flex()
                    .gap_2()
                    .child(div().text_14().medium().child(tr("Reasoning effort")))
                    .child(effort),
            )
            .when(web, |this| {
                this.child(toggle(
                    "web",
                    tr("Search"),
                    current.web_search,
                    !search,
                    |settings, on| {
                        settings.web_search = on;
                        settings.deep_research &= on;
                    },
                ))
                .child(toggle(
                    "research",
                    tr("Deep Research"),
                    current.deep_research,
                    !search,
                    |settings, on| {
                        settings.deep_research = on;
                        settings.web_search |= on;
                    },
                ))
            })
            .when(pro, |this| {
                this.child(toggle(
                    "pro",
                    tr("Pro"),
                    current.pro_mode,
                    false,
                    |settings, on| settings.pro_mode = on,
                ))
            })
            .when(fast, |this| {
                this.child(toggle(
                    "fast",
                    tr("Fast"),
                    current.fast_mode,
                    false,
                    |settings, on| settings.fast_mode = on,
                ))
            })
            .when(pro, |this| {
                this.child(hint(trf(
                    "Pro mode uses deeper multi-pass reasoning ({multiplier}× usage)",
                    &[("multiplier", "3")],
                )))
            })
            .when(fast, |this| {
                this.child(hint(trf(
                    "Fast mode uses priority processing for lower latency ({multiplier}× usage)",
                    &[("multiplier", "2")],
                )))
            })
            .when(web, |this| {
                this.child(div().text_14().medium().child(tr("Allowed tools")))
                    .child(hint(tr("Allowed tools may be used automatically. Search requires a lookup for the next answer.")))
                    .child(toggle(
                        "tool-search",
                        tr("Search tool"),
                        search,
                        false,
                        |settings, on| allow(settings, "search", on),
                    ))
                    .child(toggle(
                        "tool-browse",
                        tr("Browse tool"),
                        browse,
                        false,
                        |settings, on| allow(settings, "browse", on),
                    ))
            })
            .child(hint(tr(
                "Settings apply to the next answer and are saved with the comparison.",
            )))
    }

    fn render_turns(&self, p: Palette, cx: &App) -> impl IntoElement {
        let questions: Vec<(usize, &ChatMessage)> = self.sides[0]
            .messages
            .iter()
            .enumerate()
            .filter(|(_, message)| message.role == "user")
            .collect();
        let last = questions.len().saturating_sub(1);
        v_flex()
            .w_full()
            .gap_8()
            .children(
                questions
                    .into_iter()
                    .enumerate()
                    .map(|(turn, (_, question))| {
                        v_flex()
                            .gap_4()
                            .child(
                                h_flex().justify_end().child(
                                    div()
                                        .max_w(relative(0.95))
                                        .px_4()
                                        .py_3()
                                        .rounded(p.r_xl())
                                        .bg(p.secondary)
                                        .text_color(p.secondary_foreground)
                                        .text_14()
                                        .child(parts::read(question).text()),
                                ),
                            )
                            .child(div().flex().items_start().gap_4().children(
                                self.sides.iter().map(|side| {
                                    self.render_answer(side, turn, turn == last, p, cx)
                                }),
                            ))
                    }),
            )
    }

    fn render_answer(
        &self,
        side: &Side,
        turn: usize,
        latest: bool,
        p: Palette,
        cx: &App,
    ) -> AnyElement {
        let body = answer_index(&side.messages, turn).and_then(|index| {
            side.bodies
                .iter()
                .find(|(place, _)| *place == index)
                .map(|(_, body)| body)
        });
        let busy = latest && side.answering.is_some();
        v_flex()
            .flex_1()
            .min_w_0()
            .gap_3()
            .p_4()
            .rounded(p.r_card())
            .border_1()
            .border_color(p.border)
            .bg(p.card)
            .child(
                div()
                    .text_12()
                    .medium()
                    .text_color(p.muted_foreground)
                    .children(side.name.clone()),
            )
            .child(match body {
                Some(body) => div()
                    .text_14()
                    .child(crate::rich::text(body, cx))
                    .into_any_element(),
                None => div()
                    .text_14()
                    .text_color(p.muted_foreground)
                    .child(if busy {
                        tr("Generating…")
                    } else {
                        tr("The answer will appear here.")
                    })
                    .into_any_element(),
            })
            .when(latest && side.error, |this| {
                this.child(div().text_14().text_color(p.destructive).child(tr(
                    "This model could not complete its answer. Try again or choose another model.",
                )))
            })
            .into_any_element()
    }

    /// What comparing looks like, for plans without it.
    fn render_locked(&self, p: Palette, cx: &App) -> impl IntoElement {
        let column = |index: usize, widths: [f32; 4]| {
            v_flex()
                .flex_1()
                .gap_2p5()
                .p_4()
                .rounded(p.r_xl())
                .border_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .gap_1p5()
                        .px_2()
                        .py_0p5()
                        .mr_auto()
                        .rounded_full()
                        .bg(p.muted)
                        .text_12()
                        .medium()
                        .child(Icon::new(Lucide::Sparkles).size_3())
                        .child(side_label(index)),
                )
                .children(
                    widths.map(|width| div().h_2().w(relative(width)).rounded_full().bg(p.muted)),
                )
        };
        let billing = store(cx).read(cx).features.billing;
        v_flex()
            .w_full()
            .max_w(px(576.))
            .mx_auto()
            .items_center()
            .gap_6()
            .py_8()
            .child(
                div()
                    .relative()
                    .w_full()
                    .flex()
                    .gap_3()
                    .child(column(0, [1., 0.917, 0.8, 0.667]))
                    .child(column(1, [1., 0.75, 1., 0.5]))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .bottom(px(-1.))
                            .h(relative(0.5))
                            .bg(linear_gradient(
                                0.,
                                linear_color_stop(p.background, 0.),
                                linear_color_stop(p.background.opacity(0.), 1.),
                            )),
                    ),
            )
            .child(
                v_flex()
                    .items_center()
                    .gap_2()
                    .text_center()
                    .child(
                        div()
                            .text_20()
                            .font_semibold()
                            .child(tr("Compare answers side by side with Pro")),
                    )
                    .child(
                        div()
                            .max_w(px(448.))
                            .text_14()
                            .text_color(p.muted_foreground)
                            .child(tr(
                                "Model comparison is available on Pro, including team plans.",
                            )),
                    ),
            )
            .when(billing, |this| {
                this.child(
                    ui::button(
                        "upgrade",
                        Kind::Primary,
                        Scale::Normal,
                        None,
                        tr("Upgrade plan"),
                        cx,
                    )
                    .on_click(|_, _, cx| open_web("/settings/billing", cx)),
                )
            })
    }

    fn render_header(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let started = self.started();
        let locked = self.running() || self.saving;
        let can_save = self.can_save(cx);
        let toolbar = started.then(|| {
            h_flex()
                .gap_2()
                .child(
                    ui::button(
                        "save-comparison",
                        Kind::Outline,
                        Scale::Xs,
                        Some(Lucide::Save),
                        if self.id.is_some() && !self.dirty {
                            tr("Saved")
                        } else {
                            tr("Save comparison")
                        },
                        cx,
                    )
                    .off(locked || !can_save)
                    .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                )
                .child(
                    ui::button(
                        "new-comparison",
                        Kind::Ghost,
                        Scale::Xs,
                        None,
                        tr("New comparison"),
                        cx,
                    )
                    .off(locked)
                    .on_click(cx.listener(|this, _, _, cx| this.reset(cx))),
                )
        });
        let models = (Self::is_eligible(cx) || started).then(|| {
            div()
                .flex()
                .items_start()
                .gap_3()
                .pb_3()
                .border_b_1()
                .border_color(p.border)
                .child(self.render_side(0, p, cx))
                .child(self.render_side(1, p, cx))
        });
        v_flex()
            .w_full()
            .max_w(px(COLUMN))
            .flex_shrink_0()
            .gap_3()
            .px_4()
            .pt_1()
            .child(
                h_flex()
                    .justify_between()
                    .gap_3()
                    .child(div().text_14().font_semibold().child(tr("Compare models")))
                    .children(toolbar),
            )
            .child(self.render_history(p, cx))
            .children(models)
    }
}

/// The triangle and label of a `<details>`.
fn disclosure(
    id: impl Into<ElementId>,
    open: bool,
    label: impl Into<SharedString>,
    text: f32,
    p: Palette,
) -> Stateful<Div> {
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::Button)
        .aria_label(label.clone())
        .aria_expanded(open)
        .tab_stop(true)
        .cursor_pointer()
        .focus_visible(|style| style.text_color(p.muted_foreground))
        .text_size(px(text))
        .line_height(px(if text < 14. { 16. } else { 20. }))
        .child(triangle(open, text))
        .child(label)
}

/// The marker browsers draw before a `<summary>`.
fn triangle(open: bool, text: f32) -> impl IntoElement {
    canvas(
        |_, _, _| (),
        move |bounds, (), window, _| {
            let at = |x: f32, y: f32| {
                bounds.origin + point(bounds.size.width * x, bounds.size.height * y)
            };
            let mut path = PathBuilder::fill();
            let [a, b, c] = if open {
                [at(0., 0.2), at(0.6, 0.2), at(0.3, 0.8)]
            } else {
                [at(0., 0.04), at(0.58, 0.5), at(0., 0.96)]
            };
            path.move_to(a);
            path.line_to(b);
            path.line_to(c);
            path.close();
            if let Ok(path) = path.build() {
                window.paint_path(path, window.text_style().color);
            }
        },
    )
    .w(px(text * 1.07))
    .h(px(text * 0.7))
    .flex_shrink_0()
}

fn side_label(index: usize) -> SharedString {
    if index == 0 {
        tr("First model")
    } else {
        tr("Second model")
    }
}

/// Keeps one rendered text per answer in step with the messages.
fn render_bodies(side: &mut Side, cx: &mut Context<Compare>) {
    for (index, message) in side.messages.iter().enumerate() {
        if message.role != "assistant" {
            continue;
        }
        let content = parts::read(message);
        let text = render_citations(&content.text(), &content.citations, CitationStyle::Pill);
        if text.trim().is_empty() {
            continue;
        }
        match side.bodies.iter().find(|(place, _)| *place == index) {
            Some((_, body)) => body.update(cx, |body, cx| body.set_text(&text, cx)),
            None => {
                let body = cx.new(|cx| TextViewState::markdown(&text, cx));
                cx.observe(&body, |_, _, cx| cx.notify()).detach();
                side.bodies.push((index, body));
            }
        }
    }
}

/// Where the answer to question number `turn` is; `None` before it arrives.
fn answer_index(messages: &[ChatMessage], turn: usize) -> Option<usize> {
    let question = messages
        .iter()
        .enumerate()
        .filter(|(_, message)| message.role == "user")
        .nth(turn)?
        .0;
    messages
        .get(question + 1)
        .filter(|message| message.role == "assistant")
        .map(|_| question + 1)
}

fn allow(settings: &mut ComparisonSettings, tool: &str, on: bool) {
    settings.enabled_tools.retain(|known| known != tool);
    if on {
        settings.enabled_tools.push(tool.to_string());
    }
}

/// The settings a model can use (`normalizeComparisonSettings`).
fn normalize(
    model: Option<&Model>,
    settings: &ComparisonSettings,
    web: bool,
) -> ComparisonSettings {
    let enabled_tools = if web {
        settings.enabled_tools.clone()
    } else {
        Vec::new()
    };
    let search = enabled_tools.iter().any(|tool| tool == "search");
    ComparisonSettings {
        reasoning_effort: supported_effort(model, Some(&settings.reasoning_effort))
            .unwrap_or_else(|| "high".into()),
        pro_mode: settings.pro_mode && model.is_some_and(|model| model.supports_pro_mode),
        fast_mode: settings.fast_mode && model.is_some_and(|model| model.supports_fast_mode),
        web_search: search && (settings.web_search || settings.deep_research),
        deep_research: search && settings.deep_research,
        enabled_tools,
    }
}

impl Render for Compare {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        crate::rich::ui_block::set_can_send(false);
        if self.opened == Opened::Loading {
            return div()
                .size_full()
                .p_6()
                .child(ui::loading(p))
                .into_any_element();
        }
        if self.opened == Opened::Failed {
            return v_flex()
                .size_full()
                .items_start()
                .p_6()
                .gap_3()
                .text_14()
                .child(tr("Could not load this comparison."))
                .child(ui::link("compare", tr("Compare models"), |_, _, cx| {
                    navigate(Route::Compare(None), cx)
                }))
                .into_any_element();
        }
        let eligible = Self::is_eligible(cx);
        let body = if !eligible && !self.started() {
            self.render_locked(p, cx).into_any_element()
        } else if self.sides[0].messages.is_empty() {
            v_flex()
                .w_full()
                .items_center()
                .p_8()
                .child(
                    v_flex()
                        .max_w(px(512.))
                        .gap_3()
                        .text_center()
                        .text_14()
                        .text_color(p.muted_foreground)
                        .child(tr("Continue the conversation with both models. Each model keeps its own context and uses your existing quota."))
                        .child(div().text_12().child(tr("Save both conversations with Save comparison and reopen them from Saved comparisons. Continue this chat saves only one model's conversation. Unsaved changes are lost when you leave."))),
                )
                .into_any_element()
        } else {
            self.render_turns(p, cx).into_any_element()
        };
        let available = self.models_available(cx);
        v_flex()
            .size_full()
            .p_5()
            .items_center()
            .child(self.render_header(p, cx))
            .child(
                div()
                    .id("comparison-body")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .child(
                        div()
                            .w_full()
                            .min_h_full()
                            .max_w(px(COLUMN))
                            .mx_auto()
                            .p_4()
                            .child(body),
                    ),
            )
            .when(eligible, |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .max_w(px(COLUMN))
                        .flex_shrink_0()
                        .gap_2()
                        .px_4()
                        .pt_2()
                        .pb_4()
                        .text_14()
                        .text_color(p.muted_foreground)
                        .when(!available, |this| {
                            this.child(tr("Choose two different models."))
                        })
                        .when(self.at_limit(), |this| {
                            this.child(tr("Start a new comparison to continue."))
                        })
                        .child(self.composer.clone()),
                )
            })
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use deni_api::types::{ChatMessage, ComparisonSettings};

    use super::{answer_index, normalize};

    fn message(role: &str) -> ChatMessage {
        ChatMessage {
            role: role.into(),
            ..ChatMessage::default()
        }
    }

    #[test]
    fn an_unanswered_question_keeps_its_own_row() {
        let messages = ["user", "user", "assistant"].map(message);
        assert_eq!(answer_index(&messages, 0), None);
        assert_eq!(answer_index(&messages, 1), Some(2));
        assert_eq!(answer_index(&messages, 2), None);
    }

    #[test]
    fn settings_follow_the_tools_and_the_model() {
        let settings = ComparisonSettings {
            deep_research: true,
            pro_mode: true,
            ..ComparisonSettings::default()
        };
        let with_web = normalize(None, &settings, true);
        assert!(with_web.web_search && with_web.deep_research && !with_web.pro_mode);
        let without = normalize(None, &settings, false);
        assert!(!without.web_search && !without.deep_research);
        assert!(without.enabled_tools.is_empty());
    }
}
