//! Run's home (`run-home.tsx`): a task for a teammate, and everyone there is.

use std::path::PathBuf;

use deni_api::run::Bot;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, button::Button, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chat::composer::{Composer, ComposerEvent, Controls, Selection};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::avatar::{self, GROUP_ICON, avatar};
use crate::run::data::{Task, run};
use crate::run::sidebar::unread_dot;
use crate::store::{Route, RunRoute, navigate};
use crate::tracked_text::TrackedText;
use crate::ui::{self, ButtonExt as _, Kind, MenuItem, Scale, Tone, Type as _};

/// `max-w-[46rem]`.
const COLUMN: f32 = 736.;

pub struct Home {
    composer: Entity<Composer>,
    teammate: Option<String>,
    _subscriptions: Vec<Subscription>,
}

/// A composer for a conversation in Run.
pub fn composer(placeholder: SharedString, window: &mut Window, cx: &mut App) -> Entity<Composer> {
    let (model, effort) = run(cx).read(cx).mode(cx);
    let selection = Selection {
        model,
        effort,
        ..Selection::default()
    };
    cx.new(|cx| Composer::new(Controls::RUN, placeholder, selection, window, cx))
}

/// Saves the model or reasoning effort picked in `composer`.
pub fn save_mode(composer: &Entity<Composer>, cx: &mut App) {
    let selection = composer.read(cx).selection.clone();
    run(cx).update(cx, |data, cx| {
        data.set_mode(&selection.model, selection.effort.as_deref(), cx)
    });
}

/// Shows the account's mode in `composer`; it may have changed elsewhere.
pub fn sync_mode(composer: &Entity<Composer>, cx: &mut App) {
    let (model, effort) = run(cx).read(cx).mode(cx);
    let shown = composer.read(cx).selection.clone();
    if shown.model != model || shown.effort != effort {
        composer.update(cx, |composer, cx| {
            composer.set_model(&model, cx);
            if let Some(effort) = &effort {
                composer.set_effort(effort, cx);
            }
        });
    }
}

impl Home {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = composer(SharedString::default(), window, cx);
        let weak = cx.weak_entity();
        composer.update(cx, |composer, _| {
            composer.set_slot(move |cx| match weak.upgrade() {
                Some(this) => picker(&this, cx),
                None => Empty.into_any_element(),
            });
        });
        let subscriptions = vec![
            cx.subscribe_in(
                &composer,
                window,
                |this, composer, event, _, cx| match event {
                    ComposerEvent::Submit { text, files } => this.start(
                        Task {
                            text: text.clone(),
                            files: files.clone(),
                        },
                        cx,
                    ),
                    ComposerEvent::ModelChanged(_) | ComposerEvent::EffortChanged => {
                        save_mode(composer, cx)
                    }
                    _ => {}
                },
            ),
            cx.observe_in(&run(cx), window, |this, _, window, cx| {
                sync_mode(&this.composer, cx);
                this.address(window, cx);
                cx.notify();
            }),
        ];
        let home = Self {
            composer,
            teammate: None,
            _subscriptions: subscriptions,
        };
        home.address(window, cx);
        home
    }

    fn selected(&self, cx: &App) -> Option<Bot> {
        let data = run(cx).read(cx);
        let bots = &data.state.as_ref()?.bots;
        bots.iter()
            .find(|bot| Some(&bot.id) == self.teammate.as_ref())
            .or(bots.first())
            .cloned()
    }

    /// The message box names who gets the message.
    fn address(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.selected(cx).map(|bot| bot.name).unwrap_or_default();
        self.composer.update(cx, |composer, cx| {
            composer.set_placeholder(trf("Message {name}", &[("name", &name)]), window, cx)
        });
    }

    fn select(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.teammate = Some(id);
        self.address(window, cx);
        self.composer.update(cx, |_, cx| cx.notify());
        cx.notify();
    }

    fn start(&self, task: Task, cx: &mut Context<Self>) {
        let Some(bot) = self.selected(cx) else { return };
        let data = run(cx);
        let Some(thread) = data
            .read(cx)
            .state
            .as_ref()
            .and_then(|state| state.dm(&bot.id))
            .map(|thread| thread.id.clone())
        else {
            return;
        };
        data.update(cx, |data, _| data.put_task(thread.clone(), task));
        navigate(Route::Run(RunRoute::Thread(thread)), cx);
    }

    pub fn add_files(&self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.add_files(paths, cx));
    }
}

