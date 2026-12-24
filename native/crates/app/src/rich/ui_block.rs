//! Interactive blocks (`components/chat/intelligent-ui/`): an answer's ```ui
//! fences drawn as charts, calculators, checklists, quizzes and more.

use std::cell::{Cell as StdCell, RefCell};
use std::collections::VecDeque;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, skeleton::Skeleton, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::code::{self, Code};
use super::spec::{Action, Body, Card, Cell, Event, Progress, Sentiment, Spec, Stat};
use super::{calculator, chart, form, number, widgets};
use crate::i18n::tr;
use crate::palette::Palette;
use crate::store::{StoreEvent, store};
use crate::ui::{self, ButtonExt as _, Copied, Kind, Type as _};

/// Blocks with state (ticks, answers, inputs) kept at a time.
const MAX_VIEWS: usize = 100;

#[derive(Clone, Debug)]
pub struct Parsed {
    pub spec: Option<Arc<Spec>>,
    pub code: Code,
    pub closed: bool,
}

thread_local! {
    /// The state of the blocks shown lately. Rows of a chat leave the tree when
    /// they scroll out of sight; their blocks must not start over.
    static VIEWS: RefCell<VecDeque<(String, AnyView)>> = const { RefCell::new(VecDeque::new()) };
    static CAN_SEND: StdCell<bool> = const { StdCell::new(false) };
}

/// Whether blocks may send a message now: only in a chat that is not busy. The
/// page on screen says so each time it draws.
pub fn set_can_send(can_send: bool) {
    CAN_SEND.set(can_send);
}

pub fn can_send() -> bool {
    CAN_SEND.get()
}

/// Sends `text` as the user's next message.
pub fn send(text: &str, cx: &mut App) {
    if can_send() {
        store(cx).update(cx, |_, cx| cx.emit(StoreEvent::Prompt(text.into())));
    }
}

/// A short, stable name for `text` (djb2, like the web's `hashString`).
pub fn hash(text: &str) -> String {
    let hash = text.encode_utf16().fold(5381u32, |hash, unit| {
        hash.wrapping_mul(33) ^ u32::from(unit)
    });
    format!("{hash:x}")
}

/// Colours only these blocks use (`--iui-*`).
#[derive(Clone, Copy)]
pub struct Colors {
    series: [u32; 8],
    pub good: Hsla,
    pub critical: Hsla,
    pub grid: Hsla,
    pub axis: Hsla,
}

impl Colors {
    pub fn of(p: Palette) -> Self {
        let (series, good, critical) = if p.is_dark() {
            (
                [
                    0x3987e5, 0xd95926, 0x199e70, 0xc98500, 0xd55181, 0x008300, 0x9085e9, 0xe66767,
                ],
                0x0ca30c,
                0xe66767,
            )
        } else {
            (
                [
                    0x2a78d6, 0xeb6834, 0x1baf7a, 0xeda100, 0xe87ba4, 0x008300, 0x6250d6, 0xe34948,
                ],
                0x006300,
                0xd03b3b,
            )
        };
        Self {
            series,
            good: rgb(good).into(),
            critical: rgb(critical).into(),
            grid: p.foreground.opacity(0.09),
            axis: p.foreground.opacity(0.22),
        }
    }

    pub fn series(&self, index: usize) -> Hsla {
        rgb(self.series[index % self.series.len()]).into()
    }
}

/// Tailwind's `sm:`.
pub fn is_wide(window: &Window) -> bool {
    window.viewport_size().width >= px(640.)
}

pub fn render(key: usize, parsed: &Parsed, window: &mut Window, cx: &mut App) -> AnyElement {
    let Some(spec) = &parsed.spec else {
        return if parsed.closed {
            code::render(key, &parsed.code, window, cx)
        } else {
            placeholder(Palette::current(cx))
        };
    };
    let p = Palette::current(cx);
    let bare = matches!(
        spec.body,
        Body::Actions { .. } | Body::Stats { .. } | Body::Cards { .. }
    ) && spec.title.is_none()
        && spec.description.is_none();
    let has_header = spec.title.is_some() || spec.description.is_some();
    let body = match &spec.body {
        Body::Stats { items } => stats(items, window, p),
        Body::Actions { items } => actions(key, items, window, cx),
        Body::Cards { items } => cards(key, items, window, p),
        Body::Timeline { items } => timeline(items, p),
        _ => view(key, spec, &parsed.code.text, window, cx).into_any_element(),
    };
    v_flex()
        .id(("ui-block", key))
        .w_full()
        .text_14()
        .text_color(p.card_foreground)
        .when(!bare, |this| {
            this.rounded(p.r_xl())
                .border_1()
                .border_color(p.border)
                .bg(p.card)
                .p_4()
                .shadow(p.shadow_xs())
        })
        .when(has_header, |this| {
            this.child(
                v_flex()
                    .mb_3()
                    .gap_0p5()
                    .children(spec.title.clone().map(|title| {
                        div()
                            .text_size(px(16.))
                            .line_height(px(22.))
                            .font_semibold()
                            .child(title)
                    }))
                    .children(
                        spec.description
                            .clone()
                            .map(|text| div().text_14().text_color(p.muted_foreground).child(text)),
                    ),
            )
        })
        .child(body)
        .into_any_element()
}

