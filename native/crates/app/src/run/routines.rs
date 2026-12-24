//! Routines (`run-routines-page.tsx`): work teammates do on a schedule.

use std::cell::Cell;
use std::rc::Rc;

use deni_api::Method;
use deni_api::run::Routine;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    h_flex,
    input::{InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::data::{reload, run};
use crate::run::{error_text, excerpt, field, page, quiet};
use crate::shell::dialogs::text_input;
use crate::store::{self, request};
use crate::ui::{self, ButtonExt as _, Choice, Kind, Scale, Type as _};

struct Form {
    /// How wide the fields are.
    width: Rc<Cell<Pixels>>,
    bot: String,
    name: Entity<InputState>,
    instructions: Entity<TextareaState>,
    cron: Entity<InputState>,
    timezone: Entity<InputState>,
    busy: bool,
    error: Option<SharedString>,
}

pub struct Routines {
    form: Option<Form>,
    _data: Subscription,
}

impl Routines {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            form: None,
            _data: cx.observe(&run(cx), |_, _, cx| cx.notify()),
        }
    }

    fn add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (bot, timezone) = run(cx)
            .read(cx)
            .state
            .as_ref()
            .map(|state| {
                let bot = state.bots.first().map(|bot| bot.id.clone());
                (bot.unwrap_or_default(), state.timezone.clone())
            })
            .unwrap_or_default();
        self.form = Some(Form {
            width: Rc::new(Cell::new(px(800.))),
            bot,
            name: text_input("", tr("Monday inbox summary"), window, cx),
            instructions: cx.new(|cx| TextareaState::new(window, cx).auto_grow(2, 24)),
            cron: text_input("0 9 * * 1", "", window, cx),
            timezone: text_input(timezone, "", window, cx),
            busy: false,
            error: None,
        });
        cx.notify();
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(form) = self.form.as_mut().filter(|form| !form.busy) else {
            return;
        };
        let data = run(cx);
        let thread = data
            .read(cx)
            .state
            .as_ref()
            .and_then(|state| state.dm(&form.bot))
            .map(|thread| thread.id.clone());
        let body = json!({
            "botId": form.bot,
            "threadId": thread,
            "name": form.name.read(cx).value(),
            "instructions": form.instructions.read(cx).value(),
            "cron": form.cron.read(cx).value(),
            "timezone": form.timezone.read(cx).value(),
        });
        form.busy = true;
        form.error = None;
        cx.notify();
        let api = store::api(cx);
        request(
            window,
            cx,
            async move { api.run_send::<Value>(Method::POST, "routines", &body).await },
            |this, result, window, cx| {
                match result {
                    Ok(_) => {
                        reload(cx);
                        ui::success(tr("Routine created."), window, cx);
                        this.form = None;
                    }
                    Err(error) => {
                        if let Some(form) = &mut this.form {
                            form.busy = false;
                            form.error = Some(error_text(&error));
                        }
                    }
                }
                cx.notify();
            },
        );
    }

    fn enable(&mut self, id: String, enabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        run(cx).update(cx, |data, cx| {
            let routine = data
                .state
                .as_mut()
                .and_then(|state| state.routines.iter_mut().find(|routine| routine.id == id));
            if let Some(routine) = routine {
                routine.enabled = enabled;
                cx.notify();
            }
        });
        let body = json!({ "id": id, "enabled": enabled });
        self.change(Method::PATCH, body, window, cx);
    }

    fn change(&mut self, method: Method, body: Value, window: &mut Window, cx: &mut Context<Self>) {
        let api = store::api(cx);
        request(
            window,
            cx,
            async move { api.run_send::<Value>(method, "routines", &body).await },
            |_, result, window, cx| {
                if let Err(error) = result {
                    ui::error(error_text(&error), window, cx);
                }
                reload(cx);
            },
        );
    }

    fn render_form(
        &self,
        form: &Form,
        window: &Window,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let data = run(cx).read(cx);
        let state = data.state.as_ref();
        let teammates = state
            .map(|state| {
                state
                    .bots
                    .iter()
                    .map(|bot| Choice::new(bot.id.clone(), bot.name.clone()))
                    .collect()
            })
            .unwrap_or_default();
        let ready = state.is_some_and(|state| state.dm(&form.bot).is_some());
        let weak = cx.weak_entity();
        let measured = form.width.clone();
        v_flex()
            .gap_7()
            // A select draws at a set width.
            .on_children_prepainted(move |bounds, window, _| {
                if let Some(bounds) = bounds.first()
                    && measured.replace(bounds.size.width) != bounds.size.width
                {
                    window.refresh();
                }
            })
            .child(field(
                tr("Teammate"),
                ui::select(
                    "teammate",
                    tr("Teammate"),
                    form.width.get().into(),
                    teammates,
                    &form.bot,
                    move |bot, _, cx| {
                        _ = weak.update(cx, |this, cx| {
                            if let Some(form) = &mut this.form {
                                form.bot = bot;
                            }
                            cx.notify();
                        });
                    },
                    cx,
                ),
                p,
            ))
            .child(field(
                tr("Name"),
                ui::input(&form.name, tr("Name"), window, cx),
                p,
            ))
            .child(field(
                tr("Instructions"),
                ui::textarea(&form.instructions, tr("Instructions"), window, cx),
                p,
            ))
            .child(
                h_flex()
                    .items_start()
                    .gap_4()
                    .child(
                        field(
                            tr("Schedule (cron)"),
                            ui::input(&form.cron, tr("Schedule (cron)"), window, cx)
                                .font_family(crate::fonts::MONO),
                            p,
                        )
                        .child(quiet(
                            tr("Minute hour day month weekday, e.g. 0 9 * * 1"),
                            p,
                        ))
                        .flex_1()
                        .min_w_0(),
                    )
                    .child(
                        field(
                            tr("Time zone"),
                            ui::input(&form.timezone, tr("Time zone"), window, cx),
                            p,
                        )
                        .flex_1()
                        .min_w_0(),
                    ),
            )
            .children(
                form.error
                    .clone()
                    .map(|error| div().text_14().text_color(p.destructive).child(error)),
            )
            .child(
                h_flex()
                    .mt(px(-12.))
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button(
                            "cancel",
                            Kind::Outline,
                            Scale::Normal,
                            None,
                            tr("Cancel"),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.form = None;
                            cx.notify();
                        })),
                    )
                    .child(
                        ui::button(
                            "create",
                            Kind::Primary,
                            Scale::Normal,
                            None,
                            tr("Create routine"),
                            cx,
                        )
                        .off(form.busy || !ready)
                        .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                    ),
            )
            .into_any_element()
    }

    fn render_routine(
        &self,
        routine: Routine,
        teammate: String,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let weak = cx.weak_entity();
        let (switched, deleted) = (routine.id.clone(), routine.id.clone());
        let next = routine.next_run_at.as_deref().filter(|_| routine.enabled);
        ui::card(p)
            .p_4()
            .gap_4()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .min_w_0()
                            .child(div().text_16().medium().child(routine.name))
                            .child(
                                h_flex()
                                    .gap_1()
                                    .text_14()
                                    .text_color(p.muted_foreground)
                                    .child(format!("{teammate} ·"))
                                    .child(
                                        div().font_family(crate::fonts::MONO).child(routine.cron),
                                    )
                                    .child(format!("· {}", routine.timezone)),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_shrink_0()
                            .gap_2()
                            .child(ui::switch(
                                ui::id("enabled", &routine.id),
                                tr("Enabled"),
                                routine.enabled,
                                false,
                                {
                                    let weak = weak.clone();
                                    move |on, window, cx| {
                                        _ = weak.update(cx, |this, cx| {
                                            this.enable(switched.clone(), on, window, cx)
                                        });
                                    }
                                },
                                p,
                            ))
                            .child(
                                ui::button(
                                    ui::id("delete", &routine.id),
                                    Kind::Ghost,
                                    Scale::Sm,
                                    None,
                                    tr("Delete"),
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    let (weak, id) = (weak.clone(), deleted.clone());
                                    ui::confirm(
                                        tr("Delete routine"),
                                        tr("Delete this routine?"),
                                        tr("Delete"),
                                        move |window, cx| {
                                            _ = weak.update(cx, |this, cx| {
                                                let body = json!({ "id": id });
                                                this.change(Method::DELETE, body, window, cx)
                                            });
                                        },
                                        window,
                                        cx,
                                    );
                                }),
                            ),
                    ),
            )
            .child(
                v_flex()
                    .gap_1()
                    .text_14()
                    .text_color(p.muted_foreground)
                    .child(excerpt(&routine.instructions, 2, p))
                    .children(next.map(|next| {
                        trf("Next run: {time}", &[("time", &crate::dates::stamp(next))])
                    }))
                    .children(routine.last_error.map(|error| {
                        div()
                            .text_color(p.destructive)
                            .child(trf("Last run failed: {error}", &[("error", &error)]))
                    })),
            )
    }
}

