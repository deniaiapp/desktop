//! The settings pages (`settings-wrapper.tsx`): the nav with the month's usage
//! below it, and one page. Pages this app does not have open in the browser.

use deni_api::types::Pool;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::dates;
use crate::i18n::{tr, trf};
use crate::pages::{appearance, desktop_page, personalize::Personalize, projects::Projects};
use crate::palette::Palette;
use crate::store::{Route, SettingsPage, Store, navigate, open_web, store};
use crate::ui::{self, Type as _};

pub struct Settings {
    page: SettingsPage,
    /// The pages with state of their own.
    body: Option<AnyView>,
    _store: Subscription,
}

enum To {
    Page(SettingsPage),
    Web(&'static str),
}

impl Settings {
    pub fn new(page: SettingsPage, window: &mut Window, cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.reload_plan(cx));
        let body = match page {
            SettingsPage::Personalize => Some(cx.new(|cx| Personalize::new(window, cx)).into()),
            SettingsPage::Projects => Some(cx.new(Projects::new).into()),
            SettingsPage::Desktop => {
                crate::desktop::reset_update_status(cx);
                None
            }
            SettingsPage::Appearance => None,
        };
        Self {
            page,
            body,
            _store: cx.observe(&store(cx), |_, _, cx| cx.notify()),
        }
    }

    fn item(
        &self,
        id: &'static str,
        label: SharedString,
        icon: Lucide,
        to: To,
        p: Palette,
    ) -> AnyElement {
        let active = matches!(to, To::Page(page) if page == self.page);
        let web = matches!(to, To::Web(_));
        h_flex()
            .id(id)
            .group(id)
            .role(Role::Link)
            .aria_label(label.clone())
            .tab_stop(true)
            .h_9()
            .flex_shrink_0()
            .gap_2p5()
            .px_3()
            .rounded(p.r_button())
            .text_14()
            .whitespace_nowrap()
            .map(|this| {
                if active {
                    this.bg(p.secondary)
                        .text_color(p.secondary_foreground)
                        .medium()
                } else {
                    this.text_color(p.muted_foreground)
                        .hover(|style| style.bg(p.accent).text_color(p.accent_foreground))
                }
            })
            .focus_visible(|style| style.shadow(ui::focus_ring(p)))
            .child(Icon::new(icon).size_4())
            .child(div().flex_1().child(label))
            .when(web, |this| {
                // These open in the browser.
                this.child(
                    div()
                        .opacity(0.)
                        .group_hover(id, |style| style.opacity(0.6))
                        .child(Icon::new(Lucide::ArrowUpRight).size_3p5()),
                )
            })
            .on_click(move |_, _, cx| match to {
                To::Page(page) => navigate(Route::Settings(page), cx),
                To::Web(path) => open_web(path, cx),
            })
            .into_any_element()
    }

