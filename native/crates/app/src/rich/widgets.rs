//! Checklists, quizzes, tabs, tables and comparisons
//! (`intelligent-ui-interactive.tsx`, `intelligent-ui-widgets.tsx`), and the
//! table layout they share with charts.

use std::cmp::Ordering;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, text::TextView, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::spec::{Body, Cell, Comparison, Spec, Table};
use super::ui_block::{Colors, cell, cell_text, hash};
use crate::desktop;
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::ui::{self, Copied, Type as _};

// ---- Table layout -------------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Align {
    Start,
    End,
}

pub struct TableColumn {
    pub label: AnyElement,
    pub align: Align,
    /// The narrowest and the natural width of its content.
    pub widths: (f32, f32),
}

/// Keeps `field` of the view equal to the width of the element this is in.
pub fn measure_width<V: 'static>(
    cx: &mut Context<V>,
    field: fn(&mut V) -> &mut f32,
) -> impl IntoElement {
    let view = cx.weak_entity();
    canvas(
        move |bounds, _, cx| {
            let width = f32::from(bounds.size.width).floor();
            // The view is being drawn; tell it once the frame is done.
            cx.defer(move |cx| {
                _ = view.update(cx, |this, cx| {
                    if *field(this) != width {
                        *field(this) = width;
                        cx.notify();
                    }
                });
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

/// The narrowest and the natural width of `text`: its longest word, and all of
/// it. Japanese breaks between any two characters.
pub fn text_width(text: &str, size: f32, window: &Window) -> (f32, f32) {
    let style = window.text_style();
    let shape = |text: &str| {
        let text: SharedString = text.replace(['\n', '\r'], " ").into();
        let run = style.to_run(text.len());
        f32::from(
            window
                .text_system()
                .shape_line(text, px(size), &[run], None)
                .width(),
        )
        .ceil()
    };
    let word = text
        .split_whitespace()
        .map(|word| {
            if word.is_ascii() {
                shape(word)
            } else {
                size * 2.
            }
        })
        .fold(0f32, f32::max);
    let full = shape(text);
    (word.min(full), full)
}

/// Column widths for `available` space, the way browsers lay out tables: the
/// natural widths and a proportional share of the rest, squeezed towards the
/// narrowest when there is less.
pub fn columns(content: &[(f32, f32)], available: f32) -> Vec<f32> {
    let least: f32 = content.iter().map(|widths| widths.0).sum();
    let natural: f32 = content.iter().map(|widths| widths.1).sum();
    if natural <= available {
        let scale = if natural > 0. {
            available / natural
        } else {
            1.
        };
        content.iter().map(|widths| widths.1 * scale).collect()
    } else if least >= available {
        content.iter().map(|widths| widths.0).collect()
    } else {
        let share = (available - least) / (natural - least);
        content
            .iter()
            .map(|(min, max)| min + (max - min) * share)
            .collect()
    }
}

/// Keeps `width` equal to the width of the element this is in.
pub fn track_width(width: &Entity<f32>) -> impl IntoElement {
    let width = width.downgrade();
    canvas(
        move |bounds, _, cx| {
            let measured = f32::from(bounds.size.width).floor();
            cx.defer(move |cx| {
                _ = width.update(cx, |width, cx| {
                    if *width != measured {
                        *width = measured;
                        cx.notify();
                    }
                });
            });
        },
        |_, (), _, _| {},
    )
    .absolute()
    .size_full()
}

pub struct TableStyle {
    /// Beside every cell, above and below a header, above and below a value.
    pub padding: (f32, f32, f32),
    pub head_size: f32,
    pub head_color: Hsla,
    pub head_background: Hsla,
    pub max_height: Option<f32>,
}

impl TableStyle {
    /// The small tables of interactive blocks.
    pub fn small(head_background: Hsla, p: Palette) -> Self {
        Self {
            padding: (12., 8., 6.),
            head_size: 12.,
            head_color: p.muted_foreground,
            head_background,
            max_height: None,
        }
    }
}

/// A bordered table that scrolls sideways when it does not fit, and down
/// under its header past the style's `max_height`.
pub fn table_frame(
    id: impl Into<ElementId>,
    style: TableStyle,
    head: Vec<TableColumn>,
    widths: Vec<f32>,
    rows: Vec<Vec<AnyElement>>,
    p: Palette,
) -> AnyElement {
    let id = id.into();
    let (beside, head_padding, cell_padding) = style.padding;
    let total: f32 = widths.iter().sum();
    let aligns: Vec<Align> = head.iter().map(|column| column.align).collect();
    let line = |cells: Vec<AnyElement>, padding: f32| {
        h_flex()
            .items_start()
            .children(cells.into_iter().enumerate().map(|(at, child)| {
                div()
                    .w(px(widths[at]))
                    .flex_shrink_0()
                    .px(px(beside))
                    .py(px(padding))
                    .when(aligns[at] == Align::End, |this| {
                        this.flex().justify_end().text_right()
                    })
                    .child(child)
            }))
    };
    let body = v_flex()
        .id(ui::id("rows", &id))
        .w(px(total))
        .text_14()
        .children(
            rows.into_iter()
                .map(|row| line(row, cell_padding).border_t_1().border_color(p.border)),
        )
        .when_some(style.max_height, |this, height| {
            this.max_h(px(height)).overflow_y_scroll()
        });
    div()
        .id(id)
        .w_full()
        .overflow_x_scroll()
        .rounded(p.r_md())
        .border_1()
        .border_color(p.border)
        .bg(p.background)
        .child(
            line(
                head.into_iter().map(|column| column.label).collect(),
                head_padding,
            )
            .w(px(total))
            .bg(style.head_background)
            .rounded_t(p.r_md())
            .map(|this| {
                if style.head_size < 14. {
                    this.text_12()
                } else {
                    this.text_14().font_semibold()
                }
            })
            .text_color(style.head_color),
        )
        .child(body)
        .into_any_element()
}

// ---- Tables and comparisons ---------------------------------------------------------------------

pub struct TableView {
    spec: Arc<Spec>,
    width: f32,
    /// The sorted column, and whether it runs downwards.
    sort: Option<(usize, bool)>,
}

fn compare(left: &Cell, right: &Cell) -> Ordering {
    let empty = |cell: &Cell| matches!(cell, Cell::Empty) || *cell == Cell::Text(String::new());
    match (empty(left), empty(right)) {
        (true, true) => return Ordering::Equal,
        (true, false) => return Ordering::Greater,
        (false, true) => return Ordering::Less,
        _ => {}
    }
    if let (Cell::Number(left), Cell::Number(right)) = (left, right) {
        return left.total_cmp(right);
    }
    let words = |cell: &Cell| match cell {
        Cell::Flag(value) => value.to_string(),
        Cell::Number(value) => value.to_string(),
        Cell::Text(value) => value.to_lowercase(),
        Cell::Empty => String::new(),
    };
    natural(&words(left), &words(right))
}

/// Text order in which "item 10" comes after "item 9".
fn natural(left: &str, right: &str) -> Ordering {
    let (mut left, mut right) = (left, right);
    loop {
        let number = |text: &str| text.bytes().take_while(u8::is_ascii_digit).count();
        let (a, b) = (number(left), number(right));
        if a > 0 && b > 0 {
            let value = |text: &str| text.parse::<u128>().unwrap_or(u128::MAX);
            let order = value(&left[..a]).cmp(&value(&right[..b]));
            if order != Ordering::Equal {
                return order;
            }
            (left, right) = (&left[a..], &right[b..]);
            continue;
        }
        let (mut a, mut b) = (left.chars(), right.chars());
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x == y => (left, right) = (a.as_str(), b.as_str()),
            (x, y) => return x.cmp(&y),
        }
    }
}

impl TableView {
    pub fn new(spec: Arc<Spec>) -> Self {
        Self {
            spec,
            width: 0.,
            sort: None,
        }
    }

    fn sort_by(&mut self, column: usize, cx: &mut Context<Self>) {
        self.sort = match self.sort {
            Some((current, false)) if current == column => Some((column, true)),
            Some((current, true)) if current == column => None,
            _ => Some((column, false)),
        };
        cx.notify();
    }

    fn render_table(
        &self,
        table: &Table,
        window: &Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let mut order: Vec<&Vec<Cell>> = table.rows.iter().collect();
        if let Some((column, down)) = self.sort {
            order.sort_by(|left, right| {
                let order = compare(&left[column], &right[column]);
                if down { order.reverse() } else { order }
            });
        }
        let head: Vec<TableColumn> = table
            .columns
            .iter()
            .enumerate()
            .map(|(at, label)| {
                let numeric = table
                    .rows
                    .iter()
                    .all(|row| matches!(row[at], Cell::Number(_) | Cell::Empty));
                let active = self.sort.filter(|(column, _)| *column == at);
                let icon = match active {
                    Some((_, true)) => Lucide::ArrowDownWideNarrow,
                    Some((_, false)) => Lucide::ArrowUpNarrowWide,
                    None => Lucide::ArrowUpDown,
                };
                // The sort mark takes 12px and a gap of 4.
                let own = text_width(label, 12., window);
                let mut widths = (own.0 + 16., own.1 + 16.);
                for row in &table.rows {
                    let cell = match cell_text(&row[at]) {
                        Some(text) => text_width(&text, 14., window),
                        None => (16., 16.),
                    };
                    widths = (widths.0.max(cell.0), widths.1.max(cell.1));
                }
                let hint = trf("Sort by {column}", &[("column", label)]);
                TableColumn {
                    label: h_flex()
                        .id(("sort", at))
                        .gap_1()
                        .role(Role::Button)
                        .aria_label(hint.clone())
                        .tab_stop(true)
                        .cursor_pointer()
                        .when(active.is_some(), |this| this.text_color(p.foreground))
                        .hover(|style| style.text_color(p.foreground))
                        .focus_visible(|style| style.text_color(p.foreground).underline())
                        .tooltip(ui::tooltip(hint))
                        .child(div().min_w_0().child(label.clone()))
                        .child(Icon::new(icon).size_3().flex_shrink_0().opacity(0.7))
                        .on_click(cx.listener(move |this, _, _, cx| this.sort_by(at, cx)))
                        .into_any_element(),
                    align: if numeric { Align::End } else { Align::Start },
                    widths: (widths.0 + 24., widths.1 + 24.),
                }
            })
            .collect();
        let widths = columns(
            &head.iter().map(|column| column.widths).collect::<Vec<_>>(),
            self.width - 2.,
        );
        let rows = order
            .into_iter()
            .map(|row| row.iter().map(|value| cell(value, p)).collect())
            .collect();
        let style = TableStyle {
            max_height: Some(416.),
            ..TableStyle::small(p.muted, p)
        };
        table_frame("ui-table", style, head, widths, rows, p)
    }

    fn render_comparison(
        &self,
        comparison: &Comparison,
        window: &Window,
        p: Palette,
    ) -> AnyElement {
        let width = self.width.max(448.);
        let label = width / 4.;
        let content: Vec<(f32, f32)> = comparison
            .columns
            .iter()
            .enumerate()
            .map(|(at, column)| {
                let badge = column
                    .badge
                    .as_deref()
                    .map_or(0., |badge| text_width(badge, 10., window).1 + 18.);
                let name = text_width(&column.name, 14., window);
                let summary = column
                    .summary
                    .as_deref()
                    .map_or((0., 0.), |text| text_width(text, 12., window));
                let mut widths = (
                    name.0.max(summary.0).max(badge),
                    (name.1 * 1.06 + badge).max(summary.1),
                );
                for row in &comparison.rows {
                    let cell = match cell_text(&row.values[at]) {
                        Some(text) => text_width(&text, 14., window),
                        None => (16., 16.),
                    };
                    widths = (widths.0.max(cell.0), widths.1.max(cell.1));
                }
                (widths.0 + 24., widths.1 + 24.)
            })
            .collect();
        let widths = columns(&content, width - label);
        let head = h_flex()
            .items_end()
            .child(div().w(px(label)).flex_shrink_0())
            .children(comparison.columns.iter().enumerate().map(|(at, column)| {
                v_flex()
                    .w(px(widths[at]))
                    .flex_shrink_0()
                    .h_full()
                    .justify_end()
                    .gap_1()
                    .px_3()
                    .pt_3()
                    .pb_2()
                    .rounded_t(p.r_lg())
                    .when(column.highlight, |this| this.bg(p.muted))
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_1p5()
                            .font_semibold()
                            .child(column.name.clone())
                            .children(column.badge.clone().map(|badge| {
                                ui::badge(badge, p.primary, p.primary_foreground, p)
                                    .px_1p5()
                                    .text_size(px(10.))
                            })),
                    )
                    .children(
                        column
                            .summary
                            .clone()
                            .map(|text| div().text_12().text_color(p.muted_foreground).child(text)),
                    )
            }));
        let last = comparison.rows.len() - 1;
        let rows = comparison.rows.iter().enumerate().map(|(index, row)| {
            h_flex()
                .items_stretch()
                .border_t_1()
                .border_color(p.border)
                .child(
                    div()
                        .w(px(label))
                        .flex_shrink_0()
                        .py_2()
                        .pr_3()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(row.label.clone()),
                )
                .children(row.values.iter().enumerate().map(|(at, value)| {
                    div()
                        .w(px(widths[at]))
                        .flex_shrink_0()
                        .px_3()
                        .py_2()
                        .when(comparison.columns[at].highlight, |this| {
                            this.bg(p.muted)
                                .when(index == last, |this| this.rounded_b(p.r_lg()))
                        })
                        .child(cell(value, p))
                }))
        });
        div()
            .id("ui-comparison")
            .w_full()
            .overflow_x_scroll()
            .text_14()
            .child(v_flex().w(px(width)).child(head).children(rows))
            .into_any_element()
    }
}

impl Render for TableView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let spec = self.spec.clone();
        let body = (self.width > 0.).then(|| match &spec.body {
            Body::Table(table) => self.render_table(table, window, p, cx),
            Body::Comparison(comparison) => self.render_comparison(comparison, window, p),
            _ => div().into_any_element(),
        });
        div()
            .relative()
            .w_full()
            .min_h(px(80.))
            .child(measure_width(cx, |this| &mut this.width))
            .children(body)
    }
}

// ---- Checklist ----------------------------------------------------------------------------------

pub struct ChecklistView {
    spec: Arc<Spec>,
    /// Where the ticks are kept on disk.
    key: String,
    checked: Vec<bool>,
}

impl ChecklistView {
    pub fn new(spec: Arc<Spec>, offset: usize, cx: &App) -> Self {
        let Body::Checklist { items } = &spec.body else {
            unreachable!("only checklists open this view");
        };
        let labels: Vec<&str> = items.iter().map(|item| item.label.as_str()).collect();
        let key = format!("{}-{offset}", hash(&labels.join("\n")));
        let checked = desktop::checklist(&key, cx)
            .filter(|saved| saved.len() == items.len())
            .unwrap_or_else(|| items.iter().map(|item| item.checked).collect());
        Self { spec, key, checked }
    }
}

impl Render for ChecklistView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let spec = self.spec.clone();
        let Body::Checklist { items } = &spec.body else {
            return div().into_any_element();
        };
        let done = self.checked.iter().filter(|checked| **checked).count();
        let total = items.len();
        let copied = Copied::state("copy-list", window, cx);
        let (copy_icon, copy_label) = if copied.read(cx).is_on() {
            (Lucide::Check, tr("Copied"))
        } else {
            (Lucide::Copy, tr("Copy list"))
        };
        let text = items
            .iter()
            .zip(&self.checked)
            .map(|(item, checked)| format!("[{}] {}", if *checked { 'x' } else { ' ' }, item.label))
            .collect::<Vec<_>>()
            .join("\n");
        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .gap_3()
                    .child(div().flex_1().mb_3().child(ui::progress(
                        done as f64 / total as f64 * 100.,
                        12.,
                        p,
                    )))
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .child(trf(
                                "{done} of {total}",
                                &[("done", &done.to_string()), ("total", &total.to_string())],
                            )),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .children(items.iter().enumerate().map(|(index, item)| {
                        let checked = self.checked[index];
                        h_flex()
                            .id(("task", index))
                            .role(Role::CheckBox)
                            .aria_label(item.label.clone())
                            .aria_toggled(if checked {
                                accesskit::Toggled::True
                            } else {
                                accesskit::Toggled::False
                            })
                            .tab_stop(true)
                            .cursor_pointer()
                            .items_start()
                            .gap_3()
                            .px_2()
                            .py_1p5()
                            .rounded(p.r_md())
                            .hover(|style| style.bg(p.muted.opacity(0.6)))
                            .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                            .child(ui::check_mark(checked, false, p).mt_0p5())
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .text_14()
                                            .when(checked, |this| {
                                                this.text_color(p.muted_foreground).line_through()
                                            })
                                            .child(item.label.clone()),
                                    )
                                    .children(item.detail.clone().map(|detail| {
                                        div().text_12().text_color(p.muted_foreground).child(detail)
                                    })),
                            )
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.checked[index] = !this.checked[index];
                                desktop::save_checklist(&this.key, &this.checked, cx);
                                cx.notify();
                            }))
                    })),
            )
            .child(
                h_flex().justify_end().child(
                    ui::small_button("copy-list", copy_icon, copy_label, false, cx)
                        .on_click(move |_, _, cx| Copied::copy(&copied, text.clone(), cx)),
                ),
            )
            .into_any_element()
    }
}

