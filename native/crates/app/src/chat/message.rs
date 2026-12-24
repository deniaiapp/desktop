//! One message (`ai-elements/message.tsx`, `chat/assistant-message*.tsx`):
//! what the user sent in a bubble on the right, or an answer with its thought
//! process, Markdown, actions, forms and sources.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use deni_api::parts::{self, CitationStyle, MessageContent, Thought};
use deni_api::tools::{QuestionnaireCall, QuestionnaireState, ToolCall, ToolKind, ToolState};
use deni_api::types::{self as api, ResponseStyle};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, StyledExt as _, h_flex,
    input::{Input, InputEvent, InputState},
    shimmer::ShimmerText,
    text::TextViewState,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::chat::questionnaire::{QuestionnaireForm, Submitted};
use crate::i18n::{tr, trf};
use crate::motion::{Chevron, Unfold};
use crate::palette::Palette;
use crate::rich;
use crate::store::store;
use crate::ui::{self, ButtonExt as _, Kind, MenuItem, Scale, Type as _};

/// How to write an answer again.
#[derive(Clone, Debug, Default)]
pub struct Redo {
    pub style: Option<ResponseStyle>,
    pub instruction: Option<String>,
    pub web_search: bool,
    pub deep_research: bool,
    pub model: Option<String>,
}

pub enum MessageEvent {
    Regenerate(Redo),
    /// The answer to a form: the tool call and its output.
    Answered {
        call: String,
        output: Value,
    },
}

/// Buttons under an answer.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Actions {
    #[default]
    None,
    /// The retry menu, read aloud and copy.
    All,
}

