//! The model picker (`chat-composer-model-picker.tsx`): a ghost button that
//! opens a panel with a search field, the makers on the left and their models
//! on the right.

use deni_api::types::Model;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon,
    button::Button,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::{tr, trf};
use crate::motion::Chevron;
use crate::palette::Palette;
use crate::store::{open_web, store};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

pub struct ModelPicked(pub String);

pub struct ModelPicker {
    selected: String,
    /// Shows this instead of the icon alone for screen readers.
    label: Option<SharedString>,
    disabled: bool,
    open: bool,
    query: Entity<InputState>,
    provider: String,
    legacy_open: bool,
    anchor: Anchor,
    _query: Subscription,
}

impl EventEmitter<ModelPicked> for ModelPicker {}

/// The tiers' weights (`USAGE_TIER_MULTIPLIERS` in `@deniai/ai`), Tier 1 first.
const TIER_MULTIPLIERS: [&str; 5] = ["1", "2", "4", "8", "16"];

impl ModelPicker {
    pub fn new(selected: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let query = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search")));
        let subscription = cx.subscribe(&query, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        Self {
            selected,
            label: None,
            disabled: false,
            open: false,
            query,
            provider: "featured".into(),
            legacy_open: false,
            anchor: Anchor::BottomLeft,
            _query: subscription,
        }
    }

    /// Opens below its button instead of above.
    pub fn below(mut self) -> Self {
        self.anchor = Anchor::TopLeft;
        self
    }

    pub fn labelled(mut self, label: impl Into<SharedString>) -> Self {
        self.label = Some(label.into());
        self
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn select(&mut self, model: &str, cx: &mut Context<Self>) {
        self.selected = model.to_string();
        cx.notify();
    }

    pub fn set_disabled(&mut self, disabled: bool, cx: &mut Context<Self>) {
        if self.disabled != disabled {
            self.disabled = disabled;
            cx.notify();
        }
    }

    pub fn set_open(&mut self, open: bool, window: &mut Window, cx: &mut Context<Self>) {
        if open == self.open || (open && self.disabled) {
            return;
        }
        self.open = open;
        if open {
            self.legacy_open = false;
            let models = &store(cx).read(cx).models;
            self.provider = if models.iter().any(|model| model.featured) {
                "featured".into()
            } else {
                models
                    .iter()
                    .find(|model| model.id == self.selected)
                    .map(|model| model.author.clone())
                    .unwrap_or_default()
            };
            self.query.update(cx, |query, cx| {
                query.set_value("", window, cx);
                query.focus(window, cx);
            });
        }
        cx.notify();
    }

    fn pick(&mut self, model: String, window: &mut Window, cx: &mut Context<Self>) {
        self.set_open(false, window, cx);
        if model != self.selected {
            self.selected = model.clone();
            cx.emit(ModelPicked(model));
        }
        cx.notify();
    }

    fn trigger(&self, p: Palette, cx: &App) -> Button {
        let store = store(cx);
        let store = store.read(cx);
        let model = store.model(&self.selected);
        let name: SharedString = model
            .map(|model| model.name.clone().into())
            .unwrap_or_else(|| tr("Select model"));
        let accent = p.accent;
        Button::new("model")
            .fill(
                match (self.open, p.is_dark()) {
                    (true, _) => accent,
                    (false, true) => p.input.opacity(0.3),
                    (false, false) => p.background.opacity(0.),
                },
                if self.open {
                    p.foreground
                } else {
                    p.muted_foreground
                },
                accent,
                cx,
            )
            .rounded(p.r_button())
            .h_8()
            .px_2()
            .accessibility_label(self.label.clone().unwrap_or_else(|| name.clone()))
            .when(self.disabled, |this| this.opacity(0.5))
            .child(
                h_flex()
                    .gap_1p5()
                    .medium()
                    .child(maker_icon(model.map_or("openai", |model| &model.author)).size_3p5())
                    .child(div().max_w(px(120.)).truncate().text_14().child(name))
                    .when(store.is_available(&self.selected) == Some(false), |this| {
                        this.child(warning(p))
                    })
                    .children(
                        model
                            .and_then(|model| model.deprecation.as_ref())
                            .map(|_| ui::tag(Some(Lucide::TriangleAlert), "", p.orange()).px_1()),
                    )
                    .children(model.and_then(|model| tier_badge(model, true, p)))
                    .children(model.and_then(|model| promotion_badge(model, true, p)))
                    .child(Icon::new(Lucide::ChevronDown).size_3().opacity(0.5)),
            )
    }

    fn render_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::current(cx);
        let store = store(cx);
        let store = store.read(cx);
        let query = self.query.read(cx).value().trim().to_lowercase();
        let groups = groups(&store.models, &query);
        if !groups
            .iter()
            .any(|(provider, _)| provider == &self.provider)
            && let Some((first, _)) = groups.first()
        {
            self.provider = first.clone();
        }

        let search = h_flex()
            .flex_shrink_0()
            .h_9()
            .rounded_t(p.r_menu() - px(1.))
            .px_2p5()
            .gap_2()
            .border_b_1()
            .border_color(p.border)
            .bg(p.field())
            .child(
                Icon::new(Lucide::Search)
                    .size_4()
                    .text_color(p.muted_foreground),
            )
            .child(
                div().flex_1().child(
                    Input::new(&self.query)
                        .appearance(false)
                        .aria_label(tr("Search")),
                ),
            );

        let sidebar = v_flex()
            .id("makers")
            .w_40()
            .flex_shrink_0()
            .gap_0p5()
            .p_1p5()
            .bg(p.muted.opacity(0.3))
            .border_r_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .children(groups.iter().map(|(provider, models)| {
                let active = provider == &self.provider;
                let featured = provider == "featured";
                let yellow = if p.is_dark() {
                    component::oklch(0.852, 0.199, 91.936)
                } else {
                    component::oklch(0.681, 0.162, 75.834)
                };
                let icon = if featured {
                    Icon::new(Lucide::Sparkle)
                } else {
                    maker_icon(provider)
                };
                let key = provider.clone();
                h_flex()
                    .id(ui::id("maker", provider))
                    .role(Role::Button)
                    .tab_stop(true)
                    .w_full()
                    .gap_2()
                    .px_2p5()
                    .py_2()
                    .rounded(p.r_md())
                    .text_14()
                    .map(|this| {
                        if active {
                            this.bg(p.background)
                                .shadow(p.shadow_sm())
                                .medium()
                                .text_color(if featured { yellow } else { p.foreground })
                        } else {
                            this.text_color(p.muted_foreground).hover(|style| {
                                style.bg(p.background.opacity(0.6)).text_color(if featured {
                                    yellow
                                } else {
                                    p.foreground
                                })
                            })
                        }
                    })
                    .child(icon.size_3p5())
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(maker_name(provider)),
                    )
                    .child(div().text_12().opacity(0.5).child(models.len().to_string()))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.provider = key.clone();
                        cx.notify();
                    }))
            }));

        let shown: &[&Model] = groups
            .iter()
            .find(|(provider, _)| provider == &self.provider)
            .map_or(&[], |(_, models)| models);
        let (legacy, current): (Vec<&Model>, Vec<&Model>) =
            shown.iter().copied().partition(|model| model.legacy);
        let row = |model: &Model| {
            let id = model.id.clone();
            model_row(
                model,
                model.id == self.selected,
                store.is_available(&model.id),
                p,
            )
            .on_click(cx.listener(move |this, _, window, cx| this.pick(id.clone(), window, cx)))
        };
        let count = legacy.len();
        let legacy_open = self.legacy_open;
        let list = v_flex()
            .id("models")
            .flex_1()
            .min_h_0()
            .gap_0p5()
            .p_1p5()
            .overflow_y_scroll()
            .when(shown.is_empty(), |this| {
                this.child(
                    div()
                        .py_8()
                        .text_center()
                        .text_14()
                        .text_color(p.muted_foreground)
                        .child(tr("No models available")),
                )
            })
            .children(current.into_iter().map(row).collect::<Vec<_>>())
            .when(count > 0, |this| {
                this.child(
                    h_flex()
                        .id("legacy")
                        .role(Role::Button)
                        .tab_stop(true)
                        .w_full()
                        .gap_2()
                        .px_2p5()
                        .py_2()
                        .rounded(p.r_md())
                        .text_14()
                        .text_color(p.muted_foreground)
                        .hover(|style| style.bg(p.accent.opacity(0.4)).text_color(p.foreground))
                        .child(Icon::new(Lucide::Archive).size_4())
                        .child(div().flex_1().child(legacy_label(count)))
                        .child(Chevron::down("legacy-chevron", legacy_open))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.legacy_open = !this.legacy_open;
                            cx.notify();
                        })),
                )
            })
            .when(legacy_open, |this| {
                this.children(legacy.into_iter().map(row).collect::<Vec<_>>())
            });

        let verify = store.features.billing
            && store.plan.tier == "free"
            && !store.plan.has_verified_payment_method;
        let notice = verify.then(|| {
            v_flex()
                .flex_shrink_0()
                .items_start()
                .gap_2()
                .p_3()
                .border_t_1()
                .border_color(p.border)
                .bg(p.muted.opacity(0.3))
                .text_color(p.muted_foreground)
                .text_14()
                .child(
                    h_flex()
                        .items_start()
                        .gap_2()
                        .child(Icon::new(Lucide::CreditCard).size_5().flex_shrink_0())
                        .child(tr("Verify your card to unlock more models")),
                )
                .child(
                    ui::button(
                        "verify-card",
                        Kind::Outline,
                        Scale::Sm,
                        None,
                        tr("Verify card"),
                        cx,
                    )
                    .on_click(|_, _, cx| open_web("/settings/billing", cx)),
                )
        });

        let viewport = window.viewport_size();
        ui::panel("model-picker", p)
            .w(px(500.).min(viewport.width - px(16.)))
            .h(px(496.).min(viewport.height - px(80.)))
            .rounded(p.r_menu())
            .overflow_hidden()
            .child(search)
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .items_stretch()
                    .child(sidebar)
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .min_h_0()
                            .child(list)
                            .children(notice),
                    ),
            )
            .into_any_element()
    }
}

