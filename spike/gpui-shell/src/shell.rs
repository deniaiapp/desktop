//! The chat shell, laid out like the web app's signed-in screen
//! (deni-ai-new `app-shell.tsx`, `app-sidebar.tsx`, `chat/home.tsx`,
//! `chat/composer.tsx`, `ai-elements/message.tsx`): an indigo window with a
//! full-height sidebar and a rounded paper sheet inset by 8px. There is no
//! separate title bar: the sheet's 48px header carries the window controls.

use std::rc::Rc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Icon, StyledExt as _, TitleBar, h_flex,
    input::{InputEvent, Textarea, TextareaState},
    message_scroller::{MessageScroller, MessageScrollerState},
    text::{TextView, TextViewState},
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::{Palette, radius};
use crate::conversation::{self, ChatGroup, ChatSummary};

/// `--sidebar-width` (272px) including the container's 8px padding.
const SIDEBAR_WIDTH: f32 = 272.;
/// The sheet's inset from the window (`m-2 ml-0`).
const FRAME: f32 = 8.;
/// Home column (`max-w-[46rem]`).
const HOME_COLUMN: f32 = 736.;
/// Conversation column (`max-w-4xl` with `p-4`).
const CHAT_COLUMN: f32 = 896.;
const HEADER_HEIGHT: f32 = 48.;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    User,
    Assistant,
}

#[derive(Clone)]
struct ChatMessage {
    id: u64,
    role: Role,
    text: SharedString,
    body: Option<Entity<TextViewState>>,
    reasoning: Option<SharedString>,
    reasoning_open: bool,
    sources_open: bool,
    streaming: bool,
    with_sources: bool,
}

#[derive(Default)]
struct StreamStats {
    chunks: u32,
    update_total: Duration,
    update_max: Duration,
}

