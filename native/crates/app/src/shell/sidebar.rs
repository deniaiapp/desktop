//! The sidebar (`app-sidebar.tsx`, `app-sidebar-chat-list.tsx`): brand, mode
//! switch, navigation, the chats by folder and age, and the account menu.

use std::collections::HashSet;
use std::ops::Range;

use chrono::{DateTime, Datelike as _, Local, NaiveDate};
use deni_api::types::{ChatSummary, Pool};
use desktop_shell::settings::{SIDEBAR_WIDTH, SIDEBAR_WIDTH_RANGE};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, Selectable as _, StyledExt as _, button::Button, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::json;

use crate::i18n::{is_japanese, msg, tr, trf};
use crate::motion::Chevron;
use crate::palette::Palette;
use crate::run::sidebar::RunSidebar;
use crate::shell::{NewChat, SearchChats, dialogs};
use crate::store::{Route, RunRoute, SettingsPage, StoreEvent, navigate, open_web, store};
use crate::ui::{self, ButtonExt as _, Kind, MenuItem, Scale, Type as _};

const KONAMI: [&str; 10] = [
    "up", "up", "down", "down", "left", "right", "left", "right", "b", "a",
];

pub struct Sidebar {
    route: Route,
    /// Folders the user opened.
    open_folders: HashSet<String>,
    run: Entity<RunSidebar>,
    account_open: bool,
    /// Width while the edge is dragged.
    dragged_width: Option<f32>,
    konami: usize,
    /// What the history shows. Only the rows in view are drawn: a long
    /// history must not slow down every frame.
    rows: Vec<HistoryRow>,
    list: ListState,
    _subscriptions: Vec<Subscription>,
}

/// A row of the history. Rows that are equal are equally high.
#[derive(Clone, Debug, PartialEq)]
enum HistoryRow {
    Empty,
    Pinned,
    Folders {
        first: bool,
    },
    NoFolders,
    Folder(String),
    LeaveFolder,
    Age(&'static str),
    Chat {
        id: String,
        tagged: bool,
    },
    /// A chat in an open folder.
    Filed {
        id: String,
        tagged: bool,
        last: bool,
    },
}

/// A chat on its way to a folder.
#[derive(Clone)]
struct ChatDrag {
    id: String,
    title: SharedString,
    in_folder: bool,
}

impl Render for ChatDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        div()
            .px_3()
            .py_2()
            .max_w(px(240.))
            .truncate()
            .rounded(p.r_xl())
            .bg(p.sidebar_accent)
            .text_color(p.sidebar_accent_foreground)
            .shadow(p.shadow_lg())
            .text_14()
            .child(self.title.clone())
    }
}

/// The sidebar's edge being dragged.
struct EdgeDrag;

impl Render for EdgeDrag {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        Empty
    }
}

/// How old a chat is, in the web's groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Age {
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    ThisYear,
    Older,
}

impl Age {
    const ALL: [(Self, &str); 6] = [
        (Self::Today, msg("Today")),
        (Self::Yesterday, msg("Yesterday")),
        (Self::ThisWeek, msg("This week")),
        (Self::ThisMonth, msg("This month")),
        (Self::ThisYear, msg("This year")),
        (Self::Older, msg("Older")),
    ];

    fn of(updated: NaiveDate, today: NaiveDate) -> Self {
        let week = |date: NaiveDate| date.iso_week();
        if updated >= today {
            Self::Today
        } else if today.signed_duration_since(updated).num_days() == 1 {
            Self::Yesterday
        } else if week(updated) == week(today) {
            Self::ThisWeek
        } else if (updated.year(), updated.month()) == (today.year(), today.month()) {
            Self::ThisMonth
        } else if updated.year() == today.year() {
            Self::ThisYear
        } else {
            Self::Older
        }
    }

    fn of_chat(chat: &ChatSummary, today: NaiveDate) -> Self {
        DateTime::parse_from_rfc3339(&chat.updated_at)
            .map(|at| Self::of(at.with_timezone(&Local).date_naive(), today))
            .unwrap_or(Self::Older)
    }
}

impl Sidebar {
    pub fn new(route: Route, _: &mut Window, cx: &mut Context<Self>) -> Self {
        let store = store(cx);
        let subscriptions = vec![
            cx.observe(&store, |_, _, cx| cx.notify()),
            // The web listens for this anywhere on the page.
            cx.observe_keystrokes(|this, event, window, cx| {
                this.konami_key(&event.keystroke.key, window, cx)
            }),
        ];
        Self {
            route,
            open_folders: HashSet::new(),
            run: cx.new(RunSidebar::new),
            account_open: false,
            dragged_width: None,
            konami: 0,
            rows: Vec::new(),
            list: ListState::new(0, ListAlignment::Top, px(200.)),
            _subscriptions: subscriptions,
        }
    }