/// Who gets the task, in the place of the chat's modes.
fn picker(this: &Entity<Home>, cx: &App) -> AnyElement {
    let p = Palette::current(cx);
    let selected = this.read(cx).selected(cx);
    let name: SharedString = selected
        .as_ref()
        .map_or_else(|| tr("Teammate"), |bot| bot.name.clone().into());
    let trigger = Button::new("teammate")
        .fill(p.background.opacity(0.), p.muted_foreground, p.accent, cx)
        .accessibility_label(tr("Teammate"))
        .rounded(p.r_button())
        .h_8()
        .px_2()
        .child(
            h_flex()
                .gap_1p5()
                .text_14()
                .medium()
                .children(selected.as_ref().map(|bot| {
                    avatar(
                        &bot.name,
                        bot.icon.as_deref(),
                        Some(&bot.accent),
                        avatar::Size::Tiny,
                        p,
                    )
                }))
                .child(div().max_w(px(120.)).truncate().child(name))
                .child(Icon::new(Lucide::ChevronDown).size_3().opacity(0.5)),
        );
    let (weak, opened) = (this.downgrade(), this.downgrade());
    ui::menu(
        "teammates",
        Anchor::BottomLeft,
        288.,
        trigger,
        move |menu, _, cx| {
            let data = run(cx);
            let data = data.read(cx);
            let bots = data.state.iter().flat_map(|state| &state.bots);
            let closer = menu.closer.clone();
            bots.fold(menu, |menu, bot| {
                let (weak, id, closer) = (weak.clone(), bot.id.clone(), closer.clone());
                let picked = selected
                    .as_ref()
                    .is_some_and(|selected| selected.id == bot.id);
                menu.child(
                    h_flex()
                        .id(ui::id("pick", &bot.id))
                        .role(Role::MenuItem)
                        .aria_label(bot.name.clone())
                        .tab_stop(true)
                        .w_full()
                        .gap_2()
                        .p_2()
                        .rounded(p.r_menu_item())
                        .hover(|style| style.bg(p.accent))
                        .focus(|style| style.bg(p.accent))
                        .when(picked, |this| this.bg(p.accent))
                        .child(avatar(
                            &bot.name,
                            bot.icon.as_deref(),
                            Some(&bot.accent),
                            avatar::Size::Small,
                            p,
                        ))
                        .child(
                            v_flex()
                                .min_w_0()
                                .child(div().truncate().text_14().medium().child(bot.name.clone()))
                                .child(
                                    div()
                                        .truncate()
                                        .text_12()
                                        .text_color(p.muted_foreground)
                                        .child(bot.job.clone()),
                                ),
                        )
                        .on_click(move |_, window, cx| {
                            closer.close(window, cx);
                            _ = weak.update(cx, |this, cx| this.select(id.clone(), window, cx));
                        }),
                )
            })
            .item(
                MenuItem::new("add-teammate", tr("Add teammate"))
                    .icon(Lucide::Plus)
                    .on_click(|_, cx| navigate(Route::Run(RunRoute::NewTeammate), cx)),
            )
        },
    )
    .on_open_change(move |open, _, cx| {
        if let Some(this) = opened.upgrade() {
            let composer = this.read(cx).composer.clone();
            composer.update(cx, |composer, _| composer.set_menu_open(*open));
        }
    })
    .into_any_element()
}

