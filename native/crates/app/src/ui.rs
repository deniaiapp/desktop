//! The web app's UI components (`packages/ui`) in GPUI: buttons, cards,
//! fields, menus, selects, dialogs and page layout, with the same sizes, radii
//! and colours. Behaviour (focus, keyboard, screen readers) comes from
//! gpui-kit's components underneath.

use std::rc::Rc;

use deni_api::types::Pool;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::base::{Slider, SliderIndicator, SliderThumb, SliderTrack, slider::SliderState};
use gpui_kit::component::{
    Disableable as _, Icon, Sizable as _, Size, StyledExt as _, WindowExt as _,
    button::{Button, ButtonCustomVariant, ButtonVariants as _},
    dialog::{Dialog, DialogEntrance},
    h_flex,
    input::{Input, InputState, Textarea, TextareaState},
    notification::Notification,
    popover::PopoverState,
    spinner::Spinner,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::tr;
use crate::motion::{Floating, Hint, SwitchFace};
use crate::palette::Palette;

/// Tailwind's text sizes with their line heights; GPUI sets only the size.
pub trait Type: Styled + Sized {
    fn text_12(self) -> Self {
        self.text_size(px(12.)).line_height(px(16.))
    }

    fn text_14(self) -> Self {
        self.text_size(px(14.)).line_height(px(20.))
    }

    fn text_16(self) -> Self {
        self.text_size(px(16.)).line_height(px(24.))
    }

    fn text_20(self) -> Self {
        self.text_size(px(20.)).line_height(px(28.))
    }

    /// `font-medium`. The bundled text face is medium already (`fonts.rs`), and
    /// at 500 the system would draw Japanese visibly bolder than browsers do.
    fn medium(self) -> Self {
        self.font_weight(FontWeight::NORMAL)
    }
}

impl<T: Styled> Type for T {}

/// An element id made from a kind and a key.
pub fn id(kind: &str, key: impl std::fmt::Display) -> ElementId {
    ElementId::Name(format!("{kind}-{key}").into())
}

// ---- Buttons ------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Primary,
    Outline,
    Secondary,
    Ghost,
    Destructive,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scale {
    /// 36px
    Normal,
    /// 32px
    Sm,
    /// 24px
    Xs,
}

impl Scale {
    fn height(self) -> f32 {
        match self {
            Self::Normal => 36.,
            Self::Sm => 32.,
            Self::Xs => 24.,
        }
    }

    fn icon(self) -> f32 {
        match self {
            Self::Normal | Self::Sm => 16.,
            Self::Xs => 12.,
        }
    }
}

fn base(id: impl Into<ElementId>, kind: Kind, scale: Scale, cx: &App) -> Button {
    let p = Palette::current(cx);
    let (color, text, hover) = match kind {
        Kind::Primary => (p.primary, p.primary_foreground, p.primary.opacity(0.88)),
        Kind::Outline if p.is_dark() => {
            (p.background.opacity(0.), p.foreground, p.input.opacity(0.3))
        }
        Kind::Outline => (p.background, p.foreground, p.muted),
        Kind::Secondary => (p.secondary, p.secondary_foreground, p.secondary_hover()),
        Kind::Ghost => (
            p.background.opacity(0.),
            p.foreground,
            if p.is_dark() {
                p.muted.opacity(0.5)
            } else {
                p.muted
            },
        ),
        Kind::Destructive => {
            let strength = if p.is_dark() { 0.2 } else { 0.1 };
            (
                p.destructive.opacity(strength),
                p.destructive,
                p.destructive.opacity(strength + 0.1),
            )
        }
    };
    Button::new(id)
        .fill(color, text, hover, cx)
        .with_size(if scale == Scale::Xs {
            Size::XSmall
        } else {
            Size::Medium
        })
        .rounded(p.r_button())
        .medium()
        .map(|this| {
            if kind == Kind::Outline {
                this.h(px(scale.height())).border_1().border_color(p.border)
            } else {
                // On the web the fill ends inside a clear border.
                this.h(px(scale.height() - 2.)).m(px(1.))
            }
        })
}

/// A button with a label and maybe an icon before it.
pub fn button(
    id: impl Into<ElementId>,
    kind: Kind,
    scale: Scale,
    icon: Option<Lucide>,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    base(id, kind, scale, cx)
        .px(px(if scale == Scale::Xs { 10. } else { 12. }))
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .gap(px(if scale == Scale::Normal { 6. } else { 4. }))
                .children(icon.map(|icon| Icon::new(icon).size(px(scale.icon()))))
                .child(label),
        )
}