    pub fn set_route(&mut self, route: Route, cx: &mut Context<Self>) {
        // The folder of the open chat opens with it.
        if let Route::Chat(id) = &route
            && let Some(folder) = store(cx)
                .read(cx)
                .chat(id)
                .filter(|chat| !chat.pinned)
                .and_then(folder_of)
        {
            self.open_folders.insert(folder.to_lowercase());
        }
        self.run.update(cx, |run, cx| run.set_route(&route, cx));
        self.route = route;
        cx.notify();
    }

    #[cfg(debug_assertions)]
    pub fn open_account(&mut self, cx: &mut Context<Self>) {
        self.account_open = true;
        cx.notify();
    }

    fn konami_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) {
        if key == KONAMI[self.konami] {
            self.konami += 1;
        } else {
            self.konami = (key == KONAMI[0]) as usize;
        }
        if self.konami == KONAMI.len() {
            self.konami = 0;
            window.defer(cx, dialogs::delete_everything);
        }
    }

    fn active_chat(&self) -> Option<&str> {
        match &self.route {
            Route::Chat(id) => Some(id),
            _ => None,
        }
    }

    // ---- Top --------------------------------------------------------------------------

    fn render_top(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let run_mode = matches!(self.route, Route::Run(_));
        let run_enabled = store(cx).read(cx).features.run;
        let brand = h_flex()
            .id("brand")
            .h_8()
            .px_1p5()
            .gap_2()
            .text_color(p.sidebar_foreground)
            .child(
                svg()
                    .path(crate::LOGO_PATH)
                    .size_6()
                    .text_color(p.sidebar_foreground),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .line_height(px(20.))
                    .font_semibold()
                    .child("Deni AI"),
            )
            .on_click(|_, _, cx| navigate(Route::Home { project: None }, cx));

        let mode =
            |id: &'static str, icon: Lucide, label: SharedString, active: bool, to: Route| {
                h_flex()
                    .id(id)
                    .role(Role::Tab)
                    .aria_selected(active)
                    .tab_stop(true)
                    .h_8()
                    .flex_1()
                    .gap_1p5()
                    .justify_center()
                    .rounded(p.r_md())
                    .text_14()
                    .medium()
                    .map(|this| {
                        if active {
                            this.bg(p.background)
                                .text_color(p.foreground)
                                .shadow(p.shadow_xs())
                        } else {
                            this.text_color(p.sidebar_foreground.opacity(0.8))
                                .hover(|style| style.text_color(p.sidebar_foreground))
                        }
                    })
                    .child(Icon::new(icon).size_4())
                    .child(label)
                    .on_click(move |_, _, cx| navigate(to.clone(), cx))
            };
        let switch = run_enabled.then(|| {
            h_flex()
                .gap_1()
                .p_1()
                .rounded(p.r_lg())
                .bg(if p.is_dark() {
                    gpui_kit::white().opacity(0.05)
                } else {
                    p.sidebar_accent
                })
                .child(mode(
                    "mode-chat",
                    Lucide::MessageSquare,
                    tr("Chat"),
                    !run_mode,
                    Route::Home { project: None },
                ))
                .child(mode(
                    "mode-run",
                    Lucide::Bot,
                    tr("Run"),
                    run_mode,
                    Route::Run(RunRoute::Home),
                ))
        });

        let hint = |group: &'static str, text: &'static str, strength: f32| {
            ui::kbd(text)
                .opacity(0.)
                .group_hover(group, move |style| style.opacity(strength))
        };
        let navigation = (!run_mode).then(|| {
            v_flex()
                .gap_1()
                .child(
                    h_flex()
                        .id("new-chat")
                        .group("new-chat")
                        .role(Role::Button)
                        .aria_label(tr("New Chat"))
                        .tab_stop(true)
                        .h(px(34.))
                        .m(px(1.))
                        .px_3()
                        .gap_2()
                        .rounded(p.r_button())
                        .bg(p.primary)
                        .text_color(p.primary_foreground)
                        .text_14()
                        .medium()
                        .hover(|style| style.bg(p.primary.opacity(0.88)))
                        .child(Icon::new(Lucide::Plus).size_4())
                        .child(div().flex_1().child(tr("New Chat")))
                        .child(hint("new-chat", "Ctrl+N", 0.7))
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(NewChat), cx)),
                )
                .child(
                    v_flex()
                        .mt_1()
                        .gap_0p5()
                        .child(
                            row(
                                "nav-search",
                                Some(Lucide::MessageSquare),
                                tr("Chat Search"),
                                false,
                                p,
                            )
                            .group("nav-search")
                            .child(hint("nav-search", "Ctrl+K", 1.).text_color(p.muted_foreground))
                            .on_click(|_, window, cx| {
                                window.dispatch_action(Box::new(SearchChats), cx)
                            }),
                        )
                        .child(
                            row(
                                "nav-compare",
                                Some(Lucide::GitCompareArrows),
                                tr("Compare models"),
                                matches!(self.route, Route::Compare(_)),
                                p,
                            )
                            .on_click(|_, _, cx| navigate(Route::Compare(None), cx)),
                        )
                        .child(
                            row(
                                "nav-projects",
                                Some(Lucide::FolderClosed),
                                tr("Projects"),
                                matches!(
                                    self.route,
                                    Route::Project(_) | Route::Settings(SettingsPage::Projects)
                                ),
                                p,
                            )
                            .on_click(|_, _, cx| {
                                navigate(Route::Settings(SettingsPage::Projects), cx)
                            }),
                        ),
                )
        });
        v_flex()
            .flex_shrink_0()
            .gap_3()
            .px_1()
            .pt_2()
            .pb_2()
            .child(brand)
            .children(switch)
            .children(navigation)
    }

    // ---- Chats ------------------------------------------------------------------------

    /// The rows of the history, top to bottom.
    fn history(&self, cx: &App) -> Vec<HistoryRow> {
        let store = store(cx).read(cx);
        let chats = &store.chats;
        if chats.is_empty() {
            return vec![HistoryRow::Empty];
        }
        let mut rows = Vec::with_capacity(chats.len() + 8);
        let row = |chat: &ChatSummary| HistoryRow::Chat {
            id: chat.id.clone(),
            tagged: !chat.tags.is_empty(),
        };
        if chats.iter().any(|chat| chat.pinned) {
            rows.push(HistoryRow::Pinned);
            rows.extend(chats.iter().filter(|chat| chat.pinned).map(row));
        }
        rows.push(HistoryRow::Folders {
            first: rows.is_empty(),
        });
        let folders = dialogs::folders(store, cx);
        if folders.is_empty() {
            rows.push(HistoryRow::NoFolders);
        }
        for folder in folders {
            let open = self.open_folders.contains(&folder.to_lowercase());
            if open {
                let items = in_folder(chats, &folder);
                let count = items.len();
                rows.push(HistoryRow::Folder(folder));
                rows.extend(
                    items
                        .into_iter()
                        .enumerate()
                        .map(|(index, chat)| HistoryRow::Filed {
                            id: chat.id.clone(),
                            tagged: !chat.tags.is_empty(),
                            last: index + 1 == count,
                        }),
                );
            } else {
                rows.push(HistoryRow::Folder(folder));
            }
        }
        if cx.has_active_drag() {
            rows.push(HistoryRow::LeaveFolder);
        }
        let today = Local::now().date_naive();
        let loose: Vec<(Age, &ChatSummary)> = chats
            .iter()
            .filter(|chat| !chat.pinned && folder_of(chat).is_none())
            .map(|chat| (Age::of_chat(chat, today), chat))
            .collect();
        for (age, label) in Age::ALL {
            let mut items = loose
                .iter()
                .filter(|(of, _)| *of == age)
                .map(|(_, chat)| row(chat))
                .peekable();
            if items.peek().is_some() {
                rows.push(HistoryRow::Age(label));
                rows.extend(items);
            }
        }
        rows
    }

    fn render_chats(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let rows = self.history(cx);
        if let Some((replaced, count)) = changed_rows(&self.rows, &rows) {
            self.list.splice(replaced, count);
        }
        self.rows = rows;
        let weak = cx.weak_entity();
        list(self.list.clone(), move |index, _, cx| {
            weak.update(cx, |this, cx| this.history_row(index, cx))
                .unwrap_or_else(|_| div().into_any_element())
        })
        .flex_1()
        .min_h_0()
        .px_1()
        .py_2()
        .into_any_element()
    }

    fn history_row(&self, index: usize, cx: &Context<Self>) -> AnyElement {
        let p = Palette::current(cx);
        let Some(row) = self.rows.get(index) else {
            return div().into_any_element();
        };
        let store = store(cx).read(cx);
        let chat = |id: &str| {
            store.chat(id).map_or_else(
                || div().into_any_element(),
                |chat| self.chat_row(chat, p, cx),
            )
        };
        let heading = |text: SharedString| {
            div()
                .px_2()
                .pt_2()
                .pb_1()
                .text_12()
                .medium()
                .text_color(p.muted_foreground)
                .child(text)
        };
        let content = match row {
            HistoryRow::Empty => div()
                .w_full()
                .px_4()
                .py_8()
                .text_center()
                .text_14()
                .text_color(p.muted_foreground)
                .child(tr("No chats yet"))
                .into_any_element(),
            HistoryRow::Pinned => heading(tr("Pinned").to_uppercase().into())
                .text_size(px(11.))
                .into_any_element(),
            HistoryRow::Folders { first } => h_flex()
                .justify_between()
                .when(!first, |this| this.mt_4())
                .px_2()
                .py_2()
                .child(
                    div()
                        .text_12()
                        .medium()
                        .text_color(p.muted_foreground)
                        .child(tr("Folders")),
                )
                .child(
                    ui::icon_button(
                        "new-folder",
                        Kind::Ghost,
                        Scale::Xs,
                        Lucide::Plus,
                        tr("New Folder"),
                        cx,
                    )
                    .on_click(|_, window, cx| dialogs::new_folder(window, cx)),
                )
                .into_any_element(),
            HistoryRow::NoFolders => div()
                .p_2()
                .text_12()
                .text_color(p.muted_foreground)
                .child(tr("No folders yet"))
                .into_any_element(),
            HistoryRow::Folder(folder) => {
                self.folder_row(folder, &in_folder(&store.chats, folder), p, cx)
            }
            HistoryRow::LeaveFolder => self.leave_folder(p),
            HistoryRow::Age(label) => heading(tr(label)).mt_4().into_any_element(),
            HistoryRow::Chat { id, .. } => chat(id),
            // Together, the rows of a folder draw one line along their left.
            HistoryRow::Filed { id, last, .. } => div()
                .ml_4()
                .pl_2()
                .when(!last, |this| this.pb_1())
                .border_l_1()
                .border_color(p.sidebar_border.opacity(0.8))
                .child(chat(id))
                .into_any_element(),
        };
        let joined = matches!(row, HistoryRow::Filed { last: false, .. });
        v_flex()
            .w_full()
            .when(!joined, |this| this.pb_0p5())
            .child(content)
            .into_any_element()
    }

    fn chat_row(&self, chat: &ChatSummary, p: Palette, cx: &App) -> AnyElement {
        let title: SharedString = chat
            .title
            .clone()
            .filter(|title| !title.trim().is_empty())
            .map_or_else(|| tr("Untitled"), Into::into);
        let active = self.active_chat() == Some(&chat.id);
        let group = SharedString::from(format!("chat-{}", chat.id));
        let id = chat.id.clone();
        let pinned = chat.pinned;
        let tags = (!chat.tags.is_empty()).then(|| {
            let more = chat.tags.len().saturating_sub(2);
            h_flex()
                .mt_1()
                .gap_1()
                .overflow_hidden()
                .text_size(px(11.))
                .text_color(p.muted_foreground)
                .children(chat.tags.iter().take(2).map(|tag| {
                    ui::outline_badge(tag.clone(), p)
                        .h_4()
                        .px_1p5()
                        .text_size(px(10.))
                }))
                .when(more > 0, |this| this.child(format!("+{more}")))
        });
        let more = ui::icon_button(
            "more",
            Kind::Ghost,
            Scale::Xs,
            Lucide::Ellipsis,
            tr("More"),
            cx,
        );
        let menu = ui::menu(
            "chat-menu",
            Anchor::TopLeft,
            176.,
            more,
            move |menu, _, _| {
                let (details, pin, delete) = (id.clone(), id.clone(), id.clone());
                menu.item(
                    MenuItem::new("chat-details", tr("Edit details"))
                        .icon(Lucide::Pencil)
                        .on_click(move |window, cx| dialogs::chat_details(&details, window, cx)),
                )
                .item(
                    MenuItem::new("chat-pin", if pinned { tr("Unpin") } else { tr("Pin") })
                        .icon(Lucide::Pin)
                        .on_click(move |window, cx| {
                            dialogs::update_chat(&pin, json!({ "pinned": !pinned }), window, cx)
                        }),
                )
                .separator()
                .item(
                    MenuItem::new("chat-delete", tr("Delete"))
                        .icon(Lucide::Trash)
                        .destructive()
                        .on_click(move |window, cx| dialogs::delete_chat(&delete, window, cx)),
                )
            },
        );
        let drag = ChatDrag {
            id: chat.id.clone(),
            title: title.clone(),
            in_folder: folder_of(chat).is_some(),
        };
        let open = chat.id.clone();
        row(ui::id("chat", &chat.id), None, "", active, p)
            .aria_label(title.clone())
            .group(group.clone())
            .when(tags.is_some(), |this| this.h_auto().py_2().items_start())
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().child(title))
                    .children(tags),
            )
            .when(pinned, |this| {
                this.child(
                    Icon::new(Lucide::Pin)
                        .size_3p5()
                        .flex_shrink_0()
                        .text_color(p.muted_foreground),
                )
            })
            .child(
                div()
                    .id("chat-more")
                    .flex_shrink_0()
                    .mr(px(-4.))
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    // Its clicks do not open the chat.
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .child(menu),
            )
            .on_drag(drag, |drag, _, _, cx| cx.new(|_| drag.clone()))
            .on_click(move |_, _, cx| navigate(Route::Chat(open.clone()), cx))
            .into_any_element()
    }

    fn folder_row(
        &self,
        folder: &str,
        items: &[&ChatSummary],
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let key = folder.to_lowercase();
        let open = self.open_folders.contains(&key);
        let active = items
            .iter()
            .any(|chat| self.active_chat() == Some(&chat.id));
        let target = folder.to_string();
        h_flex()
            .id(ui::id("folder", &key))
            .role(Role::Button)
            .aria_expanded(open)
            .tab_stop(true)
            .w_full()
            .gap_2()
            .px_2()
            .py_1p5()
            .rounded(p.r_md())
            .text_14()
            .map(|this| {
                if active {
                    this.bg(p.sidebar_accent)
                        .text_color(p.sidebar_accent_foreground)
                } else {
                    this.text_color(p.sidebar_foreground.opacity(0.88))
                }
            })
            .hover(|style| style.bg(p.sidebar_accent.opacity(0.7)))
            .drag_over::<ChatDrag>(move |style, _, _, _| {
                style.bg(p.sidebar_primary.opacity(0.12)).shadow(vec![
                    BoxShadow::new(px(0.), px(0.), p.sidebar_primary.opacity(0.3))
                        .spread_radius(px(1.)),
                ])
            })
            .on_drop(move |drag: &ChatDrag, window, cx| {
                dialogs::update_chat(&drag.id, json!({ "folder": target }), window, cx);
            })
            .child(Chevron::new(
                ui::id("folder-chevron", folder.to_lowercase()),
                open,
                Icon::new(Lucide::ChevronRight)
                    .size_3p5()
                    .flex_shrink_0()
                    .text_color(p.muted_foreground),
                0.25,
            ))
            .child(
                Icon::new(if open {
                    Lucide::FolderOpen
                } else {
                    Lucide::FolderClosed
                })
                .size_4()
                .flex_shrink_0()
                .text_color(p.sidebar_primary),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(folder.to_string()),
            )
            .child(
                div()
                    .px_1p5()
                    .py_0p5()
                    .rounded_full()
                    .bg(p.sidebar_accent)
                    .text_size(px(10.))
                    .line_height(px(12.))
                    .medium()
                    .text_color(p.muted_foreground)
                    .child(items.len().to_string()),
            )
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.open_folders.remove(&key) {
                    this.open_folders.insert(key.clone());
                }
                cx.notify();
            }))
            .into_any_element()
    }

    fn leave_folder(&self, p: Palette) -> AnyElement {
        h_flex()
            .id("leave-folder")
            .mt_3()
            .w_full()
            .gap_2()
            .p_2()
            .rounded(p.r_md())
            .border_1()
            .border_dashed()
            .border_color(p.sidebar_border.opacity(0.8))
            .text_12()
            .text_color(p.muted_foreground)
            .drag_over::<ChatDrag>(move |style, _, _, _| {
                style
                    .bg(p.sidebar_primary.opacity(0.1))
                    .border_color(p.sidebar_primary.opacity(0.5))
                    .text_color(p.sidebar_foreground)
            })
            .on_drop(|drag: &ChatDrag, window, cx| {
                if drag.in_folder {
                    dialogs::update_chat(&drag.id, json!({ "folder": null }), window, cx);
                }
            })
            .child(Icon::new(Lucide::FolderClosed).size_3p5())
            .child(tr("Drop here to remove from folder"))
            .into_any_element()
    }

    // ---- Account -----------------------------------------------------------------------

    fn render_account(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (name, max_mode) = {
            let store = store(cx).read(cx);
            (
                SharedString::from(store.display_name().to_string()),
                store.plan.max_mode,
            )
        };
        let trigger = Button::new("account")
            .fill(
                if self.account_open {
                    p.sidebar_accent
                } else {
                    p.sidebar.opacity(0.)
                },
                p.sidebar_foreground,
                p.sidebar_accent,
                cx,
            )
            .selected(false)
            .accessibility_label(name.clone())
            .rounded(p.r_xl())
            .w_full()
            .h_12()
            .px_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .child(ui::avatar(&name, 32., p))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_left()
                            .text_14()
                            .child(name),
                    )
                    .when(max_mode, |this| {
                        this.child(
                            h_flex()
                                .gap_0p5()
                                .text_size(px(10.))
                                .medium()
                                .text_color(p.foreground.opacity(0.5))
                                .child(Icon::new(Lucide::Zap).size_2p5())
                                .child("MAX"),
                        )
                    }),
            );
        let toggled = cx.weak_entity();
        div()
            .flex_shrink_0()
            .w_full()
            .px_1()
            .pt_2()
            .border_t_1()
            .border_color(p.sidebar_border)
            .child(
                ui::menu(
                    "account-menu",
                    Anchor::LeftCenter,
                    256.,
                    trigger,
                    |menu, _, cx| account_menu(menu, cx),
                )
                .w_full()
                .open(self.account_open)
                .on_open_change(move |open, _, cx| {
                    _ = toggled.update(cx, |this, cx| {
                        this.account_open = *open;
                        cx.notify();
                    });
                    if *open {
                        store(cx).update(cx, |store, cx| store.reload_plan(cx));
                    }
                }),
            )
    }

    // ---- Edge ----------------------------------------------------------------------------

    pub fn width(&self, window: &Window, cx: &App) -> f32 {
        let wanted = self
            .dragged_width
            .unwrap_or(crate::desktop::settings(cx).sidebar_width as f32);
        clamp_width(wanted, window)
    }

    fn render_edge(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("sidebar-edge")
            .absolute()
            .top_0()
            .bottom_0()
            .right(px(-4.))
            .w(px(8.))
            .flex()
            .justify_center()
            .cursor_col_resize()
            .group("sidebar-edge")
            .child(
                div()
                    .h_full()
                    .w(px(2.))
                    .when(self.dragged_width.is_some(), |this| this.bg(p.ring))
                    .group_hover("sidebar-edge", |style| style.bg(p.ring.opacity(0.6))),
            )
            .on_drag(EdgeDrag, |_, _, _, cx| cx.new(|_| EdgeDrag))
            .on_click(cx.listener(|_, event: &ClickEvent, _, cx| {
                if event.click_count() == 2 {
                    crate::desktop::update_settings(cx, |settings| {
                        settings.sidebar_width = SIDEBAR_WIDTH
                    });
                }
            }))
    }
}