pub struct MessageView {
    pub message: api::ChatMessage,
    content: MessageContent,
    body: Entity<TextViewState>,
    /// This answer is being written now.
    streaming: bool,
    actions: Actions,
    /// The retry menu cannot start another answer now.
    blocked: bool,
    /// The last message: its form can be filled in.
    last: bool,
    /// Titles of the forms in the answer that continues this one, if any.
    continued: Option<HashSet<String>>,
    thoughts_open: Option<bool>,
    sources_open: bool,
    forms: HashMap<String, Entity<QuestionnaireForm>>,
    forms_open: HashSet<String>,
    retry_open: bool,
    retry_models: bool,
    refine: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<MessageEvent> for MessageView {}

/// The forms named in `message`, to hide them where they are repeated.
pub fn form_titles(message: &api::ChatMessage) -> HashSet<String> {
    parts::read(message)
        .questionnaires
        .into_iter()
        .filter_map(|call| call.questionnaire.map(|form| form.title))
        .collect()
}

impl MessageView {
    pub fn new(
        message: api::ChatMessage,
        streaming: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let content = parts::read(&message);
        let rendered = render_text(&content);
        let body = cx.new(|cx| TextViewState::markdown(&rendered, cx));
        let refine = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Refine this answer")));
        let subscriptions = vec![
            // Markdown parses in the background, so the row grows after it.
            cx.observe(&body, |_, _, cx| cx.notify()),
            cx.observe(&refine, |_, _, cx| cx.notify()),
            cx.subscribe_in(&refine, window, |this, _, event, window, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) {
                    this.submit_refinement(window, cx);
                }
            }),
        ];
        // Debug builds only: `DENI_AI_DEV_EXPAND` opens them for screenshots.
        let expanded = cfg!(debug_assertions) && std::env::var_os("DENI_AI_DEV_EXPAND").is_some();
        Self {
            message,
            content,
            body,
            streaming,
            actions: Actions::None,
            blocked: false,
            last: false,
            continued: None,
            thoughts_open: expanded.then_some(true),
            sources_open: expanded,
            forms: HashMap::new(),
            forms_open: HashSet::new(),
            retry_open: false,
            retry_models: false,
            refine,
            _subscriptions: subscriptions,
        }
    }

    pub fn set(&mut self, message: &api::ChatMessage, streaming: bool, cx: &mut Context<Self>) {
        if &self.message == message && self.streaming == streaming {
            return;
        }
        self.message = message.clone();
        self.streaming = streaming;
        self.content = parts::read(message);
        let rendered = render_text(&self.content);
        self.body
            .update(cx, |body, cx| body.set_text(&rendered, cx));
        cx.notify();
    }

    /// Where the message stands in the conversation.
    pub fn place(
        &mut self,
        actions: Actions,
        blocked: bool,
        last: bool,
        continued: Option<HashSet<String>>,
        cx: &mut Context<Self>,
    ) {
        if (self.actions, self.blocked, self.last) != (actions, blocked, last)
            || self.continued != continued
        {
            self.actions = actions;
            self.blocked = blocked;
            self.last = last;
            self.continued = continued;
            cx.notify();
        }
    }

    /// Whether a form waits for the user.
    pub fn has_open_form(message: &api::ChatMessage) -> bool {
        parts::read(message)
            .questionnaires
            .iter()
            .any(QuestionnaireCall::is_open)
    }

    fn redo(&mut self, redo: Redo, cx: &mut Context<Self>) {
        self.retry_open = false;
        cx.emit(MessageEvent::Regenerate(redo));
        cx.notify();
    }

    fn submit_refinement(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let instruction = self.refine.read(cx).value().trim().to_string();
        if instruction.is_empty() || self.blocked {
            return;
        }
        self.refine
            .update(cx, |input, cx| input.set_value("", window, cx));
        self.redo(
            Redo {
                instruction: Some(instruction),
                ..Redo::default()
            },
            cx,
        );
    }

    // ---- The user's message -----------------------------------------------------------

    fn render_user(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let id = &self.message.id;
        let files = &self.content.files;
        v_flex()
            .w_full()
            .items_end()
            .child(
                v_flex()
                    .max_w(relative(0.95))
                    .gap_2()
                    .px_4()
                    .py_3()
                    .rounded(p.r_xl())
                    .bg(p.secondary)
                    .text_color(p.foreground)
                    .text_14()
                    .children(files.iter().enumerate().map(|(index, file)| {
                        h_flex()
                            .id(ui::id(id, index))
                            .w_full()
                            .min_w(px(220.))
                            .gap_3()
                            .p_3()
                            .rounded(p.r_xl())
                            .border_1()
                            .border_color(p.border)
                            .bg(p.background.opacity(0.5))
                            .child(
                                h_flex()
                                    .size_12()
                                    .flex_shrink_0()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .bg(p.muted)
                                    .child(attachment_preview(file, p, cx)),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(div().truncate().child(file.filename.clone()))
                                    .child(
                                        div()
                                            .truncate()
                                            .text_12()
                                            .text_color(p.muted_foreground)
                                            .child(file.media_type.clone()),
                                    ),
                            )
                    }))
                    .when(!self.content.texts.is_empty(), |this| {
                        this.child(rich::text(&self.body, cx))
                    }),
            )
            .into_any_element()
    }

    // ---- Answers ------------------------------------------------------------------------

    fn render_thoughts(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let thoughts = &self.content.thoughts;
        if thoughts.is_empty() {
            return None;
        }
        let thinking = self.streaming && self.content.texts.is_empty();
        let open = self.thoughts_open.unwrap_or(thinking);
        let id = &self.message.id;
        let header = h_flex()
            .id("thoughts")
            .role(Role::Button)
            .aria_expanded(open)
            .tab_stop(true)
            .w_full()
            .gap_2()
            .text_14()
            .text_color(p.muted_foreground)
            .hover(|style| style.text_color(p.foreground))
            .child(Icon::new(Lucide::Brain).size_4())
            .child(div().flex_1().child(if thinking {
                shimmer(tr("Thinking..."))
            } else {
                tr("Thought process").into_any_element()
            }))
            .child(Chevron::down("thoughts-chevron", open))
            .on_click(cx.listener(move |this, _, _, cx| {
                this.thoughts_open = Some(!open);
                cx.notify();
            }));
        Some(
            v_flex()
                .w_full()
                .child(header)
                .child(Unfold::new(
                    "thoughts-shown",
                    open.then(|| {
                        v_flex()
                            .mt_2()
                            .gap_3()
                            .children(
                                thoughts
                                    .iter()
                                    .enumerate()
                                    .map(|(index, thought)| thought_row(id, index, thought, p)),
                            )
                            .into_any_element()
                    }),
                ))
                .into_any_element(),
        )
    }

    fn render_actions(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.actions == Actions::None || self.content.texts.is_empty() {
            return None;
        }
        let id = self.message.id.clone();
        let speaking = crate::read_aloud::speaking(cx) == Some(id.as_str());
        Some(
            h_flex()
                .gap_1()
                .child(self.render_retry(p, cx))
                .when(crate::read_aloud::is_available(), |this| {
                    let text = parts::render_citations(
                        &rich::ui_block::without_blocks(&self.content.text()),
                        &self.content.citations,
                        CitationStyle::None,
                    );
                    this.child(
                        ui::icon_button(
                            "read",
                            Kind::Ghost,
                            Scale::Sm,
                            if speaking {
                                Lucide::Square
                            } else {
                                Lucide::Volume2
                            },
                            if speaking {
                                tr("Stop reading")
                            } else {
                                tr("Read aloud")
                            },
                            cx,
                        )
                        .on_click(cx.listener(move |_, _, _, cx| {
                            crate::read_aloud::toggle(&id, &text, cx);
                            cx.notify();
                        })),
                    )
                })
                .child(
                    ui::icon_button("copy", Kind::Ghost, Scale::Sm, Lucide::Copy, tr("Copy"), cx)
                        .on_click(cx.listener(|this, _, _, cx| {
                            let text = parts::export_text(&this.message);
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        })),
                )
                .into_any_element(),
        )
    }

    fn render_retry(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let (weak, toggled) = (cx.weak_entity(), cx.weak_entity());
        let trigger = ui::icon_button(
            "retry",
            Kind::Ghost,
            Scale::Sm,
            Lucide::RefreshCcw,
            tr("Retry"),
            cx,
        )
        .off(self.blocked);
        ui::menu(
            "retry-menu",
            Anchor::TopLeft,
            256.,
            trigger,
            move |menu, _, cx| {
                let Some(this) = weak.upgrade() else {
                    return menu;
                };
                let redo = |redo: Redo| {
                    let weak = weak.clone();
                    move |_: &mut Window, cx: &mut App| {
                        _ = weak.update(cx, |this, cx| this.redo(redo.clone(), cx));
                    }
                };
                if this.read(cx).retry_models {
                    let store = store(cx);
                    let store = store.read(cx);
                    let back = weak.clone();
                    return store.models.iter().fold(
                        menu.item(
                            MenuItem::new("retry-back", tr("Change model"))
                                .icon(Lucide::ChevronLeft)
                                .keep_open()
                                .on_click(move |_, cx| {
                                    _ = back.update(cx, |this, cx| {
                                        this.retry_models = false;
                                        cx.notify();
                                    });
                                }),
                        )
                        .separator(),
                        |menu, model| {
                            menu.item(
                                MenuItem::new(ui::id("retry-model", &model.id), model.name.clone())
                                    .on_click(redo(Redo {
                                        model: Some(model.id.clone()),
                                        ..Redo::default()
                                    })),
                            )
                        },
                    );
                }
                let web_search = store(cx).read(cx).features.web_search;
                let refine = this.read(cx).refine.clone();
                let empty = refine.read(cx).value().trim().is_empty();
                let (send, models) = (weak.clone(), weak.clone());
                menu.child(
                    h_flex()
                        .w_full()
                        .gap_2()
                        .p_1()
                        .child(
                            div().flex_1().min_w_0().child(
                                Input::new(&refine)
                                    .appearance(false)
                                    .h_7()
                                    .aria_label(tr("Refine this answer")),
                            ),
                        )
                        .child(
                            ui::icon_button(
                                "refine-send",
                                Kind::Primary,
                                Scale::Sm,
                                Lucide::ArrowUp,
                                tr("Send"),
                                cx,
                            )
                            .h_7()
                            .off(empty)
                            .on_click(move |_, window, cx| {
                                _ = send.update(cx, |this, cx| this.submit_refinement(window, cx));
                            }),
                        ),
                )
                .separator()
                .item(
                    MenuItem::new("regenerate", tr("Regenerate"))
                        .icon(Lucide::RefreshCcw)
                        .on_click(redo(Redo::default())),
                )
                .separator()
                .item(
                    MenuItem::new("expand", tr("Expand answer"))
                        .icon(Lucide::ListFilter)
                        .on_click(redo(Redo {
                            style: Some(ResponseStyle::Detailed),
                            ..Redo::default()
                        })),
                )
                .item(
                    MenuItem::new("shorten", tr("Shorten answer"))
                        .icon(Lucide::ListFilter)
                        .on_click(redo(Redo {
                            style: Some(ResponseStyle::Concise),
                            ..Redo::default()
                        })),
                )
                .when(web_search, |menu| {
                    menu.separator()
                        .item(
                            MenuItem::new("retry-search", tr("Use web search"))
                                .icon(Lucide::Globe)
                                .on_click(redo(Redo {
                                    web_search: true,
                                    ..Redo::default()
                                })),
                        )
                        .item(
                            MenuItem::new("retry-research", tr("Run deep research"))
                                .icon(Lucide::Brain)
                                .on_click(redo(Redo {
                                    web_search: true,
                                    deep_research: true,
                                    ..Redo::default()
                                })),
                        )
                })
                .item(
                    MenuItem::new("retry-models", tr("Change model"))
                        .icon(Lucide::Brain)
                        .detail(
                            Icon::new(Lucide::ChevronRight)
                                .size_4()
                                .text_color(p.muted_foreground),
                        )
                        .keep_open()
                        .on_click(move |_, cx| {
                            _ = models.update(cx, |this, cx| {
                                this.retry_models = true;
                                cx.notify();
                            });
                        }),
                )
            },
        )
        .open(self.retry_open)
        .on_open_change(move |open, window, cx| {
            _ = toggled.update(cx, |this, cx| {
                this.retry_open = *open;
                this.retry_models = false;
                if !*open {
                    this.refine
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn form(
        &mut self,
        call: &QuestionnaireCall,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<Entity<QuestionnaireForm>> {
        if let Some(form) = self.forms.get(&call.id) {
            return Some(form.clone());
        }
        let questionnaire = call.questionnaire.clone()?;
        let form = cx.new(|cx| QuestionnaireForm::new(questionnaire, window, cx));
        let id = call.id.clone();
        self._subscriptions
            .push(cx.subscribe(&form, move |_, _, Submitted(output), cx| {
                cx.emit(MessageEvent::Answered {
                    call: id.clone(),
                    output: output.clone(),
                });
            }));
        self._subscriptions
            .push(cx.observe(&form, |_, _, cx| cx.notify()));
        self.forms.insert(call.id.clone(), form.clone());
        Some(form)
    }

    fn render_form(
        &mut self,
        call: &QuestionnaireCall,
        interactive: bool,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let note = |text: SharedString, color: Hsla| {
            ui::card(p)
                .w_full()
                .px_6()
                .py_5()
                .text_14()
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        match (&call.state, &call.questionnaire) {
            (QuestionnaireState::Answered(output), questionnaire) => {
                self.render_answered(call, output, questionnaire.as_ref(), p, cx)
            }
            (QuestionnaireState::Preparing, _) => ui::card(p)
                .w_full()
                .px_6()
                .py_5()
                .child(
                    h_flex()
                        .gap_2()
                        .text_14()
                        .text_color(p.muted_foreground)
                        .child(ui::spinner(16.))
                        .child(tr("Preparing questionnaire...")),
                )
                .into_any_element(),
            (QuestionnaireState::Failed, _) => note(
                tr("The questionnaire could not be submitted. Please try again."),
                p.destructive,
            ),
            (QuestionnaireState::Waiting, None) => {
                let id = call.id.clone();
                ui::card(p)
                    .w_full()
                    .items_start()
                    .gap_3()
                    .px_6().py_5()
                    .text_14()
                    .child(div().text_color(p.destructive).child(tr(
                        "This questionnaire could not be displayed because its questions are invalid.",
                    )))
                    .when(interactive, |this| {
                        this.child(
                            ui::button(
                                "without-answers",
                                Kind::Outline,
                                Scale::Normal,
                                None,
                                tr("Continue without answers"),
                                cx,
                            )
                            .on_click(cx.listener(move |_, _, _, cx| {
                                cx.emit(MessageEvent::Answered {
                                    call: id.clone(),
                                    output: json!({
                                        "status": "unavailable",
                                        "reason": "The generated questionnaire contained invalid question data.",
                                    }),
                                });
                            })),
                        )
                    })
                    .into_any_element()
            }
            (QuestionnaireState::Waiting, Some(_)) if !interactive => note(
                tr("This questionnaire is no longer active."),
                p.muted_foreground,
            ),
            (QuestionnaireState::Waiting, Some(questionnaire)) => {
                let (title, description) = (
                    questionnaire.title.clone(),
                    questionnaire.description.clone(),
                );
                let form = self.form(call, window, cx);
                ui::card(p)
                    .w_full()
                    .child(
                        v_flex()
                            .gap_2()
                            .px_6()
                            .pt_5()
                            .pb_6()
                            .border_b_1()
                            .border_color(p.border)
                            .child(
                                div()
                                    .text_size(px(16.))
                                    .line_height(px(22.))
                                    .medium()
                                    .child(title),
                            )
                            .children(description.map(|text| {
                                div().text_14().text_color(p.muted_foreground).child(text)
                            })),
                    )
                    .child(div().px_6().py_5().children(form))
                    .into_any_element()
            }
        }
    }

    fn render_answered(
        &self,
        call: &QuestionnaireCall,
        output: &Value,
        questionnaire: Option<&deni_api::tools::Questionnaire>,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let answers = output
            .get("answers")
            .and_then(Value::as_array)
            .filter(|_| output.get("status").and_then(Value::as_str) == Some("submitted"));
        let (Some(form), Some(answers)) = (questionnaire, answers) else {
            return h_flex()
                .gap_2()
                .px_3()
                .py_1p5()
                .rounded_full()
                .border_1()
                .border_color(p.border.opacity(0.7))
                .bg(p.muted.opacity(0.4))
                .text_12()
                .text_color(p.muted_foreground)
                .map(|this| match answers {
                    Some(_) => this
                        .child(
                            Icon::new(Lucide::CircleCheck)
                                .size_3p5()
                                .text_color(p.primary),
                        )
                        .child(tr("Answered")),
                    None => this.child(tr("This questionnaire is no longer active.")),
                })
                .into_any_element();
        };
        let open = self.forms_open.contains(&call.id);
        let id = call.id.clone();
        let rows = form.questions.iter().map(|question| {
            let answer = answers.iter().find(|answer| {
                answer.get("name").and_then(Value::as_str) == Some(question.name.as_str())
            });
            let values: Vec<&str> = match answer.and_then(|answer| answer.get("value")) {
                Some(Value::Array(values)) => values.iter().filter_map(Value::as_str).collect(),
                Some(Value::String(value)) => vec![value.as_str()],
                _ => Vec::new(),
            };
            let labels: Vec<&str> = values
                .into_iter()
                .filter(|value| !value.is_empty())
                .map(|value| {
                    question
                        .choices
                        .iter()
                        .find(|choice| choice.value == value)
                        .map_or(value, |choice| choice.label.as_str())
                })
                .collect();
            let skipped = answer
                .and_then(|answer| answer.get("status"))
                .and_then(Value::as_str)
                == Some("skipped");
            let text: SharedString = if !labels.is_empty() {
                labels.join(", ").into()
            } else if skipped {
                tr("Skipped")
            } else {
                tr("No answer")
            };
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(question.prompt.clone()),
                )
                .child(div().text_14().child(text))
        });
        v_flex()
            .min_w(px(224.))
            .max_w(if open { px(512.) } else { px(400.) })
            .when(open, |this| this.w_full())
            .rounded(p.r_xl())
            .border_1()
            .border_color(p.border.opacity(0.7))
            .bg(p.muted.opacity(0.4))
            .child(
                h_flex()
                    .id(ui::id("answered", &call.id))
                    .role(Role::Button)
                    .aria_expanded(open)
                    .tab_stop(true)
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(p.r_xl())
                    .text_14()
                    .hover(|style| style.bg(p.muted.opacity(0.7)))
                    .child(
                        Icon::new(Lucide::CircleCheck)
                            .size_4()
                            .text_color(p.primary),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .medium()
                            .child(form.title.clone()),
                    )
                    .child(
                        div()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .child(tr("Answered")),
                    )
                    .child(
                        Chevron::down(ui::id("answered-chevron", &call.id), open)
                            .text_color(p.muted_foreground),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if !this.forms_open.remove(&id) {
                            this.forms_open.insert(id.clone());
                        }
                        cx.notify();
                    })),
            )
            .when(open, |this| {
                this.child(
                    v_flex()
                        .gap_3()
                        .px_4()
                        .py_3()
                        .border_t_1()
                        .border_color(p.border.opacity(0.7))
                        .children(rows),
                )
            })
            .into_any_element()
    }

    fn render_sources(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let sources = &self.content.sources;
        if sources.is_empty() {
            return None;
        }
        let open = self.sources_open;
        Some(
            v_flex()
                .mt_2()
                .mb_4()
                .text_12()
                .text_color(p.primary)
                .child(
                    h_flex()
                        .id("sources")
                        .role(Role::Button)
                        .aria_expanded(open)
                        .tab_stop(true)
                        .gap_2()
                        .child(div().medium().child(tr("Sources")))
                        .child(Chevron::down("sources-chevron", open))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.sources_open = !this.sources_open;
                            cx.notify();
                        })),
                )
                .child(Unfold::new(
                    "sources-shown",
                    open.then(|| {
                        v_flex()
                            .items_start()
                            .mt_3()
                            .gap_2()
                            .children(sources.iter().enumerate().map(|(index, source)| {
                                let url = source.url.clone();
                                let title = source.title.clone().unwrap_or_else(|| url.clone());
                                h_flex()
                                    .id(("source", index))
                                    .role(Role::Link)
                                    .tab_stop(true)
                                    .gap_2()
                                    .child(Icon::new(Lucide::Book).size_4().flex_shrink_0())
                                    .child(div().medium().truncate().child(title))
                                    .on_click(move |_, _, cx| open_link(&url, cx))
                            }))
                            .into_any_element()
                    }),
                ))
                .into_any_element(),
        )
    }

    fn render_assistant(
        &mut self,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let calls = self.content.questionnaires.clone();
        if let Some(repeated) = self.continued.clone() {
            let forms: Vec<AnyElement> = calls
                .iter()
                .filter(|call| matches!(call.state, QuestionnaireState::Answered(_)))
                .filter(|call| {
                    call.questionnaire
                        .as_ref()
                        .is_none_or(|form| !repeated.contains(&form.title))
                })
                .map(|call| self.render_form(call, false, p, window, cx))
                .collect();
            return v_flex()
                .w_full()
                .items_start()
                .gap_2()
                .children(forms)
                .into_any_element();
        }
        let interactive = self.last && !self.streaming;
        let forms: Vec<AnyElement> = calls
            .iter()
            .map(|call| {
                div()
                    .w_full()
                    .max_w(relative(0.95))
                    .child(self.render_form(call, interactive, p, window, cx))
                    .into_any_element()
            })
            .collect();
        // Nothing arrived yet: the web shows its loader.
        let waiting = self.streaming && self.content == MessageContent::default();
        let notice = |icon: Lucide, text: &str| {
            h_flex()
                .w_full()
                .gap_2()
                .px_4()
                .py_3()
                .rounded(p.r_xl())
                .border_1()
                .border_color(p.border.opacity(0.6))
                .bg(p.muted.opacity(0.2))
                .text_14()
                .text_color(p.muted_foreground)
                .child(Icon::new(icon).size_4())
                .child(tr(text))
        };
        use crate::i18n::msg;
        v_flex()
            .w_full()
            .items_start()
            .gap_2()
            .text_color(p.foreground)
            .when(waiting, |this| {
                this.child(
                    div()
                        .min_h_6()
                        .text_color(p.foreground)
                        .child(ui::spinner(16.)),
                )
            })
            .children(self.render_thoughts(p, cx))
            .when(!self.content.texts.is_empty(), |this| {
                this.child(
                    v_flex()
                        .w_full()
                        .max_w(relative(0.95))
                        .gap_2()
                        .child(div().text_14().child(rich::text(&self.body, cx)))
                        .children(self.render_actions(p, cx)),
                )
            })
            .when(self.content.video_result, |this| {
                this.child(notice(
                    Lucide::VideoOff,
                    msg("Video generation is no longer available."),
                ))
            })
            .when(self.content.image_result, |this| {
                this.child(notice(
                    Lucide::ImageOff,
                    msg("Image generation is no longer available."),
                ))
            })
            .children(forms)
            .children(self.render_sources(p, cx))
            .into_any_element()
    }
}

impl Render for MessageView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let content = if self.message.role == "user" {
            self.render_user(p, cx)
        } else {
            self.render_assistant(p, window, cx)
        };
        div()
            .id(ui::id("message", &self.message.id))
            .w_full()
            .child(content)
    }
}

