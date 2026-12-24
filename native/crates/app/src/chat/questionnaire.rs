//! A form the model asks the user to fill in (`questionnaire-tool.tsx`), one
//! question at a time.

use std::collections::{HashMap, HashSet};

use deni_api::tools::{Question, Questionnaire};
use gpui_kit::component::{
    h_flex,
    input::{InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

/// The tool's output: every question answered or skipped.
pub struct Submitted(pub Value);

pub struct QuestionnaireForm {
    form: Questionnaire,
    index: usize,
    /// Picked choices by question name.
    choices: HashMap<String, Vec<String>>,
    inputs: Vec<Entity<InputState>>,
    skipped: HashSet<String>,
    error: bool,
    sent: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<Submitted> for QuestionnaireForm {}

impl QuestionnaireForm {
    pub fn new(form: Questionnaire, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inputs: Vec<_> = form
            .questions
            .iter()
            .map(|question| {
                let placeholder = question
                    .input
                    .as_ref()
                    .and_then(|input| input.placeholder.clone())
                    .unwrap_or_default();
                cx.new(|cx| InputState::new(window, cx).placeholder(placeholder))
            })
            .collect();
        let subscriptions = inputs
            .iter()
            .map(|input| {
                cx.subscribe_in(input, window, |this, _, event, _, cx| match event {
                    InputEvent::Change => this.typed(cx),
                    InputEvent::PressEnter { .. } => this.advance(cx),
                    _ => {}
                })
            })
            .collect();
        Self {
            form,
            index: 0,
            choices: HashMap::new(),
            inputs,
            skipped: HashSet::new(),
            error: false,
            sent: false,
            _subscriptions: subscriptions,
        }
    }

    fn question(&self) -> &Question {
        &self.form.questions[self.index]
    }

    fn typed(&mut self, cx: &mut Context<Self>) {
        let question = self.question();
        let (name, multiple) = (question.name.clone(), question.multiple);
        if self.inputs[self.index].read(cx).value().is_empty() {
            return;
        }
        self.skipped.remove(&name);
        self.error = false;
        if !multiple {
            self.choices.remove(&name);
        }
        cx.notify();
    }

    fn choose(&mut self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let question = self.question();
        let (name, multiple) = (question.name.clone(), question.multiple);
        self.skipped.remove(&name);
        self.error = false;
        let picked = self.choices.entry(name).or_default();
        if multiple {
            match picked.iter().position(|picked| picked == value) {
                Some(index) => _ = picked.remove(index),
                None => picked.push(value.to_string()),
            }
        } else {
            *picked = vec![value.to_string()];
            self.inputs[self.index].update(cx, |input, cx| input.set_value("", window, cx));
        }
        cx.notify();
    }

    fn typed_answer(&self, index: usize, cx: &App) -> String {
        self.inputs[index].read(cx).value().trim().to_string()
    }

    fn answered(&self, cx: &App) -> bool {
        self.choices
            .get(&self.question().name)
            .is_some_and(|picked| !picked.is_empty())
            || !self.typed_answer(self.index, cx).is_empty()
    }

    fn advance(&mut self, cx: &mut Context<Self>) {
        if self.sent {
            return;
        }
        if !self.answered(cx) && !self.skipped.contains(&self.question().name) {
            self.error = true;
        } else {
            self.next(cx);
        }
        cx.notify();
    }

    fn skip(&mut self, cx: &mut Context<Self>) {
        self.skipped.insert(self.question().name.clone());
        self.next(cx);
        cx.notify();
    }

    fn next(&mut self, cx: &mut Context<Self>) {
        self.error = false;
        if self.index + 1 < self.form.questions.len() {
            self.index += 1;
        } else {
            self.sent = true;
            cx.emit(Submitted(self.output(cx)));
        }
    }

    fn output(&self, cx: &App) -> Value {
        let answers: Vec<Value> = self
            .form
            .questions
            .iter()
            .enumerate()
            .map(|(index, question)| {
                if self.skipped.contains(&question.name) {
                    return json!({ "name": question.name, "status": "skipped" });
                }
                let typed = self.typed_answer(index, cx);
                let mut picked = self
                    .choices
                    .get(&question.name)
                    .cloned()
                    .unwrap_or_default();
                let value = if question.multiple {
                    if !typed.is_empty() {
                        picked.push(typed);
                    }
                    json!(picked)
                } else if typed.is_empty() {
                    json!(picked.pop().unwrap_or_default())
                } else {
                    json!(typed)
                };
                json!({ "name": question.name, "status": "answered", "value": value })
            })
            .collect();
        json!({ "status": "submitted", "title": self.form.title, "answers": answers })
    }
}

impl Render for QuestionnaireForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let total = self.form.questions.len();
        let last = self.index + 1 == total;
        let question = self.question().clone();
        let picked = self
            .choices
            .get(&question.name)
            .cloned()
            .unwrap_or_default();

        let progress = h_flex()
            .w_full()
            .gap_3()
            .child(div().flex_1().child(ui::progress(
                (self.index + 1) as f64 / total as f64 * 100.,
                8.,
                p,
            )))
            .child(div().text_12().text_color(p.muted_foreground).child(trf(
                "Question {current} of {total}",
                &[
                    ("current", &(self.index + 1).to_string()),
                    ("total", &total.to_string()),
                ],
            )));
        let prompt =
            h_flex()
                .flex_wrap()
                .items_baseline()
                .gap_2()
                .child(div().text_16().medium().child(question.prompt.clone()))
                .child(div().text_12().text_color(p.muted_foreground).child(
                    if question.required {
                        tr("Required")
                    } else {
                        tr("Optional")
                    },
                ));
        let choices = question
            .choices
            .iter()
            .enumerate()
            .map(|(index, choice)| {
                let checked = picked.contains(&choice.value);
                let value = choice.value.clone();
                h_flex()
                    .id(("choice", index))
                    .role(if question.multiple {
                        Role::CheckBox
                    } else {
                        Role::RadioButton
                    })
                    .aria_label(SharedString::from(choice.label.clone()))
                    .aria_toggled(if checked {
                        accesskit::Toggled::True
                    } else {
                        accesskit::Toggled::False
                    })
                    .w_full()
                    .items_start()
                    .gap_3()
                    .p_3()
                    .rounded(p.r_xl())
                    .border_1()
                    .border_color(p.border)
                    .hover(|style| style.bg(p.muted.opacity(0.5)))
                    .focus_visible(|style| style.border_color(p.ring))
                    .child(div().pt_0p5().child(
                        ui::check_mark(checked, !question.multiple, p).when(
                            // The web shows the browser's own boxes here.
                            !checked,
                            |this| {
                                this.bg(p.background)
                                    .border_1()
                                    .border_color(p.muted_foreground)
                            },
                        ),
                    ))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .gap_0p5()
                            .text_14()
                            .child(div().medium().child(choice.label.clone()))
                            .children(
                                choice
                                    .description
                                    .clone()
                                    .map(|text| div().text_color(p.muted_foreground).child(text)),
                            ),
                    )
                    .when(!self.sent, |this| {
                        this.tab_stop(true).on_click(
                            cx.listener(move |this, _, window, cx| this.choose(&value, window, cx)),
                        )
                    })
            })
            .collect::<Vec<_>>();
        let typed = (question.input.is_some() || question.choices.is_empty()).then(|| {
            let label: SharedString = question
                .input
                .as_ref()
                .map_or_else(|| tr("Your answer"), |input| input.label.clone().into());
            ui::field(
                label.clone(),
                ui::input(&self.inputs[self.index], label, window, cx),
                None,
                p,
            )
        });

        v_flex()
            .w_full()
            .gap_5()
            .child(progress)
            .child(
                v_flex()
                    .gap_3()
                    .child(prompt)
                    .children(
                        question
                            .description
                            .clone()
                            .map(|text| div().text_14().text_color(p.muted_foreground).child(text)),
                    )
                    .when(!choices.is_empty(), |this| {
                        this.child(v_flex().gap_2().children(choices))
                    })
                    .children(typed)
                    .when(self.error, |this| {
                        this.child(
                            div()
                                .text_14()
                                .text_color(p.destructive)
                                .child(tr("Please answer this question or skip it to continue.")),
                        )
                    }),
            )
            .child(
                h_flex()
                    .flex_wrap()
                    .justify_between()
                    .gap_2()
                    .pt_4()
                    .border_t_1()
                    .border_color(p.border)
                    .child(
                        ui::button(
                            "previous",
                            Kind::Outline,
                            Scale::Normal,
                            None,
                            tr("Previous"),
                            cx,
                        )
                        .off(self.index == 0 || self.sent)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.error = false;
                            this.index = this.index.saturating_sub(1);
                            cx.notify();
                        })),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .when(!question.required, |this| {
                                this.child(
                                    ui::button(
                                        "skip",
                                        Kind::Ghost,
                                        Scale::Normal,
                                        None,
                                        tr("Skip this question"),
                                        cx,
                                    )
                                    .off(self.sent)
                                    .on_click(cx.listener(|this, _, _, cx| this.skip(cx))),
                                )
                            })
                            .child(
                                ui::busy_button(
                                    "next",
                                    Kind::Primary,
                                    Scale::Normal,
                                    match (self.sent, last) {
                                        (true, _) => tr("Sending answers..."),
                                        (false, true) => tr("Submit answers"),
                                        (false, false) => tr("Next"),
                                    },
                                    self.sent,
                                    cx,
                                )
                                .on_click(cx.listener(|this, _, _, cx| this.advance(cx))),
                            ),
                    ),
            )
    }
}