fn clamp_width(width: f32, window: &Window) -> f32 {
    let (min, max) = (
        *SIDEBAR_WIDTH_RANGE.start() as f32,
        *SIDEBAR_WIDTH_RANGE.end() as f32,
    );
    let half = window.viewport_size().width.as_f32() * 0.5;
    width.clamp(min, max.min(half).max(min))
}

fn folder_of(chat: &ChatSummary) -> Option<&str> {
    chat.folder
        .as_deref()
        .map(str::trim)
        .filter(|folder| !folder.is_empty())
}

fn in_folder<'a>(chats: &'a [ChatSummary], folder: &str) -> Vec<&'a ChatSummary> {
    let folder = folder.to_lowercase();
    chats
        .iter()
        .filter(|chat| {
            !chat.pinned && folder_of(chat).is_some_and(|name| name.to_lowercase() == folder)
        })
        .collect()
}

/// The part of `old` that differs from `new`, and how many rows replace it.
pub fn changed_rows<T: PartialEq>(old: &[T], new: &[T]) -> Option<(Range<usize>, usize)> {
    let same = |(a, b): &(&T, &T)| a == b;
    let head = old.iter().zip(new).take_while(same).count();
    let tail = old[head..]
        .iter()
        .rev()
        .zip(new[head..].iter().rev())
        .take_while(same)
        .count();
    let (replaced, count) = (head..old.len() - tail, new.len() - tail - head);
    (!replaced.is_empty() || count > 0).then_some((replaced, count))
}

