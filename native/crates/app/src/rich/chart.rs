//! Charts (`intelligent-ui-chart.tsx`): bars, lines, areas, pies and donuts
//! painted as paths, with a legend, a tooltip and the data as a table.

use std::cell::Cell;
use std::f32::consts::{PI, TAU};
use std::rc::Rc;
use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use super::number;
use super::spec::{Body, Chart, ChartKind, Spec};
use super::ui_block::{Colors, is_wide};
use super::widgets::{
    Align, TableColumn, TableStyle, columns, measure_width, table_frame, text_width,
};
use crate::i18n::tr;
use crate::palette::Palette;
use crate::ui::{self, Type as _};

/// Slices of a pie before the smallest fold into "Other": colours never repeat.
const MAX_SLICES: usize = 8;
const TOP: f32 = 12.;
const RIGHT: f32 = 12.;
const BOTTOM: f32 = 28.;
const PIE: f32 = 180.;

pub struct ChartView {
    spec: Arc<Spec>,
    width: f32,
    /// Where the drawing starts in the window, for pointer positions.
    origin: Rc<Cell<Point<Pixels>>>,
    hover: Option<usize>,
    table: bool,
}

impl ChartView {
    pub fn new(spec: Arc<Spec>) -> Self {
        Self {
            spec,
            width: 0.,
            origin: Rc::default(),
            hover: None,
            table: false,
        }
    }

    fn set_hover(&mut self, hover: Option<usize>, cx: &mut Context<Self>) {
        if self.hover != hover {
            self.hover = hover;
            cx.notify();
        }
    }
}

fn wrap(chart: &Chart, value: f64) -> String {
    format!(
        "{}{}{}",
        chart.value_prefix,
        number::plain(value, 2),
        chart.value_suffix
    )
}

/// An axis label. Long units would crowd it; the tooltip still shows them.
fn axis_label(chart: &Chart, value: f64) -> String {
    let suffix = if chart.value_suffix.trim().chars().count() <= 3 {
        chart.value_suffix.as_str()
    } else {
        ""
    };
    format!("{}{}{suffix}", chart.value_prefix, number::compact(value))
}

fn shorten(label: &str, max: usize) -> String {
    if label.chars().count() > max {
        let kept: String = label.chars().take(max.max(2) - 1).collect();
        format!("{kept}…")
    } else {
        label.into()
    }
}

/// Where values and labels sit in a drawing `width` wide.
#[derive(Clone)]
struct Plot {
    height: f32,
    left: f32,
    plot_width: f32,
    plot_height: f32,
    ticks: Vec<f64>,
    count: usize,
    bars: bool,
    stacked: bool,
}

impl Plot {
    fn new(chart: &Chart, width: f32) -> Self {
        let height = if width < 480. { 200. } else { 240. };
        let count = chart.labels.len();
        let bars = chart.kind == ChartKind::Bar;
        let stacked = bars && chart.stacked && chart.series.len() > 1;
        let (mut min, mut max) = (f64::INFINITY, f64::NEG_INFINITY);
        for index in 0..count {
            let values = chart.series.iter().map(|series| series.values[index]);
            if stacked {
                max = max.max(values.clone().filter(|value| *value >= 0.).sum());
                min = min.min(values.filter(|value| *value < 0.).sum());
            } else {
                for value in values {
                    max = max.max(value);
                    min = min.min(value);
                }
            }
        }
        // Bars and areas are read against zero.
        if chart.kind != ChartKind::Line {
            min = min.min(0.);
            max = max.max(0.);
        }
        let ticks = number::ticks(min, max, if height < 220. { 4 } else { 5 });
        let longest = ticks
            .iter()
            .map(|tick| axis_label(chart, *tick).chars().count())
            .max()
            .unwrap_or(0);
        let left = (longest as f32 * 6.5 + 14.).clamp(32., 120.);
        Self {
            height,
            left,
            plot_width: (width - left - RIGHT).max(0.),
            plot_height: height - TOP - BOTTOM,
            ticks,
            count,
            bars,
            stacked,
        }
    }

    fn y(&self, value: f64) -> f32 {
        let (min, max) = (self.ticks[0], self.ticks[self.ticks.len() - 1]);
        let span = if max > min { max - min } else { 1. };
        TOP + self.plot_height - ((value - min) / span) as f32 * self.plot_height
    }

