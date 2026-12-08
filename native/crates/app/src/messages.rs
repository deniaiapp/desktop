//! Conversation rows, as the web renders them (`ai-elements/message.tsx`,
//! `chat/assistant-message.tsx`, `chain-of-thought.tsx`, `sources.tsx`):
//! user messages in a bubble on the right, assistant answers without one,
//! with a collapsible chain of thought (reasoning and tool steps), the
//! Markdown answer, an action row and the sources.

use std::rc::Rc;

use deni_api::parts::{self, MessageContent};
use deni_api::stream::Source;
use deni_api::tools::{ToolCall, ToolKind, ToolState};
use deni_api::types::{self as api, Attachment};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, StyledExt as _, h_flex,
    text::{TextView, TextViewState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::{Palette, radius};
use crate::shell::Shell;

/// Conversation column (`max-w-4xl` with `p-4`).
pub const CHAT_COLUMN: f32 = 896.;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Role {
    User,
    Assistant,
}

#[derive(Clone)]
pub struct Message {
    pub id: SharedString,
    pub role: Role,
    /// User text, or the assistant's raw Markdown (for Copy).
    pub text: SharedString,
    pub body: Option<Entity<TextViewState>>,
    pub reasoning: Option<SharedString>,
    pub tools: Rc<Vec<ToolCall>>,
    /// The chain of thought is expanded.
    pub thoughts_open: bool,
    pub sources: Rc<Vec<Source>>,
    pub sources_open: bool,
    pub files: Rc<Vec<Attachment>>,
    pub streaming: bool,
    pub error: Option<SharedString>,
}

impl Message {
    pub fn user(
        id: impl Into<SharedString>,
        text: impl Into<SharedString>,
        files: Vec<Attachment>,
    ) -> Self {
        Self {
            id: id.into(),
            role: Role::User,
            text: text.into(),
            body: None,
            reasoning: None,
            tools: Rc::default(),
            thoughts_open: false,
            sources: Rc::default(),
            sources_open: false,
            files: Rc::new(files),
            streaming: false,
            error: None,
        }
    }

    pub fn pending_assistant(id: impl Into<SharedString>, body: Entity<TextViewState>) -> Self {
        Self {
            id: id.into(),
            role: Role::Assistant,
            text: SharedString::default(),
            body: Some(body),
            reasoning: None,
            tools: Rc::default(),
            thoughts_open: true,
            sources: Rc::default(),
            sources_open: false,
            files: Rc::default(),
            streaming: true,
            error: None,
        }
    }

    /// A transcript message from the server, ready to render.
    pub fn stored(message: &api::ChatMessage, cx: &mut App) -> Self {
        let MessageContent {
            text,
            reasoning,
            tools,
            sources,
            files,
        } = parts::read(message);
        if message.role == "user" {
            return Self::user(message.id.clone(), text, files);
        }
        let rendered = parts::render_citations(&text, &sources);
        let body = cx.new(|cx| TextViewState::markdown(&rendered, cx));
        Self {
            id: message.id.clone().into(),
            role: Role::Assistant,
            text: text.into(),
            body: Some(body),
            reasoning: (!reasoning.is_empty()).then(|| reasoning.into()),
            tools: Rc::new(tools),
            // Debug builds only: `DENI_AI_DEV_EXPAND` opens them for screenshots.
            thoughts_open: cfg!(debug_assertions) && std::env::var("DENI_AI_DEV_EXPAND").is_ok(),
            sources: Rc::new(sources),
            sources_open: cfg!(debug_assertions) && std::env::var("DENI_AI_DEV_EXPAND").is_ok(),
            files: Rc::default(),
            streaming: false,
            error: None,
        }
    }
}

fn ghost_icon(id: impl Into<ElementId>, icon: Lucide, p: Palette) -> Stateful<Div> {
    h_flex()
        .id(id)
        .size_8()
        .flex_shrink_0()
        .justify_center()
        .rounded(radius::BUTTON)
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent).text_color(p.foreground))
        .child(Icon::new(icon).size_3p5())
}

fn host_chip(
    id: impl Into<ElementId>,
    label: SharedString,
    url: String,
    p: Palette,
) -> impl IntoElement {
    // `ChainOfThoughtSearchResult`: secondary badge, 12px, Globe 12px.
    h_flex()
        .id(id)
        .gap_1()
        .px_2()
        .py_0p5()
        .rounded(px(6.))
        .bg(p.secondary)
        .text_xs()
        .line_height(px(16.))
        .text_color(p.secondary_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent))
        .child(Icon::new(Lucide::Globe).size_3())
        .child(div().max_w(px(220.)).truncate().child(label))
        .on_click(move |_, _, cx| cx.open_url(&url))
}

