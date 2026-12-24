//! What Run has for the account: its teammates, conversations, skills and
//! routines (`run-api.ts`). Loaded when Run opens and after every change.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use deni_api::run::{RunState, RunStatus, join_mode, split_mode};
use deni_api::types::Attachment;
use deni_api::{ApiError, Method};
use gpui_kit::*;
use serde_json::json;

use crate::runtime::io;
use crate::store::{self, store};

/// A page that opens later than this reads the state again.
const FRESH: Duration = Duration::from_secs(15);

/// The first message of a conversation, written on the home page.
#[derive(Clone)]
pub struct Task {
    pub text: String,
    pub files: Vec<Attachment>,
}

#[derive(Default)]
pub struct RunData {
    /// Whether the server has Run set up; `None` until it answered.
    pub configured: Option<bool>,
    pub state: Option<RunState>,
    /// The last load failed, and there is nothing to show.
    pub failed: bool,
    loading: bool,
    /// Something changed while a load was on its way.
    stale: bool,
    loaded_at: Option<Instant>,
    /// Messages to send once their conversation opens.
    tasks: HashMap<String, Task>,
}

pub fn run(cx: &App) -> Entity<RunData> {
    store(cx).read(cx).run.clone()
}

/// Reads the state again: something changed.
pub fn reload(cx: &mut App) {
    run(cx).update(cx, |data, cx| data.reload(cx));
}

impl RunData {
    /// Reads the state unless it is recent.
    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        if self.loaded_at.is_none_or(|at| at.elapsed() > FRESH) {
            self.reload(cx);
        }
    }

    pub fn reload(&mut self, cx: &mut Context<Self>) {
        if self.loading {
            self.stale = true;
            return;
        }
        self.loading = true;
        self.stale = false;
        let api = store::api(cx);
        let configured = self.configured;
        let load = io(cx, async move {
            let configured = match configured {
                Some(true) => true,
                _ => api.run_get::<RunStatus>("status").await?.configured,
            };
            let state = match configured {
                true => Some(api.run_get::<RunState>("state").await?),
                false => None,
            };
            Ok::<_, ApiError>((configured, state))
        });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = this.update(cx, |this, cx| {
                this.loading = false;
                match result {
                    Some(Ok((configured, state))) => {
                        this.failed = false;
                        this.configured = Some(configured);
                        this.state = state;
                        this.loaded_at = Some(Instant::now());
                    }
                    Some(Err(ApiError::Unauthorized)) => store::expire(cx),
                    _ => this.failed = this.state.is_none(),
                }
                if this.stale {
                    this.reload(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub fn put_task(&mut self, thread: String, task: Task) {
        self.tasks.insert(thread, task);
    }

    pub fn take_task(&mut self, thread: &str) -> Option<Task> {
        self.tasks.remove(thread)
    }

    /// The model and reasoning effort teammates work with.
    pub fn mode(&self, cx: &App) -> (String, Option<String>) {
        let (model, effort) = self
            .state
            .as_ref()
            .map(|state| split_mode(&state.run_mode))
            .unwrap_or_default();
        let store = store(cx);
        let store = store.read(cx);
        let model = store.resolve_model(&[Some(&model)]);
        let effort = store::supported_effort(store.model(&model), effort.as_deref());
        (model, effort)
    }

    /// Saves the pick as the account's; Discord uses the same one.
    pub fn set_mode(&mut self, model: &str, effort: Option<&str>, cx: &mut Context<Self>) {
        let mode = join_mode(model, effort);
        let Some(state) = &mut self.state else { return };
        if state.run_mode == mode {
            return;
        }
        state.run_mode.clone_from(&mode);
        cx.notify();
        if crate::run::read_only(cx) {
            return;
        }
        let api = store::api(cx);
        // The next message carries the mode too, so a failure loses nothing.
        io(cx, async move {
            _ = api
                .run_send::<serde_json::Value>(Method::PATCH, "state", &json!({ "runMode": mode }))
                .await;
        })
        .detach();
    }
}
