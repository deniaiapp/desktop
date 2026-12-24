//! The list of projects (`projects-settings-page.tsx`).

use deni_api::types::Project;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::chat::composer::project_color;
use crate::i18n::tr;
use crate::palette::Palette;
use crate::store::{Route, api, navigate, request, store};
use crate::ui::{self, ButtonExt as _, Choice, Kind, Scale, Type as _};

pub struct Projects {
    /// The team a new project belongs to; `None` is personal.
    scope: Option<String>,
    creating: bool,
    pending: bool,
    _store: Subscription,
}

impl Projects {
    pub fn new(cx: &mut Context<Self>) -> Self {
        store(cx).update(cx, |store, cx| store.reload_projects(cx));
        Self {
            scope: None,
            creating: false,
            pending: false,
            _store: cx.observe(&store(cx), |_, _, cx| cx.notify()),
        }
    }

    fn create(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.creating = true;
        cx.notify();
        let api = api(cx);
        let body = json!({
            "name": tr("New project"),
            "color": "amber",
            "organizationId": self.scope,
        });
        request(
            window,
            cx,
            async move { api.create_project(&body).await },
            |this, result, window, cx| {
                this.creating = false;
                cx.notify();
                match result {
                    Ok(project) => {
                        let id = project.id.clone();
                        store(cx).update(cx, |store, cx| {
                            store.projects.insert(0, project);
                            store.reload_projects(cx);
                            cx.notify();
                        });
                        navigate(Route::Project(id), cx);
                    }
                    Err(error) => ui::error(crate::errors::message(&error), window, cx),
                }
            },
        );
    }

    /// Changes a project, or deletes it (`None`).
    fn change(
        &mut self,
        id: &str,
        patch: Option<Value>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.pending = true;
        cx.notify();
        let (api, id) = (api(cx), id.to_string());
        request(
            window,
            cx,
            async move {
                match patch {
                    Some(patch) => api.update_project(&id, &patch).await.map(|_| ()),
                    None => api.delete_project(&id).await,
                }
            },
            |this, result, window, cx| {
                this.pending = false;
                if let Err(error) = result {
                    ui::error(crate::errors::message(&error), window, cx);
                }
                store(cx).update(cx, |store, cx| store.reload_projects(cx));
                cx.notify();
            },
        );
    }

    fn row(&self, project: &Project, p: Palette, cx: &Context<Self>) -> AnyElement {
        let archived = project.archived_at.is_some();
        let (open, id) = (project.id.clone(), project.id.clone());
        let weak = cx.weak_entity();
        let ghost = |name: &str, icon: Lucide, label: SharedString| {
            ui::icon_button(
                ui::id(name, &project.id),
                Kind::Ghost,
                Scale::Sm,
                icon,
                label,
                cx,
            )
            .text_color(p.muted_foreground)
            .off(self.pending)
        };
        h_flex()
            .id(ui::id("project", &project.id))
            .justify_between()
            .gap_3()
            .px_4()
            .py_3()
            .rounded(p.r_xl())
            .border_1()
            .border_color(p.border)
            .hover(|style| style.bg(p.muted.opacity(0.3)))
            .child(
                h_flex()
                    .flex_1()
                    .min_w_0()
                    .gap_3()
                    .child(
                        div()
                            .size_2p5()
                            .flex_shrink_0()
                            .rounded_full()
                            .bg(project_color(&project.color)),
                    )
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        div()
                                            .min_w_0()
                                            .truncate()
                                            .text_14()
                                            .medium()
                                            .child(project.name.clone()),
                                    )
                                    .children(team_badge(project, p)),
                            )
                            .children(
                                project
                                    .description
                                    .clone()
                                    .filter(|text| !text.is_empty())
                                    .map(|text| {
                                        div()
                                            .truncate()
                                            .text_12()
                                            .text_color(p.muted_foreground)
                                            .child(text)
                                    }),
                            ),
                    ),
            )
            .child(
                h_flex()
                    .flex_shrink_0()
                    .gap_1()
                    .child(
                        ui::button(
                            ui::id("open", &project.id),
                            Kind::Ghost,
                            Scale::Sm,
                            Some(Lucide::ExternalLink),
                            tr("Open"),
                            cx,
                        )
                        .on_click(move |_, _, cx| navigate(Route::Project(open.clone()), cx)),
                    )
                    .when(project.can_manage && archived, |this| {
                        let restore = id.clone();
                        this.child(
                            ui::button(
                                ui::id("restore", &project.id),
                                Kind::Ghost,
                                Scale::Sm,
                                Some(Lucide::ArchiveRestore),
                                tr("Restore"),
                                cx,
                            )
                            .off(self.pending)
                            .on_click(cx.listener(
                                move |this, _, window, cx| {
                                    this.change(
                                        &restore,
                                        Some(json!({ "archived": false })),
                                        window,
                                        cx,
                                    )
                                },
                            )),
                        )
                        .child(
                            ghost("delete", Lucide::Trash, tr("Delete project")).on_click({
                                let id = id.clone();
                                move |_, window, cx| {
                                    let (weak, id) = (weak.clone(), id.clone());
                                    ui::confirm(
                                        tr("Permanently delete this project?"),
                                        "",
                                        tr("Delete project"),
                                        move |window, cx| {
                                            _ = weak.update(cx, |this, cx| {
                                                this.change(&id, None, window, cx)
                                            });
                                        },
                                        window,
                                        cx,
                                    );
                                }
                            }),
                        )
                    })
                    .when(project.can_manage && !archived, |this| {
                        this.child(
                            ghost("archive", Lucide::Archive, tr("Archive project")).on_click(
                                cx.listener(move |this, _, window, cx| {
                                    this.change(&id, Some(json!({ "archived": true })), window, cx)
                                }),
                            ),
                        )
                    }),
            )
            .into_any_element()
    }
}