    fn baseline(&self) -> f32 {
        let (min, max) = (self.ticks[0], self.ticks[self.ticks.len() - 1]);
        self.y(0f64.max(min).min(max))
    }

    fn band(&self) -> f32 {
        self.plot_width / self.count as f32
    }

    fn x(&self, index: usize) -> f32 {
        self.left
            + if self.bars {
                self.band() * (index as f32 + 0.5)
            } else if self.count == 1 {
                self.plot_width / 2.
            } else {
                self.plot_width / (self.count - 1) as f32 * index as f32
            }
    }

    /// The label whose column holds `x`.
    fn index_at(&self, x: f32) -> Option<usize> {
        if self.plot_width <= 0. {
            return None;
        }
        let at = if self.bars {
            ((x - self.left) / self.band()).floor()
        } else if self.count == 1 {
            0.
        } else {
            ((x - self.left) / self.plot_width * (self.count - 1) as f32).round()
        };
        (at >= 0. && at < self.count as f32).then_some(at as usize)
    }
}

/// Paints in the drawing's own coordinates.
struct Painter<'a> {
    window: &'a mut Window,
    origin: Point<Pixels>,
}

impl Painter<'_> {
    fn at(&self, x: f32, y: f32) -> Point<Pixels> {
        self.origin + point(px(x), px(y))
    }

    fn fill(&mut self, x: f32, y: f32, width: f32, height: f32, color: Hsla) {
        let bounds = Bounds::new(self.at(x, y), size(px(width), px(height)));
        self.window.paint_quad(fill(bounds, color));
    }

    fn path(&mut self, path: PathBuilder, color: Hsla) {
        if let Ok(path) = path.build() {
            self.window.paint_path(path, color);
        }
    }

    fn line(&self, builder: &mut PathBuilder, points: &[(f32, f32)]) {
        for (index, (x, y)) in points.iter().enumerate() {
            if index == 0 {
                builder.move_to(self.at(*x, *y));
            } else {
                builder.line_to(self.at(*x, *y));
            }
        }
    }

    /// A bar from the baseline to its data end, which has round corners.
    fn bar(&mut self, x: f32, from: f32, to: f32, width: f32, rounded: bool, color: Hsla) {
        let height = (to - from).abs();
        if height < 0.01 {
            return;
        }
        let radius = if rounded {
            4f32.min(width / 2.).min(height)
        } else {
            0.
        };
        let inner = if to <= from { to + radius } else { to - radius };
        let mut path = PathBuilder::fill();
        path.move_to(self.at(x, from));
        path.line_to(self.at(x, inner));
        path.curve_to(self.at(x + radius, to), self.at(x, to));
        path.line_to(self.at(x + width - radius, to));
        path.curve_to(self.at(x + width, inner), self.at(x + width, to));
        path.line_to(self.at(x + width, from));
        path.close();
        self.path(path, color);
    }

    fn bars(&mut self, chart: &Chart, plot: &Plot, hover: Option<usize>, colors: &Colors) {
        let band = plot.band();
        let group = band * if plot.count > 12 { 0.8 } else { 0.7 };
        let series = if plot.stacked { 1 } else { chart.series.len() };
        let gap = if series > 1 { 2. } else { 0. };
        let width = ((group - gap * (series - 1) as f32) / series as f32).max(1.);
        for index in 0..plot.count {
            let x = plot.left + band * index as f32 + (band - group) / 2.;
            let strength = if hover.is_some_and(|hover| hover != index) {
                0.55
            } else {
                1.
            };
            let color = |at: usize| colors.series(at).opacity(strength);
            if !plot.stacked {
                for (at, series) in chart.series.iter().enumerate() {
                    let x = x + at as f32 * (width + gap);
                    let to = plot.y(series.values[index]);
                    self.bar(x, plot.baseline(), to, width, true, color(at));
                }
                continue;
            }
            let last = |up: bool| {
                chart.series.iter().rposition(|series| {
                    let value = series.values[index];
                    if up { value > 0. } else { value < 0. }
                })
            };
            let (mut above, mut below) = (0., 0.);
            for (at, series) in chart.series.iter().enumerate() {
                let value = series.values[index];
                if value == 0. {
                    continue;
                }
                let up = value > 0.;
                let sum = if up { &mut above } else { &mut below };
                let start = *sum;
                *sum += value;
                let (from, to) = (plot.y(start), plot.y(*sum));
                // A line of the surface separates the segments.
                let inset = 1f32.min((to - from).abs() / 2.);
                let from = match (start == 0., up) {
                    (true, _) => from,
                    (_, true) => from - inset,
                    (_, false) => from + inset,
                };
                self.bar(x, from, to, group, last(up) == Some(at), color(at));
            }
        }
    }

    fn lines(
        &mut self,
        chart: &Chart,
        plot: &Plot,
        hover: Option<usize>,
        colors: &Colors,
        surface: Hsla,
    ) {
        for (at, series) in chart.series.iter().enumerate() {
            let color = colors.series(at);
            let points: Vec<(f32, f32)> = series
                .values
                .iter()
                .enumerate()
                .map(|(index, value)| (plot.x(index), plot.y(*value)))
                .collect();
            if chart.kind == ChartKind::Area && points.len() > 1 {
                let mut outline = points.clone();
                outline.push((points[points.len() - 1].0, plot.baseline()));
                outline.push((points[0].0, plot.baseline()));
                let mut path = PathBuilder::fill();
                self.line(&mut path, &outline);
                path.close();
                let strength = if chart.series.len() > 1 { 0.12 } else { 0.18 };
                self.path(path, color.opacity(strength));
            }
            if points.len() > 1 {
                let mut path = PathBuilder::stroke(px(2.));
                self.line(&mut path, &points);
                self.path(path, color);
            }
            for (index, (x, y)) in points.into_iter().enumerate() {
                if plot.count <= 12 || hover == Some(index) {
                    let radius = if hover == Some(index) { 6. } else { 5. };
                    let bounds = Bounds::new(
                        self.at(x - radius, y - radius),
                        size(px(radius * 2.), px(radius * 2.)),
                    );
                    self.window.paint_quad(quad(
                        bounds,
                        px(radius),
                        color,
                        px(2.),
                        surface,
                        BorderStyle::default(),
                    ));
                }
            }
        }
    }

    fn slice(&mut self, inner: f32, start: f32, end: f32, color: Hsla, surface: Hsla) {
        let centre = PIE / 2.;
        let outer = centre - 2.;
        // A whole circle cannot be one arc; stop just short of it.
        let end = start + (end - start).min(TAU - 1e-3);
        let large = end - start > PI;
        let at = |radius: f32, angle: f32| {
            self.at(centre + radius * angle.sin(), centre - radius * angle.cos())
        };
        let trace = |mut path: PathBuilder| {
            let radii = |radius: f32| point(px(radius), px(radius));
            if inner > 0. {
                path.move_to(at(outer, start));
                path.arc_to(radii(outer), px(0.), large, true, at(outer, end));
                path.line_to(at(inner, end));
                path.arc_to(radii(inner), px(0.), large, false, at(inner, start));
            } else {
                path.move_to(at(0., 0.));
                path.line_to(at(outer, start));
                path.arc_to(radii(outer), px(0.), large, true, at(outer, end));
            }
            path.close();
            path
        };
        let (body, edge) = (
            trace(PathBuilder::fill()),
            trace(PathBuilder::stroke(px(2.))),
        );
        self.path(body, color);
        self.path(edge, surface);
    }
}

