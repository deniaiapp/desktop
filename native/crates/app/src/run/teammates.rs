//! The forms of a teammate (`teammate-form.tsx`) and a group
//! (`run-group-form.tsx`).

use deni_api::Method;
use deni_api::run::{Bot, CreatedThread};
use gpui_kit::component::{
    StyledExt as _, h_flex,
    input::{InputEvent, InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::avatar::{self, CHARACTERS, avatar, character, ringed};
use crate::run::data::{reload, run};
use crate::run::{error_text, field, page, quiet};
use crate::shell::dialogs::text_input;
use crate::store::{self, Route, RunRoute, navigate, request};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

/// The teammates every account starts with; they cannot be deleted.
const DEFAULTS: [&str; 3] = ["chief", "research", "ops"];
/// What a teammate can be given, in the order the server keeps it.
const TOOLS: [&str; 9] = [
    "files", "shell", "browser", "web", "mcp", "memory", "skills", "routines", "handoff",
];
/// Those that need the shared computer.
const COMPUTER_TOOLS: [&str; 3] = ["files", "shell", "browser"];

fn tool_text(tool: &str) -> (SharedString, SharedString) {
    match tool {
        "files" => (tr("Files"), tr("Read and write files in the workspace")),
        "shell" => (tr("Terminal"), tr("Run commands in the sandbox")),
        "browser" => (tr("Browser"), tr("Open and operate web pages")),
        "web" => (tr("Web search"), tr("Search the web")),
        "mcp" => (tr("Connectors"), tr("Use connected MCP servers")),
        "memory" => (tr("Memory"), tr("Remember facts across conversations")),
        "skills" => (tr("Skills"), tr("Follow saved procedures")),
        "routines" => (tr("Routines"), tr("Schedule recurring work")),
        _ => (tr("Handoffs"), tr("Ask other teammates for help")),
    }
}

/// Adds a teammate, or edits one.
pub struct TeammateForm {
    /// The teammate being edited.
    id: Option<String>,
    name: Entity<InputState>,
    job: Entity<InputState>,
    instructions: Entity<TextareaState>,
    emoji: Entity<InputState>,
    icon: Option<String>,
    tools: Vec<&'static str>,
    computer: bool,
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl TeammateForm {
    pub fn new(id: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let data = run(cx);
        let bot = id
            .as_ref()
            .and_then(|id| data.read(cx).state.as_ref()?.bot(id))
            .cloned();
        let Bot {
            name,
            icon,
            job,
            instructions,
            tools,
            computer_access,
            ..
        } = bot.unwrap_or_default();
        let name = text_input(name, "", window, cx);
        let job = text_input(job, tr("Research and reports"), window, cx);
        let emoji = text_input("", tr("Emoji"), window, cx);
        let instructions = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 24)
                .default_value(instructions)
        });
        let subscriptions = vec![
            cx.observe(&data, |_, _, cx| cx.notify()),
            cx.observe(&name, |_, _, cx| cx.notify()),
            cx.subscribe(&emoji, |this, emoji, event: &InputEvent, cx| {
                if matches!(event, InputEvent::Change) {
                    let text: String = emoji.read(cx).value().trim().chars().take(8).collect();
                    this.icon = (!text.is_empty()).then_some(text);
                    cx.notify();
                }
            }),
        ];
        Self {
            id,
            name,
            job,
            instructions,
            emoji,
            icon,
            tools: match tools {
                Some(tools) => TOOLS
                    .into_iter()
                    .filter(|tool| tools.iter().any(|given| given == tool))
                    .collect(),
                None => TOOLS.to_vec(),
            },
            computer: computer_access != Some(false),
            busy: false,
            _subscriptions: subscriptions,
        }
    }

    fn existing(&self, cx: &App) -> Option<Bot> {
        let data = run(cx).read(cx);
        data.state.as_ref()?.bot(self.id.as_ref()?).cloned()
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let body = json!({
            "name": self.name.read(cx).value(),
            "job": self.job.read(cx).value(),
            "instructions": self.instructions.read(cx).value(),
            "icon": self.icon,
            "tools": (self.tools.len() < TOOLS.len()).then_some(&self.tools),
            "computerAccess": self.computer,
        });
        let api = store::api(cx);
        let id = self.id.clone();
        request(
            window,
            cx,
            async move {
                match id {
                    Some(id) => {
                        let path = format!("teammates/{}", deni_api::encode(&id));
                        api.run_send::<Value>(Method::PATCH, &path, &body).await?;
                        Ok(None)
                    }
                    None => api
                        .run_send::<CreatedThread>(Method::POST, "teammates", &body)
                        .await
                        .map(|created| Some(created.thread.id)),
                }
            },
            |this, result, window, cx| {
                this.busy = false;
                match result {
                    Ok(None) => {
                        reload(cx);
                        ui::success(tr("Teammate saved."), window, cx);
                    }
                    Ok(Some(thread)) => {
                        reload(cx);
                        ui::success(tr("Teammate added."), window, cx);
                        navigate(Route::Run(RunRoute::Thread(thread)), cx);
                    }
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                cx.notify();
            },
        );
    }

    fn delete(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = &self.id else { return };
        let (api, path) = (
            store::api(cx),
            format!("teammates/{}", deni_api::encode(id)),
        );
        request(
            window,
            cx,
            async move { api.run_delete(&path).await },
            |_, result, window, cx| match result {
                Ok(()) => {
                    reload(cx);
                    ui::success(tr("Teammate deleted."), window, cx);
                    navigate(Route::Run(RunRoute::Home), cx);
                }
                Err(error) => ui::error(error_text(&error), window, cx),
            },
        );
    }

    /// Drops something the teammate remembers.
    fn forget(&mut self, entry: String, window: &mut Window, cx: &mut Context<Self>) {
        let Some(id) = &self.id else { return };
        let (api, path) = (
            store::api(cx),
            format!("teammates/{}/memory", deni_api::encode(id)),
        );
        self.busy = true;
        cx.notify();
        request(
            window,
            cx,
            async move {
                api.run_send::<Value>(Method::DELETE, &path, &json!({ "ids": [entry] }))
                    .await
            },
            |this, result, window, cx| {
                this.busy = false;
                if let Err(error) = result {
                    ui::error(error_text(&error), window, cx);
                }
                reload(cx);
                cx.notify();
            },
        );
    }

    fn toggle(&mut self, tool: &'static str, cx: &mut Context<Self>) {
        let on = !self.tools.contains(&tool);
        self.tools = TOOLS
            .into_iter()
            .filter(|known| {
                if *known == tool {
                    on
                } else {
                    self.tools.contains(known)
                }
            })
            .collect();
        cx.notify();
    }

    fn render_icons(
        &self,
        accent: Option<&str>,
        window: &Window,
        p: Palette,
        cx: &Context<Self>,
    ) -> impl IntoElement {
        let name = self.name.read(cx).value();
        let shown = if name.trim().is_empty() { "?" } else { &name };
        h_flex()
            .gap_4()
            .child(avatar(
                shown,
                self.icon.as_deref(),
                accent,
                avatar::Size::Large,
                p,
            ))
            .child(
                h_flex()
                    .flex_1()
                    .flex_wrap()
                    .gap_2()
                    .children(CHARACTERS.iter().map(|name| {
                        let value = character(name);
                        let picked = self.icon.as_ref() == Some(&value);
                        div()
                            .id(ui::id("character", name))
                            .role(Role::Button)
                            .aria_label(tr("Character icon"))
                            .aria_selected(picked)
                            .tab_stop(true)
                            .rounded_full()
                            .cursor_pointer()
                            .focus_visible(|style| style.shadow(ui::focus_ring(p)))
                            .child(ringed(
                                "",
                                Some(&value),
                                if picked { p.primary } else { p.border },
                                avatar::Size::Medium,
                                p,
                            ))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.icon = Some(value.clone());
                                cx.notify();
                            }))
                    }))
                    .child(div().w(px(96.)).child(ui::input(
                        &self.emoji,
                        tr("Emoji icon"),
                        window,
                        cx,
                    )))
                    .child(
                        ui::button(
                            "initial",
                            Kind::Ghost,
                            Scale::Sm,
                            None,
                            tr("Use initial"),
                            cx,
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.icon = None;
                            cx.notify();
                        })),
                    ),
            )
    }

    fn render_tools(&self, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        let tool = |tool: &'static str| {
            let off = !self.computer && COMPUTER_TOOLS.contains(&tool);
            let on = !off && self.tools.contains(&tool);
            let (label, text) = tool_text(tool);
            h_flex()
                .id(ui::id("tool", tool))
                .role(Role::CheckBox)
                .aria_label(label.clone())
                .aria_selected(on)
                .flex_1()
                .min_w_0()
                .gap_3()
                .text_14()
                .when(off, |this| this.opacity(0.5))
                .when(!off, |this| {
                    this.tab_stop(true)
                        .on_click(cx.listener(move |this, _, _, cx| this.toggle(tool, cx)))
                })
                .child(ui::check_mark(on, false, p))
                .child(
                    v_flex()
                        .min_w_0()
                        .child(div().medium().child(label))
                        .child(div().text_color(p.muted_foreground).child(text)),
                )
        };
        v_flex()
            .gap_3()
            .child(div().text_14().medium().child(tr("Tools")))
            .children(TOOLS.chunks(2).map(|pair| {
                h_flex()
                    .items_start()
                    .gap_3()
                    .children(pair.iter().map(|name| tool(name)))
                    .when(pair.len() == 1, |this| this.child(div().flex_1()))
            }))
    }

    fn render_memory(&self, bot: &Bot, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        v_flex()
            .gap_2()
            .child(div().text_16().font_semibold().child(tr("Memory")))
            .child(
                v_flex()
                    .rounded(p.r_lg())
                    .border_1()
                    .border_color(p.border)
                    .children(bot.memory.iter().enumerate().map(|(index, entry)| {
                        let id = entry.id.clone();
                        h_flex()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .px_3()
                            .py_2()
                            .when(index > 0, |this| this.border_t_1().border_color(p.border))
                            .child(div().min_w_0().text_14().child(entry.text.clone()))
                            .child(
                                ui::button(
                                    ui::id("forget", &entry.id),
                                    Kind::Ghost,
                                    Scale::Sm,
                                    None,
                                    tr("Forget"),
                                    cx,
                                )
                                .off(self.busy)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.forget(id.clone(), window, cx),
                                )),
                            )
                    })),
            )
    }
}

