//! Response style and saved memories (`settings/memory.tsx`).

use deni_api::ApiError;
use deni_api::types::{Memory, MemoryItem, MemoryProfile};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, h_flex,
    input::{InputEvent, InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::{msg, tr};
use crate::palette::Palette;
use crate::shell::dialogs::text_input;
use crate::store::{api, request};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

const INSTRUCTIONS_LIMIT: usize = 4000;
const MEMORY_LIMIT: usize = 240;

enum Status {
    Loading,
    Failed,
    Ready,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    All,
    Auto,
    Manual,
}

pub struct Personalize {
    status: Status,
    profile: MemoryProfile,
    items: Vec<MemoryItem>,
    instructions: Entity<TextareaState>,
    new_memory: Entity<InputState>,
    query: Entity<InputState>,
    source: Source,
    saving: bool,
    adding: bool,
    removing: bool,
    _subscriptions: Vec<Subscription>,
}

struct Group {
    label: &'static str,
    value: fn(&mut MemoryProfile) -> &mut String,
    /// Value, name, what it means.
    options: [(&'static str, &'static str, &'static str); 3],
}

const GROUPS: [Group; 4] = [
    Group {
        label: msg("Tone"),
        value: |profile| &mut profile.tone,
        options: [
            ("concise", msg("Concise"), msg("Short and direct replies")),
            (
                "balanced",
                msg("Balanced"),
                msg("A practical mix of brevity and detail"),
            ),
            (
                "detailed",
                msg("Detailed"),
                msg("More explanation and extra context"),
            ),
        ],
    },
    Group {
        label: msg("Friendliness"),
        value: |profile| &mut profile.friendliness,
        options: [
            (
                "neutral",
                msg("Neutral"),
                msg("More matter-of-fact and restrained"),
            ),
            (
                "friendly",
                msg("Friendly"),
                msg("Approachable without being overly casual"),
            ),
            (
                "very-friendly",
                msg("Very friendly"),
                msg("More upbeat and personable"),
            ),
        ],
    },
    Group {
        label: msg("Warmth"),
        value: |profile| &mut profile.warmth,
        options: [
            ("neutral", msg("Neutral"), msg("Low emotional color")),
            ("warm", msg("Warm"), msg("Supportive and human")),
            (
                "very-warm",
                msg("Very warm"),
                msg("Extra empathetic and soft"),
            ),
        ],
    },
    Group {
        label: msg("Emoji"),
        value: |profile| &mut profile.emoji_style,
        options: [
            ("none", msg("None"), msg("Never use emoji")),
            ("light", msg("Light"), msg("Use emoji occasionally")),
            ("expressive", msg("Expressive"), msg("Emoji are welcome")),
        ],
    },
];

impl Personalize {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let instructions = cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 16));
        let new_memory = text_input(
            "",
            tr("Add something Deni should remember about you"),
            window,
            cx,
        );
        let query = text_input("", tr("Search memories"), window, cx);
        let subscriptions = vec![
            cx.subscribe_in(
                &new_memory,
                window,
                |this, _, event, window, cx| match event {
                    InputEvent::PressEnter { .. } => this.add(window, cx),
                    _ => cx.notify(),
                },
            ),
            cx.observe(&query, |_, _, cx| cx.notify()),
            cx.observe(&instructions, |_, _, cx| cx.notify()),
        ];
        let page = Self {
            status: Status::Loading,
            profile: MemoryProfile::default(),
            items: Vec::new(),
            instructions,
            new_memory,
            query,
            source: Source::All,
            saving: false,
            adding: false,
            removing: false,
            _subscriptions: subscriptions,
        };
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.memory().await },
            |this, result, window, cx| {
                match result {
                    Ok(memory) => {
                        let text = memory.profile.instructions.clone();
                        this.instructions
                            .update(cx, |input, cx| input.set_value(text, window, cx));
                        this.profile = memory.profile;
                        this.items = memory.items;
                        this.status = Status::Ready;
                    }
                    Err(_) => this.status = Status::Failed,
                }
                cx.notify();
            },
        );
        page
    }

    /// Saves the profile. `notice`: the Save button was pressed; the choices
    /// save themselves quietly.
    fn save(&mut self, notice: bool, window: &mut Window, cx: &mut Context<Self>) {
        if notice {
            self.profile.instructions = self
                .instructions
                .read(cx)
                .value()
                .chars()
                .take(INSTRUCTIONS_LIMIT)
                .collect();
        }
        self.saving = true;
        cx.notify();
        let (api, profile) = (api(cx), self.profile.clone());
        request(
            window,
            cx,
            async move { api.save_memory_profile(&profile).await },
            move |this, result, window, cx| {
                this.saving = false;
                cx.notify();
                match result {
                    Ok(_) if notice => ui::success(tr("Personalization saved."), window, cx),
                    Ok(_) => {}
                    Err(error) => ui::error(
                        failure(&error, "Failed to save personalization."),
                        window,
                        cx,
                    ),
                }
            },
        );
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let content: String = self
            .new_memory
            .read(cx)
            .value()
            .trim()
            .chars()
            .take(MEMORY_LIMIT)
            .collect();
        if content.is_empty() || self.adding {
            return;
        }
        self.adding = true;
        cx.notify();
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.add_memory(&content).await },
            |this, result, window, cx| {
                this.adding = false;
                if result.is_ok() {
                    this.new_memory
                        .update(cx, |input, cx| input.set_value("", window, cx));
                }
                this.took(
                    result,
                    tr("Memory added."),
                    "Failed to add memory.",
                    window,
                    cx,
                );
            },
        );
    }

    fn remove(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.removing = true;
        cx.notify();
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.delete_memory(&id).await },
            |this, result, window, cx| {
                this.removing = false;
                this.took(
                    result,
                    tr("Memory removed."),
                    "Failed to remove memory.",
                    window,
                    cx,
                );
            },
        );
    }

    fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.removing = true;
        cx.notify();
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.clear_memory().await },
            |this, result, window, cx| {
                this.removing = false;
                this.took(
                    result,
                    tr("All saved memories cleared."),
                    "Failed to clear memories.",
                    window,
                    cx,
                );
            },
        );
    }

    /// The list after a change; the profile here may be ahead of the server's.
    fn took(
        &mut self,
        result: Result<Memory, ApiError>,
        done: SharedString,
        failed: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match result {
            Ok(memory) => {
                self.items = memory.items;
                ui::success(done, window, cx);
            }
            Err(error) => ui::error(failure(&error, failed), window, cx),
        }
        cx.notify();
    }

    fn render_style(&self, window: &Window, p: Palette, cx: &mut Context<Self>) -> Div {
        let card = ui::card(p)
            .p_6()
            .gap_6()
            .child(div().text_16().medium().child(tr("Response Style")));
        match self.status {
            Status::Loading => return card.child(ui::loading(p)),
            Status::Failed => {
                return card.child(ui::note(tr("Unable to load personalization right now."), p));
            }
            Status::Ready => {}
        }
        let mut profile = self.profile.clone();
        let groups: Vec<_> =
            GROUPS
                .iter()
                .map(|group| {
                    let current = (group.value)(&mut profile).clone();
                    v_flex()
                        .gap_2()
                        .child(div().text_14().medium().child(tr(group.label)))
                        .child(div().grid().grid_cols(3).gap_2().children(
                            group.options.iter().map(|&(value, label, description)| {
                                let selected = current == value;
                                ui::choice_card(
                                    ui::id(group.label, value),
                                    selected,
                                    tr(label),
                                    Some(tr(description)),
                                    p,
                                )
                                .rounded(p.r_xl())
                                .on_click(cx.listener(
                                    move |this, _, window, cx| {
                                        let field = (group.value)(&mut this.profile);
                                        if field != value {
                                            *field = value.to_string();
                                            this.save(false, window, cx);
                                        }
                                    },
                                ))
                            }),
                        ))
                })
                .collect();
        let weak = cx.weak_entity();
        card.children(groups)
            .child(ui::field(
                tr("Instructions"),
                ui::textarea(&self.instructions, tr("Instructions"), window, cx)
                    .relative()
                    // The library keeps its own placeholders on one line.
                    .when(self.instructions.read(cx).value().is_empty(), |this| {
                        this.child(
                            div()
                                .absolute()
                                .inset_0()
                                .px(px(12.))
                                .py(px(12.))
                                .text_14()
                                .text_color(p.muted_foreground)
                                .child(tr("Reply in Japanese by default. Prefer practical implementation advice. When giving code suggestions, favor Next.js App Router and TypeScript strict mode.")),
                        )
                    }),
                None,
                p,
            ))
            .child(
                div()
                    .p_4()
                    .rounded(p.r_xl())
                    .border_1()
                    .border_color(p.border)
                    .child(ui::setting(
                        tr("Auto-save memories"),
                        Some(tr(
                            "Let AI automatically save durable preferences or facts from your chats.",
                        )),
                        ui::switch(
                            "auto-memory",
                            tr("Auto-save memories"),
                            self.profile.auto_memory,
                            false,
                            move |on, window, cx| {
                                _ = weak.update(cx, |this, cx| {
                                    this.profile.auto_memory = on;
                                    this.save(false, window, cx);
                                });
                            },
                            p,
                        ),
                        p,
                    )),
            )
            .child(
                h_flex().justify_end().child(
                    ui::button(
                        "save-profile",
                        Kind::Primary,
                        Scale::Normal,
                        Some(Lucide::Save),
                        tr("Save"),
                        cx,
                    )
                    .off(self.saving)
                    .on_click(cx.listener(|this, _, window, cx| this.save(true, window, cx))),
                ),
            )
    }

    fn render_memories(&self, window: &Window, p: Palette, cx: &mut Context<Self>) -> Div {
        let empty = self.items.is_empty();
        let ready = matches!(self.status, Status::Ready);
        let query = self.query.read(cx).value().trim().to_lowercase();
        let shown: Vec<&MemoryItem> = self
            .items
            .iter()
            .filter(|item| match self.source {
                Source::All => true,
                Source::Auto => item.source == "auto",
                Source::Manual => item.source == "manual",
            })
            .filter(|item| item.content.to_lowercase().contains(&query))
            .collect();
        let weak = cx.weak_entity();
        let clear = ui::button(
            "clear-memories",
            Kind::Outline,
            Scale::Normal,
            Some(Lucide::Trash),
            tr("Clear all memories"),
            cx,
        )
        .w_full()
        .text_color(p.destructive)
        .off(empty || self.removing)
        .on_click(move |_, window, cx| {
            let weak = weak.clone();
            ui::confirm(
                tr("Clear saved memories?"),
                tr(
                    "This will permanently remove every saved memory in Personalize. This action cannot be undone.",
                ),
                tr("Clear all memories"),
                move |window, cx| {
                    _ = weak.update(cx, |this, cx| this.clear(window, cx));
                },
                window,
                cx,
            );
        });
        let blank = self.new_memory.read(cx).value().trim().is_empty();
        let add = h_flex()
            .gap_2()
            .child(div().flex_1().child(ui::input(
                &self.new_memory,
                tr("Add something Deni should remember about you"),
                window,
                cx,
            )))
            .child(
                ui::button(
                    "add-memory",
                    Kind::Primary,
                    Scale::Normal,
                    Some(Lucide::Plus),
                    tr("Add"),
                    cx,
                )
                .off(blank || self.adding)
                .on_click(cx.listener(|this, _, window, cx| this.add(window, cx))),
            );
        let filters = h_flex().gap_1p5().children(
            [
                (Source::All, "all", tr("All")),
                (Source::Auto, "auto", tr("AI added")),
                (Source::Manual, "manual", tr("You added")),
            ]
            .map(|(source, id, label)| {
                ui::button(
                    id,
                    if self.source == source {
                        Kind::Secondary
                    } else {
                        Kind::Ghost
                    },
                    Scale::Sm,
                    None,
                    label,
                    cx,
                )
                .h_7()
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.source = source;
                    cx.notify();
                }))
            }),
        );
        let list = match self.status {
            Status::Loading => ui::loading(p).into_any_element(),
            Status::Failed => {
                ui::note(tr("Unable to load saved memories right now."), p).into_any_element()
            }
            Status::Ready if empty => ui::note(
                tr("No saved memories yet. Add one manually or let AI learn from your chats."),
                p,
            )
            .into_any_element(),
            Status::Ready if shown.is_empty() => {
                ui::note(tr("No memories match this search."), p).into_any_element()
            }
            Status::Ready => v_flex()
                .id("memories")
                .max_h(px(352.))
                .gap_2()
                .pr_1()
                .overflow_y_scroll()
                .children(shown.into_iter().map(|item| {
                    let id = item.id.clone();
                    h_flex()
                        .flex_shrink_0()
                        .justify_between()
                        .gap_3()
                        .p_3()
                        .rounded(p.r_xl())
                        .border_1()
                        .border_color(p.border)
                        .child(
                            v_flex()
                                .flex_1()
                                .min_w_0()
                                .items_start()
                                .gap_1()
                                .child(div().w_full().text_14().child(item.content.clone()))
                                .child(ui::outline_badge(
                                    if item.source == "auto" {
                                        tr("AI added")
                                    } else {
                                        tr("You added")
                                    },
                                    p,
                                )),
                        )
                        .child(
                            ui::icon_button(
                                ui::id("remove", &item.id),
                                Kind::Ghost,
                                Scale::Normal,
                                Lucide::Trash,
                                tr("Delete"),
                                cx,
                            )
                            .off(self.removing)
                            .on_click(cx.listener(
                                move |this, _, window, cx| this.remove(id.clone(), window, cx),
                            )),
                        )
                }))
                .into_any_element(),
        };
        ui::card(p)
            .p_6()
            .gap_6()
            .child(
                v_flex()
                    .gap_1p5()
                    .child(
                        h_flex()
                            .gap_2()
                            .text_16()
                            .medium()
                            .child(Icon::new(Lucide::Brain).size_4())
                            .child(tr("Saved Memories")),
                    )
                    .child(
                        div()
                            .text_14()
                            .text_color(p.muted_foreground)
                            .child(tr("These memories are reused across chats. AI can add them automatically, and you can add your own too.")),
                    ),
            )
            .child(
                v_flex()
                    .gap_4()
                    .child(clear)
                    .child(add)
                    .when(ready && !empty, |this| {
                        this.child(
                            v_flex()
                                .gap_2()
                                .child(ui::search_input(
                                    &self.query,
                                    tr("Search memories"),
                                    window,
                                    cx,
                                ))
                                .child(filters),
                        )
                    })
                    .child(list),
            )
    }
}

/// The server's sentence if it has one, else what went wrong here.
fn failure(error: &ApiError, english: &'static str) -> SharedString {
    if error.message().is_some() {
        crate::errors::message(error)
    } else {
        tr(english)
    }
}

/// The failures [`failure`] gets as plain text.
const _: [&str; 4] = [
    msg("Failed to save personalization."),
    msg("Failed to add memory."),
    msg("Failed to remove memory."),
    msg("Failed to clear memories."),
];

impl Render for Personalize {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        v_flex()
            .w_full()
            .child(ui::page_header(tr("Personalize"), None, Vec::new(), p))
            .child(
                v_flex()
                    .gap_6()
                    .child(self.render_style(window, p, cx))
                    .child(self.render_memories(window, p, cx)),
            )
    }
}