impl ChartView {
    fn render_plot(&self, chart: &Chart, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let base = div()
            .relative()
            .w_full()
            .child(measure_width(cx, |this| &mut this.width));
        if self.width <= 0. {
            return base.h(px(240.)).into_any_element();
        }
        let plot = Plot::new(chart, self.width);
        let colors = Colors::of(p);
        let hover = self.hover;
        let slots = ((plot.plot_width / 64.) as usize).max(1);
        let every = plot.count.div_ceil(slots).max(1);
        let longest = ((plot.band() * every as f32 / 7.) as usize).max(4);
        let small = |text: String| {
            div()
                .absolute()
                .text_size(px(11.))
                .line_height(px(16.))
                .whitespace_nowrap()
                .text_color(p.muted_foreground)
                .child(text)
        };
        let canvas = {
            let (plot, spec, origin) = (plot.clone(), self.spec.clone(), self.origin.clone());
            canvas(
                move |bounds, _, _| origin.set(bounds.origin),
                move |bounds, _, window, _| {
                    let Body::Chart(chart) = &spec.body else {
                        return;
                    };
                    let mut painter = Painter {
                        window,
                        origin: bounds.origin,
                    };
                    for tick in &plot.ticks {
                        let y = plot.y(*tick).round();
                        painter.fill(plot.left, y, plot.plot_width, 1., colors.grid);
                    }
                    let base = plot.baseline().round();
                    painter.fill(plot.left, base, plot.plot_width, 1., colors.axis);
                    if plot.bars {
                        painter.bars(chart, &plot, hover, &colors);
                    } else {
                        painter.lines(chart, &plot, hover, &colors, p.card);
                        if let Some(index) = hover {
                            let mut path =
                                PathBuilder::stroke(px(1.)).dash_array(&[px(3.), px(3.)]);
                            let x = plot.x(index);
                            painter.line(&mut path, &[(x, TOP), (x, TOP + plot.plot_height)]);
                            painter.path(path, colors.axis);
                        }
                    }
                },
            )
            .absolute()
            .size_full()
        };
        let pointer = plot.clone();
        base.id("plot")
            .h(px(plot.height))
            .child(canvas)
            .children(plot.ticks.iter().map(|tick| {
                small(axis_label(chart, *tick))
                    .left_0()
                    .w(px(plot.left - 8.))
                    .top(px(plot.y(*tick) - 8.))
                    .text_right()
            }))
            .children(
                chart
                    .labels
                    .iter()
                    .enumerate()
                    .step_by(every)
                    .map(|(index, label)| {
                        small(shorten(label, longest))
                            .left(px(plot.x(index) - 100.))
                            .w(px(200.))
                            .top(px(plot.height - 20.))
                            .text_center()
                    }),
            )
            .children(hover.map(|index| self.render_tooltip(chart, index, plot.x(index), p)))
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let at = event.position - this.origin.get();
                let index = (f32::from(at.y) >= TOP)
                    .then(|| pointer.index_at(at.x.into()))
                    .flatten();
                // Above the marks and beside them, the last label stays.
                if index.is_some() {
                    this.set_hover(index, cx);
                }
            }))
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered {
                    this.set_hover(None, cx);
                }
            }))
            .into_any_element()
    }

    fn render_tooltip(&self, chart: &Chart, index: usize, x: f32, p: Palette) -> Div {
        let colors = Colors::of(p);
        let centre = x.max(72.).min((self.width - 72.).max(72.));
        h_flex()
            .absolute()
            .top_0()
            .left(px(centre - 200.))
            .w(px(400.))
            .justify_center()
            .child(
                v_flex()
                    .min_w(px(128.))
                    .gap_0p5()
                    .px_2p5()
                    .py_2()
                    .rounded(p.r_md())
                    .border_1()
                    .border_color(p.border)
                    .bg(p.popover)
                    .text_color(p.popover_foreground)
                    .text_12()
                    .shadow(p.shadow_md())
                    .child(div().mb_0p5().child(chart.labels[index].clone()))
                    .children(chart.series.iter().enumerate().map(|(at, series)| {
                        h_flex()
                            .gap_2()
                            .whitespace_nowrap()
                            .child(swatch(8., 2., colors.series(at)))
                            .child(
                                div()
                                    .flex_1()
                                    .text_color(p.muted_foreground)
                                    .child(series.name.clone()),
                            )
                            .child(div().pl_3().child(wrap(chart, series.values[index])))
                    })),
            )
    }

    fn render_pie(
        &self,
        chart: &Chart,
        window: &Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let colors = Colors::of(p);
        let slices = slices(chart);
        let total: f64 = slices.iter().map(|(_, value)| value).sum();
        let inner = if chart.kind == ChartKind::Donut {
            PIE / 2. * 0.6
        } else {
            0.
        };
        let mut angle = 0.;
        let arcs: Vec<(f32, f32)> = slices
            .iter()
            .map(|(_, value)| {
                let start = angle;
                if total > 0. {
                    angle += (value / total) as f32 * TAU;
                }
                (start, angle)
            })
            .collect();
        let hover = self.hover;
        let origin = self.origin.clone();
        let painted = arcs.clone();
        let pie = div()
            .id("pie")
            .relative()
            .size(px(PIE))
            .flex_shrink_0()
            .child(
                canvas(
                    move |bounds, _, _| origin.set(bounds.origin),
                    move |bounds, _, window, _| {
                        let mut painter = Painter {
                            window,
                            origin: bounds.origin,
                        };
                        for (index, (start, end)) in painted.into_iter().enumerate() {
                            if end > start {
                                let strength = if hover.is_some_and(|hover| hover != index) {
                                    0.5
                                } else {
                                    1.
                                };
                                let color = colors.series(index).opacity(strength);
                                painter.slice(inner, start, end, color, p.card);
                            }
                        }
                    },
                )
                .size_full(),
            )
            .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
                let at = event.position - this.origin.get();
                let (x, y) = (f32::from(at.x) - PIE / 2., f32::from(at.y) - PIE / 2.);
                let distance = x.hypot(y);
                if distance < inner || distance > PIE / 2. {
                    return;
                }
                let angle = x.atan2(-y).rem_euclid(TAU);
                let index = arcs
                    .iter()
                    .position(|(start, end)| (*start..*end).contains(&angle));
                if index.is_some() {
                    this.set_hover(index, cx);
                }
            }))
            .when(chart.kind == ChartKind::Donut, |this| {
                let value = hover.map_or(total, |index| slices[index].1);
                this.child(
                    v_flex()
                        .absolute()
                        .inset_0()
                        .items_center()
                        .justify_center()
                        .text_center()
                        .child(div().text_16().font_semibold().child(wrap(chart, value)))
                        .children(hover.map(|index| {
                            div()
                                .max_w(px(80.))
                                .truncate()
                                .text_size(px(11.))
                                .line_height(px(16.))
                                .text_color(p.muted_foreground)
                                .child(slices[index].0.clone())
                        })),
                )
            });
        let legend = v_flex()
            .flex_1()
            .w_full()
            .min_w_0()
            .gap_1()
            .text_14()
            .children(slices.iter().enumerate().map(|(index, (label, value))| {
                let share = (total > 0.).then(|| format!(" · {}", number::percent(value / total)));
                h_flex()
                    .id(("slice", index))
                    .gap_2()
                    .px_2()
                    .py_1()
                    .rounded(p.r_md())
                    .when(hover == Some(index), |this| this.bg(p.muted))
                    .child(swatch(10., 3., colors.series(index)))
                    .child(div().min_w_0().flex_1().truncate().child(label.clone()))
                    .child(
                        div()
                            .flex_shrink_0()
                            .pl_2()
                            .text_color(p.muted_foreground)
                            .child(format!(
                                "{}{}",
                                wrap(chart, *value),
                                share.unwrap_or_default()
                            )),
                    )
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            this.set_hover(Some(index), cx);
                        }
                    }))
            }));
        div()
            .id("pie-chart")
            .flex()
            .items_center()
            .gap_4()
            .when(!is_wide(window), |this| this.flex_col())
            .child(pie)
            .child(legend)
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if !hovered {
                    this.set_hover(None, cx);
                }
            }))
            .into_any_element()
    }

    fn render_table(
        &self,
        chart: &Chart,
        window: &Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let series = if chart.kind.is_round() {
            &chart.series[..1]
        } else {
            &chart.series[..]
        };
        let head = std::iter::once((tr("Label"), Align::Start)).chain(
            series
                .iter()
                .map(|series| (series.name.clone().into(), Align::End)),
        );
        let rows: Vec<Vec<String>> = chart
            .labels
            .iter()
            .enumerate()
            .map(|(index, label)| {
                std::iter::once(label.clone())
                    .chain(
                        series
                            .iter()
                            .map(|series| wrap(chart, series.values[index])),
                    )
                    .collect()
            })
            .collect();
        let head: Vec<TableColumn> = head
            .enumerate()
            .map(|(at, (label, align))| {
                let mut widths = text_width(&label, 12., window);
                for row in &rows {
                    let cell = text_width(&row[at], 14., window);
                    widths = (widths.0.max(cell.0), widths.1.max(cell.1));
                }
                TableColumn {
                    label: div().child(label).into_any_element(),
                    align,
                    // px-3 on both sides.
                    widths: (widths.0 + 24., widths.1 + 24.),
                }
            })
            .collect();
        let widths = columns(
            &head.iter().map(|column| column.widths).collect::<Vec<_>>(),
            self.width - 2.,
        );
        let rows = rows
            .into_iter()
            .map(|row| {
                row.into_iter()
                    .map(|text| div().child(text).into_any_element())
                    .collect()
            })
            .collect();
        div()
            .relative()
            .w_full()
            .child(measure_width(cx, |this| &mut this.width))
            .child(table_frame(
                "chart-data",
                TableStyle::small(p.muted.opacity(0.5), p),
                head,
                widths,
                rows,
                p,
            ))
            .into_any_element()
    }
}

