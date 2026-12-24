//! A conversation in Run (`run-thread.tsx`): with one teammate, or with a
//! group whose members answer side by side.

use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::time::Duration;

use deni_api::run::{
    self as api, Artifact, ArtifactContent, ArtifactList, Bot, GroupStatus, Job, JobList, Mark,
    Thread, ThreadDetail, ThreadMessages,
};
use deni_api::stream::{AssistantDraft, Chunk, DraftState, approvals_answered, respond};
use deni_api::types::ChatMessage;
use deni_api::{ApiError, Method, encode};
use futures::StreamExt as _;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, StyledExt as _, h_flex,
    message_scroller::{MessageScroller, MessageScrollerState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::answer::{Answer, Step};
use crate::chat::composer::{Activity, Composer, ComposerEvent, Mention};
use crate::i18n::{tr, trf};
use crate::motion::fade_in_up;
use crate::palette::Palette;
use crate::run::avatar::{self, GROUP_ICON, avatar};
use crate::run::computer::ComputerPanel;
use crate::run::data::{Task as Message, reload, run};
use crate::run::error_text;
use crate::run::home::{composer, save_mode, sync_mode};
use crate::run::message::{Respond, RunMessage, Writer, introduction, typing};
use crate::runtime::{io, io_stream};
use crate::store::{self, Route, RunRoute, navigate, open_web, request, store};
use crate::ui::{self, ButtonExt as _, Kind, Scale, Tone, Type as _};

/// `max-w-3xl`.
const COLUMN: f32 = 768.;
/// From this window width on, the computer is docked beside the conversation.
const DOCKED: f32 = 1280.;
/// How often a running task is looked at.
const POLL: Duration = Duration::from_secs(3);
/// Redraw growing answers at most this often.
const BATCH: Duration = Duration::from_millis(50);
const SHOWN_ARTIFACTS: usize = 12;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Submitted,
    Streaming,
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Message(String),
    Typing,
    Artifacts,
    Error,
}

struct Failure {
    title: SharedString,
    text: SharedString,
    /// The plan's usage is spent.
    limit: bool,
}

struct Delivery {
    artifact: Artifact,
    preview: Option<String>,
    loading: bool,
}

pub struct ThreadView {
    pub id: String,
    /// The conversation as it was loaded; the state has the current one.
    thread: Option<Thread>,
    /// Why there is nothing to show.
    missing: Option<SharedString>,
    messages: Vec<ChatMessage>,
    views: HashMap<String, Entity<RunMessage>>,
    rows: Vec<Row>,
    phase: Phase,
    failure: Option<Failure>,
    jobs: Vec<Job>,
    /// How far each member of the group is.
    statuses: Vec<GroupStatus>,
    deliveries: Vec<Delivery>,
    resetting: bool,
    /// The conversation is on screen.
    visible: bool,
    panel_open: bool,
    panel_active: bool,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<Composer>,
    computer: Entity<ComputerPanel>,
    answer: Option<Task<()>>,
    poll: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

/// News of a group's answers.
enum GroupEvent {
    Chunk(Chunk),
    Failed(ApiError),
}

impl ThreadView {
    pub fn new(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let composer = composer(SharedString::default(), window, cx);
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let computer = cx.new(ComputerPanel::new);
        let subscriptions = vec![
            cx.subscribe_in(&composer, window, Self::on_composer),
            cx.observe(&scroller, |_, _, cx| cx.notify()),
            cx.observe_in(&run(cx), window, |this, _, window, cx| {
                sync_mode(&this.composer, cx);
                this.address(window, cx);
                this.mark_read(cx);
                this.rebuild(window, cx);
            }),
        ];
        let mut view = Self {
            id,
            thread: None,
            missing: None,
            messages: Vec::new(),
            views: HashMap::new(),
            rows: Vec::new(),
            phase: Phase::Idle,
            failure: None,
            jobs: Vec::new(),
            statuses: Vec::new(),
            deliveries: Vec::new(),
            resetting: false,
            visible: false,
            panel_open: false,
            panel_active: false,
            scroller,
            composer,
            computer,
            answer: None,
            poll: None,
            _subscriptions: subscriptions,
        };
        view.address(window, cx);
        view.load(window, cx);
        view
    }

    /// An answer is on its way: the view must stay to receive it.
    pub fn is_busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    /// The conversation comes on screen.
    pub fn shown(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.visible = true;
        self.mark_read(cx);
        self.load_jobs(window, cx);
        self.send_task(window, cx);
    }

    pub fn hidden(&mut self, cx: &mut Context<Self>) {
        self.visible = false;
        self.set_panel(false, cx);
    }

    pub fn add_files(&self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.add_files(paths, cx));
    }

    // ---- What the conversation is ------------------------------------------------------

    fn thread(&self, cx: &App) -> Option<Thread> {
        run(cx)
            .read(cx)
            .state
            .as_ref()
            .and_then(|state| state.thread(&self.id))
            .or(self.thread.as_ref())
            .cloned()
    }

    fn members(&self, cx: &App) -> Vec<Bot> {
        let Some(thread) = self.thread(cx) else {
            return Vec::new();
        };
        let data = run(cx).read(cx);
        data.state
            .as_ref()
            .map(|state| state.members(&thread).cloned().collect())
            .unwrap_or_default()
    }

