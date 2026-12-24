//! Chat search (`chat-search.tsx`), opened with Ctrl+K.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, WindowExt as _,
    dialog::DialogEntrance,
    h_flex,
    input::{Input, InputEvent, InputState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::tr;
use crate::palette::Palette;
use crate::store::{Route, navigate, store};
use crate::ui::{self, Type as _};

/// Rows shown at most; typing narrows them down.
const LIMIT: usize = 100;

struct Search {
    input: Entity<InputState>,
    selected: usize,
    scroll: ScrollHandle,
    _subscriptions: Vec<Subscription>,
}

struct Found {
    /// `None` starts a new chat.
    id: Option<String>,
    title: SharedString,
    detail: Option<SharedString>,
}

pub fn open(window: &mut Window, cx: &mut App) {
    if window.has_active_dialog(cx) {
        return;
    }
    let search = cx.new(|cx| Search::new(window, cx));
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = Palette::current(cx);
        dialog
            .entrance(DialogEntrance::FadeSlide)
            .w(px(672.))
            .p_0()
            .rounded(px(p.radius * 2.6))
            .bg(p.popover)
            .shadow(p.shadow_xl())
            .close_button(false)
            .child(search.clone())
    });
}

impl Search {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let input = cx.new(|cx| InputState::new(window, cx).placeholder(tr("Search chats...")));
        input.update(cx, |input, cx| input.focus(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(&input, window, |this, _, event, window, cx| match event {
                InputEvent::Change => {
                    this.selected = 0;
                    cx.notify();
                }
                InputEvent::PressEnter { .. } => this.choose(this.selected, window, cx),
                _ => {}
            }),
            cx.observe(&store(cx), |_, _, cx| cx.notify()),
        ];
        Self {
            input,
            selected: 0,
            scroll: ScrollHandle::new(),
            _subscriptions: subscriptions,
        }
    }

    fn found(&self, cx: &App) -> Vec<Found> {
        let query = self.input.read(cx).value().trim().to_lowercase();
        let matches = |text: &str| query.is_empty() || text.to_lowercase().contains(&query);
        let mut found = Vec::new();
        let new_chat = tr("New Chat");
        if matches(&new_chat) {
            found.push(Found {
                id: None,
                title: new_chat,
                detail: None,
            });
        }
        let store = store(cx).read(cx);
        found.extend(
            store
                .chats
                .iter()
                .filter_map(|chat| {
                    let title: SharedString = chat
                        .title
                        .clone()
                        .filter(|title| !title.trim().is_empty())
                        .map_or_else(|| tr("Untitled"), Into::into);
                    let labels: Vec<&str> = chat
                        .folder
                        .as_deref()
                        .into_iter()
                        .chain(chat.tags.iter().map(String::as_str))
                        .filter(|label| !label.is_empty())
                        .collect();
                    matches(&format!("{title} {}", labels.join(" "))).then(|| Found {
                        id: Some(chat.id.clone()),
                        title,
                        detail: (!labels.is_empty()).then(|| labels.join(" · ").into()),
                    })
                })
                .take(LIMIT),
        );
        found
    }

    fn choose(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(found) = self.found(cx).into_iter().nth(index) else {
            return;
        };
        window.close_dialog(cx);
        navigate(
            match found.id {
                Some(id) => Route::Chat(id),
                None => Route::Home { project: None },
            },
            cx,
        );
    }

    fn step(&mut self, by: isize, cx: &mut Context<Self>) {
        let count = self.found(cx).len();
        if count > 0 {
            self.selected = (self.selected as isize + by).rem_euclid(count as isize) as usize;
            self.scroll.scroll_to_item(self.selected);
            cx.notify();
        }
    }
}

impl Render for Search {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let found = self.found(cx);
        let heading = |text: SharedString| {
            div()
                .px_3()
                .py_2()
                .text_12()
                .medium()
                .text_color(p.muted_foreground)
                .child(text)
        };
        let empty = found.is_empty();
        let mut rows: Vec<AnyElement> = Vec::new();
        let mut in_chats = false;
        for (index, item) in found.into_iter().enumerate() {
            let is_action = item.id.is_none();
            // The heading belongs to the first row of its group, so that rows
            // and scroll positions count the same.
            let title = if is_action {
                Some(heading(tr("Actions")))
            } else if !in_chats {
                in_chats = true;
                Some(heading(tr("Chats")))
            } else {
                None
            };
            let row = h_flex()
                .id(("found", index))
                .role(Role::ListBoxOption)
                .aria_label(item.title.clone())
                .w_full()
                .gap_2()
                .px_3()
                .py_2()
                .rounded(p.r_menu_item())
                .text_14()
                .when(index == self.selected, |this| this.bg(p.muted))
                .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                    if *hovered && this.selected != index {
                        this.selected = index;
                        cx.notify();
                    }
                }))
                .child(
                    Icon::new(if is_action {
                        Lucide::Plus
                    } else {
                        Lucide::MessageSquare
                    })
                    .size_4()
                    .flex_shrink_0(),
                )
                .child(
                    v_flex()
                        .flex_1()
                        .min_w_0()
                        .child(div().truncate().child(item.title))
                        .children(item.detail.map(|detail| {
                            div()
                                .truncate()
                                .text_12()
                                .text_color(p.muted_foreground)
                                .child(detail)
                        })),
                )
                .when(is_action, |this| {
                    this.child(ui::kbd("Ctrl N").text_color(p.muted_foreground))
                })
                .on_click(cx.listener(move |this, _, window, cx| this.choose(index, window, cx)));
            rows.push(
                v_flex()
                    .w_full()
                    .children(title)
                    .child(row)
                    .into_any_element(),
            );
        }
        v_flex()
            .w_full()
            .text_color(p.popover_foreground)
            .capture_key_down(cx.listener(|this, event: &KeyDownEvent, _, cx| {
                let by = match event.keystroke.key.as_str() {
                    "down" => 1,
                    "up" => -1,
                    _ => return,
                };
                this.step(by, cx);
                cx.stop_propagation();
            }))
            .child(
                h_flex()
                    .w_full()
                    .h_12()
                    .px_4()
                    .gap_2()
                    .border_b_1()
                    .border_color(p.border)
                    .child(
                        Icon::new(Lucide::Search)
                            .size_4()
                            .text_color(p.muted_foreground),
                    )
                    .child(
                        div().flex_1().child(
                            Input::new(&self.input)
                                .appearance(false)
                                .aria_label(tr("Search chats...")),
                        ),
                    ),
            )
            .child(
                v_flex()
                    .id("search-results")
                    .track_scroll(&self.scroll)
                    .w_full()
                    .h(px(360.))
                    .p_1()
                    .overflow_y_scroll()
                    .when(empty, |this| {
                        this.child(
                            div()
                                .w_full()
                                .py_6()
                                .text_center()
                                .text_14()
                                .child(tr("No chats found.")),
                        )
                    })
                    .children(rows),
            )
            .child(
                h_flex()
                    .w_full()
                    .px_4()
                    .py_3()
                    .border_t_1()
                    .border_color(p.border)
                    .text_12()
                    .text_color(p.muted_foreground)
                    .child(tr("Jump across your chat history instantly.")),
            )
    }
}
