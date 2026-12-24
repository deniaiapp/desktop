//! Calculators (`IntelligentUiCalculator`): inputs on the left, results that
//! follow them on the right.

use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::slider::{SliderEvent, SliderState, SliderValue};
use gpui_kit::component::{
    StyledExt as _, h_flex,
    input::{Input as InputBox, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::expression::Expression;
use super::number;
use super::spec::{Body, Calculator, Control, Input, Spec};
use super::ui_block::is_wide;
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

enum Widget {
    Number(Entity<InputState>),
    Stepper(Entity<InputState>),
    Slider(Entity<SliderState>),
    Select,
}

pub struct CalculatorView {
    spec: Arc<Spec>,
    formulas: Vec<Option<Expression>>,
    values: Vec<f64>,
    widgets: Vec<Widget>,
    _subscriptions: Vec<Subscription>,
}

/// Lets a number field take only what can be part of a number.
pub fn is_numeric(text: &str) -> bool {
    text.chars()
        .all(|c| c.is_ascii_digit() || ".-+eE".contains(c))
}

fn clamp(value: f64, input: &Input) -> f64 {
    let value = input.min.map_or(value, |min| value.max(min));
    input.max.map_or(value, |max| value.min(max))
}

fn calculator(spec: &Spec) -> &Calculator {
    match &spec.body {
        Body::Calculator(calculator) => calculator,
        _ => unreachable!("only calculators open this view"),
    }
}

impl CalculatorView {
    pub fn new(spec: Arc<Spec>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let inputs = &calculator(&spec).inputs;
        let mut subscriptions = Vec::new();
        let widgets = inputs
            .iter()
            .enumerate()
            .map(
                |(index, input)| match (input.control, input.min, input.max) {
                    (Control::Select, ..) => Widget::Select,
                    (Control::Slider, Some(min), Some(max)) if min < max => {
                        let slider = cx.new(|_| {
                            SliderState::new()
                                .min(min as f32)
                                .max(max as f32)
                                .step(input.step.unwrap_or(1.) as f32)
                                .default_value(clamp(input.value, input) as f32)
                        });
                        subscriptions.push(cx.subscribe(&slider, move |this, _, event, cx| {
                            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
                            // The shortest text of an f32 is what the step meant.
                            this.values[index] =
                                value.end().to_string().parse().unwrap_or(f64::NAN);
                            cx.notify();
                        }));
                        Widget::Slider(slider)
                    }
                    (control, ..) => {
                        let stepper = control == Control::Stepper;
                        let state = cx.new(|cx| {
                            InputState::new(window, cx)
                                .validate(|text, _| is_numeric(text))
                                .default_value(number::bare(input.value))
                        });
                        subscriptions.push(cx.subscribe_in(
                            &state,
                            window,
                            move |this, state, event, window, cx| {
                                let text = state.read(cx).value();
                                let value = text.trim().parse::<f64>().ok();
                                match event {
                                    InputEvent::Change if stepper => {
                                        if let Some(value) = value {
                                            this.values[index] = value;
                                        }
                                    }
                                    InputEvent::Change => {
                                        this.values[index] = value.unwrap_or(f64::NAN);
                                    }
                                    InputEvent::Blur if stepper => {
                                        let spec = this.spec.clone();
                                        let input = &calculator(&spec).inputs[index];
                                        let value = clamp(this.values[index], input);
                                        this.set(index, value, window, cx);
                                    }
                                    _ => {}
                                }
                                cx.notify();
                            },
                        ));
                        if stepper {
                            Widget::Stepper(state)
                        } else {
                            Widget::Number(state)
                        }
                    }
                },
            )
            .collect();
        Self {
            formulas: calculator(&spec)
                .outputs
                .iter()
                .map(|output| Expression::parse(&output.formula))
                .collect(),
            values: inputs.iter().map(|input| input.value).collect(),
            widgets,
            _subscriptions: subscriptions,
            spec,
        }
    }

    /// Changes a value and what its control shows.
    fn set(&mut self, index: usize, value: f64, window: &mut Window, cx: &mut Context<Self>) {
        self.values[index] = value;
        match &self.widgets[index] {
            Widget::Number(state) | Widget::Stepper(state) => {
                let text = number::bare(value);
                if state.read(cx).value() != text.as_str() {
                    state.update(cx, |state, cx| state.set_value(text, window, cx));
                }
            }
            Widget::Slider(state) => state.update(cx, |state, cx| {
                state.set_value(SliderValue::Single(value as f32), window, cx)
            }),
            Widget::Select => {}
        }
        cx.notify();
    }

    fn render_input(
        &self,
        index: usize,
        input: &Input,
        window: &Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let value = self.values[index];
        let unit = input
            .unit
            .clone()
            .filter(|unit| !unit.is_empty())
            .map(|unit| {
                div()
                    .flex_shrink_0()
                    .text_12()
                    .text_color(p.muted_foreground)
                    .child(unit)
            });
        let control = match &self.widgets[index] {
            Widget::Select => {
                let choices = input
                    .options
                    .iter()
                    .flatten()
                    .map(|option| ui::Choice::new(option.value, option.label.clone()))
                    .collect();
                let weak = cx.weak_entity();
                ui::plain_select(
                    ("calculator-select", index),
                    input.label.clone(),
                    choices,
                    &value,
                    move |value, window, cx| {
                        _ = weak.update(cx, |this, cx| this.set(index, value, window, cx));
                    },
                    cx,
                )
                .into_any_element()
            }
            Widget::Slider(state) => ui::slider(state, input.label.clone(), cx).into_any_element(),
            Widget::Number(state) => h_flex()
                .gap_2()
                .child(ui::input(state, input.label.clone(), window, cx).flex_1())
                .children(unit)
                .into_any_element(),
            Widget::Stepper(state) => {
                let step = input.step.unwrap_or(1.);
                let button = |id: &'static str, icon: Lucide, label: &str, by: f64, off: bool| {
                    ui::icon_button(
                        (id, index),
                        Kind::Outline,
                        Scale::Sm,
                        icon,
                        trf(label, &[("label", &input.label)]),
                        cx,
                    )
                    .off(off)
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let spec = this.spec.clone();
                        let input = &calculator(&spec).inputs[index];
                        let next = number::bare(this.values[index] + by);
                        let next = clamp(next.parse().unwrap_or(input.value), input);
                        this.set(index, next, window, cx);
                    }))
                };
                let less = button(
                    "less",
                    Lucide::Minus,
                    crate::i18n::msg("Decrease {label}"),
                    -step,
                    input.min.is_some_and(|min| value <= min),
                );
                let more = button(
                    "more",
                    Lucide::Plus,
                    crate::i18n::msg("Increase {label}"),
                    step,
                    input.max.is_some_and(|max| value >= max),
                );
                let focused = state.read(cx).focus_handle(cx).is_focused(window);
                h_flex()
                    .gap_2()
                    .child(less)
                    .child(
                        ui::field_box(focused, p).w(px(80.)).child(
                            InputBox::new(state)
                                .appearance(false)
                                .h(px(30.))
                                .px(px(11.))
                                .text_center()
                                .aria_label(input.label.clone()),
                        ),
                    )
                    .child(more)
                    .children(unit)
                    .into_any_element()
            }
        };
        let is_slider = matches!(self.widgets[index], Widget::Slider(_));
        v_flex()
            .w_full()
            .gap_1p5()
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .text_14()
                    .child(input.label.clone())
                    .when(is_slider, |this| {
                        let unit = input.unit.as_deref().unwrap_or_default();
                        this.child(
                            div().text_color(p.muted_foreground).child(
                                format!("{} {unit}", number::bare(value))
                                    .trim_end()
                                    .to_string(),
                            ),
                        )
                    }),
            )
            .child(control)
    }
}