impl Render for TeammateForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let existing = self.existing(cx);
        if self.id.is_some() && existing.is_none() {
            return page(
                tr("Teammate not found"),
                None,
                Vec::new(),
                quiet(tr("This teammate does not exist or was deleted."), p),
                p,
            )
            .into_any_element();
        }
        let (limit, count) = run(cx)
            .read(cx)
            .state
            .as_ref()
            .map(|state| (state.teammate_limit.limit, state.bots.len()))
            .unwrap_or_default();
        let left = limit.saturating_sub(count);
        let adding = existing.is_none();
        let full = adding && left == 0;
        let title = match &existing {
            Some(bot) => trf("Edit {name}", &[("name", &bot.name)]),
            None => tr("Add teammate"),
        };
        let description = (adding && !full).then(|| match left {
            1 => tr("You can add 1 more teammate on your plan."),
            left => trf(
                "You can add {remaining} more teammates on your plan.",
                &[("remaining", &left.to_string())],
            ),
        });
        let named = !self.name.read(cx).value().trim().is_empty();
        let weak = cx.weak_entity();
        let deletable = existing
            .as_ref()
            .filter(|bot| !DEFAULTS.contains(&bot.id.as_str()))
            .map(|bot| {
                let text = trf(
                    "Delete {name}? Its conversation is deleted too.",
                    &[("name", &bot.name)],
                );
                let weak = weak.clone();
                ui::button(
                    "delete",
                    Kind::Destructive,
                    Scale::Normal,
                    None,
                    tr("Delete teammate"),
                    cx,
                )
                .on_click(move |_, window, cx| {
                    let weak = weak.clone();
                    ui::confirm(
                        tr("Delete teammate"),
                        text.clone(),
                        tr("Delete"),
                        move |window, cx| {
                            _ = weak.update(cx, |this, cx| this.delete(window, cx));
                        },
                        window,
                        cx,
                    );
                })
            });
        let body = v_flex()
            .gap_6()
            .child(
                v_flex()
                    .gap_7()
                    .child(self.render_icons(
                        existing.as_ref().map(|bot| bot.accent.as_str()),
                        window,
                        p,
                        cx,
                    ))
                    .child(field(
                        tr("Name"),
                        ui::input(&self.name, tr("Name"), window, cx),
                        p,
                    ))
                    .child(field(
                        tr("Role"),
                        ui::input(&self.job, tr("Role"), window, cx),
                        p,
                    ))
                    .child(
                        field(
                            tr("Instructions"),
                            ui::textarea(&self.instructions, tr("Instructions"), window, cx),
                            p,
                        )
                        .child(quiet(
                            tr("How this teammate works: its focus, tone, and what it should ask before doing."),
                            p,
                        )),
                    )
                    .child(
                        h_flex()
                            .gap_3()
                            .child(ui::switch(
                                "computer",
                                tr("Can use the shared computer (files, terminal, browser)"),
                                self.computer,
                                false,
                                move |on, _, cx| {
                                    _ = weak.update(cx, |this, cx| {
                                        this.computer = on;
                                        cx.notify();
                                    });
                                },
                                p,
                            ))
                            .child(div().text_14().medium().child(tr(
                                "Can use the shared computer (files, terminal, browser)",
                            ))),
                    )
                    .child(self.render_tools(p, cx)),
            )
            .children(
                existing
                    .as_ref()
                    .filter(|bot| !bot.memory.is_empty())
                    .map(|bot| self.render_memory(bot, p, cx)),
            )
            .when(full, |this| {
                this.child(div().text_14().text_color(p.destructive).child(tr(
                    "You have reached your plan's teammate limit. Upgrade your plan to add more.",
                )))
            })
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().children(deletable))
                    .child(
                        ui::button(
                            "save",
                            Kind::Primary,
                            Scale::Normal,
                            None,
                            if adding { tr("Add teammate") } else { tr("Save") },
                            cx,
                        )
                        .off(self.busy || !named || full)
                        .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            );
        page(title, description, Vec::new(), body, p).into_any_element()
    }
}