/// The view that keeps a block's state, made the first time it is shown.
fn view(key: usize, spec: &Arc<Spec>, source: &str, window: &mut Window, cx: &mut App) -> AnyView {
    let name = format!("{}-{key}", hash(source.trim()));
    let known = VIEWS.with_borrow_mut(|views| {
        let at = views.iter().position(|(known, _)| *known == name)?;
        let entry = views.remove(at)?;
        let view = entry.1.clone();
        views.push_back(entry);
        Some(view)
    });
    if let Some(view) = known {
        return view;
    }
    let spec = spec.clone();
    let view: AnyView = match &spec.body {
        Body::Chart(_) => cx.new(|_| chart::ChartView::new(spec)).into(),
        Body::Calculator(_) => cx
            .new(|cx| calculator::CalculatorView::new(spec, window, cx))
            .into(),
        Body::Form(_) => cx.new(|cx| form::FormView::new(spec, window, cx)).into(),
        Body::Checklist { .. } => cx
            .new(|cx| widgets::ChecklistView::new(spec, key, cx))
            .into(),
        Body::Quiz { .. } => cx.new(|_| widgets::QuizView::new(spec)).into(),
        Body::Tabs { .. } => cx.new(|_| widgets::TabsView::new(spec)).into(),
        _ => cx.new(|_| widgets::TableView::new(spec)).into(),
    };
    VIEWS.with_borrow_mut(|views| {
        views.push_back((name, view.clone()));
        if views.len() > MAX_VIEWS {
            views.pop_front();
        }
    });
    view
}

/// What stands in while the answer is still writing the block.
fn placeholder(p: Palette) -> AnyElement {
    v_flex()
        .w_full()
        .gap_3()
        .p_4()
        .rounded(p.r_xl())
        .border_1()
        .border_color(p.border)
        .bg(p.card)
        .child(
            h_flex()
                .gap_2()
                .text_12()
                .text_color(p.muted_foreground)
                .child(Icon::new(Lucide::Sparkles).size_3p5())
                .child(tr("Building interactive view…")),
        )
        .child(Skeleton::new().h_4().w(relative(1. / 3.)).rounded(p.r_md()))
        .child(Skeleton::new().h(px(112.)).w_full().rounded(p.r_md()))
        .into_any_element()
}

/// A value of a table or comparison.
pub fn cell(value: &Cell, p: Palette) -> AnyElement {
    let mark = |icon: Lucide, color: Hsla| {
        h_flex()
            .h_5()
            .text_color(color)
            .child(Icon::new(icon).size_4())
            .into_any_element()
    };
    match value {
        Cell::Flag(true) => mark(Lucide::Check, Colors::of(p).good),
        Cell::Flag(false) => mark(Lucide::X, p.muted_foreground),
        _ => match cell_text(value) {
            Some(text) => div().child(text).into_any_element(),
            None => div()
                .text_color(p.muted_foreground)
                .child("—")
                .into_any_element(),
        },
    }
}

/// The words of a value, if it has any.
pub fn cell_text(value: &Cell) -> Option<String> {
    match value {
        Cell::Number(value) => Some(number::plain(*value, 2)),
        Cell::Text(text) if !text.is_empty() => Some(text.clone()),
        _ => None,
    }
}

// ---- Blocks without state -----------------------------------------------------------------------