/// The small buttons of interactive blocks, with an icon on either side.
pub fn action_button(
    id: impl Into<ElementId>,
    kind: Kind,
    before: Option<Lucide>,
    label: impl Into<SharedString>,
    after: Option<Lucide>,
    cx: &App,
) -> Button {
    let label = label.into();
    let icon = |icon: Lucide| Icon::new(icon).size_3p5();
    base(id, kind, Scale::Sm, cx)
        .px_3()
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .gap_1p5()
                .children(before.map(icon))
                .child(label)
                .children(after.map(icon)),
        )
}

/// A 24px icon in a toolbar.
pub fn tool_button(
    id: impl Into<ElementId>,
    icon: Lucide,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let p = Palette::current(cx);
    let label = label.into();
    let clear = p.background.opacity(0.);
    Button::new(id)
        .fill(clear, p.muted_foreground, p.muted, cx)
        .size_6()
        .px_0()
        .rounded(p.r_sm())
        .accessibility_label(label.clone())
        .tooltip(label)
        .child(Icon::new(icon).size_4())
}

/// The 28px ghost buttons under an interactive block.
pub fn small_button(
    id: impl Into<ElementId>,
    icon: Lucide,
    label: impl Into<SharedString>,
    muted: bool,
    cx: &App,
) -> Button {
    let p = Palette::current(cx);
    let label = label.into();
    base(id, Kind::Ghost, Scale::Sm, cx)
        .h(px(26.))
        .px(px(7.))
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .gap_1p5()
                .text_12()
                .when(muted, |this| this.text_color(p.muted_foreground))
                .child(Icon::new(icon).size_3p5())
                .child(label),
        )
}

/// Whether a copy button copied just now: it shows a check for two seconds.
#[derive(Default)]
pub struct Copied(Option<Task<()>>);

impl Copied {
    /// The state of the button called `id` in the view being drawn.
    pub fn state(id: impl Into<ElementId>, window: &mut Window, cx: &mut App) -> Entity<Self> {
        window.use_keyed_state(id, cx, |_, _| Self::default())
    }

    pub fn is_on(&self) -> bool {
        self.0.is_some()
    }

    pub fn icon(&self) -> Lucide {
        if self.is_on() {
            Lucide::Check
        } else {
            Lucide::Copy
        }
    }

    pub fn copy(this: &Entity<Self>, text: String, cx: &mut App) {
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        this.update(cx, |this, cx| {
            this.0 = Some(cx.spawn(async move |this, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_secs(2))
                    .await;
                _ = this.update(cx, |this, cx| {
                    this.0 = None;
                    cx.notify();
                });
            }));
            cx.notify();
        });
    }
}

/// A button whose work is running: a spinner stands in for the icon.
pub fn busy_button(
    id: impl Into<ElementId>,
    kind: Kind,
    scale: Scale,
    label: impl Into<SharedString>,
    busy: bool,
    cx: &App,
) -> Button {
    let label = label.into();
    base(id, kind, scale, cx)
        .px_3()
        .accessibility_label(label.clone())
        .child(
            h_flex()
                .gap_1p5()
                .when(busy, |this| this.child(spinner(16.)))
                .child(label),
        )
        .off(busy)
}

/// A square button that shows only an icon; the label is its tooltip and the
/// name screen readers use.
pub fn icon_button(
    id: impl Into<ElementId>,
    kind: Kind,
    scale: Scale,
    icon: Lucide,
    label: impl Into<SharedString>,
    cx: &App,
) -> Button {
    let label = label.into();
    let size = if scale == Scale::Sm {
        14.
    } else {
        scale.icon()
    };
    base(id, kind, scale, cx)
        .w(px(if kind == Kind::Outline {
            scale.height()
        } else {
            scale.height() - 2.
        }))
        .px_0()
        .accessibility_label(label.clone())
        .tooltip(label)
        .child(Icon::new(icon).size(px(size)))
}

pub trait ButtonExt: Sized {
    fn fill(self, color: Hsla, text: Hsla, hover: Hsla, cx: &App) -> Self;
    /// Disabled, drawn at half strength.
    fn off(self, off: bool) -> Self;
}

impl ButtonExt for Button {
    fn fill(self, color: Hsla, text: Hsla, hover: Hsla, cx: &App) -> Self {
        self.custom(
            ButtonCustomVariant::new(cx)
                .color(color)
                .foreground(text)
                .hover(hover)
                .active(hover),
        )
        // The custom variant only tints with `color`; this is the whole fill.
        .bg(color)
        .text_color(text)
    }

    fn off(self, off: bool) -> Self {
        self.disabled(off).when(off, |this| this.opacity(0.5))
    }
}

pub fn spinner(size: f32) -> impl IntoElement {
    Spinner::new().with_size(Size::Size(px(size)))
}

