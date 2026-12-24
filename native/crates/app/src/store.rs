//! What the signed-in account has: its plan, models, chats and projects, read
//! from the server once and shared by every view. Views observe the store and
//! ask it to move between pages.

use std::collections::HashMap;
use std::future::Future;

use deni_api::types as api;
use deni_api::{ApiClient, ApiError};
use gpui_kit::*;

use crate::i18n::{msg, tr};
use crate::run::data::RunData;
use crate::runtime::io;
use crate::services::Services;

/// A page of the app.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Route {
    Home { project: Option<String> },
    Chat(String),
    Project(String),
    Compare(Option<String>),
    Settings(SettingsPage),
    Run(RunRoute),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SettingsPage {
    Appearance,
    Personalize,
    Projects,
    Desktop,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunRoute {
    Home,
    Thread(String),
    Skills,
    Routines,
    Notifications,
    NewTeammate,
    EditTeammate(String),
    NewGroup,
    Settings,
}

pub enum StoreEvent {
    Navigate(Route),
    SignOut,
    SessionExpired,
    /// Chats that are gone; `None` means all of them.
    ChatsDeleted(Option<Vec<String>>),
    /// A block in an answer sends `text` as the next message.
    Prompt(String),
}

/// The public status page's checks: of each model, the worst of each
/// generation, and the worst of all (every model takes the same route).
#[derive(Default)]
pub struct Health {
    models: HashMap<String, bool>,
    families: HashMap<String, bool>,
    route: Option<bool>,
}

pub struct Store {
    pub services: Services,
    pub user: api::User,
    pub plan: api::Plan,
    pub features: api::Features,
    pub preferred_model: Option<String>,
    pub default_model: String,
    pub models: Vec<api::Model>,
    pub health: Health,
    pub chats: Vec<api::ChatSummary>,
    pub projects: Vec<api::Project>,
    pub teams: Vec<api::ProjectTeam>,
    pub projects_loaded: bool,
    pub run: Entity<RunData>,
}

impl EventEmitter<StoreEvent> for Store {}

/// Everything the first screen needs.
pub struct Loaded {
    pub bootstrap: api::Bootstrap,
    pub models: api::ModelsResponse,
    pub chats: api::ChatList,
}

struct Current(Entity<Store>);

impl Global for Current {}

/// The store of the signed-in account. Views exist only while there is one.
pub fn store(cx: &App) -> Entity<Store> {
    cx.global::<Current>().0.clone()
}

pub fn api(cx: &App) -> ApiClient {
    store(cx).read(cx).services.api.clone()
}

pub fn navigate(route: Route, cx: &mut App) {
    store(cx).update(cx, |_, cx| cx.emit(StoreEvent::Navigate(route)));
}

/// A page of the web app in the browser, for what this app does not have.
pub fn open_web(path: &str, cx: &mut App) {
    let base = api(cx).base().clone();
    if let Ok(url) = base.join(path) {
        cx.open_url(url.as_str());
    }
}

/// Runs a request and hands its result back to the view, in its window.
pub fn request<V, T>(
    window: &Window,
    cx: &mut Context<V>,
    future: impl Future<Output = Result<T, ApiError>> + Send + 'static,
    done: impl FnOnce(&mut V, Result<T, ApiError>, &mut Window, &mut Context<V>) + 'static,
) where
    V: 'static,
    T: Send + 'static,
{
    let task = io(cx, future);
    cx.spawn_in(window, async move |this, cx| {
        let Some(result) = task.await else { return };
        _ = this.update_in(cx, |this, window, cx| {
            if matches!(result, Err(ApiError::Unauthorized)) {
                expire(cx);
            }
            done(this, result, window, cx);
        });
    })
    .detach();
}

/// The session is gone: the app goes back to the sign-in screen.
pub fn expire(cx: &mut App) {
    store(cx).update(cx, |_, cx| cx.emit(StoreEvent::SessionExpired));
}

impl Store {
    pub fn install(services: Services, loaded: Loaded, cx: &mut App) -> Entity<Self> {
        let Loaded {
            bootstrap,
            models,
            chats,
        } = loaded;
        let cursor = chats.next_cursor.clone();
        let run = cx.new(|_| RunData::default());
        let store = cx.new(|cx| {
            let mut store = Self {
                services,
                user: bootstrap.user,
                plan: bootstrap.plan,
                features: bootstrap.features,
                preferred_model: bootstrap.preferences.preferred_model,
                default_model: models.default_model,
                models: models.models,
                health: Health::default(),
                chats: chats.chats,
                projects: Vec::new(),
                teams: Vec::new(),
                projects_loaded: false,
                run,
            };
            store.load_rest(cursor, cx);
            store.reload_projects(cx);
            store.load_health(cx);
            store
        });
        cx.set_global(Current(store.clone()));
        store
    }

    /// Runs a request in the background; failures other than a lost session
    /// are ignored (the next reload catches up).
    fn background<T: Send + 'static>(
        &self,
        cx: &mut Context<Self>,
        future: impl Future<Output = Result<T, ApiError>> + Send + 'static,
        done: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
    ) {
        let task = io(cx, future);
        cx.spawn(async move |this, cx| {
            let result = task.await;
            _ = this.update(cx, |this, cx| match result {
                Some(Ok(value)) => {
                    done(this, value, cx);
                    cx.notify();
                }
                Some(Err(ApiError::Unauthorized)) => cx.emit(StoreEvent::SessionExpired),
                _ => {}
            });
        })
        .detach();
    }

    /// The pages of the chat list after the first.
    fn load_rest(&mut self, cursor: Option<String>, cx: &mut Context<Self>) {
        if cursor.is_none() {
            return;
        }
        let api = self.services.api.clone();
        self.background(
            cx,
            async move { all_chats(&api, cursor).await },
            |this, more, _| {
                for chat in more {
                    if !this.chats.iter().any(|known| known.id == chat.id) {
                        this.chats.push(chat);
                    }
                }
            },
        );
    }

    pub fn reload_chats(&mut self, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        self.background(
            cx,
            async move {
                let first = api.chats(None, 100).await?;
                let mut chats = first.chats;
                chats.extend(all_chats(&api, first.next_cursor).await?);
                Ok(chats)
            },
            |this, chats, _| this.chats = chats,
        );
    }

    pub fn reload_projects(&mut self, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        self.background(cx, async move { api.projects().await }, |this, list, _| {
            this.projects = list.projects;
            this.teams = list.teams;
            this.projects_loaded = true;
        });
    }

    /// Usage and plan, which change with every answer.
    pub fn reload_plan(&mut self, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        self.background(
            cx,
            async move { api.bootstrap().await },
            |this, bootstrap, _| {
                this.user = bootstrap.user;
                this.plan = bootstrap.plan;
                this.features = bootstrap.features;
            },
        );
    }

    fn load_health(&mut self, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        self.background(
            cx,
            async move { api.model_health().await },
            |this, health, _| {
                let now = chrono::Utc::now();
                let mut summary = Health::default();
                for check in health.models {
                    // An old check says nothing about now.
                    let stale = check
                        .stale_at
                        .as_deref()
                        .and_then(|at| chrono::DateTime::parse_from_rfc3339(at).ok())
                        .is_some_and(|at| at < now);
                    if stale {
                        continue;
                    }
                    let family = summary
                        .families
                        .entry(model_family(&check.model).to_string())
                        .or_insert(true);
                    *family &= check.available;
                    summary.route = Some(summary.route.unwrap_or(true) && check.available);
                    summary.models.insert(check.model, check.available);
                }
                this.health = summary;
            },
        );
    }

    // ---- Models ---------------------------------------------------------------------

    pub fn model(&self, id: &str) -> Option<&api::Model> {
        self.models.iter().find(|model| model.id == id)
    }

    /// The model a new chat starts with: `candidates` in order, then the
    /// account's pick, then the default.
    pub fn resolve_model(&self, candidates: &[Option<&str>]) -> String {
        candidates
            .iter()
            .copied()
            .flatten()
            .chain(self.preferred_model.as_deref())
            .chain([self.default_model.as_str()])
            .find(|id| self.model(id).is_some())
            .map(str::to_string)
            .or_else(|| self.models.first().map(|model| model.id.clone()))
            .unwrap_or_default()
    }

    /// Remembers the pick for new chats.
    pub fn prefer_model(&mut self, id: &str, cx: &mut Context<Self>) {
        self.preferred_model = Some(id.to_string());
        let (api, id) = (self.services.api.clone(), id.to_string());
        self.background(
            cx,
            async move { api.set_preferred_model(&id).await },
            |_, _, _| {},
        );
        cx.notify();
    }

    pub fn is_available(&self, model: &str) -> Option<bool> {
        let health = &self.health;
        health
            .models
            .get(model)
            .or_else(|| health.families.get(model_family(model)))
            .copied()
            .or(health.route)
    }

    // ---- Usage ----------------------------------------------------------------------

    pub fn plan_name(&self) -> SharedString {
        tr(match self.plan.tier.as_str() {
            "go" => msg("Go"),
            "plus" => msg("Plus"),
            "pro" => msg("Pro"),
            _ => msg("Free"),
        })
    }

    pub fn is_usage_blocked(&self) -> bool {
        !self.plan.max_mode
            && self
                .plan
                .pool
                .as_ref()
                .is_some_and(|pool| pool.limit - pool.used.total() <= 0.)
    }

    /// The web's threshold: a tenth of the pool, between 3 and 20.
    pub fn is_usage_low(&self) -> bool {
        !self.plan.max_mode
            && self.plan.pool.as_ref().is_some_and(|pool| {
                let remaining = pool.limit - pool.used.total();
                remaining > 0. && remaining <= (pool.limit * 0.1).ceil().clamp(3., 20.)
            })
    }

    // ---- Chats ----------------------------------------------------------------------

    pub fn chat(&self, id: &str) -> Option<&api::ChatSummary> {
        self.chats.iter().find(|chat| chat.id == id)
    }

    pub fn update_chat(
        &mut self,
        id: &str,
        patch: serde_json::Value,
        window: &Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(chat) = self.chats.iter_mut().find(|chat| chat.id == id) {
            let text = |key: &str| patch.get(key).map(|v| v.as_str().map(str::to_string));
            if let Some(title) = text("title") {
                chat.title = title;
            }
            if let Some(folder) = text("folder") {
                chat.folder = folder;
            }
            if let Some(pinned) = patch.get("pinned").and_then(|value| value.as_bool()) {
                chat.pinned = pinned;
            }
            if let Some(tags) = patch.get("tags").and_then(|value| value.as_array()) {
                chat.tags = tags
                    .iter()
                    .filter_map(|tag| tag.as_str().map(str::to_string))
                    .collect();
            }
            cx.notify();
        }
        let (api, id) = (self.services.api.clone(), id.to_string());
        request(
            window,
            cx,
            async move { api.update_chat(&id, &patch).await },
            |this, result, window, cx| {
                if let Err(error) = result {
                    crate::ui::error(crate::errors::message(&error), window, cx);
                }
                this.reload_chats(cx);
            },
        );
    }

    pub fn delete_chat(&mut self, id: String, window: &Window, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        let removed = id.clone();
        request(
            window,
            cx,
            async move { api.delete_chat(&id).await },
            move |this, result, window, cx| match result {
                Ok(_) => {
                    this.chats.retain(|chat| chat.id != removed);
                    cx.emit(StoreEvent::ChatsDeleted(Some(vec![removed])));
                    cx.notify();
                }
                Err(_) => crate::ui::error(
                    tr("Failed to delete conversations. Please try again."),
                    window,
                    cx,
                ),
            },
        );
    }

    pub fn first_name(&self) -> Option<&str> {
        self.user.name.split_whitespace().next()
    }

    pub fn display_name(&self) -> &str {
        let name = self.user.name.trim();
        if name.is_empty() {
            &self.user.email
        } else {
            name
        }
    }

    /// Projects that are not archived.
    pub fn active_projects(&self) -> impl Iterator<Item = &api::Project> {
        self.projects
            .iter()
            .filter(|project| project.archived_at.is_none())
    }

    pub fn project(&self, id: &str) -> Option<&api::Project> {
        self.projects.iter().find(|project| project.id == id)
    }
}