pub fn team_badge(project: &Project, p: Palette) -> Option<Div> {
    project.organization_name.clone().map(|name| {
        ui::outline_badge("", p)
            .font_weight(FontWeight::NORMAL)
            .child(Icon::new(Lucide::Users).size_3())
            .child(name)
    })
}

impl Render for Projects {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let weak = cx.weak_entity();
        let store = store(cx);
        let store = store.read(cx);
        let mut actions = Vec::new();
        if !store.teams.is_empty() {
            let mut choices = vec![Choice::new(None, tr("Personal"))];
            // A team without a paid plan cannot hold projects.
            choices.extend(
                store
                    .teams
                    .iter()
                    .filter(|team| team.can_share_projects)
                    .map(|team| Choice::new(Some(team.id.clone()), team.name.clone())),
            );
            actions.push(
                ui::select(
                    "scope",
                    tr("Projects"),
                    160.,
                    choices,
                    &self.scope,
                    move |scope, _, cx| {
                        _ = weak.update(cx, |this, cx| {
                            this.scope = scope;
                            cx.notify();
                        });
                    },
                    cx,
                )
                .into_any_element(),
            );
        }
        actions.push(
            ui::button(
                "new-project",
                Kind::Primary,
                Scale::Normal,
                Some(Lucide::Plus),
                tr("New project"),
                cx,
            )
            .off(self.creating)
            .on_click(cx.listener(|this, _, window, cx| this.create(window, cx)))
            .into_any_element(),
        );

        let heading = |icon: Option<Lucide>, text: SharedString| {
            h_flex()
                .gap_2()
                .text_14()
                .medium()
                .text_color(p.muted_foreground)
                .children(icon.map(|icon| Icon::new(icon).size_3p5()))
                .child(text)
        };
        let section = |title: Option<Div>, projects: Vec<&Project>| {
            (!projects.is_empty()).then(|| {
                v_flex().gap_2().children(title).children(
                    projects
                        .into_iter()
                        .map(|project| self.row(project, p, cx))
                        .collect::<Vec<_>>(),
                )
            })
        };
        let active: Vec<&Project> = store.active_projects().collect();
        let list = v_flex().w_full().gap_6().map(|this| {
            if !store.projects_loaded {
                return this.child(ui::loading(p));
            }
            if active.is_empty() {
                return this.child(ui::note(tr("No projects yet."), p).text_center());
            }
            let personal = active
                .iter()
                .copied()
                .filter(|project| project.organization_id.is_none())
                .collect();
            let title = (!store.teams.is_empty()).then(|| heading(None, tr("Personal")));
            this.children(section(title, personal))
                .children(store.teams.iter().filter_map(|team| {
                    let projects = active
                        .iter()
                        .copied()
                        .filter(|project| project.organization_id.as_ref() == Some(&team.id))
                        .collect();
                    section(
                        Some(heading(Some(Lucide::Users), team.name.clone().into())),
                        projects,
                    )
                }))
        });
        let archived = store
            .projects
            .iter()
            .filter(|project| project.archived_at.is_some())
            .collect();
        v_flex()
            .w_full()
            .child(ui::page_header(
                tr("Projects"),
                Some(tr(
                    "Organize chats with custom instructions and a default model.",
                )),
                actions,
                p,
            ))
            .child(list.children(section(Some(heading(None, tr("Archived"))), archived)))
    }
}