impl Render for ModelPicker {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let (weak, toggled) = (cx.weak_entity(), cx.weak_entity());
        let trigger = self.trigger(p, cx);
        ui::popover(
            "model-popover",
            self.anchor,
            trigger,
            move |_, window, cx| {
                weak.update(cx, |this, cx| this.render_panel(window, cx))
                    .unwrap_or_else(|_| div().into_any_element())
            },
        )
        .open(self.open)
        .on_open_change(move |open, window, cx| {
            _ = toggled.update(cx, |this, cx| this.set_open(*open, window, cx));
        })
    }
}

fn legacy_label(count: usize) -> SharedString {
    let count = count.to_string();
    if count == "1" {
        trf("{count} legacy model", &[("count", &count)])
    } else {
        trf("{count} legacy models", &[("count", &count)])
    }
}

/// The makers with their models in catalog order, the featured ones first,
/// narrowed to `query`.
fn groups<'a>(models: &'a [Model], query: &str) -> Vec<(String, Vec<&'a Model>)> {
    let mut groups: Vec<(String, Vec<&Model>)> = Vec::new();
    let featured: Vec<&Model> = models.iter().filter(|model| model.featured).collect();
    if !featured.is_empty() {
        groups.push(("featured".into(), featured));
    }
    for model in models {
        match groups
            .iter_mut()
            .find(|(author, _)| author == &model.author)
        {
            Some((_, list)) => list.push(model),
            None => groups.push((model.author.clone(), vec![model])),
        }
    }
    if !query.is_empty() {
        for (provider, list) in &mut groups {
            list.retain(|model| {
                [
                    model.name.as_str(),
                    &model.id,
                    &model.author,
                    provider,
                    &description(model).unwrap_or_default(),
                ]
                .join(" ")
                .to_lowercase()
                .contains(query)
            });
        }
        groups.retain(|(_, list)| !list.is_empty());
    }
    groups
}