fn swatch(size: f32, radius: f32, color: Hsla) -> Div {
    div()
        .size(px(size))
        .flex_shrink_0()
        .rounded(px(radius))
        .bg(color)
}

/// The labels and values of a pie; past eight, the smallest become "Other".
fn slices(chart: &Chart) -> Vec<(String, f64)> {
    let mut slices: Vec<(String, f64)> = chart
        .labels
        .iter()
        .cloned()
        .zip(chart.series[0].values.iter().copied())
        .collect();
    if slices.len() > MAX_SLICES {
        slices.sort_by(|left, right| right.1.total_cmp(&left.1));
        let rest = slices.drain(MAX_SLICES - 1..).map(|(_, value)| value).sum();
        slices.push((tr("Other").to_string(), rest));
    }
    slices
}

impl Render for ChartView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let spec = self.spec.clone();
        let Body::Chart(chart) = &spec.body else {
            return div().into_any_element();
        };
        let p = Palette::current(cx);
        let colors = Colors::of(p);
        let round = chart.kind.is_round();
        let legend = h_flex()
            .flex_1()
            .min_w_0()
            .flex_wrap()
            .gap_x_4()
            .gap_y_1()
            .text_12()
            .text_color(p.muted_foreground)
            .when(!round && chart.series.len() > 1, |this| {
                this.children(chart.series.iter().enumerate().map(|(index, series)| {
                    h_flex()
                        .gap_1p5()
                        .child(swatch(10., 3., colors.series(index)))
                        .child(series.name.clone())
                }))
            });
        let body = if self.table {
            self.render_table(chart, window, p, cx)
        } else if round {
            self.render_pie(chart, window, p, cx)
        } else {
            self.render_plot(chart, p, cx)
        };
        v_flex()
            .w_full()
            .gap_3()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_2()
                    .child(legend)
                    .child(
                        div().mt(px(-4.)).flex_shrink_0().child(
                            ui::small_button(
                                "chart-data-toggle",
                                Lucide::Table,
                                if self.table {
                                    tr("Show chart")
                                } else {
                                    tr("Show data")
                                },
                                true,
                                cx,
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.table = !this.table;
                                this.hover = None;
                                cx.notify();
                            })),
                        ),
                    ),
            )
            .child(body)
            .into_any_element()
    }
}