pub struct Shell {
    chats: Vec<ChatSummary>,
    active_chat: Option<u64>,
    messages: Vec<ChatMessage>,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    composer_focused: bool,
    sidebar_open: bool,
    announcement_open: bool,
    next_id: u64,
    prompt_index: usize,
    web_search: bool,
    chunk_interval: Duration,
    stream_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("何でも聞いてください...")
        });
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));

        let mut subscriptions = vec![
            crate::theme::follow_appearance(window, cx),
            cx.observe(&scroller, |_, _, cx| cx.notify()),
        ];
        subscriptions.push(
            cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
                match event {
                    // Shift+Enter inserts a newline. While an IME composition is
                    // open the platform consumes Enter to commit it.
                    InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                    InputEvent::Focus => {
                        this.composer_focused = true;
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        this.composer_focused = false;
                        cx.notify();
                    }
                    _ => {}
                }
            }),
        );

        let chunk_interval = std::env::var("DENI_SPIKE_CHUNK_MS")
            .ok()
            .and_then(|value| value.parse().ok())
            .map(Duration::from_millis)
            .unwrap_or(Duration::from_millis(30));

        let mut shell = Self {
            chats: conversation::sample_chats(),
            active_chat: None,
            messages: Vec::new(),
            scroller,
            composer,
            composer_focused: false,
            sidebar_open: true,
            announcement_open: true,
            next_id: 1,
            prompt_index: 0,
            web_search: true,
            chunk_interval,
            stream_task: None,
            _subscriptions: subscriptions,
        };

        let preload = std::env::var("DENI_SPIKE_MESSAGES")
            .ok()
            .and_then(|value| value.parse::<usize>().ok())
            .unwrap_or(6);
        shell.preload(preload, cx);
        if std::env::var("DENI_SPIKE_AUTOSEND").is_ok() {
            shell.send(window, cx);
        }
        shell
    }

    fn next_id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    fn preload(&mut self, count: usize, cx: &mut Context<Self>) {
        if count == 0 {
            return;
        }
        let started = Instant::now();
        let reply = conversation::render_citations(conversation::REPLY);
        for index in 0..count {
            let id = self.next_id();
            if index % 2 == 0 {
                let prompt = conversation::PROMPTS[(index / 2) % conversation::PROMPTS.len()];
                self.messages.push(user_message(id, prompt.into()));
            } else {
                let body = cx.new(|cx| TextViewState::markdown(&reply, cx));
                self.observe_body(id, &body, cx);
                self.messages.push(assistant_message(id, body, false));
            }
        }
        self.active_chat = self.chats.get(1).map(|chat| chat.id);
        let total = self.messages.len();
        self.scroller.update(cx, |state, cx| state.reset(total, cx));
        eprintln!(
            "[spike] preloaded {count} messages in {:?}",
            started.elapsed()
        );
    }

    fn observe_body(&mut self, id: u64, body: &Entity<TextViewState>, cx: &mut Context<Self>) {
        let subscription = cx.observe(body, move |this, _, cx| {
            if let Some(index) = this.messages.iter().position(|message| message.id == id) {
                this.scroller.update(cx, |state, cx| {
                    _ = state.remeasure_items(index..index + 1, cx);
                });
            }
        });
        self._subscriptions.push(subscription);
    }

    fn is_streaming(&self) -> bool {
        self.stream_task.is_some()
    }

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_streaming() {
            return;
        }
        let mut text = self.composer.read(cx).value();
        if text.trim().is_empty() {
            text = conversation::PROMPTS[self.prompt_index % conversation::PROMPTS.len()].into();
            self.prompt_index += 1;
        }
        self.composer
            .update(cx, |state, cx| state.set_value("", window, cx));
        if self.active_chat.is_none() {
            self.active_chat = self.chats.get(1).map(|chat| chat.id);
        }

        let user_id = self.next_id();
        self.messages.push(user_message(user_id, text));
        let assistant_id = self.next_id();
        let body = cx.new(|cx| TextViewState::markdown("", cx));
        self.observe_body(assistant_id, &body, cx);
        self.messages
            .push(assistant_message(assistant_id, body.clone(), true));
        let total = self.messages.len();
        self.scroller.update(cx, |state, cx| {
            if state.item_count() + 2 == total {
                _ = state.append(2, cx);
            } else {
                state.reset(total, cx);
            }
            state.scroll_to_end(cx);
        });
        cx.notify();

        let interval = self.chunk_interval;
        self.stream_task = Some(cx.spawn(async move |this, cx| {
            let mut raw = String::new();
            let mut stats = StreamStats::default();
            for chunk in conversation::chunks(conversation::REPLY) {
                cx.background_executor().timer(interval).await;
                raw.push_str(&chunk);
                let rendered = conversation::render_citations(&raw);
                let keep_going = this
                    .update(cx, |this, cx| {
                        if this.stream_task.is_none() {
                            return false;
                        }
                        let started = Instant::now();
                        body.update(cx, |state, cx| state.set_text(&rendered, cx));
                        let elapsed = started.elapsed();
                        stats.chunks += 1;
                        stats.update_total += elapsed;
                        stats.update_max = stats.update_max.max(elapsed);
                        if stats.chunks == 4
                            && let Some(message) =
                                this.messages.iter_mut().find(|m| m.id == assistant_id)
                        {
                            message.reasoning_open = false;
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
            if stats.chunks > 0 {
                eprintln!(
                    "[spike] streamed {} chunks: avg update {:?}, max {:?}",
                    stats.chunks,
                    stats.update_total / stats.chunks,
                    stats.update_max
                );
            }
            _ = this.update(cx, |this, cx| this.finish_stream(assistant_id, cx));
        }));
    }

    fn finish_stream(&mut self, id: u64, cx: &mut Context<Self>) {
        if let Some(message) = self.messages.iter_mut().find(|message| message.id == id) {
            message.streaming = false;
            message.with_sources = true;
            message.reasoning_open = false;
        }
        self.stream_task = None;
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        self.stream_task = None;
        if let Some(message) = self
            .messages
            .iter_mut()
            .rev()
            .find(|m| m.role == Role::Assistant)
        {
            message.streaming = false;
            message.reasoning_open = false;
        }
        cx.notify();
    }

    fn update_message(
        &mut self,
        id: u64,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut ChatMessage),
    ) {
        if let Some(index) = self.messages.iter().position(|message| message.id == id) {
            edit(&mut self.messages[index]);
            self.scroller.update(cx, |state, cx| {
                _ = state.remeasure_items(index..index + 1, cx);
            });
            cx.notify();
        }
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stream_task = None;
        self.messages.clear();
        self.active_chat = None;
        self.scroller.update(cx, |state, cx| state.reset(0, cx));
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    // ---- Sidebar -------------------------------------------------------

    fn render_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let brand = h_flex()
            .id("brand")
            .h_8()
            .px_1p5()
            .gap_2()
            .rounded(radius::SIDEBAR_INNER)
            .window_control_area(WindowControlArea::Drag)
            .child(
                svg()
                    .path(crate::LOGO_PATH)
                    .size_6()
                    .text_color(p.sidebar_foreground),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_semibold()
                    .text_color(p.sidebar_foreground)
                    .child("Deni AI"),
            )
            .child(
                div()
                    .px_1p5()
                    .rounded(radius::BADGE)
                    .border_1()
                    .border_color(p.sidebar_border)
                    .text_xs()
                    .line_height(px(20.))
                    .font_medium()
                    .text_color(p.island_muted_foreground)
                    .child("ベータ"),
            );

        let mode_item = |id: &'static str, icon: Lucide, label: &'static str, active: bool| {
            h_flex()
                .id(id)
                .h_8()
                .flex_1()
                .gap_1p5()
                .justify_center()
                .rounded(radius::SIDEBAR_INNER)
                .text_sm()
                .line_height(px(20.))
                .font_medium()
                .cursor_pointer()
                .map(|this| {
                    if active {
                        this.bg(p.sidebar_primary)
                            .text_color(p.sidebar_primary_foreground)
                            .shadow(p.shadow_xs())
                    } else {
                        this.text_color(p.sidebar_foreground.opacity(0.8))
                            .hover(|style| style.bg(p.sidebar_accent))
                    }
                })
                .child(Icon::new(icon).size_4())
                .child(label)
        };
        let mode_switch = h_flex()
            .gap_1()
            .p_1()
            .rounded(radius::SIDEBAR_ITEM)
            .bg(p.switch_track)
            .border_1()
            .border_color(p.sidebar_border)
            .child(mode_item(
                "mode-chat",
                Lucide::MessageSquare,
                "チャット",
                true,
            ))
            .child(mode_item("mode-run", Lucide::Bot, "Run", false));

        let new_chat = h_flex()
            .id("new-chat")
            .h_9()
            .w_full()
            .px_3()
            .gap_2()
            .rounded(radius::BUTTON)
            .bg(p.island_primary)
            .text_color(p.island_primary_foreground)
            .text_sm()
            .line_height(px(20.))
            .font_medium()
            .cursor_pointer()
            .hover(|style| style.bg(p.island_primary.opacity(0.9)))
            .child(Icon::new(Lucide::Plus).size_4())
            .child(div().flex_1().child("新しいチャット"))
            .child(kbd("Ctrl+N", p.island_primary_foreground.opacity(0.7)))
            .on_click(cx.listener(|this, _, window, cx| this.new_chat(window, cx)));

        let nav = v_flex()
            .mt_1()
            .gap_0p5()
            .child(sidebar_row(
                "nav-search",
                Some(Lucide::MessageSquare),
                "チャット検索",
                false,
                p,
            ))
            .child(sidebar_row(
                "nav-compare",
                Some(Lucide::GitCompareArrows),
                "モデルを比較する",
                false,
                p,
            ))
            .child(sidebar_row(
                "nav-projects",
                Some(Lucide::FolderClosed),
                "プロジェクト",
                false,
                p,
            ));

        let mut history = v_flex()
            .id("history")
            .flex_1()
            .min_h_0()
            .px_1()
            .overflow_y_scroll();
        let mut first = true;
        for group in ChatGroup::ALL {
            let items: Vec<_> = self
                .chats
                .iter()
                .filter(|chat| chat.group == group)
                .collect();
            if items.is_empty() {
                continue;
            }
            let mut section = v_flex().when(!first, |this| this.mt_4()).child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .line_height(px(16.))
                    .font_medium()
                    .text_color(p.island_muted_foreground)
                    .child(group.label()),
            );
            for chat in items {
                let id = chat.id;
                let pinned = group == ChatGroup::Pinned;
                section = section.child(
                    sidebar_row(
                        ("chat", id),
                        None,
                        chat.title.clone(),
                        self.active_chat == Some(id),
                        p,
                    )
                    .when(pinned, |this| {
                        this.child(
                            Icon::new(Lucide::Pin)
                                .size_3p5()
                                .text_color(p.island_muted_foreground),
                        )
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.active_chat = Some(id);
                        cx.notify();
                    })),
                );
            }
            history = history.child(section);
            first = false;
        }

        let footer = div()
            .px_1()
            .pt_2()
            .border_t_1()
            .border_color(p.sidebar_border)
            .child(
                h_flex()
                    .id("account")
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .rounded(radius::SIDEBAR_ITEM)
                    .cursor_pointer()
                    .hover(|style| style.bg(p.sidebar_accent))
                    .child(
                        div()
                            .size_8()
                            .flex()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(p.island_primary)
                            .text_color(p.island_primary_foreground)
                            .text_sm()
                            .line_height(px(20.))
                            .font_medium()
                            .child("R"),
                    )
                    .child(
                        div()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(p.sidebar_foreground)
                            .child("rai"),
                    ),
            );

        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .p_2()
            .child(
                v_flex()
                    .size_full()
                    .px_1()
                    .pt_3()
                    .pb_2()
                    .child(
                        v_flex()
                            .px_1()
                            .pt_2()
                            .pb_2()
                            .gap_3()
                            .child(brand)
                            .child(mode_switch)
                            .child(v_flex().child(new_chat).child(nav)),
                    )
                    .child(history)
                    .child(footer),
            )
    }

    // ---- Sheet -----------------------------------------------------------

    fn render_header(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let announcement = self.announcement_open.then(|| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .text_sm()
                .line_height(px(20.))
                .child(
                    Icon::new(Lucide::CodeXml)
                        .size_4()
                        .text_color(p.muted_foreground),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(p.muted_foreground)
                        .child("Flixa - 低コストで高性能なコーディングエージェント"),
                )
                .child(
                    h_flex()
                        .id("announcement-link")
                        .gap_1()
                        .flex_shrink_0()
                        .font_medium()
                        .text_color(p.primary)
                        .cursor_pointer()
                        .child("ダウンロード")
                        .child(Icon::new(Lucide::ArrowRight).size_3())
                        .on_click(|_, _, cx| cx.open_url("https://flixa.engineer")),
                )
                .child(div().flex_1())
                .child(
                    ghost_icon("announcement-close", Lucide::X, 24., 14., p).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.announcement_open = false;
                            cx.notify();
                        },
                    )),
                )
        });

        // GPUI clips children to a rectangle, not to the sheet's rounded
        // corners, so the header rounds its own top corners. The window
        // controls sit 4px down and 8px in, where the 18px corner has already
        // curved away (3px at 8px in), so their hover fill stays inside it.
        TitleBar::new()
            .h(px(HEADER_HEIGHT))
            .rounded_tl(radius::SHEET)
            .rounded_tr(radius::SHEET)
            .pt(px(4.))
            .pr(px(8.))
            .bg(p.background)
            .border_color(p.border)
            .child(
                h_flex()
                    .size_full()
                    .px_4()
                    .gap_2()
                    .child(
                        ghost_icon("toggle-sidebar", Lucide::PanelLeft, 32., 16., p)
                            .ml(px(-4.))
                            .tooltip(|window, cx| {
                                Tooltip::new("サイドバーを切り替え").build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_open = !this.sidebar_open;
                                cx.notify();
                            })),
                    )
                    .children(announcement),
            )
    }

    fn render_home(&self, p: Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .px_6()
            .py_4()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(HOME_COLUMN))
                    .gap_8()
                    .py_6()
                    .child(
                        // 36px semibold, leading 1.1, tracking -0.035em (`chat/home.tsx`).
                        div()
                            .font_family(crate::fonts::DISPLAY)
                            .text_size(px(36.))
                            .line_height(relative(1.1))
                            .font_semibold()
                            .text_color(p.foreground)
                            .child(crate::tracked_text::TrackedText::new(
                                "greeting",
                                "今、何を考えていますか？",
                                -0.035,
                            )),
                    )
                    .child(self.render_composer(p, true, window, cx)),
            )
            .into_any_element()
    }

    fn render_conversation(
        &self,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let messages: Rc<Vec<ChatMessage>> = Rc::new(self.messages.clone());
        let weak = cx.entity().downgrade();
        v_flex()
            .flex_1()
            .min_h_0()
            .child(
                MessageScroller::new(
                    "conversation",
                    self.scroller.clone(),
                    move |index, _, cx| render_message(&messages[index], weak.clone(), cx),
                )
                .with_bottom_fade(p.background)
                .with_jump_button_label("最新へ")
                .flex_1(),
            )
            .child(
                h_flex().w_full().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(CHAT_COLUMN))
                        .px_4()
                        .pb_4()
                        .child(self.render_composer(p, false, window, cx)),
                ),
            )
            .into_any_element()
    }

    fn render_composer(
        &self,
        p: Palette,
        home: bool,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let streaming = self.is_streaming();
        let send = h_flex()
            .id("send")
            .size_8()
            .flex_shrink_0()
            .justify_center()
            .rounded(radius::BUTTON)
            .bg(p.primary)
            .text_color(p.primary_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(p.primary.opacity(0.9)))
            .child(
                Icon::new(if streaming {
                    Lucide::Square
                } else {
                    Lucide::CornerDownLeft
                })
                .size_4(),
            )
            .tooltip(move |window, cx| {
                Tooltip::new(if streaming { "停止" } else { "送信" }).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if streaming {
                    this.stop(cx);
                } else {
                    this.send(window, cx);
                }
            }));

        let main_row = h_flex()
            .items_center()
            .gap_1()
            .p_2()
            .child(
                ghost_icon("attach", Lucide::Plus, 32., 16., p)
                    .tooltip(|window, cx| Tooltip::new("写真やファイルを追加").build(window, cx)),
            )
            .child(
                div().flex_1().min_w_0().px_1().child(
                    Textarea::new(&self.composer)
                        .appearance(false)
                        .aria_label("メッセージ"),
                ),
            )
            .child(
                ghost_icon("voice", Lucide::Mic, 32., 16., p)
                    .tooltip(|window, cx| Tooltip::new("音声入力").build(window, cx)),
            )
            .child(send);

        let web_search = self.web_search;
        let tools_row = (self.composer_focused || !home).then(|| {
            h_flex()
                .flex_wrap()
                .gap_1()
                .px_3()
                .pb_3()
                .when(web_search, |this| {
                    this.child(
                        h_flex()
                            .id("search-chip")
                            .size_8()
                            .justify_center()
                            .rounded(radius::BUTTON)
                            .bg(gpui_kit::hsla(240. / 360., 0.04, 0.16, 1.))
                            .text_color(gpui_kit::white())
                            .cursor_pointer()
                            .child(Icon::new(Lucide::Globe).size_3p5())
                            .tooltip(|window, cx| Tooltip::new("検索").build(window, cx))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.web_search = false;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    h_flex()
                        .id("model-picker")
                        .h_8()
                        .px_2()
                        .gap_1p5()
                        .rounded(radius::BUTTON)
                        .when(p.is_dark(), |this| this.bg(p.input.opacity(0.3)))
                        .text_sm()
                        .line_height(px(20.))
                        .font_medium()
                        .text_color(p.muted_foreground)
                        .cursor_pointer()
                        .hover(|style| style.bg(p.accent).text_color(p.foreground))
                        .child(Icon::new(Lucide::Bot).size_4())
                        .child("Claude Opus 5.5")
                        .child(
                            Icon::new(Lucide::ChevronDown)
                                .size_3()
                                .text_color(p.muted_foreground.opacity(0.5)),
                        ),
                )
                .child(
                    h_flex()
                        .id("effort")
                        .h_8()
                        .px_3()
                        .gap_1p5()
                        .rounded(radius::BUTTON)
                        .text_sm()
                        .line_height(px(20.))
                        .font_medium()
                        .text_color(p.muted_foreground)
                        .cursor_pointer()
                        .hover(|style| style.bg(p.accent).text_color(p.foreground))
                        .child(Icon::new(Lucide::Brain).size_4())
                        .child("高")
                        .child(
                            Icon::new(Lucide::ChevronDown)
                                .size_4()
                                .text_color(p.muted_foreground.opacity(0.5)),
                        ),
                )
        });

        let project_row = home.then(|| {
            h_flex()
                .gap_2()
                .px_2()
                .py_2()
                .border_t_1()
                .border_color(p.border)
                .child(
                    h_flex()
                        .id("project-select")
                        .h_8()
                        .min_w(px(176.))
                        .px_2()
                        .gap_2()
                        .rounded(radius::BUTTON)
                        .border_1()
                        .border_color(p.border)
                        .text_sm()
                        .line_height(px(20.))
                        .text_color(p.foreground)
                        .cursor_pointer()
                        .child(
                            Icon::new(Lucide::FolderKanban)
                                .size_3p5()
                                .text_color(p.muted_foreground),
                        )
                        .child(div().flex_1().child("プロジェクトなし"))
                        .child(
                            Icon::new(Lucide::ChevronDown)
                                .size_3p5()
                                .text_color(p.muted_foreground),
                        ),
                )
                .child(
                    h_flex()
                        .id("project-new")
                        .h_8()
                        .px_2p5()
                        .gap_1()
                        .rounded(radius::BUTTON)
                        .border_1()
                        .border_color(p.border)
                        .text_sm()
                        .line_height(px(20.))
                        .text_color(p.foreground)
                        .cursor_pointer()
                        .hover(|style| style.bg(p.accent))
                        .child(Icon::new(Lucide::Plus).size_3p5())
                        .child("新規"),
                )
        });

        v_flex()
            .w_full()
            .rounded(radius::COMPOSER)
            .border_1()
            .border_color(if self.composer_focused {
                p.ring
            } else {
                p.border
            })
            .bg(p.card)
            .shadow(p.shadow_md())
            .overflow_hidden()
            .child(main_row)
            .children(tools_row)
            .children(project_row)
    }
}

