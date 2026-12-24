//! Tables of an answer: a frame with buttons that copy, save and enlarge it
//! (Streamdown's table on the web).

use std::sync::Arc;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::text::{MarkdownParseContext, TextView, markdown_ast};
use gpui_kit::component::{WindowExt as _, dialog::DialogEntrance, h_flex, v_flex};
use gpui_kit::*;

use super::widgets::{
    Align, TableColumn, TableStyle, columns, table_frame, text_width, track_width,
};
use crate::i18n::tr;
use crate::palette::Palette;
use crate::ui;

#[derive(Debug)]
struct Cell {
    /// Its Markdown.
    source: SharedString,
    /// Its words.
    text: String,
}

#[derive(Debug)]
struct Content {
    /// The header first.
    rows: Vec<Vec<Cell>>,
    ends: Vec<bool>,
    markdown: String,
}

#[derive(Clone, Debug)]
pub struct Table(Arc<Content>);

#[derive(Clone, Copy)]
enum Format {
    Markdown,
    Csv,
    Tsv,
}

impl Table {
    pub fn parse(
        node: &markdown_ast::Table,
        source: &str,
        cx: &MarkdownParseContext,
    ) -> Option<Self> {
        let rows: Vec<Vec<Cell>> = node
            .children
            .iter()
            .filter_map(|row| row.children())
            .map(|cells| {
                cells
                    .iter()
                    .map(|cell| Cell {
                        source: cell
                            .children()
                            .into_iter()
                            .flatten()
                            .filter_map(|child| cx.node_source(child))
                            .collect::<String>()
                            .into(),
                        text: cell.to_string(),
                    })
                    .collect()
            })
            .collect();
        let ends = node
            .align
            .iter()
            .map(|align| matches!(align, markdown_ast::AlignKind::Right))
            .collect();
        (!rows.is_empty() && !rows[0].is_empty()).then(|| {
            Self(Arc::new(Content {
                rows,
                ends,
                markdown: source.trim().to_string(),
            }))
        })
    }

    fn export(&self, format: Format) -> String {
        let line = |row: &Vec<Cell>, format: Format| {
            row.iter()
                .map(|cell| match format {
                    Format::Csv => csv(&cell.text),
                    _ => cell.text.replace(['\t', '\n', '\r'], " "),
                })
                .collect::<Vec<_>>()
                .join(if matches!(format, Format::Csv) {
                    ","
                } else {
                    "\t"
                })
        };
        match format {
            Format::Markdown => self.0.markdown.clone(),
            Format::Csv | Format::Tsv => self
                .0
                .rows
                .iter()
                .map(|row| line(row, format))
                .collect::<Vec<_>>()
                .join("\n"),
        }
    }

    /// The table alone, fitted to `available` pixels.
    fn body(&self, id: ElementId, available: f32, window: &Window, cx: &App) -> AnyElement {
        let p = Palette::current(cx);
        let content = &self.0;
        let align = |at: usize| match content.ends.get(at) {
            Some(true) => Align::End,
            _ => Align::Start,
        };
        let view = |row: usize, at: usize, cell: &Cell| {
            super::base(
                TextView::markdown(
                    ui::id("cell", format!("{id}-{row}-{at}")),
                    cell.source.clone(),
                ),
                cx,
            )
            .markdown_extensions(super::extensions())
            .into_any_element()
        };
        let head: Vec<TableColumn> = content.rows[0]
            .iter()
            .enumerate()
            .map(|(at, cell)| {
                // Headers do not wrap; semibold is a little wider.
                let own = (text_width(&cell.text, 14., window).1 * 1.05).ceil() + 1.;
                let widths = content.rows[1..]
                    .iter()
                    .filter_map(|row| row.get(at))
                    .map(|cell| text_width(&cell.text, 14., window))
                    .fold((own, own), |widths, cell| {
                        (widths.0.max(cell.0), widths.1.max(cell.1 + 1.))
                    });
                TableColumn {
                    label: view(0, at, cell),
                    align: align(at),
                    // px-4 on both sides.
                    widths: (widths.0 + 32., widths.1 + 32.),
                }
            })
            .collect();
        let count = head.len();
        let widths = columns(
            &head.iter().map(|column| column.widths).collect::<Vec<_>>(),
            available - 2.,
        );
        let rows = content.rows[1..]
            .iter()
            .enumerate()
            .map(|(row, cells)| {
                cells
                    .iter()
                    .take(count)
                    .enumerate()
                    .map(|(at, cell)| view(row + 1, at, cell))
                    .collect()
            })
            .collect();
        let style = TableStyle {
            padding: (16., 8., 8.),
            head_size: 14.,
            head_color: p.foreground,
            head_background: p.muted.opacity(0.8),
            max_height: None,
        };
        table_frame(id, style, head, widths, rows, p)
    }
}

