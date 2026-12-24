//! Forms (`IntelligentUiForm`): fields that fill in the next message.

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, h_flex,
    input::{InputEvent, InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::calculator::is_numeric;
use super::spec::{Body, FieldKind, Form, Piece, Spec, pieces};
use super::ui_block::{can_send, send};
use crate::i18n::tr;
use crate::palette::Palette;
use crate::ui::{self, ButtonExt as _, Kind, Type as _};

enum Widget {
    Line(Entity<InputState>),
    Text(Entity<TextareaState>),
    Select(String),
}

pub struct FormView {
    spec: Arc<Spec>,
    widgets: Vec<Widget>,
    sent: bool,
    _subscriptions: Vec<Subscription>,
}

fn form(spec: &Spec) -> &Form {
    match &spec.body {
        Body::Form(form) => form,
        _ => unreachable!("only forms open this view"),
    }
}

/// The message a form sends; an empty field reads as a dash.
fn message(form: &Form, values: &[String]) -> String {
    pieces(&form.prompt)
        .into_iter()
        .map(|piece| match piece {
            Piece::Text(text) => text,
            Piece::Field(name) => form
                .fields
                .iter()
                .position(|field| field.id == name)
                .map(|index| values[index].trim())
                .filter(|value| !value.is_empty())
                .unwrap_or("—"),
        })
        .collect()
}

impl FormView {
    pub fn new(spec: Arc<Spec>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = Vec::new();
        let widgets = form(&spec)
            .fields
            .iter()
            .map(|field| {
                let placeholder = field.placeholder.clone().unwrap_or_default();
                match (field.input, &field.options) {
                    (FieldKind::Select, Some(options)) => Widget::Select(options[0].clone()),
                    (FieldKind::Textarea, _) => Widget::Text(cx.new(|cx| {
                        TextareaState::new(window, cx)
                            .auto_grow(2, 12)
                            .placeholder(placeholder)
                    })),
                    (kind, _) => {
                        let state = cx.new(|cx| {
                            InputState::new(window, cx)
                                .placeholder(placeholder)
                                .validate(move |text, _| {
                                    text.len() <= 1500
                                        && (kind != FieldKind::Number || is_numeric(text))
                                })
                        });
                        subscriptions.push(cx.subscribe_in(
                            &state,
                            window,
                            |this, _, event, window, cx| {
                                if matches!(event, InputEvent::PressEnter { .. }) {
                                    this.submit(window, cx);
                                }
                            },
                        ));
                        Widget::Line(state)
                    }
                }
            })
            .collect();
        Self {
            spec,
            widgets,
            sent: false,
            _subscriptions: subscriptions,
        }
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.sent || !can_send() {
            return;
        }
        let values: Vec<String> = self
            .widgets
            .iter()
            .map(|widget| match widget {
                Widget::Line(state) => state.read(cx).value().to_string(),
                Widget::Text(state) => state.read(cx).value().to_string(),
                Widget::Select(value) => value.clone(),
            })
            .collect();
        let spec = self.spec.clone();
        let form = form(&spec);
        // The first empty field that has to be filled in gets the focus.
        let missing = (0..values.len())
            .find(|index| form.fields[*index].required && values[*index].trim().is_empty());
        if let Some(index) = missing {
            match &self.widgets[index] {
                Widget::Line(state) => state.update(cx, |state, cx| state.focus(window, cx)),
                Widget::Text(state) => state.update(cx, |state, cx| state.focus(window, cx)),
                Widget::Select(_) => {}
            }
            return;
        }
        self.sent = true;
        cx.notify();
        let text = message(form, &values);
        cx.defer(move |cx| send(&text, cx));
    }
}

impl Render for FormView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let spec = self.spec.clone();
        let form = form(&spec);
        let fields: Vec<Div> = form
            .fields
            .iter()
            .enumerate()
            .map(|(index, field)| {
                let label = field.label.clone();
                let control = match &self.widgets[index] {
                    Widget::Line(state) => ui::input(state, label, window, cx).into_any_element(),
                    Widget::Text(state) => {
                        ui::textarea(state, label, window, cx).into_any_element()
                    }
                    Widget::Select(value) => {
                        let choices = field
                            .options
                            .iter()
                            .flatten()
                            .map(|option| ui::Choice::new(option.clone(), option.clone()))
                            .collect();
                        let weak = cx.weak_entity();
                        ui::plain_select(
                            ("form-select", index),
                            label,
                            choices,
                            value,
                            move |value, _, cx| {
                                _ = weak.update(cx, |this, cx| {
                                    this.widgets[index] = Widget::Select(value);
                                    cx.notify();
                                });
                            },
                            cx,
                        )
                        .into_any_element()
                    }
                };
                v_flex()
                    .w_full()
                    .child(
                        h_flex()
                            .gap_1()
                            .text_14()
                            .child(field.label.clone())
                            .when(field.required, |this| {
                                this.child(div().text_color(p.muted_foreground).child("*"))
                            }),
                    )
                    .child(control)
            })
            .collect();
        v_flex()
            .w_full()
            .gap_3()
            .child(
                v_flex()
                    .relative()
                    .gap_3()
                    .children(fields)
                    // A sent form keeps its answers but takes no more.
                    .when(self.sent, |this| {
                        this.opacity(0.5)
                            .child(div().absolute().inset_0().occlude())
                    }),
            )
            .child(
                h_flex()
                    .justify_end()
                    .gap_2()
                    .when(self.sent, |this| {
                        this.child(
                            h_flex()
                                .gap_1p5()
                                .text_12()
                                .text_color(p.muted_foreground)
                                .child(Icon::new(Lucide::Check).size_3p5())
                                .child(tr("Sent")),
                        )
                    })
                    .child(
                        ui::action_button(
                            "form-send",
                            Kind::Primary,
                            Some(Lucide::Send),
                            form.submit_label
                                .clone()
                                .map_or_else(|| tr("Send"), SharedString::from),
                            None,
                            cx,
                        )
                        .off(self.sent || !can_send())
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::super::spec::{Body, Spec};
    use super::message;

    #[test]
    fn answers_fill_the_message() {
        let spec = Spec::parse(
            r#"{"type":"form","fields":[{"id":"city","label":"City"},{"id":"days","label":"Days"}],
                "prompt":"Plan {days} days in {city}. {"}"#,
        )
        .expect("a form");
        let Body::Form(form) = &spec.body else {
            panic!("a form");
        };
        assert_eq!(
            message(form, &[" Kyoto ".into(), String::new()]),
            "Plan — days in Kyoto. {"
        );
    }
}