/// A conversation with two or more teammates.
pub struct GroupForm {
    title: Entity<InputState>,
    members: Vec<String>,
    busy: bool,
    _data: Subscription,
}

impl GroupForm {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            title: text_input("", tr("Launch team"), window, cx),
            members: Vec::new(),
            busy: false,
            _data: cx.observe(&run(cx), |_, _, cx| cx.notify()),
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        cx.notify();
        let mut body = json!({ "botIds": self.members });
        let title = self.title.read(cx).value().trim().to_string();
        if !title.is_empty() {
            body["title"] = title.into();
        }
        let api = store::api(cx);
        request(
            window,
            cx,
            async move {
                api.run_send::<CreatedThread>(Method::POST, "threads", &body)
                    .await
            },
            |this, result, window, cx| {
                this.busy = false;
                match result {
                    Ok(created) => {
                        reload(cx);
                        navigate(Route::Run(RunRoute::Thread(created.thread.id)), cx);
                    }
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                cx.notify();
            },
        );
    }
}

impl Render for GroupForm {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let bots = run(cx)
            .read(cx)
            .state
            .as_ref()
            .map(|state| state.bots.clone())
            .unwrap_or_default();
        let member = |bot: &Bot| {
            let on = self.members.contains(&bot.id);
            let id = bot.id.clone();
            h_flex()
                .id(ui::id("member", &bot.id))
                .role(Role::CheckBox)
                .aria_label(bot.name.clone())
                .aria_selected(on)
                .tab_stop(true)
                .flex_1()
                .min_w_0()
                .gap_3()
                .text_14()
                .medium()
                .child(ui::check_mark(on, false, p))
                .child(avatar(
                    &bot.name,
                    bot.icon.as_deref(),
                    Some(&bot.accent),
                    avatar::Size::Small,
                    p,
                ))
                .child(bot.name.clone())
                .on_click(cx.listener(move |this, _, _, cx| {
                    match this.members.iter().position(|member| member == &id) {
                        Some(index) => {
                            this.members.remove(index);
                        }
                        None => this.members.push(id.clone()),
                    }
                    cx.notify();
                }))
        };
        let body = v_flex()
            .gap_6()
            .child(
                v_flex()
                    .gap_7()
                    .child(field(
                        tr("Name"),
                        ui::input(&self.title, tr("Name"), window, cx),
                        p,
                    ))
                    .child(
                        v_flex()
                            .gap_2()
                            .child(div().mb_1().text_14().medium().child(tr("Members")))
                            .children(bots.chunks(2).map(|pair| {
                                h_flex()
                                    .gap_2()
                                    .children(pair.iter().map(member))
                                    .when(pair.len() == 1, |this| this.child(div().flex_1()))
                            })),
                    ),
            )
            .child(
                h_flex().justify_end().child(
                    ui::button(
                        "create",
                        Kind::Primary,
                        Scale::Normal,
                        None,
                        tr("Create group"),
                        cx,
                    )
                    .off(self.busy || self.members.len() < 2)
                    .on_click(cx.listener(|this, _, window, cx| this.create(window, cx))),
                ),
            );
        page(
            tr("New group"),
            Some(tr(
                "Talk to several teammates at once. Each reply is attributed.",
            )),
            Vec::new(),
            body,
            p,
        )
    }
}