    fn is_group(&self, cx: &App) -> bool {
        self.thread(cx).is_some_and(|thread| thread.is_group())
    }

    /// Whose name the conversation goes by.
    fn title(&self, cx: &App) -> String {
        let Some(thread) = self.thread(cx) else {
            return String::new();
        };
        match self.members(cx).first() {
            Some(bot) if !thread.is_group() => bot.name.clone(),
            _ => thread.title,
        }
    }

    fn address(&self, window: &mut Window, cx: &mut Context<Self>) {
        let name = self.title(cx);
        let group = self.is_group(cx);
        let placeholder = if group {
            trf("Message {name} · @everyone", &[("name", &name)])
        } else {
            trf("Message {name}", &[("name", &name)])
        };
        let mentions = if group {
            self.members(cx)
                .into_iter()
                .map(|bot| Mention {
                    name: bot.name.into(),
                    icon: bot.icon,
                    accent: bot.accent,
                })
                .collect()
        } else {
            Vec::new()
        };
        self.composer.update(cx, |composer, cx| {
            composer.set_placeholder(placeholder, window, cx);
            composer.set_mentions(mentions, cx);
        });
    }

    fn active_job(&self) -> Option<&Job> {
        self.jobs.iter().find(|job| job.is_active())
    }

    // ---- Loading -----------------------------------------------------------------------

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (api, path) = (store::api(cx), format!("threads/{}", encode(&self.id)));
        request(
            window,
            cx,
            async move { api.run_get::<ThreadDetail>(&path).await },
            |this, result, window, cx| {
                let first = this.thread.is_none();
                match result {
                    Ok(detail) => {
                        this.thread = Some(detail.thread);
                        // An answer that started meanwhile knows better.
                        if this.phase == Phase::Idle {
                            this.messages = detail.messages;
                        }
                        this.missing = None;
                        this.address(window, cx);
                    }
                    Err(error) if first => this.missing = Some(error_text(&error)),
                    Err(_) => {}
                }
                this.rebuild(window, cx);
                if first && this.thread.is_some() {
                    this.scroller
                        .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
                    this.load_artifacts(window, cx);
                    this.send_task(window, cx);
                }
            },
        );
    }

    /// Looks at the tasks of the conversation, again and again while one runs.
    fn load_jobs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.poll = None;
        let (api, path) = (
            store::api(cx),
            format!("jobs?threadId={}&limit=20", encode(&self.id)),
        );
        request(
            window,
            cx,
            async move { api.run_get::<JobList>(&path).await },
            |this, result, window, cx| {
                let was_running = this.jobs.iter().any(Job::is_running);
                if let Ok(list) = result {
                    this.jobs = list.jobs;
                }
                let running = this.jobs.iter().any(Job::is_running);
                if running || this.is_busy() {
                    this.poll = Some(cx.spawn_in(window, async move |this, cx| {
                        cx.background_executor().timer(POLL).await;
                        _ = this.update_in(cx, |this, window, cx| this.load_jobs(window, cx));
                    }));
                } else if was_running {
                    // The task ran without this window: its answer is on the server.
                    this.load(window, cx);
                    this.load_artifacts(window, cx);
                    reload(cx);
                }
                this.rebuild(window, cx);
            },
        );
    }

    fn load_artifacts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (api, path) = (
            store::api(cx),
            format!("artifacts?threadId={}", encode(&self.id)),
        );
        request(
            window,
            cx,
            async move { api.run_get::<ArtifactList>(&path).await },
            |this, result, window, cx| {
                let Ok(list) = result else { return };
                let mut known: HashMap<String, Option<String>> = this
                    .deliveries
                    .drain(..)
                    .map(|delivery| (delivery.artifact.id, delivery.preview))
                    .collect();
                this.deliveries = list
                    .artifacts
                    .into_iter()
                    .take(SHOWN_ARTIFACTS)
                    .map(|artifact| Delivery {
                        preview: known.remove(&artifact.id).flatten(),
                        artifact,
                        loading: false,
                    })
                    .collect();
                this.rebuild(window, cx);
            },
        );
    }

    fn mark_read(&mut self, cx: &mut Context<Self>) {
        if !self.visible || !self.thread(cx).is_some_and(|thread| thread.unread) {
            return;
        }
        run(cx).update(cx, |data, cx| {
            let thread = data
                .state
                .as_mut()
                .and_then(|state| state.threads.iter_mut().find(|thread| thread.id == self.id));
            if let Some(thread) = thread {
                thread.unread = false;
                cx.notify();
            }
        });
        if let Some(thread) = &mut self.thread {
            thread.unread = false;
        }
        if crate::run::read_only(cx) {
            return;
        }
        let (api, path) = (store::api(cx), format!("threads/{}", encode(&self.id)));
        io(cx, async move {
            _ = api
                .run_send::<Value>(Method::PATCH, &path, &json!({ "unread": false }))
                .await;
        })
        .detach();
    }

    // ---- Sending -----------------------------------------------------------------------

    fn on_composer(
        &mut self,
        composer: &Entity<Composer>,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Submit { text, files } => self.send(
                Message {
                    text: text.clone(),
                    files: files.clone(),
                },
                window,
                cx,
            ),
            ComposerEvent::Stop => self.stop(window, cx),
            ComposerEvent::ModelChanged(_) | ComposerEvent::EffortChanged => {
                save_mode(composer, cx)
            }
            _ => {}
        }
    }

    /// Sends what was written on the home page for this conversation.
    fn send_task(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.thread.is_none() || self.is_busy() {
            return;
        }
        let task = run(cx).update(cx, |data, _| data.take_task(&self.id));
        if let Some(task) = task {
            self.send(task, window, cx);
        }
    }

    fn send(&mut self, task: Message, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_busy() {
            return;
        }
        let id = uuid::Uuid::new_v4().to_string();
        let message = api::user_message(id, &task.text, &task.files);
        self.messages.push(message.clone());
        self.post(message, window, cx);
        self.scroller
            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    /// Sends `input`: a new message, or an answer with its approvals answered.
    fn post(&mut self, input: ChatMessage, window: &mut Window, cx: &mut Context<Self>) {
        self.failure = None;
        self.phase = Phase::Submitted;
        self.statuses.clear();
        if self.is_group(cx) {
            self.post_to_group(input, window, cx);
        } else {
            self.post_to_teammate(input, window, cx);
        }
        self.load_jobs(window, cx);
        self.rebuild(window, cx);
    }

    fn post_to_teammate(
        &mut self,
        input: ChatMessage,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let waiting = self.jobs.iter().find(|job| job.is_waiting());
        let mut body = json!({
            "threadId": self.id,
            "botId": self.members(cx).first().map(|bot| bot.id.clone()),
            "messages": [input],
            "runMode": self.mode(cx),
        });
        if let Some(job) = waiting {
            body["jobId"] = job.id.clone().into();
        }
        // An approval goes on with the answer that asked for it.
        let draft = if input.role == "assistant" {
            AssistantDraft::continuing(input)
        } else {
            AssistantDraft::default()
        };
        let api = store::api(cx);
        let mut answer = Answer::start(draft, async move { api.run_stream("chat", &body).await });
        self.answer = Some(cx.spawn_in(window, async move |this, cx| {
            loop {
                let step = answer.next(cx).await;
                let more = this.update_in(cx, |this, window, cx| {
                    this.on_step(&answer, step, window, cx)
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    fn mode(&self, cx: &App) -> String {
        let selection = &self.composer.read(cx).selection;
        api::join_mode(&selection.model, selection.effort.as_deref())
    }

    /// Returns whether to keep reading.
    fn on_step(
        &mut self,
        answer: &Answer,
        step: Step,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let draft = &answer.draft;
        if draft.has_content() {
            let mut message = draft.message.clone();
            if message.id.is_empty() {
                message.id = "answer".into();
            }
            self.put_message(message);
            if self.phase == Phase::Submitted && answer.accepted {
                self.phase = Phase::Streaming;
            }
        }
        let done = draft.state != DraftState::Streaming;
        let more = match step {
            Step::Progress => !done,
            Step::Ended => false,
            Step::Failed(ApiError::Unauthorized) => {
                store::expire(cx);
                false
            }
            Step::Failed(error) => {
                // Cut off after it started: the task goes on, and the tasks
                // being polled tell when its answer can be read.
                if !(answer.accepted && matches!(error, ApiError::Network(_))) {
                    self.failure = Some(failure(&error));
                }
                false
            }
        };
        if !more {
            if let Some(error) = draft.error.clone().filter(|text| !text.is_empty()) {
                self.failure = Some(Failure {
                    title: tr("Failed to send"),
                    text: error.into(),
                    limit: false,
                });
            }
            if draft.state == DraftState::Finished {
                self.tell(cx);
            }
            self.finish(window, cx);
        } else {
            self.rebuild(window, cx);
        }
        more
    }

    /// Puts `message` in its place, or below the others.
    fn put_message(&mut self, message: ChatMessage) {
        // The id of an answer can change once, from a placeholder.
        let known = self
            .messages
            .iter()
            .position(|known| known.id == message.id || known.id == "answer");
        match known {
            Some(index) => self.messages[index] = message,
            None => self.messages.push(message),
        }
    }

    fn post_to_group(&mut self, input: ChatMessage, window: &mut Window, cx: &mut Context<Self>) {
        let body = json!({
            "threadId": self.id,
            "messages": [input],
            "runMode": self.mode(cx),
        });
        let api = store::api(cx);
        let mut events = io_stream(move |tx| async move {
            let mut stream = match api.run_stream("group-chat", &body).await {
                Ok(stream) => stream,
                Err(error) => {
                    _ = tx.unbounded_send(GroupEvent::Failed(error));
                    return;
                }
            };
            while let Some(item) = stream.next().await {
                let event = match item {
                    Ok(chunk) => GroupEvent::Chunk(chunk),
                    Err(error) => GroupEvent::Failed(error),
                };
                if tx.unbounded_send(event).is_err() {
                    return;
                }
            }
        });
        self.answer = Some(cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = events.next().await {
                cx.background_executor().timer(BATCH).await;
                let mut batch = vec![first];
                while let Ok(event) = events.try_recv() {
                    batch.push(event);
                }
                let updated = this.update_in(cx, |this, window, cx| {
                    for event in batch {
                        this.on_group_event(event, cx);
                    }
                    this.rebuild(window, cx);
                });
                if updated.is_err() {
                    return;
                }
            }
            _ = this.update_in(cx, |this, window, cx| {
                if this.failure.is_none() {
                    this.tell(cx);
                }
                this.finish(window, cx);
            });
        }));
    }

    fn on_group_event(&mut self, event: GroupEvent, cx: &mut Context<Self>) {
        let chunk = match event {
            GroupEvent::Chunk(chunk) => chunk,
            GroupEvent::Failed(ApiError::Unauthorized) => return store::expire(cx),
            GroupEvent::Failed(error) => {
                self.failure = Some(failure(&error));
                return;
            }
        };
        let data = chunk.get("data").cloned().unwrap_or_default();
        match chunk.get("type").and_then(Value::as_str) {
            Some("data-group-message") => {
                let message = data.get("message").cloned().unwrap_or_default();
                if let Ok(message) = serde_json::from_value::<ChatMessage>(message) {
                    self.phase = Phase::Streaming;
                    self.put_message(message);
                }
            }
            Some("data-group-status") => {
                if let Ok(status) = serde_json::from_value::<GroupStatus>(data) {
                    let known = self
                        .statuses
                        .iter_mut()
                        .find(|known| known.author.id == status.author.id);
                    match known {
                        Some(known) => *known = status,
                        None => self.statuses.push(status),
                    }
                }
            }
            Some("error") => {
                let text = chunk.get("errorText").and_then(Value::as_str);
                self.failure = Some(Failure {
                    title: tr("Failed to send"),
                    text: text.unwrap_or_default().to_string().into(),
                    limit: false,
                });
            }
            _ => {}
        }
    }

    /// The answer arrived while the window was in the background.
    fn tell(&self, cx: &mut Context<Self>) {
        crate::desktop::notify_reply(&self.title(cx), cx);
    }

    fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Idle;
        self.load_jobs(window, cx);
        self.load_artifacts(window, cx);
        reload(cx);
        store(cx).update(cx, |store, cx| store.reload_plan(cx));
        self.rebuild(window, cx);
    }

    /// Stops reading the answer and the task behind it.
    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.answer = None;
        self.phase = Phase::Idle;
        // What was said so far stays.
        self.jobs.clear();
        self.poll = None;
        self.rebuild(window, cx);
        let api = store::api(cx);
        let jobs = format!("jobs?threadId={}&limit=20", encode(&self.id));
        request(
            window,
            cx,
            async move {
                let list = api.run_get::<JobList>(&jobs).await?;
                for job in list.jobs.iter().filter(|job| job.is_active()) {
                    let path = format!("jobs/{}", encode(&job.id));
                    let stopped = api
                        .run_send::<Value>(Method::POST, &path, &json!({ "action": "cancel" }))
                        .await;
                    match stopped {
                        // It ended by itself in the meantime.
                        Err(ApiError::Server { status: 409, .. }) | Ok(_) => {}
                        Err(error) => return Err(error),
                    }
                }
                Ok(())
            },
            |this, result, window, cx| {
                if let Err(error) = result {
                    ui::error(error_text(&error), window, cx);
                }
                this.load_jobs(window, cx);
                reload(cx);
            },
        );
    }

    fn on_respond(
        &mut self,
        view: &Entity<RunMessage>,
        event: &Respond,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.is_busy() {
            return;
        }
        let id = view.read(cx).message.id.clone();
        let Some(index) = self.messages.iter().position(|message| message.id == id) else {
            return;
        };
        if !respond(
            &mut self.messages[index],
            &event.approval,
            event.approved,
            None,
        ) {
            return;
        }
        let message = self.messages[index].clone();
        // Each member of a group waits for its own approvals.
        let last = index + 1 == self.messages.len();
        if (last || self.is_group(cx)) && approvals_answered(&message) {
            self.post(message, window, cx);
        } else {
            self.rebuild(window, cx);
        }
    }

    /// Starts the conversation over; `clear` also deletes what is there.
    fn reset(&mut self, clear: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.resetting = true;
        cx.notify();
        let (api, path) = (
            store::api(cx),
            format!("threads/{}/reset", encode(&self.id)),
        );
        let body = if clear {
            json!({ "clear": true })
        } else {
            json!({})
        };
        request(
            window,
            cx,
            async move {
                api.run_send::<ThreadMessages>(Method::POST, &path, &body)
                    .await
            },
            |this, result, window, cx| {
                this.resetting = false;
                match result {
                    Ok(left) => {
                        this.messages = left.messages;
                        this.failure = None;
                        this.load_artifacts(window, cx);
                        reload(cx);
                    }
                    Err(error) => ui::error(error_text(&error), window, cx),
                }
                this.rebuild(window, cx);
            },
        );
    }

    fn delete_group(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (api, path) = (store::api(cx), format!("threads/{}", encode(&self.id)));
        request(
            window,
            cx,
            async move { api.run_delete(&path).await },
            |_, result, window, cx| match result {
                Ok(()) => {
                    reload(cx);
                    navigate(Route::Run(RunRoute::Home), cx);
                }
                Err(error) => ui::error(error_text(&error), window, cx),
            },
        );
    }

    // ---- Deliverables --------------------------------------------------------------------

    fn preview(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(delivery) = self.deliveries.get_mut(index) else {
            return;
        };
        if delivery.preview.take().is_some() {
            return self.remeasure_row(&Row::Artifacts, cx);
        }
        delivery.loading = true;
        let id = delivery.artifact.id.clone();
        let (api, path) = (store::api(cx), format!("artifacts/{}", encode(&id)));
        request(
            window,
            cx,
            async move { api.run_get::<ArtifactContent>(&path).await },
            move |this, result, window, cx| {
                let delivery = this
                    .deliveries
                    .iter_mut()
                    .find(|delivery| delivery.artifact.id == id);
                if let Some(delivery) = delivery {
                    delivery.loading = false;
                    match result {
                        Ok(file) => delivery.preview = Some(file.content),
                        Err(error) => ui::error(error_text(&error), window, cx),
                    }
                }
                this.remeasure_row(&Row::Artifacts, cx);
            },
        );
        cx.notify();
    }

    fn revise(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(delivery) = self.deliveries.get(index) else {
            return;
        };
        let text = trf(
            "Revise the artifact \"{title}\" at {path} and register the updated file.",
            &[
                ("title", &delivery.artifact.title),
                ("path", &delivery.artifact.path),
            ],
        );
        self.composer.update(cx, |composer, cx| {
            composer.set_value(&text, window, cx);
            composer.focus(window, cx);
        });
    }

    // ---- Rows ----------------------------------------------------------------------------

    /// The newest answer has no text yet, so the dots stand in for it.
    fn awaits_text(&self) -> bool {
        match self.messages.last() {
            Some(message) if message.role != "user" => !message.parts.iter().any(|part| {
                part.get("type").and_then(Value::as_str) == Some("text")
                    && part
                        .get("text")
                        .and_then(Value::as_str)
                        .is_some_and(|text| !text.trim().is_empty())
            }),
            _ => true,
        }
    }

    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let group = self.is_group(cx);
        let members = self.members(cx);
        let busy = self.is_busy();
        let last = self.messages.len().saturating_sub(1);
        let mut known = HashSet::new();
        for (index, message) in self.messages.iter().enumerate() {
            known.insert(message.id.clone());
            let author = api::author(message);
            let bot = author
                .as_ref()
                .and_then(|author| members.iter().find(|bot| bot.id == author.id));
            let writer = group.then(|| Writer {
                name: bot
                    .map(|bot| bot.name.clone())
                    .or(author.as_ref().map(|author| author.name.clone()))
                    .unwrap_or_else(|| tr("Teammate").to_string()),
                icon: bot.and_then(|bot| bot.icon.clone()),
                accent: bot.map(|bot| bot.accent.clone()).unwrap_or_default(),
            });
            let streaming = message.role == "assistant"
                && if group {
                    busy && self.statuses.iter().any(|status| {
                        status.is_working()
                            && Some(&status.author.id) == author.as_ref().map(|a| &a.id)
                    })
                } else {
                    self.phase == Phase::Streaming && index == last
                };
            match self.views.get(&message.id) {
                Some(view) => view.update(cx, |view, cx| {
                    view.set(message, writer, streaming, busy, cx)
                }),
                None => {
                    let view =
                        cx.new(|cx| RunMessage::new(message.clone(), writer, streaming, busy, cx));
                    self._subscriptions
                        .push(cx.subscribe_in(&view, window, Self::on_respond));
                    self._subscriptions
                        .push(cx.observe(&view, |this, view, cx| {
                            let id = view.read(cx).message.id.clone();
                            this.remeasure_row(&Row::Message(id), cx);
                        }));
                    self.views.insert(message.id.clone(), view);
                }
            }
        }
        self.views.retain(|id, _| known.contains(id));

        let working = busy
            || self
                .jobs
                .iter()
                .any(|job| matches!(job.status.as_str(), "queued" | "running"));
        let any_working = self.statuses.iter().any(GroupStatus::is_working);
        let typing = self.awaits_text() && if group { busy && !any_working } else { working };
        let mut rows: Vec<Row> = self
            .messages
            .iter()
            .map(|message| Row::Message(message.id.clone()))
            .collect();
        if typing {
            rows.push(Row::Typing);
        }
        if !self.deliveries.is_empty() {
            rows.push(Row::Artifacts);
        }
        if self.failure.is_some() {
            rows.push(Row::Error);
        }
        self.set_rows(rows, cx);

        let job = self.active_job().map(|job| job.id.clone());
        let working = busy || job.is_some();
        let teammate = members.into_iter().next().filter(|_| !group);
        self.computer.update(cx, |computer, cx| {
            computer.set_teammate(teammate, cx);
            computer.set_work(job, working, cx);
        });

        let activity = match self.phase {
            Phase::Idle => Activity::Idle,
            Phase::Submitted => Activity::Submitted,
            Phase::Streaming => Activity::Streaming,
        };
        self.composer.update(cx, |composer, cx| {
            composer.set_activity(activity, false, cx)
        });
        cx.notify();
    }

    /// Replaces only the rows that changed, so the scroll position holds.
    fn set_rows(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let head = self
            .rows
            .iter()
            .zip(&rows)
            .take_while(|(a, b)| a == b)
            .count();
        let tail = self.rows[head..]
            .iter()
            .rev()
            .zip(rows[head..].iter().rev())
            .take_while(|(a, b)| a == b)
            .count();
        let (old, new) = (self.rows.len(), rows.len());
        self.rows = rows;
        if head + tail < old || head + tail < new {
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(head..old - tail, new - tail - head, cx);
                // The last row has more room below it.
                scroller.remeasure(cx);
            });
        }
    }

    fn remeasure_row(&mut self, row: &Row, cx: &mut Context<Self>) {
        if let Some(index) = self.rows.iter().position(|known| known == row) {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(index..index + 1, cx);
            });
        }
        cx.notify();
    }

    // ---- Rendering -----------------------------------------------------------------------

    fn set_panel(&mut self, active: bool, cx: &mut Context<Self>) {
        if self.panel_active != active {
            self.panel_active = active;
            self.computer
                .update(cx, |computer, cx| computer.set_active(active, cx));
        }
    }

    fn render_header(&self, docked: bool, p: Palette, cx: &Context<Self>) -> impl IntoElement {
        let group = self.is_group(cx);
        let members = self.members(cx);
        let bot = members.first();
        let title = self.title(cx);
        let thread = self.thread(cx);
        let icon = if group {
            thread
                .and_then(|thread| thread.icon)
                .filter(|icon| !icon.is_empty())
                .or_else(|| Some(GROUP_ICON.into()))
        } else {
            bot.and_then(|bot| bot.icon.clone())
        };
        let subtitle = if group {
            members
                .iter()
                .map(|bot| bot.name.as_str())
                .collect::<Vec<_>>()
                .join(" · ")
        } else {
            bot.map(|bot| bot.job.clone()).unwrap_or_default()
        };
        let job = self.active_job();
        let working = self.is_busy() || job.is_some();
        let empty = self.messages.is_empty();
        let fresh = self.messages.last().and_then(api::mark) == Some(Mark::Reset);
        let weak = cx.weak_entity();
        let note = |text: SharedString, color: Hsla| {
            div()
                .text_12()
                .text_color(color)
                .child(text)
                .into_any_element()
        };
        let mut actions: Vec<AnyElement> = Vec::new();
        if working && job.is_some_and(|job| job.status == "finalizing") {
            actions.push(note(tr("Saving result…"), p.muted_foreground));
        } else if working && !self.is_busy() && job.is_some_and(Job::is_waiting) {
            actions.push(note(tr("Waiting for your help…"), p.amber()));
        } else if working {
            actions.push(
                ui::button(
                    "stop",
                    Kind::Destructive,
                    Scale::Xs,
                    Some(Lucide::Square),
                    tr("Stop"),
                    cx,
                )
                .on_click(cx.listener(|this, _, window, cx| this.stop(window, cx)))
                .into_any_element(),
            );
        } else {
            actions.push(
                ui::button(
                    "reset",
                    Kind::Ghost,
                    Scale::Xs,
                    Some(Lucide::RotateCcw),
                    tr("Reset conversation"),
                    cx,
                )
                .tooltip(tr(
                    "Earlier messages stay here but are no longer sent to the model.",
                ))
                .off(self.resetting || empty || fresh)
                .on_click(cx.listener(|this, _, window, cx| this.reset(false, window, cx)))
                .into_any_element(),
            );
            let clear = weak.clone();
            actions.push(
                ui::icon_button(
                    "clear",
                    Kind::Ghost,
                    Scale::Xs,
                    Lucide::Trash,
                    tr("Clear conversation"),
                    cx,
                )
                .off(self.resetting || empty)
                .on_click(move |_, window, cx| {
                    let clear = clear.clone();
                    ui::confirm(
                        tr("Clear conversation"),
                        tr("Delete this conversation's history? The teammate and its files stay."),
                        tr("Delete"),
                        move |window, cx| {
                            _ = clear.update(cx, |this, cx| this.reset(true, window, cx));
                        },
                        window,
                        cx,
                    );
                })
                .into_any_element(),
            );
            if group {
                actions.push(
                    ui::button(
                        "delete",
                        Kind::Ghost,
                        Scale::Xs,
                        None,
                        tr("Delete group"),
                        cx,
                    )
                    .on_click(move |_, window, cx| {
                        let weak = weak.clone();
                        ui::confirm(
                            tr("Delete group"),
                            tr("Delete this group? Its teammates stay."),
                            tr("Delete"),
                            move |window, cx| {
                                _ = weak.update(cx, |this, cx| this.delete_group(window, cx));
                            },
                            window,
                            cx,
                        );
                    })
                    .into_any_element(),
                );
            }
        }
        if !docked {
            actions.push(
                ui::button(
                    "computer",
                    Kind::Ghost,
                    Scale::Xs,
                    Some(Lucide::Monitor),
                    tr("Computer"),
                    cx,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.panel_open = true;
                    cx.notify();
                }))
                .into_any_element(),
            );
        }
        h_flex()
            .h(px(54.))
            .flex_shrink_0()
            .gap_2p5()
            .px_4()
            .border_b_1()
            .border_color(p.border)
            .child(avatar(
                &title,
                icon.as_deref(),
                bot.filter(|_| !group).map(|bot| bot.accent.as_str()),
                avatar::Size::Medium,
                p,
            ))
            .child(
                v_flex()
                    .flex_1()
                    .min_w_0()
                    .child(div().truncate().text_16().font_semibold().child(title))
                    .child(
                        div()
                            .truncate()
                            .text_12()
                            .text_color(p.muted_foreground)
                            .child(subtitle),
                    ),
            )
            .child(h_flex().flex_shrink_0().gap_1().children(actions))
    }

    /// Who the message went to, and how far each is.
    fn render_statuses(&self, p: Palette, cx: &App) -> impl IntoElement {
        let members = self.members(cx);
        v_flex()
            .flex_shrink_0()
            .gap_2()
            .px_4()
            .py_2()
            .border_b_1()
            .border_color(p.border)
            .text_size(px(11.))
            .line_height(px(16.))
            .text_color(p.muted_foreground)
            .child(tr("@everyone to ask everyone · @name to ask a teammate"))
            .when(!self.statuses.is_empty(), |this| {
                this.child(
                    h_flex()
                        .id("statuses")
                        .role(Role::Status)
                        .aria_label(tr("Teammate responses"))
                        .flex_wrap()
                        .gap_2()
                        .children(self.statuses.iter().map(|status| {
                            let bot = members.iter().find(|bot| bot.id == status.author.id);
                            let failed = status.status == "failed";
                            h_flex()
                                .id(ui::id("status", &status.author.id))
                                .gap_1p5()
                                .px_2()
                                .py_1()
                                .rounded_full()
                                .border_1()
                                .border_color(if failed {
                                    p.destructive.opacity(0.3)
                                } else {
                                    p.border
                                })
                                .when(failed, |this| this.text_color(p.destructive))
                                .when_some(status.error.clone(), |this, error| {
                                    this.tooltip(ui::tooltip(error))
                                })
                                .child(avatar(
                                    &status.author.name,
                                    bot.and_then(|bot| bot.icon.as_deref()),
                                    bot.map(|bot| bot.accent.as_str()),
                                    avatar::Size::Chip,
                                    p,
                                ))
                                .child(status.author.name.clone())
                                .child(match status.status.as_str() {
                                    _ if status.is_working() => ui::spinner(12.).into_any_element(),
                                    "waiting" => tr("Needs your help").into_any_element(),
                                    "failed" => tr("Failed").into_any_element(),
                                    _ => tr("Done").into_any_element(),
                                })
                        })),
                )
            })
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::current(cx);
        let content = match self.rows.get(index) {
            Some(Row::Message(id)) => div()
                .w_full()
                .children(self.views.get(id).cloned())
                .into_any_element(),
            Some(Row::Typing) => h_flex()
                .child(fade_in_up("typing-shown", div().child(typing(p))))
                .into_any_element(),
            Some(Row::Artifacts) => self.render_artifacts(p, cx),
            Some(Row::Error) => self.render_failure(p, cx),
            None => return div().into_any_element(),
        };
        let last = index + 1 == self.rows.len();
        h_flex()
            .w_full()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(COLUMN))
                    .px_5()
                    .when(index == 0, |this| this.pt_6())
                    .pb(px(if last { 24. } else { 20. }))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_failure(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        let Some(failure) = &self.failure else {
            return div().into_any_element();
        };
        div()
            .w_full()
            .child(ui::alert_with(
                Tone::Failed,
                None,
                failure.title.clone(),
                h_flex()
                    .relative()
                    .items_start()
                    .justify_between()
                    .gap_4()
                    .child(div().flex_1().min_w_0().child(failure.text.clone()))
                    .child(
                        // Beside the title, in the corner.
                        h_flex()
                            .flex_shrink_0()
                            .mt(px(-22.))
                            .gap_2()
                            .when(failure.limit, |this| {
                                this.child(
                                    ui::button(
                                        "plans",
                                        Kind::Primary,
                                        Scale::Xs,
                                        None,
                                        tr("See plans"),
                                        cx,
                                    )
                                    .on_click(|_, _, cx| open_web("/settings/billing", cx)),
                                )
                            })
                            .child(
                                ui::button(
                                    "dismiss",
                                    Kind::Ghost,
                                    Scale::Xs,
                                    None,
                                    tr("Dismiss"),
                                    cx,
                                )
                                .text_color(p.destructive)
                                .on_click(cx.listener(
                                    |this, _, window, cx| {
                                        this.failure = None;
                                        this.rebuild(window, cx);
                                    },
                                )),
                            ),
                    ),
                p,
            ))
            .into_any_element()
    }

    fn render_artifacts(&self, p: Palette, cx: &Context<Self>) -> AnyElement {
        v_flex()
            .w_full()
            .mt_4()
            .gap_2()
            .child(
                div()
                    .text_12()
                    .medium()
                    .text_color(p.muted_foreground)
                    .child(tr("Deliverables").to_uppercase()),
            )
            .children(self.deliveries.iter().enumerate().map(|(index, delivery)| {
                let artifact = &delivery.artifact;
                let id = artifact.id.clone();
                let name = artifact.title.clone();
                v_flex()
                    .gap_2()
                    .p_3()
                    .rounded(p.r_lg())
                    .border_1()
                    .border_color(p.border)
                    .bg(p.card)
                    .child(
                        h_flex()
                            .items_start()
                            .gap_2()
                            .child(
                                Icon::new(Lucide::FolderClosed)
                                    .size_4()
                                    .mt_0p5()
                                    .flex_shrink_0()
                                    .text_color(p.muted_foreground),
                            )
                            .child(
                                v_flex()
                                    .flex_1()
                                    .min_w_0()
                                    .child(
                                        div()
                                            .truncate()
                                            .text_14()
                                            .medium()
                                            .child(artifact.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .truncate()
                                            .font_family(crate::fonts::MONO)
                                            .text_12()
                                            .text_color(p.muted_foreground)
                                            .child(artifact.path.clone()),
                                    )
                                    .children(
                                        artifact
                                            .description
                                            .clone()
                                            .filter(|text| !text.is_empty())
                                            .map(|text| {
                                                div()
                                                    .mt_1()
                                                    .text_12()
                                                    .text_color(p.muted_foreground)
                                                    .child(text)
                                            }),
                                    ),
                            ),
                    )
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .child(
                                ui::button(
                                    ui::id("preview", &id),
                                    Kind::Ghost,
                                    Scale::Xs,
                                    None,
                                    if delivery.preview.is_some() {
                                        tr("Hide preview")
                                    } else {
                                        tr("Preview")
                                    },
                                    cx,
                                )
                                .off(delivery.loading)
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.preview(index, window, cx),
                                )),
                            )
                            .child(
                                ui::button(
                                    ui::id("download", &id),
                                    Kind::Ghost,
                                    Scale::Xs,
                                    Some(Lucide::Download),
                                    tr("Download"),
                                    cx,
                                )
                                .on_click(move |_, window, cx| {
                                    let api = store::api(cx);
                                    let path = format!("artifacts/{}?mode=download", encode(&id));
                                    crate::export::download(
                                        &name,
                                        async move { api.run_bytes(&path).await },
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .child(
                                ui::button(
                                    ui::id("revise", &artifact.id),
                                    Kind::Outline,
                                    Scale::Xs,
                                    None,
                                    tr("Request revision"),
                                    cx,
                                )
                                .on_click(cx.listener(
                                    move |this, _, window, cx| this.revise(index, window, cx),
                                )),
                            ),
                    )
                    .children(delivery.preview.clone().map(|text| {
                        div()
                            .id(ui::id("preview-text", &artifact.id))
                            .max_h(px(224.))
                            .overflow_y_scroll()
                            .rounded(px(4.))
                            .bg(p.muted)
                            .p_2()
                            .font_family(crate::fonts::MONO)
                            .text_12()
                            .child(text)
                    }))
            }))
            .into_any_element()
    }
}

/// What the alert under the messages says about a failed send.
fn failure(error: &ApiError) -> Failure {
    let mut failure = Failure {
        title: tr("Failed to send"),
        text: error_text(error),
        limit: false,
    };
    match error.code() {
        Some("llm_unconfigured") => {
            failure.title = tr("No AI model is configured");
            failure.text = tr(
                "Teammates cannot answer until a language model is configured for Run on this server.",
            );
        }
        Some("usage_limit") => {
            failure.title = tr("Usage limit reached");
            failure.limit = true;
        }
        _ => {}
    }
    failure
}

impl Render for ThreadView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        crate::rich::ui_block::set_can_send(false);
        if let Some(text) = self.missing.clone() {
            return super::page(
                tr("Conversation not found"),
                None,
                Vec::new(),
                super::quiet(text, p),
                p,
            )
            .into_any_element();
        }
        if self.thread.is_none() {
            return h_flex()
                .size_full()
                .justify_center()
                .child(ui::spinner(20.))
                .into_any_element();
        }
        let docked = window.viewport_size().width >= px(DOCKED);
        self.set_panel(self.visible && (docked || self.panel_open), cx);
        let group = self.is_group(cx);
        let list = if self.rows.is_empty() {
            let members = self.members(cx);
            let job = if group {
                members
                    .iter()
                    .map(|bot| bot.name.as_str())
                    .collect::<Vec<_>>()
                    .join(" · ")
            } else {
                members
                    .first()
                    .map(|bot| bot.job.clone())
                    .unwrap_or_default()
            };
            div()
                .flex_1()
                .min_h_0()
                .child(introduction(&self.title(cx), &job, p))
                .into_any_element()
        } else {
            let weak = cx.weak_entity();
            MessageScroller::new(
                "run-conversation",
                self.scroller.clone(),
                move |index, _, cx| {
                    weak.update(cx, |this, cx| this.render_row(index, cx))
                        .unwrap_or_else(|_| div().into_any_element())
                },
            )
            .with_jump_button_label(tr("Scroll to bottom"))
            // The rows space themselves.
            .with_list_style(StyleRefinement::default().pt_0().pb_0())
            .with_row_style(StyleRefinement::default().px_0().pb_0())
            .flex_1()
            .into_any_element()
        };
        let conversation = v_flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .child(self.render_header(docked, p, cx))
            .when(group, |this| this.child(self.render_statuses(p, cx)))
            .child(v_flex().flex_1().min_h_0().w_full().child(list))
            .child(
                h_flex().w_full().flex_shrink_0().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(COLUMN))
                        .px_4()
                        .pt_2()
                        .pb_4()
                        .child(self.composer.clone()),
                ),
            );
        div()
            .relative()
            .size_full()
            .flex()
            .child(conversation)
            .when(docked, |this| this.child(self.computer.clone()))
            .when(!docked && self.panel_open, |this| {
                this.child(
                    div()
                        .id("computer-backdrop")
                        .absolute()
                        .inset_0()
                        .occlude()
                        .bg(gpui_kit::black().opacity(0.1))
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.panel_open = false;
                            cx.notify();
                        })),
                )
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .right_0()
                        .h_full()
                        .occlude()
                        .shadow(p.shadow_lg())
                        .child(self.computer.clone()),
                )
            })
            .into_any_element()
    }
}
