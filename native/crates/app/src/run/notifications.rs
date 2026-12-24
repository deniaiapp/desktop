//! Notifications (`run-notifications-page.tsx`): what teammates finished,
//! failed at, or need help with.

use deni_api::Method;
use deni_api::run::{Notification, NotificationList};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::tr;
use crate::palette::Palette;
use crate::run::data::{reload, run};
use crate::run::{error_text, excerpt, page, quiet};
use crate::store::{self, Route, RunRoute, navigate, request};
use crate::ui::{self, Kind, Scale, Type as _};

pub struct Notifications {
    items: Option<Vec<Notification>>,
}

impl Notifications {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut view = Self { items: None };
        view.load(window, cx);
        view
    }

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let api = store::api(cx);
        request(
            window,
            cx,
            async move { api.run_get::<NotificationList>("notifications").await },
            |this, result, window, cx| {
                match result {
                    Ok(list) => this.items = Some(list.notifications),
                    Err(error) => {
                        this.items.get_or_insert_default();
                        ui::error(error_text(&error), window, cx);
                    }
                }
                cx.notify();
            },
        );
    }

    /// Marks one notification read, or all of them.
    fn mark(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let now = chrono::Utc::now().to_rfc3339();
        for item in self.items.iter_mut().flatten() {
            if id.as_ref().is_none_or(|id| &item.id == id) {
                item.read_at.get_or_insert_with(|| now.clone());
            }
        }
        cx.notify();
        let api = store::api(cx);
        let body = match id {
            Some(id) => json!({ "id": id }),
            None => json!({ "all": true }),
        };
        request(
            window,
            cx,
            async move {
                api.run_send::<Value>(Method::PATCH, "notifications", &body)
                    .await
            },
            |this, result, window, cx| {
                if let Err(error) = result {
                    ui::error(error_text(&error), window, cx);
                    this.load(window, cx);
                }
                reload(cx);
            },
        );
    }

    fn render_item(
        &self,
        index: usize,
        item: &Notification,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let unread = item.read_at.is_none();
        let kind = match item.kind.as_str() {
            "completed" => tr("Completed"),
            "failed" => tr("Failed"),
            "approval" => tr("Approval"),
            "takeover" => tr("Takeover"),
            "info" => tr("Info"),
            other => other.to_string().into(),
        };
        let thread = item.job_id.as_ref().and_then(|id| {
            let data = run(cx).read(cx);
            let job = data.state.as_ref()?.jobs.iter().find(|job| &job.id == id)?;
            Some(job.thread_id.clone())
        });
        let (opened, read) = (item.id.clone(), item.id.clone());
        h_flex()
            .items_start()
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .when(index > 0, |this| this.border_t_1().border_color(p.border))
            .child(
                v_flex()
                    .min_w_0()
                    .gap_1()
                    .child(
                        h_flex()
                            .gap_2()
                            .child(if item.kind == "failed" {
                                ui::badge(
                                    kind,
                                    p.destructive.opacity(if p.is_dark() { 0.2 } else { 0.1 }),
                                    p.destructive,
                                    p,
                                )
                            } else {
                                ui::secondary_badge(kind, p)
                            })
                            .child(
                                div()
                                    .text_14()
                                    .when(unread, |this| this.font_semibold())
                                    .child(item.title.clone()),
                            ),
                    )
                    .child(excerpt(&item.body, 3, p))
                    .child(
                        div()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .child(crate::dates::stamp(&item.created_at)),
                    ),
            )
            .child(
                v_flex()
                    .flex_shrink_0()
                    .items_end()
                    .gap_1()
                    .children(thread.map(|thread| {
                        ui::button(
                            ui::id("open", &item.id),
                            Kind::Ghost,
                            Scale::Sm,
                            None,
                            tr("Open"),
                            cx,
                        )
                        .on_click(cx.listener(
                            move |this, _, window, cx| {
                                if unread {
                                    this.mark(Some(opened.clone()), window, cx);
                                }
                                navigate(Route::Run(RunRoute::Thread(thread.clone())), cx);
                            },
                        ))
                    }))
                    .when(unread, |this| {
                        this.child(
                            ui::button(
                                ui::id("read", &item.id),
                                Kind::Ghost,
                                Scale::Sm,
                                None,
                                tr("Mark read"),
                                cx,
                            )
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.mark(Some(read.clone()), window, cx)
                                },
                            )),
                        )
                    }),
            )
    }
}

impl Render for Notifications {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let items = self.items.as_deref();
        let unread = items.is_some_and(|items| items.iter().any(|item| item.read_at.is_none()));
        let body = match items {
            None => ui::loading(p),
            Some([]) => quiet(tr("No notifications."), p),
            Some(items) => v_flex()
                .rounded(p.r_lg())
                .border_1()
                .border_color(p.border)
                .children(
                    items
                        .iter()
                        .enumerate()
                        .map(|(index, item)| self.render_item(index, item, p, cx)),
                ),
        };
        let actions = unread
            .then(|| {
                ui::button(
                    "read-all",
                    Kind::Outline,
                    Scale::Normal,
                    Some(Lucide::CheckCheck),
                    tr("Mark all read"),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.mark(None, window, cx)))
                .into_any_element()
            })
            .into_iter()
            .collect();
        page(tr("Notifications"), None, actions, body, p)
    }
}