/// A centred spinner while a page loads.
pub fn loading(p: Palette) -> Div {
    h_flex()
        .w_full()
        .justify_center()
        .py_8()
        .text_color(p.muted_foreground)
        .child(spinner(20.))
}

/// Text that opens a page in the browser.
pub fn link(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Stateful<Div> {
    div()
        .id(id)
        .cursor_pointer()
        .role(Role::Link)
        .tab_stop(true)
        .hover(|style| style.underline())
        .focus_visible(|style| style.underline())
        .child(label.into())
        .on_click(on_click)
}

pub fn tooltip(
    text: impl Into<SharedString>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    let text = text.into();
    move |window, cx| {
        let tooltip = Tooltip::new(text.clone()).build(window, cx);
        cx.new(|_| Hint(tooltip)).into()
    }
}

// ---- Surfaces --------------------------------------------------------------------------

pub fn badge(label: impl Into<SharedString>, color: Hsla, text: Hsla, p: Palette) -> Div {
    h_flex()
        .h_5()
        .px_2()
        .gap_1()
        .flex_shrink_0()
        .rounded(p.r_badge())
        .bg(color)
        .text_color(text)
        .text_12()
        .medium()
        .child(label.into())
}

pub fn secondary_badge(label: impl Into<SharedString>, p: Palette) -> Div {
    badge(label, p.secondary, p.secondary_foreground, p)
}

pub fn outline_badge(label: impl Into<SharedString>, p: Palette) -> Div {
    badge(label, p.background.opacity(0.), p.foreground, p)
        .border_1()
        .border_color(p.border)
}

/// The small rounded tags of the model picker.
pub fn tag(icon: Option<Lucide>, label: impl Into<SharedString>, color: Hsla) -> Div {
    h_flex()
        .flex_shrink_0()
        .gap_0p5()
        .px_1p5()
        .py_0p5()
        .rounded(px(4.))
        .bg(color.opacity(0.15))
        .text_color(color)
        .text_size(px(10.))
        .line_height(px(12.))
        .medium()
        .children(icon.map(|icon| Icon::new(icon).size_3()))
        .child(label.into())
}

pub fn card(p: Palette) -> Div {
    v_flex()
        .rounded(p.r_card())
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .text_color(p.card_foreground)
        .shadow(p.shadow_md())
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Plain,
    Warning,
    /// Red text on a plain card.
    Failed,
    /// Red text on a red tint.
    Danger,
    Info,
}

/// The web's `Alert`: an icon and a title, with more below.
pub fn alert_with(
    tone: Tone,
    icon: Option<Lucide>,
    title: impl Into<SharedString>,
    body: impl IntoElement,
    p: Palette,
) -> Div {
    alert_box(tone, icon, title.into(), Some(body.into_any_element()), p)
}

fn alert_box(
    tone: Tone,
    icon: Option<Lucide>,
    title: SharedString,
    body: Option<AnyElement>,
    p: Palette,
) -> Div {
    let blue = component::oklch(0.623, 0.214, 259.815);
    let (border, fill, text) = match tone {
        Tone::Plain => (p.border, p.card, p.card_foreground),
        Tone::Warning => (p.amber().opacity(0.5), p.amber().opacity(0.1), p.amber()),
        Tone::Failed => (p.border, p.card, p.destructive),
        Tone::Danger => (
            p.destructive.opacity(0.4),
            p.destructive.opacity(0.1),
            p.destructive,
        ),
        Tone::Info => (
            blue.opacity(0.5),
            blue.opacity(0.1),
            if p.is_dark() {
                component::oklch(0.97, 0.014, 254.604)
            } else {
                component::oklch(0.379, 0.146, 265.522)
            },
        ),
    };
    h_flex()
        .w_full()
        .items_start()
        .gap_2p5()
        .px_4()
        .py_3()
        .rounded(p.r_card())
        .border_1()
        .border_color(border)
        .bg(fill)
        .text_color(text)
        .text_14()
        .children(icon.map(|icon| div().pt_0p5().child(Icon::new(icon).size_4())))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_0p5()
                .child(div().medium().child(title))
                .children(body),
        )
}

/// A dashed box that says a list is empty.
pub fn empty(
    icon: Option<Lucide>,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    p: Palette,
) -> Div {
    v_flex()
        .w_full()
        .items_center()
        .justify_center()
        .gap_4()
        .p_12()
        .rounded(p.r_card())
        .children(icon.map(|icon| {
            h_flex()
                .size_10()
                .justify_center()
                .rounded(p.r_xl())
                .bg(p.muted)
                .child(Icon::new(icon).size_5())
        }))
        .child(
            v_flex()
                .items_center()
                .gap_2()
                .max_w(px(384.))
                .text_center()
                .child(
                    div()
                        .text_size(px(18.))
                        .line_height(px(28.))
                        .medium()
                        .child(title.into()),
                )
                .children(
                    description
                        .map(|text| div().text_14().text_color(p.muted_foreground).child(text)),
                ),
        )
}