/// A 36px row with an icon and a label.
pub fn row(
    id: impl Into<ElementId>,
    icon: Option<Lucide>,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
) -> Stateful<Div> {
    let label = label.into();
    h_flex()
        .id(id)
        .role(Role::Button)
        .tab_stop(true)
        .w_full()
        .min_h_9()
        .h_9()
        .flex_shrink_0()
        .px_3()
        .gap_2()
        .rounded(p.r_xl())
        .text_14()
        .text_color(p.sidebar_foreground)
        .hover(|style| {
            style
                .bg(p.sidebar_accent)
                .text_color(p.sidebar_accent_foreground)
        })
        .focus_visible(|style| style.bg(p.sidebar_accent))
        .when(active, |this| {
            this.bg(p.sidebar_accent)
                .medium()
                .text_color(p.sidebar_accent_foreground)
        })
        .children(icon.map(|icon| Icon::new(icon).size_4().flex_shrink_0()))
        .when(!label.is_empty(), |this| {
            this.aria_label(label.clone())
                .child(div().flex_1().min_w_0().truncate().child(label))
        })
}

/// What is left of the month's pool.
fn usage_bar(pool: &Pool, max_mode: bool, p: Palette) -> Div {
    let left: SharedString = if max_mode {
        tr("Max Mode")
    } else {
        trf(
            "{percent}% left",
            &[("percent", &format!("{:.0}", pool.remaining_percent()))],
        )
    };
    v_flex()
        .gap_1()
        .child(
            h_flex()
                .justify_between()
                .gap_2()
                .text_12()
                .child(
                    div()
                        .text_color(p.muted_foreground)
                        .child(tr("Monthly usage")),
                )
                .child(
                    div()
                        .text_color(if max_mode {
                            p.amber()
                        } else {
                            p.foreground.opacity(0.8)
                        })
                        .child(left),
                ),
        )
        .child(ui::usage_track(pool, 4., p))
}