/// A conversation: who it is with and its last line.
fn conversation(
    route: RunRoute,
    name: &str,
    picture: Div,
    preview: &str,
    unread: bool,
    p: Palette,
) -> impl IntoElement {
    h_flex()
        .id(ui::id("conversation", name))
        .role(Role::Link)
        .aria_label(name.to_string())
        .tab_stop(true)
        .gap_3()
        .p_2()
        .rounded(p.r_lg())
        .hover(|style| style.bg(p.accent))
        .focus_visible(|style| style.bg(p.accent))
        .child(picture)
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            div()
                                .truncate()
                                .text_14()
                                .medium()
                                .when(unread, |this| this.font_semibold())
                                .child(name.to_string()),
                        )
                        .when(unread, |this| this.child(unread_dot(p))),
                )
                .when(!preview.is_empty(), |this| {
                    this.child(
                        div()
                            .truncate()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .child(preview.replace('\n', " ")),
                    )
                }),
        )
        .on_click(move |_, _, cx| navigate(Route::Run(route.clone()), cx))
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let data = run(cx);
        let data = data.read(cx);
        let Some(state) = &data.state else {
            return div().into_any_element();
        };
        let missing_model = !state.ready
            && state
                .capabilities
                .is_some_and(|capabilities| !capabilities.llm);
        let bots = state.bots.iter().map(|bot| {
            let dm = state.dm(&bot.id);
            let route = match dm {
                Some(dm) => RunRoute::Thread(dm.id.clone()),
                None => RunRoute::EditTeammate(bot.id.clone()),
            };
            let preview = dm
                .map(|dm| dm.last_preview.as_str())
                .filter(|text| !text.is_empty())
                .unwrap_or(&bot.job);
            conversation(
                route,
                &bot.name,
                avatar(
                    &bot.name,
                    bot.icon.as_deref(),
                    Some(&bot.accent),
                    avatar::Size::Medium,
                    p,
                ),
                preview,
                dm.is_some_and(|dm| dm.unread),
                p,
            )
            .into_any_element()
        });
        let groups = state.groups().into_iter().map(|group| {
            let icon = group.icon.as_deref().filter(|icon| !icon.is_empty());
            conversation(
                RunRoute::Thread(group.id.clone()),
                &group.title,
                avatar(
                    &group.title,
                    icon.or(Some(GROUP_ICON)),
                    None,
                    avatar::Size::Medium,
                    p,
                ),
                &group.last_preview,
                group.unread,
                p,
            )
            .into_any_element()
        });
        let list = v_flex()
            .gap_2()
            .child(
                h_flex()
                    .justify_between()
                    .px_2()
                    .text_color(p.muted_foreground)
                    .child(div().text_14().medium().child(tr("Teammates")))
                    .child(
                        div()
                            .id("limit")
                            .text_12()
                            .tooltip(ui::tooltip(tr("Teammates on your plan")))
                            .child(trf(
                                "{used} / {limit}",
                                &[
                                    ("used", &state.bots.len().to_string()),
                                    ("limit", &state.teammate_limit.limit.to_string()),
                                ],
                            )),
                    ),
            )
            .child(v_flex().children(bots).children(groups))
            .child(
                h_flex()
                    .gap_1()
                    .child(
                        ui::button(
                            "add-teammate",
                            Kind::Ghost,
                            Scale::Sm,
                            Some(Lucide::Plus),
                            tr("Add teammate"),
                            cx,
                        )
                        .on_click(|_, _, cx| navigate(Route::Run(RunRoute::NewTeammate), cx)),
                    )
                    .child(
                        ui::button(
                            "new-group",
                            Kind::Ghost,
                            Scale::Sm,
                            Some(Lucide::Users),
                            tr("New group"),
                            cx,
                        )
                        .on_click(|_, _, cx| navigate(Route::Run(RunRoute::NewGroup), cx)),
                    ),
            );
        div()
            .id("run-home")
            .size_full()
            .overflow_y_scroll()
            .child(
                v_flex()
                    .w_full()
                    .min_h_full()
                    .items_center()
                    .justify_center()
                    .px_6()
                    .py_4()
                    .child(
                        v_flex()
                            .w_full()
                            .max_w(px(COLUMN))
                            .gap_8()
                            .py_6()
                            .child(crate::motion::fade_in_up("greeting-shown",
                                div()
                                    .flex()
                                    .justify_center()
                                    .text_center()
                                    .font_family(if p.monospace {
                                        crate::fonts::MONO
                                    } else {
                                        crate::fonts::DISPLAY
                                    })
                                    .text_size(px(30.))
                                    .line_height(relative(1.1))
                                    .font_semibold()
                                    .child(TrackedText::new(
                                        "run-title",
                                        tr("What should your teammates do?"),
                                        -0.035,
                                    )),
                            ))
                            .when(missing_model, |this| {
                                this.child(ui::alert_with(
                                    Tone::Plain,
                                    None,
                                    tr("No AI model is configured"),
                                    tr("Teammates cannot answer until a language model is configured for Run on this server."),
                                    p,
                                ))
                            })
                            .child(self.composer.clone())
                            .child(list),
                    ),
            )
            .into_any_element()
    }
}