/// A round picture with the first letter as its fallback.
pub fn avatar(name: &str, size: f32, p: Palette) -> Div {
    let initial: String = name
        .trim()
        .chars()
        .next()
        .map(|c| c.to_uppercase().collect())
        .unwrap_or_default();
    h_flex()
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .rounded_full()
        .bg(p.primary)
        .text_color(p.primary_foreground)
        .text_size(px(if size < 28. { 12. } else { 16. }))
        .line_height(px(size))
        .child(initial)
}

pub fn progress(percent: f64, height: f32, p: Palette) -> Div {
    div()
        .w_full()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(p.muted)
        .child(
            div()
                .h_full()
                .w(relative((percent / 100.).clamp(0., 1.) as f32))
                .map(|this| {
                    if percent < 100. {
                        this.rounded_l_full()
                    } else {
                        this.rounded_full()
                    }
                })
                .bg(p.primary),
        )
}

/// The month's pool as one bar, coloured by product.
pub fn usage_track(pool: &Pool, height: f32, p: Palette) -> Div {
    let used = pool.used;
    let total = used.total().max(pool.limit);
    let segments = [
        (used.chat, p.usage_chat),
        (used.flixa, p.usage_flixa),
        (used.run, p.usage_run),
        (used.one, p.usage_one),
    ];
    div()
        .flex()
        .w_full()
        .h(px(height))
        .rounded_full()
        .overflow_hidden()
        .bg(p.usage_track)
        .children(
            segments
                .into_iter()
                .filter(|(value, _)| *value > 0. && total > 0.)
                .map(|(value, color)| div().h_full().w(relative((value / total) as f32)).bg(color)),
        )
}

pub fn separator(p: Palette) -> Div {
    div().w_full().h(px(1.)).flex_shrink_0().bg(p.border)
}

/// Black in light themes, the way `<kbd>` hints sit in rows and buttons.
pub fn kbd(text: &'static str) -> Div {
    div().flex_shrink_0().text_12().medium().child(text)
}

// ---- Fields -------------------------------------------------------------------------------

/// The box of a text field: filled, no border until focused.
pub fn field_box(focused: bool, p: Palette) -> Div {
    div()
        .w_full()
        .rounded(p.r_field())
        .border_1()
        .border_color(if focused { p.ring } else { p.ring.opacity(0.) })
        .bg(p.field())
        .when(focused, |this| this.shadow(focus_ring(p)))
}

/// `ring-3 ring-ring/30`.
pub fn focus_ring(p: Palette) -> Vec<BoxShadow> {
    vec![BoxShadow::new(px(0.), px(0.), p.ring.opacity(0.3)).spread_radius(px(3.))]
}

pub fn input(
    state: &Entity<InputState>,
    label: impl Into<SharedString>,
    window: &Window,
    cx: &App,
) -> Div {
    let p = Palette::current(cx);
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    field_box(focused, p).child(
        Input::new(state)
            .appearance(false)
            .h(px(34.))
            .px(px(11.))
            .aria_label(label),
    )
}

/// A field with a magnifying glass.
pub fn search_input(
    state: &Entity<InputState>,
    label: impl Into<SharedString>,
    window: &Window,
    cx: &App,
) -> Div {
    let p = Palette::current(cx);
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    field_box(focused, p).child(
        h_flex()
            .pl_3()
            .gap_2p5()
            .child(
                Icon::new(Lucide::Search)
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(p.muted_foreground),
            )
            .child(
                Input::new(state)
                    .appearance(false)
                    .h(px(34.))
                    .pl_0()
                    .pr(px(11.))
                    .aria_label(label),
            ),
    )
}

pub fn textarea(
    state: &Entity<TextareaState>,
    label: impl Into<SharedString>,
    window: &Window,
    cx: &App,
) -> Div {
    let p = Palette::current(cx);
    let focused = state.read(cx).focus_handle(cx).is_focused(window);
    field_box(focused, p)
        .px(px(2.))
        .py(px(4.))
        .child(Textarea::new(state).appearance(false).aria_label(label))
}

/// A label above a control, with an optional hint below.
pub fn field(
    label: impl Into<SharedString>,
    control: impl IntoElement,
    hint: Option<SharedString>,
    p: Palette,
) -> Div {
    v_flex()
        .w_full()
        .gap_2()
        .child(div().text_14().medium().child(label.into()))
        .child(control)
        .children(hint.map(|hint| div().text_12().text_color(p.muted_foreground).child(hint)))
}