// ---- Shared pieces ---------------------------------------------------------

/// A 36px sidebar row: icon, label, rounded 14px; the active row gets the
/// accent fill and the amber bar on its left edge.
fn sidebar_row(
    id: impl Into<ElementId>,
    icon: Option<Lucide>,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .relative()
        .h_9()
        .px_3()
        .gap_2()
        .rounded(radius::SIDEBAR_ITEM)
        .text_sm()
        .line_height(px(20.))
        .text_color(p.sidebar_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.sidebar_accent))
        .when(active, |this| {
            this.bg(p.sidebar_accent)
                .font_medium()
                .text_color(p.sidebar_accent_foreground)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_2()
                        .bottom_2()
                        .w(px(3.))
                        .rounded_full()
                        .bg(p.sidebar_primary),
                )
        })
        .children(icon.map(|icon| Icon::new(icon).size_4()))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}

fn kbd(label: &'static str, color: Hsla) -> impl IntoElement {
    div()
        .text_xs()
        .line_height(px(16.))
        .text_color(color)
        .child(label)
}

fn ghost_icon(
    id: &'static str,
    icon: Lucide,
    size: f32,
    icon_size: f32,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .rounded(radius::BUTTON)
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent).text_color(p.foreground))
        .child(Icon::new(icon).size(px(icon_size)))
}