fn description(model: &Model) -> Option<SharedString> {
    model.description.as_deref().map(tr)
}

pub fn maker_name(author: &str) -> SharedString {
    match author {
        "featured" => tr("Featured"),
        "openai" => "OpenAI".into(),
        "anthropic" => "Anthropic".into(),
        "google" => "Google".into(),
        "xai" => "xAI".into(),
        "deepseek" => "DeepSeek".into(),
        other => other.to_string().into(),
    }
}

pub fn maker_icon(author: &str) -> Icon {
    match author {
        "openai" | "anthropic" | "google" | "xai" | "deepseek" => {
            Icon::default().path(SharedString::from(format!("brands/{author}.svg")))
        }
        _ => Icon::new(Lucide::Bot),
    }
}

fn warning(p: Palette) -> Icon {
    let yellow = if p.is_dark() {
        component::oklch(0.852, 0.199, 91.936)
    } else {
        component::oklch(0.795, 0.184, 86.047)
    };
    Icon::new(Lucide::TriangleAlert)
        .size_3p5()
        .text_color(yellow)
}

/// `2026-10-23` as the web writes it: `Oct 23, 2026`, or `2026年10月23日`.
fn tier_badge(model: &Model, compact: bool, p: Palette) -> Option<AnyElement> {
    let tier = model.usage_tier;
    if tier <= 1 {
        return None;
    }
    let number = tier.to_string();
    let multiplier = TIER_MULTIPLIERS
        .get(tier as usize - 1)
        .copied()
        .unwrap_or("1");
    let hint = trf(
        "Tier {tier}: each token counts {multiplier}× toward your usage",
        &[("tier", &number), ("multiplier", multiplier)],
    );
    let label = if compact {
        number.into()
    } else {
        trf("Tier {tier}", &[("tier", &number)])
    };
    Some(
        ui::tag(Some(Lucide::Coins), label, p.amber())
            .when(compact, |this| this.px_1())
            .id(ui::id("tier", &model.id))
            .tooltip(ui::tooltip(hint))
            .into_any_element(),
    )
}

