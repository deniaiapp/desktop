//! The sheet's 48px header: the sidebar button, announcements that take turns,
//! and the window controls.

use std::time::Duration;

use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, TitleBar, h_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::i18n::{is_japanese, msg, tr, trf};
use crate::motion::announce;
use crate::palette::Palette;
use crate::shell::ToggleSidebar;
use crate::store::{open_web, store};
use crate::ui::{self, Kind, Scale, Type as _};

pub const HEIGHT: f32 = 48.;
/// The set of announcements, as the web names it: dismissing hides this set.
const ANNOUNCEMENTS: &str = "deni-announcements-2026-08-terms";
const ROTATION: Duration = Duration::from_secs(8);

struct Announcement {
    icon: Lucide,
    text: &'static str,
    action: &'static str,
    path: &'static str,
}

const ITEMS: [Announcement; 3] = [
    Announcement {
        icon: Lucide::CodeXml,
        text: msg("Flixa - A low-cost, high-performance coding agent"),
        action: msg("Download"),
        path: "/flixa",
    },
    Announcement {
        icon: Lucide::ScrollText,
        text: msg("Updates - Check out the latest changes"),
        action: msg("Read"),
        path: "/changelog",
    },
    Announcement {
        icon: Lucide::ShieldCheck,
        text: msg("2FA - Enhance your security with two-factor authentication"),
        action: msg("Setup"),
        path: "/account/security",
    },
];

/// The day Run closes; its pages say so while it is read-only.
fn run_end() -> String {
    if is_japanese() {
        "2026年12月31日".into()
    } else {
        "December 31, 2026".into()
    }
}

pub struct Header {
    shown: usize,
    /// How often the announcement has changed; the first one is just there.
    turns: usize,
    /// A page of Run is open.
    run: bool,
    _rotation: Task<()>,
    _store: Subscription,
}

impl Header {
    pub fn new(_: &mut Window, cx: &mut Context<Self>) -> Self {
        // Any order will do; the clock is random enough.
        let first = chrono::Utc::now().timestamp_subsec_millis() as usize % ITEMS.len();
        let rotation = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(ROTATION).await;
                let next = this.update(cx, |this, cx| {
                    this.shown = (this.shown + 1) % ITEMS.len();
                    this.turns += 1;
                    cx.notify();
                });
                if next.is_err() {
                    return;
                }
            }
        });
        Self {
            shown: first,
            turns: 0,
            run: false,
            _rotation: rotation,
            // It says when Run is read-only.
            _store: cx.observe(&store(cx), |_, _, cx| cx.notify()),
        }
    }

    pub fn set_run(&mut self, run: bool, cx: &mut Context<Self>) {
        if self.run != run {
            self.run = run;
            cx.notify();
        }
    }

    /// Stays for as long as Run is read-only; it cannot be dismissed.
    fn run_notice(p: Palette) -> Div {
        let text = trf(
            "Deni Run is now read-only and ends on {date}. Save any conversations you need before then.",
            &[("date", &run_end())],
        );
        h_flex()
            .flex_1()
            .min_w_0()
            .gap_2()
            .text_14()
            .medium()
            .text_color(p.foreground)
            .child(Icon::new(Lucide::CalendarClock).size_4().flex_shrink_0())
            .child(div().min_w_0().truncate().child(text))
            .child(
                ui::link("run-notice", "", |_, _, cx| {
                    let locale = if is_japanese() { "ja" } else { "en" };
                    cx.open_url(&format!(
                        "https://support.deniai.app/{locale}/run/get-started"
                    ));
                })
                .flex()
                .items_center()
                .gap_1()
                .flex_shrink_0()
                .text_color(p.primary)
                .aria_label(tr("Learn more"))
                .child(tr("Learn more"))
                .child(Icon::new(Lucide::ArrowRight).size_3()),
            )
    }
}

impl Render for Header {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let settings = crate::desktop::settings(cx);
        let item = &ITEMS[self.shown];
        let notice = (self.run && crate::run::read_only(cx)).then(|| Self::run_notice(p));
        let pinned = notice.is_some();
        let announcement = (!pinned
            && settings.dismissed_announcement.as_deref() != Some(ANNOUNCEMENTS))
        .then(|| {
            let path = item.path;
            let text = h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .text_14()
                .child(Icon::new(item.icon).size_4().flex_shrink_0().text_color(
                    if item.path == "/account/security" {
                        p.success
                    } else {
                        p.primary
                    },
                ))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .text_color(p.muted_foreground)
                        .child(tr(item.text)),
                )
                .child(
                    ui::link("announcement", "", move |_, _, cx| open_web(path, cx))
                        .flex()
                        .items_center()
                        .gap_1()
                        .flex_shrink_0()
                        .medium()
                        .text_color(p.foreground)
                        .aria_label(tr(item.action))
                        .child(tr(item.action))
                        .child(Icon::new(Lucide::ArrowRight).size_3()),
                );
            let text = if self.turns == 0 {
                text.into_any_element()
            } else {
                announce(("announcement-shown", self.turns), text)
            };
            h_flex().flex_1().min_w_0().gap_2().child(text).child(
                ui::icon_button(
                    "announcement-close",
                    Kind::Ghost,
                    Scale::Xs,
                    Lucide::X,
                    tr("Dismiss"),
                    cx,
                )
                .text_color(p.muted_foreground)
                .on_click(cx.listener(|_, _, _, cx| {
                    crate::desktop::update_settings(cx, |settings| {
                        settings.dismissed_announcement = Some(ANNOUNCEMENTS.into())
                    });
                })),
            )
        });
        // GPUI clips children to a rectangle, not to the sheet's rounded
        // corners, so the header rounds its own top corners.
        TitleBar::new()
            .h(px(HEIGHT))
            .rounded_tl(p.r_sheet())
            .rounded_tr(p.r_sheet())
            .pt(px(4.))
            .pl_0()
            .pr(px(8.))
            // `border-highlight/60 bg-secondary/50 dark:bg-highlight/10`
            .bg(match (pinned, p.is_dark()) {
                (false, _) => p.background,
                (true, false) => p.background.blend(p.secondary.opacity(0.5)),
                (true, true) => p.background.blend(p.highlight.opacity(0.1)),
            })
            .border_color(if pinned {
                p.highlight.opacity(0.6)
            } else {
                p.border
            })
            .child(
                h_flex()
                    .size_full()
                    .px_4()
                    .gap_2()
                    .child(
                        ui::icon_button(
                            "toggle-sidebar",
                            Kind::Ghost,
                            Scale::Sm,
                            Lucide::PanelLeft,
                            tr("Toggle sidebar"),
                            cx,
                        )
                        .ml(px(-4.))
                        .on_click(|_, window, cx| {
                            window.dispatch_action(Box::new(ToggleSidebar), cx)
                        }),
                    )
                    .when(announcement.is_none() && !pinned, |this| {
                        this.child(div().flex_1())
                    })
                    .children(notice)
                    .children(announcement),
            )
    }
}