/// A 44 by 20 switch.
pub fn switch(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    checked: bool,
    disabled: bool,
    on_change: impl Fn(bool, &mut Window, &mut App) + 'static,
    p: Palette,
) -> Stateful<Div> {
    div()
        .id(id)
        .role(Role::Switch)
        .aria_label(label.into())
        .aria_toggled(if checked {
            accesskit::Toggled::True
        } else {
            accesskit::Toggled::False
        })
        .w(px(44.))
        .h(px(20.))
        .flex_shrink_0()
        .rounded_full()
        .when(disabled, |this| this.opacity(0.5))
        .when(!disabled, |this| {
            this.tab_stop(true)
                .focus_visible(|style| style.shadow(focus_ring(p)))
                .on_click(move |_, window, cx| on_change(!checked, window, cx))
        })
        .child(SwitchFace {
            checked,
            palette: p,
        })
}

/// An 8px track with a wide white thumb that stays inside it.
pub fn slider(state: &Entity<SliderState>, label: impl Into<SharedString>, cx: &App) -> Slider {
    let p = Palette::current(cx);
    let filled = state.read(cx).percentage().end;
    let thumb = 24.;
    Slider::new(state)
        .accessibility_label(label)
        .w_full()
        .h_4()
        .child(
            SliderTrack::new(state)
                .flex()
                .items_center()
                .w_full()
                .h_4()
                .child(
                    SliderIndicator::new(state)
                        .relative()
                        .w_full()
                        .h_2()
                        .rounded_full()
                        .bg(p.input.opacity(0.9))
                        .child(
                            div()
                                .absolute()
                                .left_0()
                                .h_full()
                                .w(relative(filled))
                                .rounded_full()
                                .bg(p.primary),
                        )
                        .child(
                            SliderThumb::new(state)
                                .absolute()
                                .top(px(-4.))
                                .left(relative(filled))
                                .ml(px(-thumb * filled))
                                .w(px(thumb))
                                .h_4()
                                .rounded_full()
                                .border_1()
                                .border_color(black().opacity(0.1))
                                .bg(white())
                                .shadow(p.shadow_md()),
                        ),
                ),
        )
}

/// The box of a checkbox or radio button; the row around it handles clicks.
pub fn check_mark(checked: bool, round: bool, p: Palette) -> Div {
    h_flex()
        .size_4()
        .flex_shrink_0()
        .justify_center()
        .map(|this| {
            if round {
                this.rounded_full()
            } else {
                this.rounded(px(5.))
            }
        })
        .bg(if checked {
            p.primary
        } else {
            p.input.opacity(0.9)
        })
        .text_color(p.primary_foreground)
        .when(checked, |this| {
            this.child(if round {
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(p.primary_foreground)
                    .into_any_element()
            } else {
                Icon::new(Lucide::Check).size_3p5().into_any_element()
            })
        })
}

/// One option of a group as a bordered card; the picked one has a dark edge.
pub fn choice_card(
    id: impl Into<ElementId>,
    selected: bool,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    p: Palette,
) -> Stateful<Div> {
    let title = title.into();
    v_flex()
        .id(id)
        .role(Role::RadioButton)
        .aria_label(title.clone())
        .aria_selected(selected)
        .tab_stop(true)
        .min_w_0()
        .gap_1()
        .p(px(12.))
        .border_1()
        .border_color(if selected { p.foreground } else { p.border })
        .when(selected, |this| this.bg(p.accent))
        .when(!selected, |this| {
            this.hover(|style| style.bg(p.accent.opacity(0.6)))
        })
        .focus_visible(|style| style.shadow(focus_ring(p)))
        .when(!title.is_empty(), |this| {
            this.child(div().text_14().medium().child(title))
        })
        .children(
            description.map(|text| div().text_12().text_color(p.muted_foreground).child(text)),
        )
}

/// A dashed note where a list would be.
pub fn note(text: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .w_full()
        .p_6()
        .rounded(p.r_xl())
        .border_1()
        .border_dashed()
        .border_color(p.border)
        .text_14()
        .text_color(p.muted_foreground)
        .child(text.into())
}

/// A row of a settings page: a label and hint with a control on the right.
pub fn setting(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    p: Palette,
) -> Div {
    h_flex()
        .w_full()
        .justify_between()
        .gap_4()
        .child(
            v_flex()
                .min_w_0()
                .flex_1()
                .gap_0p5()
                .child(div().text_14().medium().child(label.into()))
                .children(
                    description
                        .map(|text| div().text_12().text_color(p.muted_foreground).child(text)),
                ),
        )
        .child(div().flex_shrink_0().child(control))
}

// ---- Menus and popovers ----------------------------------------------------------------------

/// Closes the popover an element sits in.
#[derive(Clone)]
pub struct Closer(WeakEntity<PopoverState>);