/// A step of the chain of thought: a 16px icon with a rail below it.
fn step(
    icon: Lucide,
    label: impl IntoElement,
    body: Option<AnyElement>,
    last: bool,
    p: Palette,
) -> impl IntoElement {
    h_flex()
        .items_start()
        .gap_2()
        .child(
            v_flex()
                .items_center()
                .h_full()
                .child(Icon::new(icon).size_4().text_color(p.muted_foreground))
                .when(!last, |this| {
                    this.child(div().mt_1().w(px(1.)).flex_1().min_h(px(8.)).bg(p.border))
                }),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1p5()
                .pb_3()
                .child(
                    div()
                        .text_sm()
                        .line_height(px(20.))
                        .text_color(p.foreground)
                        .child(label),
                )
                .children(body),
        )
}

fn tool_step(
    call: &ToolCall,
    message_id: &str,
    index: usize,
    last: bool,
    p: Palette,
) -> AnyElement {
    let (label, icon): (SharedString, Lucide) = match (&call.kind, call.state) {
        (ToolKind::Search, ToolState::Running) => ("検索中...".into(), Lucide::Globe),
        (ToolKind::Search, ToolState::Failed) => ("検索に失敗しました".into(), Lucide::Globe),
        (ToolKind::Search, ToolState::Done) => (
            format!("{}件見つかりました", call.results.len()).into(),
            Lucide::Globe,
        ),
        (ToolKind::Browse, ToolState::Running) => ("ページを開いています...".into(), Lucide::Globe),
        (ToolKind::Browse, ToolState::Failed) => ("ページを開けませんでした".into(), Lucide::Globe),
        (ToolKind::Browse, ToolState::Done) => ("ページを開きました".into(), Lucide::Globe),
        (ToolKind::Other(name), _) => (name.clone().into(), Lucide::Wrench),
    };
    let query = (call.kind == ToolKind::Search)
        .then(|| call.target.clone())
        .flatten()
        .map(|query| {
            div()
                .text_xs()
                .line_height(px(16.))
                .text_color(p.muted_foreground)
                .child(format!("「{query}」"))
                .into_any_element()
        });
    let chips = (!call.results.is_empty()).then(|| {
        h_flex()
            .flex_wrap()
            .gap_1p5()
            .children(call.results.iter().enumerate().map(|(n, result)| {
                let label: SharedString = if call.kind == ToolKind::Browse {
                    result
                        .title
                        .clone()
                        .unwrap_or_else(|| parts::host(&result.url))
                        .into()
                } else {
                    parts::host(&result.url).into()
                };
                host_chip(
                    ElementId::Name(format!("tool-{message_id}-{index}-{n}").into()),
                    label,
                    result.url.clone(),
                    p,
                )
            }))
            .into_any_element()
    });
    let body = match (query, chips) {
        (None, None) => None,
        (query, chips) => Some(
            v_flex()
                .gap_1p5()
                .children(query)
                .children(chips)
                .into_any_element(),
        ),
    };
    step(icon, label, body, last, p).into_any_element()
}

fn chain_of_thought(message: &Message, weak: &WeakEntity<Shell>, p: Palette) -> Option<AnyElement> {
    let thinking = message.streaming && message.text.is_empty();
    if message.reasoning.is_none() && message.tools.is_empty() && !thinking {
        return None;
    }
    let open = message.thoughts_open;
    let id = message.id.clone();
    let weak = weak.clone();
    let header = h_flex()
        .id(ElementId::Name(format!("thoughts-{id}").into()))
        .gap_2()
        .text_sm()
        .line_height(px(20.))
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.text_color(p.foreground))
        .child(Icon::new(Lucide::Brain).size_4())
        .child(if thinking {
            "考え中..."
        } else {
            "思考プロセス"
        })
        .child(
            Icon::new(Lucide::ChevronDown)
                .size_4()
                .when(open, |icon| icon.rotate(gpui_kit::percentage(0.5))),
        )
        .on_click({
            let id = id.clone();
            move |_, _, cx| {
                _ = weak.update(cx, |this, cx| {
                    this.toggle_message(&id, cx, |m| m.thoughts_open = !m.thoughts_open)
                });
            }
        });

    let mut steps: Vec<AnyElement> = Vec::new();
    let total = message.reasoning.is_some() as usize + message.tools.len();
    if let Some(reasoning) = &message.reasoning {
        let body = div()
            .text_xs()
            .line_height(px(18.))
            .text_color(p.muted_foreground)
            .child(reasoning.clone())
            .into_any_element();
        steps.push(step(Lucide::Dot, "推論", Some(body), total == 1, p).into_any_element());
    }
    for (index, call) in message.tools.iter().enumerate() {
        let position = steps.len() + 1;
        steps.push(tool_step(call, &id, index, position == total, p));
    }

    Some(
        v_flex()
            .child(header)
            .when(open && !steps.is_empty(), |this| {
                this.child(v_flex().mt_2().children(steps))
            })
            .into_any_element(),
    )
}

fn attachment_chips(files: &[Attachment], message_id: &str, p: Palette) -> impl IntoElement {
    h_flex()
        .flex_wrap()
        .justify_end()
        .gap_2()
        .children(files.iter().enumerate().map(|(index, file)| {
            let icon = if file.media_type.starts_with("image/") {
                Lucide::Image
            } else {
                Lucide::FileText
            };
            h_flex()
                .id(ElementId::Name(format!("file-{message_id}-{index}").into()))
                .gap_2()
                .px_3()
                .py_2()
                .rounded(radius::BUTTON)
                .border_1()
                .border_color(p.border)
                .bg(p.background.opacity(0.5))
                .text_sm()
                .line_height(px(20.))
                .child(Icon::new(icon).size_4().text_color(p.muted_foreground))
                .child(
                    div()
                        .max_w(px(220.))
                        .truncate()
                        .child(file.filename.clone()),
                )
        }))
}