// ---- Quiz ---------------------------------------------------------------------------------------

pub struct QuizView {
    spec: Arc<Spec>,
    answers: Vec<Option<usize>>,
}

impl QuizView {
    pub fn new(spec: Arc<Spec>) -> Self {
        let count = match &spec.body {
            Body::Quiz { questions } => questions.len(),
            _ => 0,
        };
        Self {
            spec,
            answers: vec![None; count],
        }
    }
}

impl Render for QuizView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let colors = Colors::of(p);
        let spec = self.spec.clone();
        let Body::Quiz { questions } = &spec.body else {
            return div().into_any_element();
        };
        let total = questions.len();
        let answered = self.answers.iter().flatten().count();
        let score = questions
            .iter()
            .zip(&self.answers)
            .filter(|(question, answer)| **answer == Some(question.answer()))
            .count();
        let total_text = total.to_string();
        let status = if answered == total {
            trf(
                "Score: {score} / {total}",
                &[("score", &score.to_string()), ("total", &total_text)],
            )
        } else {
            trf(
                "{answered} of {total} answered",
                &[("answered", &answered.to_string()), ("total", &total_text)],
            )
        };
        let questions = questions.iter().enumerate().map(|(at, question)| {
            let selected = self.answers[at];
            let choices = question.choices.iter().enumerate().map(|(index, choice)| {
                let correct = selected.is_some() && index == question.answer();
                let wrong = selected == Some(index) && !correct;
                let mark = |icon: Lucide, color: Hsla| {
                    Icon::new(icon).size_4().flex_shrink_0().text_color(color)
                };
                h_flex()
                    .id(("choice", at * 10 + index))
                    .role(Role::Button)
                    .aria_label(choice.clone())
                    .gap_2()
                    .px_3()
                    .py_2()
                    .rounded(p.r_md())
                    .border_1()
                    .border_color(p.border)
                    .text_14()
                    .child(div().flex_1().min_w_0().child(choice.clone()))
                    .when(correct, |this| {
                        this.border_color(colors.good)
                            .bg(colors.good.opacity(0.1))
                            .child(mark(Lucide::CircleCheck, colors.good))
                    })
                    .when(wrong, |this| {
                        this.border_color(colors.critical)
                            .bg(colors.critical.opacity(0.1))
                            .child(mark(Lucide::CircleX, colors.critical))
                    })
                    .when(selected.is_some() && !correct && !wrong, |this| {
                        this.opacity(0.6)
                    })
                    .when(selected.is_none(), |this| {
                        this.tab_stop(true)
                            .cursor_pointer()
                            .hover(|style| style.bg(p.muted.opacity(0.6)))
                            .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.answers[at] = Some(index);
                                cx.notify();
                            }))
                    })
            });
            v_flex()
                .gap_2()
                .child(
                    h_flex()
                        .items_start()
                        .gap_1p5()
                        .text_14()
                        .child(
                            div()
                                .flex_shrink_0()
                                .text_color(p.muted_foreground)
                                .child(format!("{}.", at + 1)),
                        )
                        .child(div().min_w_0().child(question.question.clone())),
                )
                .child(v_flex().gap_1p5().children(choices))
                .children(
                    question
                        .explanation
                        .clone()
                        .filter(|text| selected.is_some() && !text.is_empty())
                        .map(|text| {
                            div()
                                .px_3()
                                .py_2()
                                .rounded(p.r_md())
                                .bg(p.muted.opacity(0.6))
                                .text_14()
                                .text_color(p.muted_foreground)
                                .child(text)
                        }),
                )
        });
        v_flex()
            .w_full()
            .gap_5()
            .children(questions.collect::<Vec<_>>())
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .pt_3()
                    .border_t_1()
                    .border_color(p.border)
                    .child(div().text_14().text_color(p.muted_foreground).child(status))
                    .when(answered > 0, |this| {
                        this.child(
                            ui::small_button(
                                "quiz-reset",
                                Lucide::RotateCcw,
                                tr("Try again"),
                                false,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.answers.fill(None);
                                cx.notify();
                            })),
                        )
                    }),
            )
            .into_any_element()
    }
}