impl Closer {
    pub fn new(state: WeakEntity<PopoverState>) -> Self {
        Self(state)
    }

    pub fn close(&self, window: &mut Window, cx: &mut App) {
        _ = self.0.update(cx, |state, cx| state.dismiss(window, cx));
    }
}

/// The panel of menus and popovers.
pub fn panel(id: impl Into<ElementId>, p: Palette) -> Stateful<Div> {
    v_flex()
        .id(id)
        .occlude()
        .rounded(p.r_menu())
        .border_1()
        .border_color(p.border)
        .bg(p.popover)
        .text_color(p.popover_foreground)
        .shadow(p.shadow_lg())
        // Arrow keys move between rows, like the web's menus.
        .on_key_down(|event, window, cx| match event.keystroke.key.as_str() {
            "down" => {
                window.focus_next(cx);
                cx.stop_propagation();
            }
            "up" => {
                window.focus_prev(cx);
                cx.stop_propagation();
            }
            _ => {}
        })
}

/// A popover without its own chrome: `content` returns a [`panel`].
pub fn popover<E: IntoElement>(
    id: impl Into<ElementId>,
    anchor: Anchor,
    trigger: Button,
    content: impl Fn(Closer, &mut Window, &mut App) -> E + 'static,
) -> Floating {
    Floating::new(id, anchor, trigger, move |closer, window, cx| {
        content(closer, window, cx).into_any_element()
    })
}

/// One row of a menu.
#[derive(IntoElement)]
pub struct MenuItem {
    id: ElementId,
    icon: Option<Icon>,
    dot: Option<Hsla>,
    label: SharedString,
    detail: Option<AnyElement>,
    checked: Option<bool>,
    destructive: bool,
    disabled: bool,
    keep_open: bool,
    closer: Option<Closer>,
    on_click: Option<OnPick>,
}

type OnPick = Rc<dyn Fn(&mut Window, &mut App)>;

impl MenuItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            icon: None,
            dot: None,
            label: label.into(),
            detail: None,
            checked: None,
            destructive: false,
            disabled: false,
            keep_open: false,
            closer: None,
            on_click: None,
        }
    }

    pub fn icon(mut self, icon: impl Into<Icon>) -> Self {
        self.icon = Some(icon.into());
        self
    }

    /// A coloured dot before the label.
    pub fn dot(mut self, color: Hsla) -> Self {
        self.dot = Some(color);
        self
    }

    /// Something at the end of the row.
    pub fn detail(mut self, detail: impl IntoElement) -> Self {
        self.detail = Some(detail.into_any_element());
        self
    }

    /// A row that shows a check when it is on.
    pub fn checked(mut self, checked: bool) -> Self {
        self.checked = Some(checked);
        self
    }

    pub fn destructive(mut self) -> Self {
        self.destructive = true;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    /// Leaves the menu open after a click.
    pub fn keep_open(mut self) -> Self {
        self.keep_open = true;
        self
    }

    pub fn on_click(mut self, handler: impl Fn(&mut Window, &mut App) + 'static) -> Self {
        self.on_click = Some(Rc::new(handler));
        self
    }
}

impl RenderOnce for MenuItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let p = Palette::current(cx);
        let hover = if self.destructive {
            p.destructive.opacity(0.1)
        } else {
            p.accent
        };
        let (closer, on_click, keep_open) = (self.closer, self.on_click, self.keep_open);
        h_flex()
            .id(self.id)
            .role(Role::MenuItem)
            .aria_label(self.label.clone())
            .w_full()
            .px_3()
            .py_2()
            .gap_2p5()
            .rounded(p.r_menu_item())
            .text_14()
            .medium()
            .when(self.destructive, |this| this.text_color(p.destructive))
            .when(self.disabled, |this| this.opacity(0.5))
            .when(!self.disabled, |this| {
                this.tab_stop(true)
                    .hover(move |style| style.bg(hover))
                    .focus(move |style| style.bg(hover))
                    .on_click(move |_, window, cx| {
                        if !keep_open && let Some(closer) = &closer {
                            closer.close(window, cx);
                        }
                        if let Some(handler) = &on_click {
                            handler(window, cx);
                        }
                    })
            })
            .children(self.icon.map(|icon| icon.size_4().flex_shrink_0()))
            .children(
                self.dot
                    .map(|color| div().size_2p5().flex_shrink_0().rounded_full().bg(color)),
            )
            .child(div().flex_1().min_w_0().truncate().child(self.label))
            .children(self.detail)
            .when(self.checked == Some(true), |this| {
                this.child(Icon::new(Lucide::Check).size_4().flex_shrink_0())
            })
    }
}

/// The rows of an open menu.
pub struct Menu {
    pub closer: Closer,
    rows: Vec<AnyElement>,
    p: Palette,
}