fn account_menu(menu: ui::Menu, cx: &mut App) -> ui::Menu {
    let p = Palette::current(cx);
    let store = store(cx);
    let store = store.read(cx);
    let name = store.display_name().to_string();
    let billing = store.features.billing;
    let max_mode = store.plan.max_mode;
    let usage = v_flex()
        .px_2()
        .py_1p5()
        .gap_2p5()
        .child(
            h_flex()
                .justify_between()
                .child(div().text_12().medium().child(tr("Usage")))
                .child(
                    div()
                        .px_1p5()
                        .py_0p5()
                        .rounded(p.r_md())
                        .bg(p.muted)
                        .text_size(px(10.))
                        .line_height(px(14.))
                        .medium()
                        .text_color(p.muted_foreground)
                        .child(store.plan_name()),
                ),
        )
        .children(
            store
                .plan
                .pool
                .as_ref()
                .map(|pool| usage_bar(pool, max_mode, p)),
        )
        .when(billing, |this| {
            this.child(
                ui::link("view-billing", tr("View billing"), |_, _, cx| {
                    open_web("/settings/billing", cx)
                })
                .text_size(px(11.))
                .line_height(px(14.))
                .text_color(p.muted_foreground),
            )
        });
    let web = |id: &'static str, label: SharedString, icon: Lucide, path: &'static str| {
        MenuItem::new(id, label)
            .icon(icon)
            .on_click(move |_, cx| open_web(path, cx))
    };
    menu.child(
        h_flex()
            .gap_2()
            .px_2()
            .py_1p5()
            .child(ui::avatar(&name, 24., p))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .text_14()
                    .child(div().truncate().medium().child(name))
                    .child(div().truncate().child(store.user.email.clone())),
            ),
    )
    .separator()
    .child(usage)
    .when(max_mode || store.plan.max_mode_available, |menu| {
        menu.separator().item(web(
            "max-mode",
            if max_mode {
                tr("Disable Max Mode")
            } else {
                tr("Enable Max Mode")
            },
            Lucide::Zap,
            "/settings/billing",
        ))
    })
    .child(
        div()
            .px_2()
            .py_1p5()
            .text_12()
            .text_color(p.muted_foreground)
            .child(format!("Deni AI {}", env!("CARGO_PKG_VERSION"))),
    )
    .item(web(
        "account-page",
        tr("Account"),
        Lucide::User,
        "/account/settings",
    ))
    .item(
        MenuItem::new("settings-page", tr("Settings"))
            .icon(Lucide::Settings)
            .on_click(|_, cx| navigate(Route::Settings(SettingsPage::Appearance), cx)),
    )
    .when(billing, |menu| {
        menu.item(web(
            "team-page",
            tr("Team"),
            Lucide::Users,
            "/settings/team",
        ))
    })
    .item(
        MenuItem::new("help", tr("Help Center"))
            .icon(Lucide::CircleQuestionMark)
            .on_click(|_, cx| cx.open_url(&support_url(""))),
    )
    .separator()
    .item(
        MenuItem::new("logout", tr("Logout"))
            .icon(Lucide::LogOut)
            .on_click(|_, cx| {
                crate::store::store(cx).update(cx, |_, cx| cx.emit(StoreEvent::SignOut));
            }),
    )
}