fn stats(items: &[Stat], window: &Window, p: Palette) -> AnyElement {
    let colors = Colors::of(p);
    let columns = match items.len() {
        1 => 1,
        2 => 2,
        _ if is_wide(window) => 3,
        _ => 2,
    };
    div()
        .grid()
        .grid_cols(columns)
        .gap_2()
        .children(items.iter().map(|item| {
            let (icon, color) = match item.sentiment {
                Some(Sentiment::Positive) => (Some(Lucide::TrendingUp), colors.good),
                Some(Sentiment::Negative) => (Some(Lucide::TrendingDown), colors.critical),
                Some(Sentiment::Neutral) => (Some(Lucide::Minus), p.muted_foreground),
                None => (None, p.muted_foreground),
            };
            v_flex()
                .min_w_0()
                .gap_1()
                .p_3()
                .rounded(p.r_lg())
                .border_1()
                .border_color(p.border)
                .bg(p.background.opacity(0.6))
                .child(
                    div()
                        .text_12()
                        .truncate()
                        .text_color(p.muted_foreground)
                        .child(item.label.clone()),
                )
                .child(
                    div()
                        .text_size(px(24.))
                        .line_height(px(30.))
                        .font_semibold()
                        .child(cell_text(&item.value).unwrap_or_default()),
                )
                .children(item.change.clone().map(|change| {
                    h_flex()
                        .gap_1()
                        .text_12()
                        .text_color(color)
                        .children(icon.map(|icon| Icon::new(icon).size_3p5().flex_shrink_0()))
                        .child(change)
                }))
                .children(
                    item.detail
                        .clone()
                        .map(|detail| div().text_12().text_color(p.muted_foreground).child(detail)),
                )
        }))
        .into_any_element()
}

fn timeline(items: &[Event], p: Palette) -> AnyElement {
    let colors = Colors::of(p);
    let last = items.len() - 1;
    v_flex()
        .gap_4()
        .children(items.iter().enumerate().map(|(index, item)| {
            let (icon, color) = match item.status {
                Progress::Done => (Lucide::CircleCheck, colors.good),
                Progress::Current => (Lucide::CircleDot, p.foreground),
                Progress::Upcoming => (Lucide::Circle, p.muted_foreground),
            };
            h_flex()
                .relative()
                .items_start()
                .gap_3()
                .when(index < last, |this| {
                    this.child(
                        div()
                            .absolute()
                            .top(px(24.))
                            .bottom(px(-16.))
                            .left(px(9.))
                            .w(px(1.))
                            .bg(p.foreground.opacity(0.2)),
                    )
                })
                .child(
                    div()
                        .mt_0p5()
                        .flex_shrink_0()
                        .bg(p.card)
                        .text_color(color)
                        .child(Icon::new(icon).size(px(19.))),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .gap_0p5()
                        .child(
                            h_flex()
                                .flex_wrap()
                                .items_center()
                                .gap_x_2()
                                .child(
                                    div()
                                        .text_14()
                                        .when(item.status == Progress::Upcoming, |this| {
                                            this.text_color(p.foreground.opacity(0.8))
                                        })
                                        .child(item.title.clone()),
                                )
                                .children(item.time.clone().map(|time| {
                                    div()
                                        .text_12()
                                        .pt_0p5()
                                        .text_color(p.muted_foreground)
                                        .child(time)
                                }))
                                .when(item.status == Progress::Current, |this| {
                                    this.child(
                                        ui::secondary_badge(tr("Now"), p)
                                            .px_1p5()
                                            .text_size(px(10.)),
                                    )
                                }),
                        )
                        .children(item.detail.clone().map(|detail| {
                            div().text_14().text_color(p.muted_foreground).child(detail)
                        })),
                )
        }))
        .into_any_element()
}

fn actions(key: usize, items: &[Action], window: &mut Window, cx: &mut App) -> AnyElement {
    let sendable = can_send();
    let buttons: Vec<AnyElement> = items
        .iter()
        .enumerate()
        .map(|(index, action)| {
            let id = ui::id("ui-action", format!("{key}-{index}"));
            let label = action.label.clone();
            if let Some(url) = action.url.clone().filter(|url| !url.is_empty()) {
                ui::action_button(
                    id,
                    Kind::Outline,
                    None,
                    label,
                    Some(Lucide::ArrowUpRight),
                    cx,
                )
                .on_click(move |_, _, cx| cx.open_url(&url))
                .into_any_element()
            } else if let Some(text) = action.copy.clone().filter(|text| !text.is_empty()) {
                let copied = Copied::state(("ui-copied", index), window, cx);
                let icon = copied.read(cx).icon();
                ui::action_button(id, Kind::Outline, Some(icon), label, None, cx)
                    .on_click(move |_, _, cx| Copied::copy(&copied, text.clone(), cx))
                    .into_any_element()
            } else {
                let prompt = action.prompt.clone().unwrap_or_default();
                ui::action_button(id, Kind::Outline, None, label, None, cx)
                    .off(!sendable)
                    .on_click(move |_, _, cx| send(&prompt, cx))
                    .into_any_element()
            }
        })
        .collect();
    h_flex()
        .flex_wrap()
        .gap_2()
        .children(buttons)
        .into_any_element()
}