impl Menu {
    pub fn item(mut self, mut item: MenuItem) -> Self {
        item.closer = Some(self.closer.clone());
        self.rows.push(item.into_any_element());
        self
    }

    pub fn separator(mut self) -> Self {
        let p = self.p;
        self.rows
            .push(div().py_1().px_1().child(separator(p)).into_any_element());
        self
    }

    pub fn child(mut self, element: impl IntoElement) -> Self {
        self.rows.push(element.into_any_element());
        self
    }
}

impl gpui_kit::prelude::FluentBuilder for Menu {}

/// A dropdown menu at `trigger`. `build` runs on every frame it is open.
pub fn menu(
    id: impl Into<ElementId>,
    anchor: Anchor,
    width: f32,
    trigger: Button,
    build: impl Fn(Menu, &mut Window, &mut App) -> Menu + 'static,
) -> Floating {
    popover(id, anchor, trigger, move |closer, window, cx| {
        let p = Palette::current(cx);
        let menu = build(
            Menu {
                closer,
                rows: Vec::new(),
                p,
            },
            window,
            cx,
        );
        panel("menu", p)
            .role(Role::Menu)
            .min_w(px(width))
            .max_h(window.viewport_size().height * 0.7)
            .overflow_y_scroll()
            .p_1()
            .children(menu.rows)
    })
}

pub struct Choice<T> {
    pub value: T,
    pub label: SharedString,
    pub icon: Option<Lucide>,
}

impl<T> Choice<T> {
    pub fn new(value: T, label: impl Into<SharedString>) -> Self {
        Self {
            value,
            label: label.into(),
            icon: None,
        }
    }
}

/// The width that fits the picked choice (`w-fit`).
pub fn select_width<T: PartialEq>(choices: &[Choice<T>], current: &T, window: &Window) -> f32 {
    let label = choices.iter().find(|choice| choice.value == *current);
    label.map_or(120., |choice| {
        // Padding, the gap and the arrow.
        crate::rich::text_width(&choice.label, 14., window) + 48.
    })
}

/// A select: a filled field that opens the list of `choices`.
pub fn select<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    width: f32,
    choices: Vec<Choice<T>>,
    current: &T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Floating {
    let p = Palette::current(cx);
    select_with(
        id,
        choices,
        current,
        on_select,
        width,
        |id, content| {
            Button::new(id)
                .fill(p.field(), p.foreground, p.field(), cx)
                .accessibility_label(label)
                .rounded(p.r_field())
                .w(px(width))
                .h_9()
                .px_3()
                .child(content)
        },
        p,
    )
}

/// A select as wide as its parent, outlined like the browser's own.
pub fn plain_select<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    choices: Vec<Choice<T>>,
    current: &T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
    cx: &App,
) -> Floating {
    let p = Palette::current(cx);
    // Opaque, or the shadow would show through.
    let fill = if p.is_dark() {
        p.card.blend(p.input.opacity(0.3))
    } else {
        p.card
    };
    select_with(
        id,
        choices,
        current,
        on_select,
        200.,
        |id, content| {
            Button::new(id)
                .fill(fill, p.foreground, fill, cx)
                .accessibility_label(label)
                .rounded(p.r_md())
                .border_1()
                .border_color(p.input)
                .shadow(p.shadow_xs())
                .w_full()
                .h_9()
                .px_2p5()
                .child(content)
        },
        p,
    )
    .w_full()
}

fn select_with<T: Clone + PartialEq + 'static>(
    id: impl Into<ElementId>,
    choices: Vec<Choice<T>>,
    current: &T,
    on_select: impl Fn(T, &mut Window, &mut App) + 'static,
    menu_width: f32,
    trigger: impl FnOnce(ElementId, Div) -> Button,
    p: Palette,
) -> Floating {
    let id = id.into();
    let shown = choices
        .iter()
        .find(|choice| &choice.value == current)
        .map(|choice| choice.label.clone())
        .unwrap_or_default();
    let content = h_flex()
        .w_full()
        .gap_1p5()
        .justify_between()
        .child(div().flex_1().min_w_0().truncate().text_left().child(shown))
        .child(
            Icon::new(Lucide::ChevronDown)
                .size_4()
                .text_color(p.muted_foreground),
        );
    let trigger = trigger(ElementId::Name(format!("{id}-trigger").into()), content);
    let current = current.clone();
    let choices = Rc::new(choices);
    let on_select = Rc::new(on_select);
    menu(
        id,
        Anchor::TopLeft,
        menu_width,
        trigger,
        move |menu, _, _| {
            choices
                .iter()
                .enumerate()
                .fold(menu, |menu, (index, choice)| {
                    let (value, on_select) = (choice.value.clone(), on_select.clone());
                    menu.item(
                        MenuItem::new(("choice", index), choice.label.clone())
                            .checked(choice.value == current)
                            .when_some(choice.icon, |this, icon| this.icon(icon))
                            .on_click(move |window, cx| on_select(value.clone(), window, cx)),
                    )
                })
        },
    )
}