/// A page of the help center in the interface language.
pub fn support_url(path: &str) -> String {
    let language = if is_japanese() { "ja" } else { "en" };
    format!("https://support.deniai.app/{language}{path}")
}

impl Render for Sidebar {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let body = if matches!(self.route, Route::Run(_)) {
            self.run.clone().into_any_element()
        } else {
            self.render_chats(cx)
        };
        div()
            .id("sidebar")
            .relative()
            .w(px(self.width(window, cx)))
            .h_full()
            .flex_shrink_0()
            .p_2()
            .text_color(p.sidebar_foreground)
            .on_drag_move(
                cx.listener(|this, event: &DragMoveEvent<EdgeDrag>, window, cx| {
                    let x = event.event.position.x.as_f32();
                    this.dragged_width = Some(clamp_width(x, window));
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.save_width(cx)),
            )
            .on_mouse_up_out(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.save_width(cx)),
            )
            .child(
                v_flex()
                    .size_full()
                    .px_1()
                    .pt_3()
                    .pb_2()
                    // The empty space at the top moves the window.
                    .child(
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .right_0()
                            .h_5()
                            .window_control_area(WindowControlArea::Drag),
                    )
                    .child(self.render_top(p, cx))
                    .child(body)
                    .child(self.render_account(p, cx)),
            )
            .child(self.render_edge(p, cx))
    }
}

