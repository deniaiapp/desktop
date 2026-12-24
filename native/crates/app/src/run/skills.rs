//! Skills (`run-skills-page.tsx`): procedures teammates follow.

use deni_api::Method;
use deni_api::run::Skill;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    h_flex,
    input::{InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::tr;
use crate::palette::Palette;
use crate::run::data::{reload, run};
use crate::run::{error_text, excerpt, field, page, quiet};
use crate::shell::dialogs::text_input;
use crate::store::{self, request};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Type as _};

struct Editor {
    /// The skill being edited; `None` writes a new one.
    id: Option<String>,
    name: Entity<InputState>,
    body: Entity<TextareaState>,
    busy: bool,
    _inputs: [Subscription; 2],
}

pub struct Skills {
    editor: Option<Editor>,
    _data: Subscription,
}

impl Skills {
    pub fn new(cx: &mut Context<Self>) -> Self {
        Self {
            editor: None,
            _data: cx.observe(&run(cx), |_, _, cx| cx.notify()),
        }
    }

    fn edit(&mut self, skill: Option<&Skill>, window: &mut Window, cx: &mut Context<Self>) {
        let text = skill.map(|skill| skill.body.clone()).unwrap_or_default();
        let name = text_input(
            skill.map(|skill| skill.name.clone()).unwrap_or_default(),
            "",
            window,
            cx,
        );
        let body = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 24)
                .default_value(text)
        });
        name.update(cx, |name, cx| name.focus(window, cx));
        self.editor = Some(Editor {
            id: skill.map(|skill| skill.id.clone()),
            _inputs: [
                cx.observe(&name, |_, _, cx| cx.notify()),
                cx.observe(&body, |_, _, cx| cx.notify()),
            ],
            name,
            body,
            busy: false,
        });
        cx.notify();
    }

    fn close(&mut self, cx: &mut Context<Self>) {
        self.editor = None;
        cx.notify();
    }

    /// Saves the skill, or deletes it.
    fn send(&mut self, delete: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editor.as_mut().filter(|editor| !editor.busy) else {
            return;
        };
        editor.busy = true;
        let mut body = if delete {
            json!({})
        } else {
            json!({
                "name": editor.name.read(cx).value(),
                "body": editor.body.read(cx).value(),
            })
        };
        let method = match &editor.id {
            Some(id) => {
                body["id"] = id.clone().into();
                if delete {
                    Method::DELETE
                } else {
                    Method::PATCH
                }
            }
            None => Method::POST,
        };
        cx.notify();
        let api = store::api(cx);
        request(
            window,
            cx,
            async move { api.run_send::<Value>(method, "skills", &body).await },
            move |this, result, window, cx| match result {
                Ok(_) => {
                    reload(cx);
                    if !delete {
                        ui::success(tr("Skill saved."), window, cx);
                    }
                    this.close(cx);
                }
                Err(error) => {
                    if let Some(editor) = &mut this.editor {
                        editor.busy = false;
                    }
                    ui::error(error_text(&error), window, cx);
                    cx.notify();
                }
            },
        );
    }

    fn render_editor(
        &self,
        editor: &Editor,
        window: &Window,
        p: Palette,
        cx: &Context<Self>,
    ) -> AnyElement {
        let filled = !editor.name.read(cx).value().trim().is_empty()
            && !editor.body.read(cx).value().trim().is_empty();
        v_flex()
            .gap_3()
            .child(field(
                tr("Name"),
                ui::input(&editor.name, tr("Name"), window, cx),
                p,
            ))
            .child(field(
                tr("Instructions (Markdown)"),
                ui::textarea(&editor.body, tr("Instructions (Markdown)"), window, cx),
                p,
            ))
            .child(
                h_flex()
                    .justify_between()
                    .gap_2()
                    .child(div().when(editor.id.is_some(), |this| {
                        this.child(
                            ui::button(
                                "delete",
                                Kind::Ghost,
                                Scale::Normal,
                                None,
                                tr("Delete"),
                                cx,
                            )
                            .off(editor.busy)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.send(true, window, cx)),
                            ),
                        )
                    }))
                    .child(
                        h_flex()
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
                                .on_click(cx.listener(|this, _, _, cx| this.close(cx))),
                            )
                            .child(
                                ui::button(
                                    "save",
                                    Kind::Primary,
                                    Scale::Normal,
                                    None,
                                    tr("Save"),
                                    cx,
                                )
                                .off(editor.busy || !filled)
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.send(false, window, cx)),
                                ),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for Skills {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let skills = run(cx)
            .read(cx)
            .state
            .as_ref()
            .map(|state| state.skills.clone())
            .unwrap_or_default();
        let adding = self.editor.as_ref().filter(|editor| editor.id.is_none());
        let body = v_flex()
            .gap_6()
            .children(adding.map(|editor| {
                ui::card(p)
                    .p_6()
                    .child(self.render_editor(editor, window, p, cx))
            }))
            .when(skills.is_empty() && adding.is_none(), |this| {
                this.child(quiet(tr("No skills yet."), p))
            })
            .children(skills.into_iter().map(|skill| {
                let editor = self
                    .editor
                    .as_ref()
                    .filter(|editor| editor.id.as_ref() == Some(&skill.id));
                let opened = skill.clone();
                ui::card(p)
                    .p_4()
                    .gap_4()
                    .child(
                        h_flex()
                            .justify_between()
                            .gap_1p5()
                            .child(div().text_16().medium().child(skill.name.clone()))
                            .when(editor.is_none(), |this| {
                                this.child(
                                    ui::button(
                                        ui::id("edit", &skill.id),
                                        Kind::Ghost,
                                        Scale::Sm,
                                        None,
                                        tr("Edit"),
                                        cx,
                                    )
                                    .on_click(cx.listener(
                                        move |this, _, window, cx| {
                                            this.edit(Some(&opened), window, cx)
                                        },
                                    )),
                                )
                            }),
                    )
                    .child(match editor {
                        Some(editor) => self.render_editor(editor, window, p, cx),
                        None => excerpt(&skill.body, 3, p).into_any_element(),
                    })
            }));
        let action = ui::button(
            "new-skill",
            Kind::Primary,
            Scale::Normal,
            Some(Lucide::Plus),
            tr("New skill"),
            cx,
        )
        .off(adding.is_some())
        .on_click(cx.listener(|this, _, window, cx| this.edit(None, window, cx)))
        .into_any_element();
        page(tr("Skills"), None, vec![action], body, p)
    }
}