// ---- Dialogs ----------------------------------------------------------------------------------

/// Dresses `dialog` as the web's: a title, `body`, and a footer row.
pub fn dialog(
    dialog: Dialog,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    body: Option<AnyElement>,
    footer: Vec<AnyElement>,
    cx: &App,
) -> Dialog {
    let p = Palette::current(cx);
    let has_footer = !footer.is_empty();
    dialog
        .entrance(DialogEntrance::FadeSlide)
        .w(px(448.))
        .p_6()
        .rounded(px(p.radius * 2.6))
        .bg(p.popover)
        .shadow(p.shadow_xl())
        .close_button(false)
        .child(
            v_flex()
                .w_full()
                .relative()
                .gap_6()
                .text_14()
                .text_color(p.popover_foreground)
                .child(
                    v_flex()
                        .gap_1p5()
                        .pr_8()
                        .child(
                            div()
                                .text_size(px(16.))
                                .line_height(px(20.))
                                .medium()
                                .child(title.into()),
                        )
                        .children(
                            description
                                .map(|text| div().text_color(p.muted_foreground).child(text)),
                        ),
                )
                .children(body)
                .when(has_footer, |this| {
                    this.child(h_flex().gap_2().justify_end().children(footer))
                })
                .child(
                    div().absolute().top(px(-8.)).right(px(-8.)).child(
                        icon_button(
                            "dialog-close",
                            Kind::Secondary,
                            Scale::Sm,
                            Lucide::X,
                            tr("Close"),
                            cx,
                        )
                        .on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                ),
        )
}

pub fn cancel_button(cx: &App) -> AnyElement {
    button(
        "dialog-cancel",
        Kind::Outline,
        Scale::Normal,
        None,
        tr("Cancel"),
        cx,
    )
    .on_click(|_, window, cx| window.close_dialog(cx))
    .into_any_element()
}

/// Asks before something that cannot be undone.
pub fn confirm(
    title: impl Into<SharedString>,
    description: impl Into<SharedString>,
    action: impl Into<SharedString>,
    on_confirm: impl Fn(&mut Window, &mut App) + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let (title, description, action) = (title.into(), description.into(), action.into());
    let on_confirm = Rc::new(on_confirm);
    window.open_dialog(cx, move |host, _, cx| {
        let on_confirm = on_confirm.clone();
        dialog(
            host,
            title.clone(),
            Some(description.clone()),
            None,
            vec![
                cancel_button(cx),
                button(
                    "dialog-confirm",
                    Kind::Destructive,
                    Scale::Normal,
                    None,
                    action.clone(),
                    cx,
                )
                .on_click(move |_, window, cx| {
                    window.close_dialog(cx);
                    on_confirm(window, cx);
                })
                .into_any_element(),
            ],
            cx,
        )
    });
}

// ---- Notices ----------------------------------------------------------------------------------

pub fn success(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::success(text), cx);
}

pub fn info(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::info(text), cx);
}

pub fn error(text: impl Into<SharedString>, window: &mut Window, cx: &mut App) {
    window.push_notification(Notification::error(text), cx);
}

// ---- Pages ------------------------------------------------------------------------------------

pub fn page_header(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
    p: Palette,
) -> Div {
    h_flex()
        .w_full()
        .items_end()
        .justify_between()
        .gap_6()
        .pb_6()
        .child(
            v_flex()
                .min_w_0()
                .gap_1p5()
                .child(div().text_20().font_semibold().child(title.into()))
                .children(
                    description
                        .map(|text| div().text_14().text_color(p.muted_foreground).child(text)),
                ),
        )
        .child(h_flex().flex_shrink_0().gap_2().children(actions))
}

/// A settings row: heading and hint on the left, controls on the right.
pub fn page_section(
    first: bool,
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    body: impl IntoElement,
    p: Palette,
) -> Div {
    h_flex()
        .w_full()
        .items_start()
        .gap_10()
        .py_6()
        .map(|this| {
            if first {
                this.pt_0()
            } else {
                this.border_t_1().border_color(p.border)
            }
        })
        .child(
            v_flex()
                .w(px(240.))
                .flex_shrink_0()
                .gap_1()
                .child(div().text_16().font_semibold().child(title.into()))
                .children(
                    description
                        .map(|text| div().text_14().text_color(p.muted_foreground).child(text)),
                ),
        )
        .child(v_flex().flex_1().min_w_0().gap_4().child(body))
}