fn cards(key: usize, items: &[Card], window: &Window, p: Palette) -> AnyElement {
    let columns = if items.len() > 1 && is_wide(window) {
        2
    } else {
        1
    };
    div()
        .grid()
        .grid_cols(columns)
        .gap_2()
        .children(items.iter().enumerate().map(|(index, card)| {
            let url = card.url.clone();
            let prompt = card.prompt.clone().filter(|prompt| !prompt.is_empty());
            let off = url.is_none() && prompt.is_some() && !can_send();
            let clickable = !off && (url.is_some() || prompt.is_some());
            v_flex()
                .id(ui::id("ui-card", format!("{key}-{index}")))
                .relative()
                .min_w_0()
                .p_3()
                .rounded(p.r_lg())
                .border_1()
                .border_color(p.border)
                .bg(p.background.opacity(0.6))
                .when(url.is_some(), |this| {
                    this.role(Role::Link).pr_8().child(
                        div()
                            .absolute()
                            .right_3()
                            .bottom_3()
                            .text_color(p.muted_foreground)
                            .child(Icon::new(Lucide::ArrowUpRight).size_3p5()),
                    )
                })
                .when(url.is_none() && prompt.is_some(), |this| {
                    this.role(Role::Button)
                })
                .when(off, |this| this.opacity(0.6))
                .when(clickable, |this| {
                    this.aria_label(card.title.clone())
                        .tab_stop(true)
                        .cursor_pointer()
                        .hover(|style| style.bg(p.muted.opacity(0.6)))
                        .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                        .on_click(move |_, _, cx| match (&url, &prompt) {
                            (Some(url), _) => cx.open_url(url),
                            (None, Some(prompt)) => send(prompt, cx),
                            _ => {}
                        })
                })
                .child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_2()
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(14.))
                                        .line_height(px(19.))
                                        .child(card.title.clone()),
                                )
                                .children(card.subtitle.clone().map(|text| {
                                    div().text_12().text_color(p.muted_foreground).child(text)
                                })),
                        )
                        .children(
                            card.badge
                                .clone()
                                .map(|badge| ui::secondary_badge(badge, p)),
                        ),
                )
                .children(card.description.clone().map(|text| {
                    div()
                        .mt_1p5()
                        .text_14()
                        .text_color(p.muted_foreground)
                        .child(text)
                }))
        }))
        .into_any_element()
}

/// `markdown` without its interactive blocks, for reading aloud.
pub fn without_blocks(markdown: &str) -> String {
    let mut out = String::new();
    // The fence of the block being skipped.
    let mut inside: Option<&str> = None;
    for line in markdown.lines() {
        let text = line.trim_start_matches(' ');
        if let Some(fence) = inside {
            if text.trim_end() == fence {
                inside = None;
            }
            continue;
        }
        let marks = text.len() - text.trim_start_matches(['`', '~']).len();
        if marks >= 3 && line.len() - text.len() <= 3 && text[marks..].trim_end() == "ui" {
            inside = Some(&text[..marks]);
        } else {
            out.push_str(line);
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::{hash, without_blocks};

    #[test]
    fn blocks_are_left_out_of_speech() {
        let markdown = "Hi\n\n```ui\n{\"type\":\"stats\"}\n```\n\nBye\n```js\n1\n```";
        assert_eq!(without_blocks(markdown), "Hi\n\n\nBye\n```js\n1\n```\n");
        assert_eq!(without_blocks("a\n````ui\n```\n````\nb"), "a\nb\n");
        assert_eq!(without_blocks("a\n```ui\n{"), "a\n");
    }

    #[test]
    fn hashes_are_stable() {
        assert_eq!(hash("a"), hash("a"));
        assert_ne!(hash("a"), hash("b"));
    }
}
