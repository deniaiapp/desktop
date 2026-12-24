//! The marks of cited sources in an answer (`chat/inline-citation.tsx`): a
//! small pill that opens its page and shows it under the pointer, or the list
//! of pages when it stands for several.

use deni_api::parts::{cited_sources, host, label};
use deni_api::stream::Source;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::hover_card::HoverCard;
use gpui_kit::component::text::{
    InlineElement, InlineRenderContext, MarkdownNode, MarkdownParseContext, MarkdownPlugin,
    markdown_ast,
};
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::*;

use crate::chat::message::open_link;
use crate::i18n::trf;
use crate::palette::Palette;
use crate::ui::{self, Type as _};

pub struct Citations;

impl MarkdownPlugin for Citations {
    fn name(&self) -> &str {
        "citation"
    }

    fn parse(
        &self,
        node: &markdown_ast::Node,
        _: &MarkdownParseContext<'_>,
    ) -> Option<MarkdownNode> {
        let markdown_ast::Node::Link(link) = node else {
            return None;
        };
        let sources = cited_sources(link.title.as_deref()?)?;
        let name = label(&sources[0]);
        // What a selection copies.
        let markdown = format!("[{name}]({})", sources[0].url);
        Some(
            MarkdownNode::new("citation", sources)
                .text(name)
                .markdown(markdown),
        )
    }

    fn render_inline(
        &self,
        node: &MarkdownNode,
        _: &InlineRenderContext,
        _: &mut Window,
        cx: &mut App,
    ) -> Option<InlineElement> {
        let sources = node.data::<Vec<Source>>()?;
        let key = node.source_range().map_or(0, |range| range.start);
        Some(InlineElement::new(pill(key, sources, cx)).with_baseline(px(15.)))
    }
}

fn pill(key: usize, sources: &[Source], cx: &App) -> AnyElement {
    let p = Palette::current(cx);
    let first = &sources[0];
    let name: SharedString = label(first).into();
    let mark = h_flex()
        .id(("citation", key))
        .tab_stop(true)
        .max_w(px(224.))
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded_full()
        .bg(p.muted)
        .text_12()
        .font_weight(FontWeight::NORMAL)
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent).text_color(p.foreground))
        .focus_visible(|style| style.shadow(ui::focus_ring(p)))
        .child(div().min_w_0().truncate().child(name.clone()));
    let mark = if sources.len() == 1 {
        let url = first.url.clone();
        mark.role(Role::Link)
            .aria_label(name)
            .on_click(move |_, _, cx| open_link(&url, cx))
    } else {
        let count = sources.len().to_string();
        mark.role(Role::Button)
            .aria_label(trf("{count} sources", &[("count", &count)]))
            .child(
                div()
                    .flex_shrink_0()
                    .child(format!("+{}", sources.len() - 1)),
            )
    };
    let listed = sources.to_vec();
    div()
        .mx_0p5()
        .child(
            HoverCard::new(("citation-card", key))
                .appearance(false)
                .anchor(Anchor::TopLeft)
                .open_delay(std::time::Duration::from_millis(if sources.len() == 1 {
                    600
                } else {
                    150
                }))
                .trigger(mark)
                .content(move |_, _, cx| {
                    let p = Palette::current(cx);
                    let panel = ui::panel("citation-panel", p)
                        .w(px(320.))
                        .max_h(px(384.))
                        .my_1()
                        .gap_1()
                        .p_2()
                        .overflow_y_scroll()
                        .children(
                            listed
                                .iter()
                                .enumerate()
                                .map(|(index, source)| details(index, source, p)),
                        );
                    crate::motion::float_in("citation-shown", panel)
                }),
        )
        .into_any_element()
}

fn details(index: usize, source: &Source, p: Palette) -> impl IntoElement {
    let url = source.url.clone();
    v_flex()
        .id(("source", index))
        .role(Role::Link)
        .aria_label(SharedString::from(label(source)))
        .tab_stop(true)
        .flex_shrink_0()
        .gap_1()
        .p_2()
        .rounded(p.r_xl())
        .cursor_pointer()
        .hover(|style| style.bg(p.muted))
        .focus_visible(|style| style.bg(p.muted))
        .child(
            h_flex()
                .gap_1p5()
                .text_12()
                .text_color(p.muted_foreground)
                .child(Icon::new(Lucide::Globe).size_3())
                .child(div().min_w_0().truncate().child(host(&source.url))),
        )
        .child(div().text_14().medium().line_clamp(2).child(label(source)))
        .children(
            source
                .description
                .as_deref()
                .map(snippet)
                .filter(|text| !text.is_empty())
                .map(|text| {
                    div()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .line_clamp(3)
                        .child(text)
                }),
        )
        .on_click(move |_, _, cx| open_link(&url, cx))
}

/// Search snippets are Markdown of the page; this is their text on one line.
fn snippet(markdown: &str) -> String {
    markdown
        .replace(['#', '*', '_', '`', '>', '|'], " ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}