/// A value of a CSV line, quoted when it has to be.
fn csv(text: &str) -> String {
    if text.contains(['"', ',', '\n', '\r']) {
        format!("\"{}\"", text.replace('"', "\"\""))
    } else {
        text.into()
    }
}

pub fn render(key: usize, table: &Table, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = Palette::current(cx);
    let width = window.use_keyed_state(("table-width", key), cx, |_, _| 0f32);
    let available = *width.read(cx);
    let copy_table = table.clone();
    let save_table = table.clone();
    let large_table = table.clone();
    let toolbar = h_flex()
        .justify_end()
        .gap_1()
        .child(ui::menu(
            ("table-copy", key),
            Anchor::TopRight,
            128.,
            ui::tool_button(
                ("table-copy-button", key),
                Lucide::Copy,
                tr("Copy table"),
                cx,
            ),
            move |menu, _, _| {
                [
                    ("Markdown", Format::Markdown),
                    ("CSV", Format::Csv),
                    ("TSV", Format::Tsv),
                ]
                .into_iter()
                .fold(menu, |menu, (name, format)| {
                    let table = copy_table.clone();
                    menu.item(ui::MenuItem::new(name, name).on_click(move |_, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(table.export(format)));
                    }))
                })
            },
        ))
        .child(ui::menu(
            ("table-save", key),
            Anchor::TopRight,
            128.,
            ui::tool_button(
                ("table-save-button", key),
                Lucide::Download,
                tr("Download table"),
                cx,
            ),
            move |menu, _, _| {
                [
                    ("CSV", "table.csv", Format::Csv),
                    ("Markdown", "table.md", Format::Markdown),
                ]
                .into_iter()
                .fold(menu, |menu, (name, file, format)| {
                    let table = save_table.clone();
                    menu.item(ui::MenuItem::new(name, name).on_click(move |window, cx| {
                        let text = table.export(format);
                        crate::export::download(file, async { Ok(text.into_bytes()) }, window, cx);
                    }))
                })
            },
        ))
        .child(
            ui::tool_button(
                ("table-enlarge", key),
                Lucide::Maximize,
                tr("View fullscreen"),
                cx,
            )
            .on_click(move |_, window, cx| enlarge(large_table.clone(), window, cx)),
        );
    v_flex()
        .w_full()
        .gap_2()
        .p_2()
        .rounded(p.r_xl())
        .border_1()
        .border_color(p.border)
        .bg(p.sidebar)
        .child(toolbar)
        .child(
            div()
                .relative()
                .w_full()
                .min_h_8()
                .child(track_width(&width))
                .children(
                    (available > 0.).then(|| {
                        table.body(ElementId::from(("table", key)), available, window, cx)
                    }),
                ),
        )
        .into_any_element()
}

/// Shows the table over the whole window.
fn enlarge(table: Table, window: &mut Window, cx: &mut App) {
    window.open_dialog(cx, move |dialog, window, cx| {
        let p = Palette::current(cx);
        let size = window.viewport_size() - gpui_kit::size(px(48.), px(48.));
        dialog
            .entrance(DialogEntrance::FadeSlide)
            .w(size.width)
            .h(size.height)
            .p_4()
            .rounded(p.r_xl())
            .bg(p.background)
            .child(
                div()
                    .id("large-table")
                    .size_full()
                    .pt_6()
                    .overflow_y_scroll()
                    .child(table.body(
                        "large-table-body".into(),
                        f32::from(size.width) - 40.,
                        window,
                        cx,
                    )),
            )
    });
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use super::{Cell, Content, Format, Table};

    #[test]
    fn tables_leave_as_csv_and_tsv() {
        let cell = |text: &str| Cell {
            source: text.to_string().into(),
            text: text.into(),
        };
        let table = Table(Arc::new(Content {
            rows: vec![
                vec![cell("Name"), cell("Note")],
                vec![cell("a"), cell("x, \"y\"")],
            ],
            ends: vec![],
            markdown: "| Name |".into(),
        }));
        assert_eq!(table.export(Format::Csv), "Name,Note\na,\"x, \"\"y\"\"\"");
        assert_eq!(table.export(Format::Tsv), "Name\tNote\na\tx, \"y\"");
    }
}
