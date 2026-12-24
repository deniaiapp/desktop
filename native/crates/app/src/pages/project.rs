//! One project (`project-page.tsx`): its chats and its settings.

use deni_api::types::{Project, ProjectChat};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, StyledExt as _, h_flex,
    input::{InputState, TextareaState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::i18n::tr;
use crate::pages::projects::team_badge;
use crate::palette::Palette;
use crate::shell::dialogs::text_input;
use crate::store::{Route, SettingsPage, api, navigate, request, store};
use crate::ui::{self, ButtonExt as _, Choice, Kind, Scale, Type as _};

pub struct ProjectPage {
    id: String,
    chats: Option<Vec<ProjectChat>>,
    name: Entity<InputState>,
    description: Entity<InputState>,
    instructions: Entity<TextareaState>,
    default_model: Option<String>,
    /// The fields show the project (it may load after the page opens).
    filled: bool,
    saving: bool,
    _store: Subscription,
}

impl ProjectPage {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let name = text_input("", tr("Project name"), window, cx);
        let description = text_input("", tr("Short description (optional)"), window, cx);
        let instructions = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(2, 24)
                .placeholder(tr("Tell the AI how to behave in this project — goals, tone, constraints, output format, etc."))
        });
        let mut page = Self {
            id: id.clone(),
            chats: None,
            name,
            description,
            instructions,
            default_model: None,
            filled: false,
            saving: false,
            _store: cx.observe_in(&store(cx), window, |this, _, window, cx| {
                this.fill(window, cx);
                cx.notify();
            }),
        };
        page.fill(window, cx);
        let api = api(cx);
        request(
            window,
            cx,
            async move { api.project_chats(&id).await },
            |this, result, window, cx| {
                match result {
                    Ok(list) => this.chats = Some(list.chats),
                    Err(error) => {
                        this.chats = Some(Vec::new());
                        ui::error(crate::errors::message(&error), window, cx);
                    }
                }
                cx.notify();
            },
        );
        page
    }

    fn fill(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.filled {
            return;
        }
        let Some(project) = store(cx).read(cx).project(&self.id).cloned() else {
            return;
        };
        self.filled = true;
        self.default_model = project.default_model;
        self.name
            .update(cx, |input, cx| input.set_value(project.name, window, cx));
        self.description.update(cx, |input, cx| {
            input.set_value(project.description.unwrap_or_default(), window, cx)
        });
        self.instructions.update(cx, |input, cx| {
            input.set_value(project.instructions, window, cx)
        });
    }

    fn patch(
        &mut self,
        patch: Value,
        done: SharedString,
        leave: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.saving = true;
        cx.notify();
        let (api, id) = (api(cx), self.id.clone());
        request(
            window,
            cx,
            async move { api.update_project(&id, &patch).await },
            move |this, result, window, cx| {
                this.saving = false;
                match result {
                    Ok(_) => {
                        ui::success(done, window, cx);
                        store(cx).update(cx, |store, cx| store.reload_projects(cx));
                        if leave {
                            navigate(Route::Settings(SettingsPage::Projects), cx);
                        }
                    }
                    Err(error) => ui::error(crate::errors::message(&error), window, cx),
                }
                cx.notify();
            },
        );
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut name = self.name.read(cx).value().trim().to_string();
        if name.is_empty()
            && let Some(project) = store(cx).read(cx).project(&self.id)
        {
            name = project.name.clone();
        }
        let description = self.description.read(cx).value().trim().to_string();
        let patch = json!({
            "name": name,
            "description": (!description.is_empty()).then_some(description),
            "instructions": self.instructions.read(cx).value(),
            "defaultModel": self.default_model,
        });
        self.patch(patch, tr("Project saved"), false, window, cx);
    }

    fn render_chats(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let id = self.id.clone();
        let list = match &self.chats {
            None => ui::loading(p).into_any_element(),
            Some(chats) if chats.is_empty() => div()
                .text_12()
                .text_color(p.muted_foreground)
                .child(tr("No chats yet."))
                .into_any_element(),
            Some(chats) => v_flex()
                .gap_1()
                .children(chats.iter().map(|chat| {
                    let id = chat.id.clone();
                    let title: SharedString = chat
                        .title
                        .clone()
                        .map_or_else(|| tr("Untitled chat"), Into::into);
                    div()
                        .id(ui::id("chat", &chat.id))
                        .role(Role::Link)
                        .aria_label(title.clone())
                        .tab_stop(true)
                        .w_full()
                        .truncate()
                        .rounded(p.r_xl())
                        .px_2()
                        .py_1p5()
                        .text_14()
                        .hover(|style| style.bg(p.muted.opacity(0.6)))
                        .focus_visible(|style| style.bg(p.muted.opacity(0.6)))
                        .child(title)
                        .on_click(move |_, _, cx| navigate(Route::Chat(id.clone()), cx))
                }))
                .into_any_element(),
        };
        v_flex()
            .id("project-chats")
            .w_64()
            .h_full()
            .flex_shrink_0()
            .gap_3()
            .p_4()
            .border_r_1()
            .border_color(p.border)
            .overflow_y_scroll()
            .child(
                h_flex()
                    .justify_between()
                    .child(
                        div()
                            .text_14()
                            .medium()
                            .text_color(p.muted_foreground)
                            .child(tr("Chats")),
                    )
                    .child(
                        ui::button(
                            "project-new-chat",
                            Kind::Ghost,
                            Scale::Xs,
                            Some(Lucide::Plus),
                            tr("New chat"),
                            cx,
                        )
                        .h_7()
                        .on_click(move |_, _, cx| {
                            navigate(
                                Route::Home {
                                    project: Some(id.clone()),
                                },
                                cx,
                            )
                        }),
                    ),
            )
            .child(list)
    }

    fn render_settings(
        &self,
        project: &Project,
        window: &Window,
        p: Palette,
        cx: &mut Context<Self>,
    ) -> Div {
        let manage = project.can_manage;
        let hint = |text: SharedString| div().text_12().text_color(p.muted_foreground).child(text);
        // Labels of the form take only the height of their letters.
        let label = |text: SharedString| div().text_14().line_height(px(14.)).medium().child(text);
        let field = |name: SharedString, control: Div| {
            v_flex().w_full().gap_2().child(label(name)).child(control)
        };
        let weak = cx.weak_entity();
        let store = store(cx);
        let store = store.read(cx);
        let mut models = vec![Choice::new(None, tr("Use the usual chat model"))];
        models.extend(
            store
                .models
                .iter()
                .map(|model| Choice::new(Some(model.id.clone()), model.name.clone())),
        );
        let width = ui::select_width(&models, &self.default_model, window);
        let model = v_flex()
            .gap_2()
            .child(label(tr("Default model")))
            .child(ui::select(
                "project-model",
                tr("Default model"),
                width,
                models,
                &self.default_model,
                move |model, _, cx| {
                    _ = weak.update(cx, |this, cx| {
                        this.default_model = model;
                        cx.notify();
                    });
                },
                cx,
            ))
            .child(hint(tr(
                "New chats in this project start with this model. You can still switch per chat.",
            )));

        let sharing = (project.can_share && !store.teams.is_empty()).then(|| {
            let mut teams = vec![Choice::new(None, tr("Only you"))];
            // A project already shared there stays selected after a plan lapses.
            teams.extend(
                store
                    .teams
                    .iter()
                    .filter(|team| {
                        team.can_share_projects
                            || project.organization_id.as_ref() == Some(&team.id)
                    })
                    .map(|team| Choice::new(Some(team.id.clone()), team.name.clone())),
            );
            let current = project.organization_id.clone();
            let weak = cx.weak_entity();
            let width = ui::select_width(&teams, &project.organization_id, window);
            v_flex()
                .gap_2()
                .child(label(tr("Team sharing")))
                .child(ui::select(
                    "project-team",
                    tr("Team sharing"),
                    width,
                    teams,
                    &project.organization_id,
                    move |team, window, cx| {
                        if team == current {
                            return;
                        }
                        let done = if team.is_some() {
                            tr("Project shared with the team.")
                        } else {
                            tr("Project is personal again.")
                        };
                        _ = weak.update(cx, |this, cx| {
                            let patch = json!({ "organizationId": team });
                            this.patch(patch, done, false, window, cx);
                        });
                    },
                    cx,
                ))
                .child(hint(tr("Team members get the project instructions and default model. Their chats stay private.")))
        });
        let weak = cx.weak_entity();
        let actions = h_flex()
            .justify_end()
            .gap_2()
            .child(
                ui::button(
                    "project-archive",
                    Kind::Outline,
                    Scale::Normal,
                    Some(Lucide::Archive),
                    tr("Archive"),
                    cx,
                )
                .off(self.saving || project.archived_at.is_some())
                .on_click(move |_, window, cx| {
                    let weak = weak.clone();
                    ui::confirm(
                        tr("Archive this project?"),
                        "",
                        tr("Archive"),
                        move |window, cx| {
                            _ = weak.update(cx, |this, cx| {
                                this.patch(
                                    json!({ "archived": true }),
                                    tr("Project archived"),
                                    true,
                                    window,
                                    cx,
                                )
                            });
                        },
                        window,
                        cx,
                    );
                }),
            )
            .child(
                ui::button(
                    "project-save",
                    Kind::Primary,
                    Scale::Normal,
                    Some(Lucide::Save),
                    tr("Save"),
                    cx,
                )
                .off(self.saving)
                .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
            );
        v_flex()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .text_14()
                    .font_semibold()
                    .child(Icon::new(Lucide::MessageSquare).size_4())
                    .child(tr("Project settings"))
                    .children(team_badge(project, p)),
            )
            .child(
                v_flex()
                    .gap_4()
                    // Members of a team read these; only managers change them.
                    .when(!manage, |this| this.opacity(0.6))
                    .child(field(
                        tr("Name"),
                        ui::input(&self.name, tr("Name"), window, cx),
                    ))
                    .child(field(
                        tr("Description"),
                        ui::input(&self.description, tr("Description"), window, cx),
                    ))
                    .child(field(
                        tr("Custom instructions"),
                        ui::textarea(&self.instructions, tr("Custom instructions"), window, cx),
                    ))
                    .child(model),
            )
            .children(sharing)
            .child(if manage {
                actions
            } else {
                hint(tr("You can use this team project. Only owners, admins, or the creator can edit it."))
            })
    }
}

impl Render for ProjectPage {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let (project, loaded) = {
            let store = store(cx).read(cx);
            (store.project(&self.id).cloned(), store.projects_loaded)
        };
        let settings = match &project {
            Some(project) => self
                .render_settings(project, window, p, cx)
                .into_any_element(),
            None if loaded => {
                ui::empty(Some(Lucide::FolderClosed), tr("Project not found"), None, p)
                    .into_any_element()
            }
            None => ui::loading(p).into_any_element(),
        };
        div()
            .size_full()
            .p_5()
            .flex()
            .child(self.render_chats(p, cx))
            .child(
                div()
                    .id("project-settings")
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .p_6()
                    .overflow_y_scroll()
                    .child(settings),
            )
    }
}