fn render_text(content: &MessageContent) -> String {
    parts::render_citations(&content.text(), &content.citations, CitationStyle::Pill)
}

pub fn shimmer(text: SharedString) -> AnyElement {
    ShimmerText::new(text)
        .duration(Duration::from_secs(2))
        .into_any_element()
}

pub fn open_link(url: &str, cx: &mut App) {
    if parts::is_web_url(url) {
        cx.open_url(url);
    }
}

fn attachment_preview(file: &api::Attachment, p: Palette, _: &App) -> AnyElement {
    let icon = if file.media_type.starts_with("image/") {
        Lucide::Image
    } else {
        Lucide::FileText
    };
    Icon::new(icon)
        .size_4()
        .text_color(p.muted_foreground)
        .into_any_element()
}

/// A row of the thought process: an icon, its label and what belongs to it.
pub fn step(
    icon: Lucide,
    label: AnyElement,
    active: bool,
    body: Vec<AnyElement>,
    p: Palette,
) -> Div {
    h_flex()
        .items_start()
        .gap_2()
        .text_14()
        .text_color(if active {
            p.foreground
        } else {
            p.muted_foreground
        })
        .child(
            div()
                .pt_0p5()
                .flex_shrink_0()
                .child(Icon::new(icon).size_4()),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .child(div().child(label))
                .children(body),
        )
}

