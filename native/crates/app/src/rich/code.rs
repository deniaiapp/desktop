//! A code block (`ai-elements/code-block.tsx`): a header with the language and
//! a copy button above the highlighted code.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{h_flex, text::TextView, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::tr;
use crate::palette::Palette;
use crate::ui::{self, Copied, Kind, Scale, Type as _};

#[derive(Clone, Debug, PartialEq)]
pub struct Code {
    pub language: SharedString,
    pub text: SharedString,
}

pub fn render(key: usize, code: &Code, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = Palette::current(cx);
    let language: SharedString = if code.language.is_empty() {
        "text".into()
    } else {
        code.language.clone()
    };
    // The code goes through the Markdown view for its highlighting and
    // selection; a longer fence keeps backticks inside it intact.
    let fence = "`".repeat(longest_run(&code.text).max(2) + 1);
    let markdown = format!("{fence}{language}\n{}\n{fence}", code.text);
    let source = code.text.clone();
    // React needs the web's bundler; a page runs in any browser.
    let previewable = matches!(language.to_lowercase().as_str(), "html" | "htm");
    let html = source.clone();
    let copied = Copied::state(("code-copied", key), window, cx);
    let icon = copied.read(cx).icon();
    v_flex()
        .w_full()
        .rounded(p.r_md())
        .border_1()
        .border_color(p.border)
        .bg(p.background)
        .child(
            h_flex()
                .w_full()
                .justify_between()
                .px_3()
                .py_1()
                .rounded_t(p.r_md())
                .border_b_1()
                .border_color(p.border)
                .bg(p.muted.opacity(0.8))
                .text_12()
                .text_color(p.muted_foreground)
                .child(div().font_family(crate::fonts::MONO).child(language))
                .child(
                    h_flex()
                        .gap_2()
                        .when(previewable, |this| {
                            this.child(
                                ui::icon_button(
                                    ("preview-code", key),
                                    Kind::Ghost,
                                    Scale::Sm,
                                    Lucide::Eye,
                                    tr("Preview"),
                                    cx,
                                )
                                .text_color(p.muted_foreground)
                                .on_click(move |_, window, cx| {
                                    crate::export::preview(&html, window, cx)
                                }),
                            )
                        })
                        .child(
                            ui::icon_button(
                                ("copy-code", key),
                                Kind::Ghost,
                                Scale::Sm,
                                icon,
                                tr("Copy"),
                                cx,
                            )
                            .text_color(p.muted_foreground)
                            .on_click(move |_, _, cx| {
                                Copied::copy(&copied, source.to_string(), cx);
                            }),
                        ),
                ),
        )
        .child(
            super::base(TextView::markdown(("code", key), markdown), cx)
                .code_block_actions(|_, _, _| div())
                .style(
                    component::text::TextViewStyle::default().code_block(
                        StyleRefinement::default()
                            .bg(p.background.opacity(0.))
                            .border_0()
                            .p_4(),
                    ),
                ),
        )
        .into_any_element()
}

fn longest_run(text: &str) -> usize {
    text.split(|c| c != '`').map(str::len).max().unwrap_or(0)
}
