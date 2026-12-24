//! Markdown answers as the web shows them: its type scale, code blocks with a
//! header, citation pills, and the interactive blocks of the ```ui language.

mod calculator;
mod chart;
mod citation;
mod code;
mod expression;
mod form;
mod number;
mod spec;
mod table;
pub mod ui_block;
mod widgets;

use std::sync::{Arc, OnceLock};

use deni_api::parts::is_web_url;
use gpui_kit::component::text::{
    MarkdownExtensions, MarkdownNode, TextView, TextViewState, TextViewStyle, markdown_ast,
};
use gpui_kit::*;

use crate::palette::Palette;

/// The fenced language of an interactive block.
const UI_LANGUAGE: &str = "ui";

/// How wide `text` is on one line of `size` pixels.
pub fn text_width(text: &str, size: f32, window: &Window) -> f32 {
    widgets::text_width(text, size, window).1
}

fn extensions() -> MarkdownExtensions {
    static EXTENSIONS: OnceLock<MarkdownExtensions> = OnceLock::new();
    EXTENSIONS
        .get_or_init(|| {
            MarkdownExtensions::default()
                .block_parser(|node, cx| {
                    if let markdown_ast::Node::Table(table) = node {
                        let source = cx.node_source(node).unwrap_or_default().to_string();
                        let table = table::Table::parse(table, &source, cx)?;
                        return Some(
                            MarkdownNode::new("table", table)
                                .text(node.to_string())
                                .markdown(source),
                        );
                    }
                    let markdown_ast::Node::Code(code) = node else {
                        return None;
                    };
                    let language = code.lang.clone().unwrap_or_default();
                    let source = cx.node_source(node).unwrap_or_default().to_string();
                    // A fence that is still open has no closing line.
                    let closed =
                        source.trim_end().ends_with("```") || source.trim_end().ends_with("~~~");
                    let block = code::Code {
                        language: language.clone().into(),
                        text: code.value.clone().into(),
                    };
                    let node = if language == UI_LANGUAGE {
                        MarkdownNode::new(
                            "ui",
                            ui_block::Parsed {
                                spec: spec::Spec::parse(&code.value).map(Arc::new),
                                code: block,
                                closed,
                            },
                        )
                    } else {
                        MarkdownNode::new("code", block)
                    };
                    Some(node.text(code.value.clone()).markdown(source))
                })
                .block_renderer("code", |node, window, cx| {
                    let key = node.source_range().map_or(0, |range| range.start);
                    match node.data::<code::Code>() {
                        Some(block) => code::render(key, block, window, cx),
                        None => div().into_any_element(),
                    }
                })
                .block_renderer("table", |node, window, cx| {
                    let key = node.source_range().map_or(0, |range| range.start);
                    match node.data::<table::Table>() {
                        Some(table) => table::render(key, table, window, cx),
                        None => div().into_any_element(),
                    }
                })
                .block_renderer("ui", |node, window, cx| {
                    let key = node.source_range().map_or(0, |range| range.start);
                    match node.data::<ui_block::Parsed>() {
                        Some(parsed) => ui_block::render(key, parsed, window, cx),
                        None => div().into_any_element(),
                    }
                })
                .plugin(citation::Citations)
        })
        .clone()
}

/// The view of a message body. Text is 14px on 20px lines.
pub fn text(state: &Entity<TextViewState>, cx: &App) -> TextView {
    base(TextView::new(state), cx)
        .markdown_extensions(extensions())
        .stream_fade(true)
}

fn base(view: TextView, cx: &App) -> TextView {
    let p = Palette::current(cx);
    let style = TextViewStyle::default()
        .paragraph_gap(rems(1.))
        .heading_font_size(|level, _| {
            px(match level {
                1 => 30.,
                2 => 24.,
                3 => 20.,
                4 => 18.,
                5 => 16.,
                _ => 14.,
            })
        });
    view.selectable(true)
        .style(style)
        .inline_code_style(
            StyleRefinement::default()
                .font_family(crate::fonts::MONO)
                .rounded(p.r_md())
                .bg(p.muted)
                .text_size(px(13.))
                .px(px(6.)),
        )
        // Markers stand at the edge of the text, 28px apart.
        .list_style(
            StyleRefinement::default()
                .text_left()
                .pr(px(4.))
                // The library adds 3.5px between items; the web has 8.
                .pb(px(4.5))
                .text_color(p.foreground),
        )
        .blockquote_style(
            StyleRefinement::default()
                .border_l_4()
                .border_color(p.muted_foreground.opacity(0.3))
                .pl_4(),
        )
        .on_link_click(|url, _, _, cx| {
            if is_web_url(url) {
                cx.open_url(url);
            }
        })
}