/// A page the model read, as a small badge that opens it.
pub fn page_chip(id: ElementId, label: String, url: String, p: Palette) -> AnyElement {
    ui::secondary_badge("", p)
        .id(id)
        .role(Role::Link)
        .tab_stop(true)
        .h_auto()
        .py_0p5()
        .font_normal()
        .child(Icon::new(Lucide::Globe).size_3())
        .child(div().max_w(px(260.)).truncate().child(label))
        .on_click(move |_, _, cx| open_link(&url, cx))
        .into_any_element()
}

fn thought_row(message: &str, index: usize, thought: &Thought, p: Palette) -> AnyElement {
    match thought {
        Thought::Reasoning { title, body } => {
            let title: SharedString = if title.is_empty() {
                tr("Reasoning")
            } else {
                title.clone().into()
            };
            let body: SharedString = if body.is_empty() {
                tr("No details")
            } else {
                body.clone().into()
            };
            step(
                Lucide::Brain,
                title.into_any_element(),
                false,
                vec![
                    div()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(body)
                        .into_any_element(),
                ],
                p,
            )
            .into_any_element()
        }
        Thought::Tool(call) => tool_row(message, index, call, p),
    }
}

fn tool_row(message: &str, index: usize, call: &ToolCall, p: Palette) -> AnyElement {
    let active = call.state == ToolState::Running;
    let label = match (&call.kind, call.state) {
        (ToolKind::Search, ToolState::Running) => shimmer(tr("Searching...")),
        (ToolKind::Search, ToolState::Failed) => tr("Search failed").into_any_element(),
        (ToolKind::Search, ToolState::Done) => trf(
            "Found {count} results",
            &[("count", &call.results.len().to_string())],
        )
        .into_any_element(),
        (ToolKind::Browse, ToolState::Running) => shimmer(tr("Opening page...")),
        (ToolKind::Browse, ToolState::Failed) => tr("Failed to open page").into_any_element(),
        (ToolKind::Browse, ToolState::Done) => tr("Opened page").into_any_element(),
        (ToolKind::Other(name), _) => SharedString::from(name.clone()).into_any_element(),
    };
    let mut pages: Vec<(String, String)> = call
        .results
        .iter()
        .map(|result| {
            let label = match (&call.kind, &result.title) {
                (ToolKind::Browse, Some(title)) if !title.trim().is_empty() => title.clone(),
                _ => parts::host(&result.url),
            };
            (label, result.url.clone())
        })
        .collect();
    if call.kind == ToolKind::Browse
        && pages.is_empty()
        && let Some(url) = &call.target
    {
        pages.push((parts::host(url), url.clone()));
    }
    let chips = (!pages.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_2()
            .children(pages.into_iter().enumerate().map(|(n, (label, url))| {
                page_chip(ui::id(message, format!("{index}-{n}")), label, url, p)
            }))
            .into_any_element()
    });
    step(Lucide::Globe, label, active, chips.into_iter().collect(), p).into_any_element()
}