impl Render for Routines {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let routines: Vec<(Routine, String)> = run(cx)
            .read(cx)
            .state
            .as_ref()
            .map(|state| {
                state
                    .routines
                    .iter()
                    .map(|routine| {
                        let bot = state.bot(&routine.bot_id).map(|bot| bot.name.clone());
                        (routine.clone(), bot.unwrap_or_default())
                    })
                    .collect()
            })
            .unwrap_or_default();
        let body = v_flex()
            .gap_6()
            .children(self.form.as_ref().map(|form| {
                ui::card(p)
                    .p_6()
                    .child(self.render_form(form, window, p, cx))
            }))
            .when(routines.is_empty() && self.form.is_none(), |this| {
                this.child(quiet(tr("No routines yet."), p))
            })
            .children(
                routines
                    .into_iter()
                    .map(|(routine, bot)| self.render_routine(routine, bot, p, cx)),
            );
        let action = ui::button(
            "new-routine",
            Kind::Primary,
            Scale::Normal,
            Some(Lucide::Plus),
            tr("New routine"),
            cx,
        )
        .off(self.form.is_some())
        .on_click(cx.listener(|this, _, window, cx| this.add(window, cx)))
        .into_any_element();
        page(tr("Routines"), None, vec![action], body, p)
    }
}