fn user_message(id: u64, text: SharedString) -> ChatMessage {
    ChatMessage {
        id,
        role: Role::User,
        text,
        body: None,
        reasoning: None,
        reasoning_open: false,
        sources_open: false,
        streaming: false,
        with_sources: false,
    }
}

fn assistant_message(id: u64, body: Entity<TextViewState>, streaming: bool) -> ChatMessage {
    ChatMessage {
        id,
        role: Role::Assistant,
        text: conversation::REPLY.into(),
        body: Some(body),
        reasoning: Some(conversation::REASONING.into()),
        reasoning_open: streaming,
        sources_open: false,
        streaming,
        with_sources: !streaming,
    }
}

fn render_message(message: &ChatMessage, weak: WeakEntity<Shell>, cx: &mut App) -> AnyElement {
    let p = Palette::current(cx);
    let row = h_flex()
        .id(("message", message.id))
        .w_full()
        .justify_center()
        .px_4();
    // `max-w-4xl p-4` column, then `p-4` content with 32px between groups.
    let column = v_flex()
        .w_full()
        .max_w(px(CHAT_COLUMN))
        .px_4()
        .py_4()
        .gap_2();

    match message.role {
        Role::User => row
            .child(
                column.items_end().child(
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
                ),
            )
            .into_any_element(),
        Role::Assistant => {
            let id = message.id;
            let reasoning = message.reasoning.clone().map(|text| {
                let open = message.reasoning_open;
                let weak = weak.clone();
                v_flex()
                    .child(
                        h_flex()
                            .id(("reasoning-toggle", id))
                            .gap_2()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(p.muted_foreground)
                            .cursor_pointer()
                            .hover(|style| style.text_color(p.foreground))
                            .child(Icon::new(Lucide::Brain).size_4())
                            .child(if message.streaming && open {
                                "考え中..."
                            } else {
                                "思考プロセス"
                            })
                            .child(
                                Icon::new(Lucide::ChevronDown)
                                    .size_4()
                                    .when(open, |icon| icon.rotate(gpui_kit::percentage(0.5))),
                            )
                            .on_click(move |_, _, cx| {
                                _ = weak.update(cx, |this, cx| {
                                    this.update_message(id, cx, |m| {
                                        m.reasoning_open = !m.reasoning_open
                                    })
                                });
                            }),
                    )
                    .when(open, |this| {
                        this.child(
                            h_flex()
                                .mt_2()
                                .gap_2()
                                .items_start()
                                .child(
                                    div()
                                        .mt(px(7.))
                                        .size_1p5()
                                        .rounded_full()
                                        .bg(p.muted_foreground),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_sm()
                                        .line_height(px(20.))
                                        .text_color(p.muted_foreground)
                                        .child(text),
                                ),
                        )
                    })
            });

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

            let actions = (!message.streaming).then(|| {
                let copy_text = message.text.clone();
                h_flex()
                    .gap_1()
                    .child(
                        ghost_icon_dyn(("retry", id), Lucide::RefreshCcw, p)
                            .tooltip(|window, cx| Tooltip::new("再試行").build(window, cx)),
                    )
                    .child(
                        ghost_icon_dyn(("copy", id), Lucide::Copy, p)
                            .tooltip(|window, cx| Tooltip::new("コピー").build(window, cx))
                            .on_click(move |_, _, cx| {
                                cx.write_to_clipboard(ClipboardItem::new_string(
                                    copy_text.to_string(),
                                ))
                            }),
                    )
            });

            let sources = message.with_sources.then(|| {
                let open = message.sources_open;
                let weak = weak.clone();
                v_flex()
                    .mt_2()
                    .mb_4()
                    .child(
                        h_flex()
                            .id(("sources-toggle", id))
                            .gap_1()
                            .text_xs()
                            .line_height(px(16.))
                            .text_color(p.primary)
                            .cursor_pointer()
                            .child("ソース")
                            .child(
                                Icon::new(Lucide::ChevronDown)
                                    .size_3()
                                    .when(open, |icon| icon.rotate(gpui_kit::percentage(0.5))),
                            )
                            .on_click(move |_, _, cx| {
                                _ = weak.update(cx, |this, cx| {
                                    this.update_message(id, cx, |m| {
                                        m.sources_open = !m.sources_open
                                    })
                                });
                            }),
                    )
                    .when(open, |this| {
                        this.child(
                            v_flex().mt_3().gap_2().children(
                                conversation::SOURCES
                                    .iter()
                                    .enumerate()
                                    .map(|(index, source)| {
                                        let url = source.url;
                                        h_flex()
                                            .id(("source", id * 100 + index as u64))
                                            .gap_2()
                                            .text_sm()
                                            .line_height(px(20.))
                                            .font_medium()
                                            .text_color(p.primary)
                                            .cursor_pointer()
                                            .child(Icon::new(Lucide::Book).size_4())
                                            .child(source.title)
                                            .on_click(move |_, _, cx| cx.open_url(url))
                                    }),
                            ),
                        )
                    })
            });

            row.child(
                column
                    .text_color(p.foreground)
                    .children(reasoning)
                    .children(body)
                    .children(actions)
                    .children(sources),
            )
            .into_any_element()
        }
    }
}