// ---- Tabs ---------------------------------------------------------------------------------------

pub struct TabsView {
    spec: Arc<Spec>,
    tab: usize,
}

impl TabsView {
    pub fn new(spec: Arc<Spec>) -> Self {
        Self { spec, tab: 0 }
    }
}

impl Render for TabsView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let spec = self.spec.clone();
        let Body::Tabs { tabs } = &spec.body else {
            return div().into_any_element();
        };
        let faded = if p.is_dark() {
            p.muted_foreground
        } else {
            p.foreground.opacity(0.6)
        };
        let list = h_flex()
            .flex_wrap()
            .p_1()
            .rounded(px(18.))
            .bg(p.muted)
            .children(tabs.iter().enumerate().map(|(index, tab)| {
                let active = index == self.tab;
                h_flex()
                    .id(("tab", index))
                    .role(Role::Tab)
                    .aria_label(tab.label.clone())
                    .aria_selected(active)
                    .tab_stop(true)
                    .cursor_pointer()
                    .px(px(11.))
                    .py(px(3.))
                    .rounded_full()
                    .border_1()
                    .border_color(p.background.opacity(0.))
                    .text_14()
                    .whitespace_nowrap()
                    .text_color(if active { p.foreground } else { faded })
                    .when(active && p.is_dark(), |this| {
                        this.border_color(p.input).bg(p.input.opacity(0.3))
                    })
                    .when(active && !p.is_dark(), |this| this.bg(p.background))
                    .hover(|style| style.text_color(p.foreground))
                    .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                    .child(tab.label.clone())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.tab = index;
                        cx.notify();
                    }))
            }));
        v_flex()
            .w_full()
            .items_start()
            .gap_2()
            .child(list)
            .child(div().w_full().pt_2().text_14().child(super::base(
                TextView::markdown(("tab-text", self.tab), tabs[self.tab].content.clone()),
                cx,
            )))
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use std::cmp::Ordering;

    use super::super::spec::Cell;
    use super::{columns, compare, natural};

    #[test]
    fn columns_share_the_space() {
        assert_eq!(columns(&[(10., 50.), (10., 150.)], 400.), [100., 300.]);
        assert_eq!(columns(&[(50., 100.), (50., 250.)], 225.), [75., 150.][..]);
        // Too narrow: the table scrolls instead.
        assert_eq!(columns(&[(50., 100.), (60., 300.)], 80.), [50., 60.]);
    }

    #[test]
    fn cells_sort_naturally() {
        assert_eq!(natural("item 9", "item 10"), Ordering::Less);
        assert_eq!(natural("a", "a"), Ordering::Equal);
        assert_eq!(natural("a", "ab"), Ordering::Less);
        assert_eq!(
            compare(&Cell::Number(2.), &Cell::Number(10.)),
            Ordering::Less
        );
        assert_eq!(compare(&Cell::Empty, &Cell::Number(1.)), Ordering::Greater);
        assert_eq!(
            compare(&Cell::Text("b".into()), &Cell::Text(String::new())),
            Ordering::Less
        );
    }
}