#[cfg(test)]
mod tests {
    use super::super::spec::{Body, Chart, Spec};
    use super::{Plot, shorten, slices};

    fn chart(json: &str) -> Chart {
        match Spec::parse(json).expect("a chart").body {
            Body::Chart(chart) => chart,
            _ => unreachable!(),
        }
    }

    #[test]
    fn bars_start_at_zero_and_labels_are_found_by_position() {
        let chart = chart(
            r#"{"type":"chart","labels":["a","b"],"series":[{"name":"x","values":[50,90]}]}"#,
        );
        let plot = Plot::new(&chart, 600.);
        assert_eq!(plot.ticks[0], 0.);
        assert!(plot.y(90.) < plot.y(50.));
        for index in 0..2 {
            assert_eq!(plot.index_at(plot.x(index)), Some(index));
        }
        assert_eq!(plot.index_at(0.), None);
    }

    #[test]
    fn stacks_add_up() {
        let chart = chart(
            r#"{"type":"chart","stacked":true,"labels":["a"],"series":[
                {"name":"x","values":[60]},{"name":"y","values":[60]},{"name":"z","values":[-30]}]}"#,
        );
        let plot = Plot::new(&chart, 600.);
        assert!(plot.ticks[0] <= -30. && plot.ticks[plot.ticks.len() - 1] >= 120.);
    }

    #[test]
    fn small_slices_fold() {
        let labels: Vec<String> = (1..=10).map(|value| format!("\"{value}\"")).collect();
        let chart = chart(&format!(
            r#"{{"type":"chart","kind":"pie","labels":[{}],"series":[{{"name":"x","values":[1,2,3,4,5,6,7,8,9,10]}}]}}"#,
            labels.join(",")
        ));
        let slices = slices(&chart);
        assert_eq!(slices.len(), 8);
        assert_eq!(slices[0], ("10".into(), 10.));
        assert_eq!(slices[7].1, 6.);
    }

    #[test]
    fn long_labels_are_cut() {
        assert_eq!(shorten("September", 4), "Sep…");
        assert_eq!(shorten("Sep", 4), "Sep");
    }
}