fn ghost_icon_dyn(id: impl Into<ElementId>, icon: Lucide, p: Palette) -> Stateful<Div> {
    h_flex()
        .id(id)
        .size_8()
        .justify_center()
        .rounded(radius::BUTTON)
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent).text_color(p.foreground))
        .child(Icon::new(icon).size_3p5())
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let body = if self.messages.is_empty() {
            self.render_home(p, window, cx)
        } else {
            self.render_conversation(p, window, cx)
        };
        let _ = cx.theme();
        h_flex()
            .size_full()
            .bg(p.sidebar)
            .font(crate::fonts::with_fallbacks(cx.theme().font_family.clone()))
            .when(self.sidebar_open, |this| {
                this.child(self.render_sidebar(p, cx))
            })
            .child(
                // The indigo frame is padding on this wrapper, so the sheet
                // inside fills the rest exactly (`m-2 ml-0` on the web).
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pt(px(FRAME))
                    .pr(px(FRAME))
                    .pb(px(FRAME))
                    .when(!self.sidebar_open, |this| this.pl(px(FRAME)))
                    .child(
                        v_flex()
                            .size_full()
                            .rounded(radius::SHEET)
                            .shadow(p.shadow_sm())
                            .overflow_hidden()
                            .bg(p.background)
                            .text_color(p.foreground)
                            .child(self.render_header(p, cx))
                            .child(body),
                    ),
            )
    }
}