    fn groups(&self, store: &Store, p: Palette) -> Vec<(SharedString, Vec<AnyElement>)> {
        let item = |id, label, icon, to| self.item(id, label, icon, to, p);
        let page = |page| To::Page(page);
        vec![
            (
                tr("Account"),
                vec![
                    item(
                        "nav-account",
                        tr("Account"),
                        Lucide::User,
                        To::Web("/account/settings"),
                    ),
                    item(
                        "nav-security",
                        tr("Security"),
                        Lucide::Shield,
                        To::Web("/account/security"),
                    ),
                    item(
                        "nav-keys",
                        tr("API Keys"),
                        Lucide::KeyRound,
                        To::Web("/settings/api-keys"),
                    ),
                ],
            ),
            (
                tr("Preferences"),
                [
                    Some(item(
                        "nav-appearance",
                        tr("Appearance"),
                        Lucide::Palette,
                        page(SettingsPage::Appearance),
                    )),
                    store.features.memory.then(|| {
                        item(
                            "nav-personalize",
                            tr("Personalize"),
                            Lucide::Sparkles,
                            page(SettingsPage::Personalize),
                        )
                    }),
                    Some(item(
                        "nav-projects",
                        tr("Projects"),
                        Lucide::FolderClosed,
                        page(SettingsPage::Projects),
                    )),
                    Some(item(
                        "nav-desktop",
                        tr("Desktop app"),
                        Lucide::Monitor,
                        page(SettingsPage::Desktop),
                    )),
                    Some(item(
                        "nav-import",
                        tr("Import"),
                        Lucide::Upload,
                        To::Web("/settings/import"),
                    )),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
            (
                tr("Plan"),
                [
                    store.features.billing.then(|| {
                        item(
                            "nav-billing",
                            tr("Billing"),
                            Lucide::CreditCard,
                            To::Web("/settings/billing"),
                        )
                    }),
                    Some(item(
                        "nav-ads",
                        tr("Ads"),
                        Lucide::Megaphone,
                        To::Web("/settings/ads"),
                    )),
                    Some(item(
                        "nav-team",
                        tr("Team"),
                        Lucide::Users,
                        To::Web("/settings/team"),
                    )),
                ]
                .into_iter()
                .flatten()
                .collect(),
            ),
        ]
    }

    fn render_nav(&self, store: &Store, p: Palette) -> impl IntoElement {
        v_flex()
            .id("settings-nav")
            .role(Role::Navigation)
            .aria_label(tr("Settings"))
            .w(px(224.))
            .flex_shrink_0()
            .max_h_full()
            .pt(px(28.))
            .pb_12()
            .gap_5()
            .overflow_y_scroll()
            .children(self.groups(store, p).into_iter().map(|(label, items)| {
                v_flex()
                    .flex_shrink_0()
                    .gap_0p5()
                    .child(
                        div()
                            .px_3()
                            .pb_1()
                            .text_12()
                            .medium()
                            .text_color(p.muted_foreground)
                            .child(label),
                    )
                    .children(items)
            }))
            .child(
                v_flex()
                    .flex_shrink_0()
                    .px_3()
                    .pt_4()
                    .gap_3()
                    .border_t_1()
                    .border_color(p.border)
                    .text_14()
                    .when(store.features.billing, |this| {
                        this.child(
                            v_flex()
                                .gap_0p5()
                                .child(
                                    div()
                                        .text_12()
                                        .text_color(p.muted_foreground)
                                        .child(tr("Your Plan")),
                                )
                                .child(div().font_semibold().child(store.plan_name())),
                        )
                    })
                    .children(
                        store
                            .plan
                            .pool
                            .as_ref()
                            .map(|pool| usage_meter(pool, store.plan.max_mode, p)),
                    ),
            )
    }
}

/// The month's usage (`CombinedUsageMeter`).
fn usage_meter(pool: &Pool, max_mode: bool, p: Palette) -> impl IntoElement {
    let share = |value: f64| {
        if pool.limit > 0. {
            value / pool.limit * 100.
        } else {
            0.
        }
    };
    let used = share(pool.used.total());
    let percent = |value: f64| format!("{value:.1}");
    let segments = [
        (tr("Deni AI Chat"), pool.used.chat, p.usage_chat),
        (tr("Flixa"), pool.used.flixa, p.usage_flixa),
        (tr("Deni Run"), pool.used.run, p.usage_run),
        (tr("Deni One"), pool.used.one, p.usage_one),
    ];
    let legend: Vec<_> = segments
        .into_iter()
        .filter(|(_, value, _)| *value > 0.)
        .map(|(label, value, color)| {
            let share = share(value);
            h_flex()
                .gap_1p5()
                .child(div().size_2().rounded_full().bg(color))
                .child(label)
                .child(if share < 0.05 {
                    "<0.1%".to_string()
                } else {
                    format!("{share:.1}%")
                })
        })
        .collect();
    v_flex()
        .gap_1p5()
        .child(div().text_12().text_color(p.muted_foreground).child(trf(
            "Resets on {date}",
            &[("date", &dates::full(&pool.period_end))],
        )))
        .child(
            v_flex()
                .gap_2()
                .child(
                    h_flex().justify_between().child(tr("Monthly usage")).child(
                        div()
                            .text_color(p.muted_foreground)
                            .child(trf("{percent}% used", &[("percent", &percent(used))])),
                    ),
                )
                .child(ui::usage_track(pool, 8., p))
                .when(!legend.is_empty(), |this| {
                    this.child(
                        h_flex()
                            .flex_wrap()
                            .gap_x_3()
                            .gap_y_1()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .children(legend),
                    )
                })
                .child(
                    h_flex()
                        .justify_between()
                        .text_12()
                        .text_color(p.muted_foreground)
                        .child(if max_mode {
                            h_flex()
                                .gap_1()
                                .child(
                                    Icon::new(Lucide::Zap)
                                        .size_3()
                                        .text_color(component::oklch(0.623, 0.214, 259.815)),
                                )
                                .child(tr("Max Mode active"))
                        } else {
                            div().child(trf(
                                "{percent}% remaining",
                                &[("percent", &percent((100. - used).max(0.)))],
                            ))
                        })
                        .child(trf(
                            "Resets {date}",
                            &[("date", &dates::short(&pool.period_end))],
                        )),
                ),
        )
}

impl Render for Settings {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        // The web's `lg` breakpoint.
        let wide = window.viewport_size().width >= px(1024.);
        let nav = {
            let store = store(cx);
            let store = store.read(cx);
            if wide {
                self.render_nav(store, p).into_any_element()
            } else {
                h_flex()
                    .id("settings-nav")
                    .flex_shrink_0()
                    .w_full()
                    .pt(px(28.))
                    .gap_1()
                    .overflow_x_scroll()
                    .children(
                        self.groups(store, p)
                            .into_iter()
                            .flat_map(|(_, items)| items),
                    )
                    .into_any_element()
            }
        };
        let body = match (&self.body, self.page) {
            (Some(body), _) => body.clone().into_any_element(),
            (None, SettingsPage::Desktop) => desktop_page::render(cx).into_any_element(),
            _ => appearance::render(cx).into_any_element(),
        };
        div().size_full().flex().justify_center().child(
            div()
                .flex()
                .when(!wide, |this| this.flex_col().gap_6())
                .when(wide, |this| this.items_start().gap(px(32.)))
                .size_full()
                .max_w(px(1152. + 56.))
                .pl(px(28.))
                .pr(px(20.))
                .child(nav)
                .child(
                    div()
                        .id("settings-body")
                        .flex_1()
                        .when(wide, |this| this.h_full())
                        .min_h_0()
                        .min_w_0()
                        .overflow_y_scroll()
                        // Room for the shadows of cards.
                        .px_2()
                        .child(
                            div()
                                .w_full()
                                .max_w(px(832.))
                                .when(wide, |this| this.pt(px(28.)))
                                .pb_12()
                                .child(body),
                        ),
                ),
        )
    }
}