fn promotion_badge(model: &Model, compact: bool, p: Palette) -> Option<AnyElement> {
    let promotion = model.promotion.as_ref()?;
    let ends = chrono::DateTime::parse_from_rfc3339(&promotion.ends_at).ok()?;
    if ends <= chrono::Utc::now() {
        return None;
    }
    // The last day it applies: `ends_at` is the first moment it no longer does.
    let last = (ends - chrono::Duration::milliseconds(1)).with_timezone(&chrono::Local);
    let percent = promotion.percent_off.to_string();
    let hint = trf(
        "v8 launch: {percent}% off usage until {date}",
        &[
            ("percent", &percent),
            ("date", &crate::dates::day(last.date_naive(), false)),
        ],
    );
    let label = if compact {
        format!("-{percent}%").into()
    } else {
        trf("{percent}% off", &[("percent", &percent)])
    };
    Some(
        ui::tag(Some(Lucide::Sparkles), label, p.emerald())
            .when(compact, |this| this.px_1())
            .id(ui::id("promotion", &model.id))
            .tooltip(ui::tooltip(hint))
            .into_any_element(),
    )
}

fn deprecation_badge(model: &Model, p: Palette) -> Option<AnyElement> {
    let deprecation = model.deprecation.as_ref()?;
    let date = deprecation.date.parse().map_or_else(
        |_| deprecation.date.clone(),
        |date| crate::dates::day(date, true),
    );
    let with_date = |text: &str| trf(text, &[("date", &date)]);
    use crate::i18n::msg;
    let (label, hint) = if deprecation.tentative {
        (
            with_date(msg("Earliest retirement {date}")),
            with_date(msg("This model is not expected to retire before {date}.")),
        )
    } else if deprecation.kind == "retirement" {
        (
            with_date(msg("Retires {date}")),
            with_date(msg("This model is scheduled to retire on {date}.")),
        )
    } else {
        (
            with_date(msg("Shutdown {date}")),
            with_date(msg("This model is scheduled to be shut down on {date}.")),
        )
    };
    Some(
        ui::tag(Some(Lucide::TriangleAlert), label, p.orange())
            .id(ui::id("deprecation", &model.id))
            .tooltip(ui::tooltip(hint))
            .into_any_element(),
    )
}

fn model_row(model: &Model, selected: bool, available: Option<bool>, p: Palette) -> Stateful<Div> {
    let status = available.map(|available| {
        if available {
            div()
                .id(ui::id("health", &model.id))
                .size_1p5()
                .flex_shrink_0()
                .rounded_full()
                .bg(component::oklch(0.696, 0.17, 162.48))
                .tooltip(ui::tooltip(tr("Operational")))
        } else {
            div()
                .id(ui::id("health", &model.id))
                .flex_shrink_0()
                .child(warning(p))
                .tooltip(ui::tooltip(tr("This model is currently unavailable.")))
        }
    });
    v_flex()
        .id(ui::id("model", &model.id))
        .role(Role::Button)
        .aria_label(SharedString::from(model.name.clone()))
        .tab_stop(true)
        .w_full()
        .flex_shrink_0()
        .gap_1()
        .p_2()
        .rounded(p.r_md())
        .map(|this| {
            if selected {
                this.bg(p.accent.opacity(0.7))
                    .text_color(p.accent_foreground)
            } else {
                this.hover(|style| style.bg(p.accent.opacity(0.4)))
            }
        })
        .focus_visible(|style| style.bg(p.accent.opacity(0.4)))
        .child(
            h_flex()
                .flex_wrap()
                .gap_1p5()
                .text_size(px(14.))
                .line_height(px(16.))
                .medium()
                .child(maker_icon(&model.author).size_3p5())
                .child(model.name.clone())
                .children(status)
                .children(deprecation_badge(model, p))
                .children(tier_badge(model, false, p))
                .children(promotion_badge(model, false, p)),
        )
        .children(description(model).map(|text| {
            div()
                .pl_5()
                .text_12()
                .text_color(p.muted_foreground)
                .child(text)
        }))
}