impl Sidebar {
    fn save_width(&mut self, cx: &mut Context<Self>) {
        if let Some(width) = self.dragged_width.take() {
            crate::desktop::update_settings(cx, |settings| {
                settings.sidebar_width = width.round() as u32
            });
            cx.notify();
        }
    }
}

#[cfg(test)]
mod tests {
    use chrono::NaiveDate;

    use super::{Age, changed_rows};

    #[test]
    fn chats_group_by_age_with_weeks_from_monday() {
        let day = |text: &str| text.parse::<NaiveDate>().unwrap();
        // A Wednesday.
        let today = day("2026-12-23");
        let age = |text: &str| Age::of(day(text), today);
        assert_eq!(age("2026-12-23"), Age::Today);
        assert_eq!(age("2026-12-22"), Age::Yesterday);
        assert_eq!(age("2026-12-21"), Age::ThisWeek);
        assert_eq!(age("2026-12-20"), Age::ThisMonth);
        assert_eq!(age("2026-11-30"), Age::ThisYear);
        assert_eq!(age("2025-12-23"), Age::Older);
    }

    #[test]
    fn only_the_rows_that_changed_are_replaced() {
        let old = ["today", "a", "b", "older", "c"];
        assert_eq!(changed_rows(&old, &old), None);
        // A new chat on top.
        let new = ["today", "new", "a", "b", "older", "c"];
        assert_eq!(changed_rows(&old, &new), Some((1..1, 1)));
        // One deleted, one renamed.
        assert_eq!(
            changed_rows(&old, &["today", "b", "older", "c"]),
            Some((1..2, 0))
        );
        assert_eq!(
            changed_rows(&old, &["today", "a", "x", "older", "c"]),
            Some((2..3, 1))
        );
        // Repeated rows are not counted from both ends.
        assert_eq!(changed_rows(&["a"], &["a", "a"]), Some((1..1, 1)));
        assert_eq!(changed_rows(&old, &[]), Some((0..5, 0)));
    }
}
