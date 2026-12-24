//! The sidebar in Run mode (`run-sidebar-content.tsx`): the pages, then the
//! teammates and groups, each of which opens its conversation.

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, skeleton::Skeleton, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::tr;
use crate::palette::Palette;
use crate::run::avatar::{self, avatar};
use crate::run::data::run;
use crate::shell::sidebar::row;
use crate::store::{Route, RunRoute, navigate};
use crate::ui::{self, Type as _};

pub struct RunSidebar {
    route: Option<RunRoute>,
    _data: Subscription,
}

impl RunSidebar {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            route: None,
            _data: cx.observe(&run(cx), |_, _, cx| cx.notify()),
        }
    }

    pub fn set_route(&mut self, route: &Route, cx: &mut Context<Self>) {
        self.route = match route {
            Route::Run(route) => Some(route.clone()),
            _ => None,
        };
        cx.notify();
    }
}

fn open(route: RunRoute) -> impl Fn(&ClickEvent, &mut Window, &mut App) {
    move |_, _, cx| navigate(Route::Run(route.clone()), cx)
}

/// The dot of a conversation with something new.
pub fn unread_dot(p: Palette) -> impl IntoElement {
    div()
        .id("unread")
        .aria_label(tr("Unread"))
        .size_2()
        .flex_shrink_0()
        .rounded_full()
        .bg(p.primary)
}

impl Render for RunSidebar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let data = run(cx);
        let data = data.read(cx);
        let state = data.state.as_ref();
        let is = |route: &RunRoute| self.route.as_ref() == Some(route);
        let unread = state.map_or(0, |state| state.unread_notifications);
        let pages = [
            (RunRoute::Skills, Lucide::Sparkles, tr("Skills"), 0),
            (RunRoute::Routines, Lucide::CalendarClock, tr("Routines"), 0),
            (
                RunRoute::Notifications,
                Lucide::Bell,
                tr("Notifications"),
                unread,
            ),
            (RunRoute::Settings, Lucide::Settings, tr("Run settings"), 0),
        ];
        let top = v_flex()
            .px_1()
            .py_2()
            .gap_0p5()
            .child(
                h_flex()
                    .id("new-task")
                    .role(Role::Button)
                    .aria_label(tr("New task"))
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
                    .child(tr("New task"))
                    .on_click(open(RunRoute::Home)),
            )
            .children(pages.into_iter().map(|(route, icon, label, count)| {
                row(ui::id("run-page", &label), Some(icon), label, is(&route), p)
                    .when(count > 0, |this| {
                        this.child(div().text_12().medium().child(count.to_string()))
                    })
                    .on_click(open(route))
            }));

        let mut people = v_flex().px_1().py_2().gap_0p5().child(
            h_flex()
                .h_8()
                .mb(px(-2.))
                .px_3()
                .text_12()
                .medium()
                .text_color(p.sidebar_foreground.opacity(0.7))
                .child(tr("Teammates")),
        );
        if let Some(state) = state {
            people = people
                .children(state.bots.iter().map(|bot| {
                    let dm = state.dm(&bot.id);
                    let route = match dm {
                        Some(dm) => RunRoute::Thread(dm.id.clone()),
                        None => RunRoute::EditTeammate(bot.id.clone()),
                    };
                    row(ui::id("bot", &bot.id), None, "", is(&route), p)
                        .aria_label(bot.name.clone())
                        .child(avatar(
                            &bot.name,
                            bot.icon.as_deref(),
                            Some(&bot.accent),
                            avatar::Size::Small,
                            p,
                        ))
                        .child(div().flex_1().min_w_0().truncate().child(bot.name.clone()))
                        .when(dm.is_some_and(|dm| dm.unread), |this| {
                            this.child(unread_dot(p))
                        })
                        .on_click(open(route))
                }))
                .children({
                    let mut groups = state.groups();
                    groups.sort_by_key(|group| !group.pinned);
                    groups.into_iter().map(|group| {
                        let route = RunRoute::Thread(group.id.clone());
                        row(
                            ui::id("group", &group.id),
                            Some(Lucide::Users),
                            group.title.clone(),
                            is(&route),
                            p,
                        )
                        .when(group.unread, |this| {
                            this.font_semibold().child(unread_dot(p))
                        })
                        .on_click(open(route))
                    })
                })
                .child(
                    row(
                        "add-teammate",
                        Some(Lucide::Plus),
                        tr("Add teammate"),
                        false,
                        p,
                    )
                    .on_click(open(RunRoute::NewTeammate)),
                );
        } else if data.failed || data.configured == Some(false) {
            people = people.child(
                div()
                    .px_2()
                    .py_1()
                    .text_14()
                    .text_color(p.muted_foreground)
                    .child(tr("Run is unavailable")),
            );
        } else {
            people = people.child(
                h_flex()
                    .h_9()
                    .px_2()
                    .gap_2()
                    .child(Skeleton::new().size_4().rounded(p.r_md()))
                    .child(Skeleton::new().h_4().w(px(140.)).rounded(p.r_md())),
            );
        }
        v_flex()
            .id("run-sidebar")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .child(top)
            .child(people)
    }
}