impl Render for CalculatorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let spec = self.spec.clone();
        let Calculator { inputs, outputs } = calculator(&spec);
        let values: HashMap<&str, f64> = inputs
            .iter()
            .zip(&self.values)
            .map(|(input, value)| (input.id.as_str(), *value))
            .collect();
        let changed = inputs
            .iter()
            .zip(&self.values)
            .any(|(input, value)| input.value != *value);
        let controls: Vec<Div> = inputs
            .iter()
            .enumerate()
            .map(|(index, input)| self.render_input(index, input, window, p, cx))
            .collect();
        let results = v_flex()
            .h_full()
            .gap_1()
            .p_3()
            .rounded(p.r_lg())
            .bg(p.muted.opacity(0.6))
            .children(outputs.iter().enumerate().map(|(index, output)| {
                let result = self.formulas[index]
                    .as_ref()
                    .map_or(f64::NAN, |formula| formula.evaluate(&values));
                h_flex()
                    .items_baseline()
                    .justify_between()
                    .gap_3()
                    .py_1()
                    .when(output.highlight && index > 0, |this| {
                        this.pt_2().border_t_1().border_color(p.border)
                    })
                    .child(
                        div()
                            .min_w_0()
                            .text_14()
                            .text_color(if output.highlight {
                                p.foreground
                            } else {
                                p.muted_foreground
                            })
                            .child(output.label.clone()),
                    )
                    .child(
                        div()
                            .text_right()
                            .map(|this| {
                                if output.highlight {
                                    this.text_20().font_semibold()
                                } else {
                                    this.text_14()
                                }
                            })
                            .child(number::result(result, &output.format)),
                    )
            }));
        div()
            .grid()
            .grid_cols(if is_wide(window) { 2 } else { 1 })
            .gap_4()
            .child(
                v_flex()
                    .min_w_0()
                    .gap_3()
                    .children(controls)
                    .when(changed, |this| {
                        this.child(
                            h_flex().child(
                                ui::small_button(
                                    "calculator-reset",
                                    Lucide::RotateCcw,
                                    tr("Reset"),
                                    true,
                                    cx,
                                )
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        let spec = this.spec.clone();
                                        for (index, input) in
                                            calculator(&spec).inputs.iter().enumerate()
                                        {
                                            this.set(index, input.value, window, cx);
                                        }
                                    },
                                )),
                            ),
                        )
                    }),
            )
            .child(div().min_w_0().child(results))
    }
}

#[cfg(test)]
mod tests {
    use super::is_numeric;

    #[test]
    fn number_fields_take_numbers() {
        assert!(["", "-", "1.5", "1e3", "-.5"].into_iter().all(is_numeric));
        assert!(!is_numeric("1a") && !is_numeric("1,5"));
    }
}