pub fn render_message(message: &Message, weak: WeakEntity<Shell>, cx: &mut App) -> AnyElement {
    let p = Palette::current(cx);
    let id = message.id.clone();
    let row = h_flex()
        .id(ElementId::Name(format!("message-{id}").into()))
        .w_full()
        .justify_center()
        .px_4();
    let column = v_flex()
        .w_full()
        .max_w(px(CHAT_COLUMN))
        .px_4()
        .py_4()
        .gap_2();

    match message.role {
        Role::User => row
            .child(
                column
                    .items_end()
                    .when(!message.files.is_empty(), |this| {
                        this.child(attachment_chips(&message.files, &id, p))
                    })
                    .when(!message.text.is_empty(), |this| {
                        this.child(
                            div()
                                .max_w(relative(0.95))
                                .px_4()
                                .py_2p5()
                                .rounded(radius::SHEET)
                                .rounded_tr(px(8.))
                                .bg(p.secondary)
                                .text_color(p.secondary_foreground)
                                .text_size(px(15.))
                                .line_height(px(24.))
                                .child(message.text.clone()),
                        )
                    }),
            )
            .into_any_element(),
        Role::Assistant => {
            let thoughts = chain_of_thought(message, &weak, p);

            // Chat text is 15px with a 1.625 line height (`message.tsx`).
            let body = message.body.clone().map(|state| {
                div().text_size(px(15.)).line_height(relative(1.625)).child(
                    TextView::new(&state)
                        .selectable(true)
                        .stream_fade(true)
                        .inline_code_style(
                            StyleRefinement::default()
                                .rounded(px(6.))
                                .bg(p.muted)
                                .px(px(6.)),
                        ),
                )
            });

            let error = message.error.clone().map(|error| {
                div()
                    .px_3()
                    .py_2()
                    .rounded(px(14.))
                    .bg(gpui_kit::component::oklch(0.53, 0.2, 25.).opacity(0.1))
                    .text_sm()
                    .line_height(px(20.))
                    .text_color(gpui_kit::component::oklch(0.6, 0.2, 25.))
                    .child(error)
            });

            let actions = (!message.streaming && !message.text.is_empty()).then(|| {
                let copy_text = message.text.clone();
                h_flex().gap_1().child(
                    ghost_icon(
                        ElementId::Name(format!("copy-{id}").into()),
                        Lucide::Copy,
                        p,
                    )
                    .tooltip(|window, cx| Tooltip::new("コピー").build(window, cx))
                    .on_click(move |_, _, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy_text.to_string()))
                    }),
                )
            });

            let sources =
                (!message.sources.is_empty() && !message.streaming).then(|| {
                    let open = message.sources_open;
                    let weak = weak.clone();
                    let toggle_id = id.clone();
                    let list = message.sources.clone();
                    v_flex()
                        .mt_2()
                        .mb_4()
                        .child(
                            h_flex()
                                .id(ElementId::Name(format!("sources-{id}").into()))
                                .gap_1()
                                .text_xs()
                                .line_height(px(16.))
                                .text_color(p.primary)
                                .cursor_pointer()
                                .child(format!("ソース（{}）", list.len()))
                                .child(
                                    Icon::new(Lucide::ChevronDown)
                                        .size_3()
                                        .when(open, |icon| icon.rotate(gpui_kit::percentage(0.5))),
                                )
                                .on_click(move |_, _, cx| {
                                    _ = weak.update(cx, |this, cx| {
                                        this.toggle_message(&toggle_id, cx, |m| {
                                            m.sources_open = !m.sources_open
                                        })
                                    });
                                }),
                        )
                        .when(open, |this| {
                            this.child(v_flex().mt_3().gap_2().children(
                                list.iter().enumerate().map(|(index, source)| {
                                    let url = source.url.clone();
                                    let title = source
                                        .title
                                        .clone()
                                        .unwrap_or_else(|| parts::host(&source.url));
                                    h_flex()
                                        .id(ElementId::Name(format!("source-{id}-{index}").into()))
                                        .gap_2()
                                        .text_sm()
                                        .line_height(px(20.))
                                        .font_medium()
                                        .text_color(p.primary)
                                        .cursor_pointer()
                                        .child(Icon::new(Lucide::Book).size_4().flex_shrink_0())
                                        .child(div().truncate().child(title))
                                        .on_click(move |_, _, cx| cx.open_url(&url))
                                }),
                            ))
                        })
                });

            row.child(
                column
                    .text_color(p.foreground)
                    .children(thoughts)
                    .children(body)
                    .children(error)
                    .children(actions)
                    .children(sources),
            )
            .into_any_element()
        }
    }
}