async fn all_chats(
    api: &ApiClient,
    mut cursor: Option<String>,
) -> Result<Vec<api::ChatSummary>, ApiError> {
    let mut chats = Vec::new();
    while let Some(current) = cursor {
        let page = api.chats(Some(&current), 100).await?;
        chats.extend(page.chats);
        cursor = page.next_cursor;
    }
    Ok(chats)
}

/// The model id up to its major version: `gpt-6.2-sol` and `gpt-6.1-terra`
/// share `gpt-6`.
pub fn model_family(id: &str) -> &str {
    let Some(start) = id.find(|c: char| c.is_ascii_digit()) else {
        return id;
    };
    let digits = id[start..]
        .find(|c: char| !c.is_ascii_digit())
        .unwrap_or(id.len() - start);
    &id[..start + digits]
}

/// `effort` if the model takes it, else the closest it does (high, medium, its
/// first); `None` without effort control.
pub fn supported_effort(model: Option<&api::Model>, effort: Option<&str>) -> Option<String> {
    let efforts = &model?.efforts;
    [effort, Some("high"), Some("medium")]
        .into_iter()
        .flatten()
        .find(|candidate| efforts.iter().any(|value| value == candidate))
        .map(str::to_string)
        .or_else(|| efforts.first().cloned())
}

#[cfg(test)]
mod tests {
    use super::model_family;

    #[test]
    fn families_stop_at_the_major_version() {
        assert_eq!(model_family("claude-haiku-5.5"), "claude-haiku-5");
        assert_eq!(model_family("gpt-6.2-sol"), "gpt-6");
        assert_eq!(model_family("grok-5"), "grok-5");
        assert_eq!(model_family("healer-alpha"), "healer-alpha");
    }
}
