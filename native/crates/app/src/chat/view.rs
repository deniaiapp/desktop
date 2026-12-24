//! A conversation (`chat/chat-interface.tsx`, `use-chat-branches.ts`,
//! `use-chat-page-sync.ts`): its messages, the answer being written, and the
//! composer below. The messages are kept as the server's `UIMessage`s, since
//! every request sends the window the user sees.

use std::collections::{HashMap, HashSet};
use std::time::Duration;

use deni_api::ApiError;
use deni_api::stream::{AssistantDraft, DraftState};
use deni_api::types::{self as api, Attachment, ChatMessage, ChatOptions, SendMessage, Trigger};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon, WindowExt as _, h_flex,
    message_scroller::{MessageScroller, MessageScrollerState},
    notification::Notification,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use serde_json::{Value, json};

use crate::answer::{Answer, Step};
use crate::chat::composer::{Activity, Composer, ComposerEvent, Controls, Selection};
use crate::chat::message::{self, Actions, MessageEvent, MessageView, Redo};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::runtime::io;
use crate::store::{self, Route, SettingsPage, navigate, open_web, request, store};
use crate::ui::{self, Kind, MenuItem, Scale, Tone, Type as _};

/// Conversation column (`max-w-4xl` with `p-4`).
pub const CHAT_COLUMN: f32 = 896.;
const OLDER_PAGE: usize = 20;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Idle,
    Submitted,
    Streaming,
    /// The answer is written on the server and this client only waits: the
    /// chat was opened mid-answer, or the connection dropped.
    Waiting,
}

/// A row of the conversation.
#[derive(Clone, Debug, PartialEq)]
enum Row {
    Older,
    Message(String),
    /// Answers to the same message; one is shown.
    Branch {
        group: String,
        members: Vec<String>,
    },
    Loader,
    Waiting,
    Error,
}

pub struct ChatView {
    pub id: String,
    /// The chat exists on the server; sending creates it otherwise.
    saved: bool,
    project: Option<(String, Option<String>)>,
    messages: Vec<ChatMessage>,
    views: HashMap<String, Entity<MessageView>>,
    rows: Vec<Row>,
    /// The answer picked in each branch, when not the last.
    branches: HashMap<String, usize>,
    oldest_index: usize,
    has_more: bool,
    loading: bool,
    loading_older: bool,
    phase: Phase,
    error: Option<SharedString>,
    scroller: Entity<MessageScrollerState>,
    pub composer: Entity<Composer>,
    answer_task: Option<Task<()>>,
    poll_task: Option<Task<()>>,
    exporting: bool,
    _subscriptions: Vec<Subscription>,
}

/// What a request adds to the composer's settings.
#[derive(Default)]
struct Extra {
    message_id: Option<String>,
    redo: Option<Redo>,
}

impl ChatView {
    /// A chat the server has: its latest messages load right away.
    pub fn open(id: String, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = store(cx).read(cx).resolve_model(&[]);
        let web_search = store(cx).read(cx).features.web_search;
        let selection = Selection {
            model,
            web_search,
            ..Selection::default()
        };
        let mut this = Self::build(id, true, None, selection, window, cx);
        this.loading = true;
        this.load(window, cx);
        this
    }

    /// A chat that starts with the message typed on the home screen.
    pub fn start(
        project: Option<String>,
        selection: Selection,
        text: String,
        files: Vec<Attachment>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let id = uuid::Uuid::new_v4().to_string();
        let project = project.map(|id| {
            let name = store(cx)
                .read(cx)
                .project(&id)
                .map(|project| project.name.clone());
            (id, name)
        });
        let mut this = Self::build(id, false, project, selection, window, cx);
        this.send(text, &files, window, cx);
        this
    }

    fn build(
        id: String,
        saved: bool,
        project: Option<(String, Option<String>)>,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let composer = cx.new(|cx| {
            Composer::new(
                Controls::CHAT,
                tr("What would you like to know?"),
                selection,
                window,
                cx,
            )
        });
        let subscriptions = vec![
            cx.observe_in(&scroller, window, |this, _, window, cx| {
                this.maybe_load_older(window, cx);
                cx.notify();
            }),
            cx.subscribe_in(&composer, window, Self::on_composer),
            cx.observe(&store(cx), |this, _, cx| {
                this.sync_composer(cx);
                cx.notify();
            }),
        ];
        Self {
            id,
            saved,
            project,
            messages: Vec::new(),
            views: HashMap::new(),
            rows: Vec::new(),
            branches: HashMap::new(),
            oldest_index: 0,
            has_more: false,
            loading: false,
            loading_older: false,
            phase: Phase::Idle,
            error: None,
            scroller,
            composer,
            answer_task: None,
            poll_task: None,
            exporting: false,
            _subscriptions: subscriptions,
        }
    }

    /// An answer is being written: the view must stay alive to receive it.
    pub fn is_busy(&self) -> bool {
        self.phase != Phase::Idle
    }

    // ---- Loading ------------------------------------------------------------------------

    fn load(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (api, id) = (store::api(cx), self.id.clone());
        request(
            window,
            cx,
            async move { api.chat(&id).await },
            |this, result, window, cx| {
                this.loading = false;
                match result {
                    Ok(detail) => {
                        this.adopt(detail, window, cx);
                        this.scroller
                            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
                    }
                    Err(error) => this.error = Some(crate::errors::message(&error)),
                }
                this.rebuild(window, cx);
            },
        );
    }

    /// Takes over a page of the chat from the server, keeping older messages
    /// already loaded.
    fn adopt(&mut self, detail: api::ChatDetail, window: &mut Window, cx: &mut Context<Self>) {
        let store = store(cx).read(cx);
        let default = detail
            .project_id
            .as_deref()
            .and_then(|id| store.project(id))
            .and_then(|project| project.default_model.as_deref());
        let model = store.resolve_model(&[detail.model.as_deref(), default]);
        if self.messages.is_empty() {
            self.composer
                .update(cx, |composer, cx| composer.set_model(&model, cx));
        }
        self.project = detail.project_id.map(|id| (id, detail.project_name));
        let overlap = detail
            .messages
            .first()
            .and_then(|first| self.messages.iter().position(|known| known.id == first.id));
        match overlap {
            Some(index) => self.messages.truncate(index),
            None => {
                self.messages.clear();
                self.oldest_index = detail.oldest_index;
                self.has_more = detail.has_more;
            }
        }
        self.messages.extend(detail.messages);
        if self.messages.last().is_some_and(ChatMessage::is_pending) {
            self.wait(window, cx);
        }
    }

    /// Asks once a second whether the answer is done, then reads it.
    fn wait(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.phase = Phase::Waiting;
        let (api, id) = (store::api(cx), self.id.clone());
        self.poll_task = Some(cx.spawn_in(window, async move |this, cx| {
            let mut failures = 0;
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let (api, id) = (api.clone(), id.clone());
                let Ok(status) = this.update(cx, |_, cx| {
                    io(cx, async move {
                        let status = api.chat_status(&id).await?;
                        if status.generating {
                            return Ok(None);
                        }
                        api.chat(&id).await.map(Some)
                    })
                }) else {
                    return;
                };
                let detail = match status.await {
                    Some(Ok(Some(detail))) => detail,
                    Some(Ok(None)) => {
                        failures = 0;
                        continue;
                    }
                    Some(Err(ApiError::Unauthorized)) => {
                        _ = this.update(cx, |_, cx| store::expire(cx));
                        return;
                    }
                    _ => {
                        failures += 1;
                        if failures < 30 {
                            continue;
                        }
                        _ = this.update_in(cx, |this, window, cx| {
                            this.phase = Phase::Idle;
                            this.error = Some(tr(
                                "Couldn't reach the server. Check your connection and try again.",
                            ));
                            this.rebuild(window, cx);
                        });
                        return;
                    }
                };
                _ = this.update_in(cx, |this, window, cx| {
                    this.phase = Phase::Idle;
                    this.adopt(detail, window, cx);
                    this.refresh_account(cx);
                    this.rebuild(window, cx);
                });
                return;
            }
        }));
    }

    /// When the list is scrolled to its first row, fetch the page before it.
    fn maybe_load_older(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let scroller = self.scroller.read(cx);
        if !self.has_more
            || self.loading_older
            || self.loading
            || matches!(self.phase, Phase::Submitted | Phase::Streaming)
            || scroller.is_following_tail()
            || scroller.logical_scroll_top().item_ix > 1
        {
            return;
        }
        self.loading_older = true;
        let (api, id, before) = (store::api(cx), self.id.clone(), self.oldest_index);
        request(
            window,
            cx,
            async move { api.older_messages(&id, before, OLDER_PAGE).await },
            |this, result, window, cx| {
                this.loading_older = false;
                match result {
                    Ok(page) => {
                        this.oldest_index = page.oldest_index;
                        this.has_more = page.has_more && !page.messages.is_empty();
                        this.messages.splice(0..0, page.messages);
                    }
                    // Scrolling up again asks again.
                    Err(error) => ui::error(crate::errors::message(&error), window, cx),
                }
                this.rebuild(window, cx);
            },
        );
        cx.notify();
    }

    // ---- Sending ------------------------------------------------------------------------

    fn on_composer(
        &mut self,
        _: &Entity<Composer>,
        event: &ComposerEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            ComposerEvent::Submit { text, files } => self.send(text.clone(), files, window, cx),
            ComposerEvent::Stop => self.stop(window, cx),
            ComposerEvent::ModelChanged(model) => self.save_model(model, window, cx),
            _ => {}
        }
    }

    fn save_model(&mut self, model: &str, window: &mut Window, cx: &mut Context<Self>) {
        store(cx).update(cx, |store, cx| store.prefer_model(model, cx));
        if self.saved {
            let (api, id) = (store::api(cx), self.id.clone());
            let patch = json!({ "model": model });
            // A send saves it again, so a failure here loses nothing.
            request(
                window,
                cx,
                async move { api.update_chat(&id, &patch).await },
                |_, _, _, _| {},
            );
        }
    }

    fn has_open_form(&self) -> bool {
        self.messages.last().is_some_and(MessageView::has_open_form)
    }

    fn is_blocked(&self, cx: &App) -> bool {
        self.loading || self.has_open_form() || store(cx).read(cx).is_usage_blocked()
    }

    /// Sends `text` with the composer's settings, unless an answer is on its way.
    pub fn send(
        &mut self,
        text: String,
        files: &[Attachment],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.phase != Phase::Idle || self.is_blocked(cx) {
            return;
        }
        let user = ChatMessage::user(uuid::Uuid::new_v4().to_string(), text, files);
        self.messages.push(user);
        let sent = self.messages.clone();
        self.ask(
            sent,
            AssistantDraft::default(),
            Extra::default(),
            window,
            cx,
        );
        self.scroller
            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    /// Fills in a form and lets the model go on with the same answer.
    fn answer_form(
        &mut self,
        call: &str,
        output: &Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.phase != Phase::Idle {
            return;
        }
        let Some(message) = self.messages.last_mut() else {
            return;
        };
        let part = message
            .parts
            .iter_mut()
            .find(|part| part.get("toolCallId").and_then(Value::as_str) == Some(call));
        let Some(Value::Object(part)) = part else {
            return;
        };
        part.insert("state".into(), "output-available".into());
        part.insert("output".into(), output.clone());
        let draft = AssistantDraft::continuing(message.clone());
        let sent = self.messages.clone();
        self.ask(sent, draft, Extra::default(), window, cx);
    }

    /// Writes the answer `id` again, next to the ones there are.
    fn regenerate(&mut self, id: &str, redo: Redo, window: &mut Window, cx: &mut Context<Self>) {
        if self.phase != Phase::Idle || self.is_blocked(cx) {
            return;
        }
        let Some(target) = self.messages.iter().position(|message| message.id == id) else {
            return;
        };
        let group = self.messages[target]
            .branch_group()
            .map(str::to_string)
            .unwrap_or_else(|| uuid::Uuid::new_v4().simple().to_string()[..8].to_string());
        let before = self.messages.clone();
        self.messages[target].set_branch_group(&group);
        let siblings = |message: &ChatMessage| message.branch_group() == Some(group.as_str());
        let first = self.messages.iter().position(siblings).unwrap_or(target);
        let end = self.messages.iter().rposition(siblings).unwrap_or(target) + 1;
        // The server writes the answer from what came before all of them.
        let sent = self.messages[..first].to_vec();
        self.messages.truncate(end);
        self.branches.remove(&group);
        self.composer.update(cx, |composer, cx| {
            if redo.web_search {
                composer.set_web_search(true, cx);
            }
            if let Some(model) = &redo.model {
                composer.set_model(model, cx);
            }
        });
        if let Some(model) = redo.model.clone() {
            self.save_model(&model, window, cx);
        }
        let mut draft = AssistantDraft::default();
        draft.message.set_branch_group(&group);
        let extra = Extra {
            message_id: Some(id.to_string()),
            redo: Some(redo),
        };
        self.ask_or_restore(sent, draft, extra, Some(before), window, cx);
        self.scroller
            .update(cx, |scroller, cx| scroller.scroll_to_end(cx));
    }

    fn ask(
        &mut self,
        sent: Vec<ChatMessage>,
        draft: AssistantDraft,
        extra: Extra,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.ask_or_restore(sent, draft, extra, None, window, cx);
    }

    /// Sends `sent` and writes the answer below the messages. `restore` is the
    /// conversation to go back to when no answer comes.
    fn ask_or_restore(
        &mut self,
        sent: Vec<ChatMessage>,
        draft: AssistantDraft,
        extra: Extra,
        restore: Option<Vec<ChatMessage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let selection = self.composer.read(cx).selection.clone();
        let redo = extra.redo;
        let options = match &redo {
            Some(redo) => ChatOptions {
                web_search: selection.web_search || redo.web_search,
                deep_research: selection.deep_research || redo.deep_research,
                ..selection.options()
            },
            None => selection.options(),
        };
        let body = SendMessage {
            id: self.id.clone(),
            messages: sent,
            trigger: if redo.is_some() {
                Trigger::RegenerateMessage
            } else {
                Trigger::SubmitMessage
            },
            message_id: extra.message_id,
            model: selection.model,
            options,
            visual_layout: crate::desktop::settings(cx).visual_layout.as_str(),
            response_style: redo
                .as_ref()
                .map(|redo| redo.style.unwrap_or(api::ResponseStyle::Retry)),
            force_web_search: redo.as_ref().is_some_and(|redo| redo.web_search),
            additional_instruction: redo.and_then(|redo| redo.instruction),
            ..SendMessage::default()
        };
        let create = (!self.saved).then(|| self.project.as_ref().map(|(id, _)| id.clone()));
        let api = store::api(cx);
        let continuing = !draft.message.parts.is_empty();
        let mut answer = Answer::start(draft, async move {
            if let Some(project) = create {
                api.create_chat(&body.id, project.as_deref()).await?;
            }
            api.send_message(&body).await
        });

        self.error = None;
        self.phase = Phase::Submitted;
        self.rebuild(window, cx);
        let memory = self.watch_memory(cx);
        self.answer_task = Some(cx.spawn_in(window, async move |this, cx| {
            // The new answer has its place in the list.
            let mut placed = continuing;
            loop {
                let step = answer.next(cx).await;
                let more = this.update_in(cx, |this, window, cx| {
                    this.on_step(&answer, step, &mut placed, restore.as_ref(), window, cx)
                });
                if !more.unwrap_or(false) {
                    break;
                }
            }
            _ = this.update(cx, |this, cx| {
                this.answer_task = None;
                // Only now: the server names the chat before closing the stream.
                this.refresh_account(cx);
            });
            if let Some(memory) = memory {
                memory.report(cx).await;
            }
        }));
    }

    /// Returns whether to keep reading.
    fn on_step(
        &mut self,
        answer: &Answer,
        step: Step,
        placed: &mut bool,
        restore: Option<&Vec<ChatMessage>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if answer.accepted {
            self.saved = true;
        }
        let draft = &answer.draft;
        if draft.has_content() && (!*placed || self.phase != Phase::Idle) {
            let mut message = draft.message.clone();
            if message.id.is_empty() {
                message.id = "answer".into();
            }
            if *placed && let Some(last) = self.messages.last_mut() {
                *last = message;
            } else {
                self.messages.push(message);
                *placed = true;
            }
            if self.phase == Phase::Submitted {
                self.phase = Phase::Streaming;
            }
        }
        let done = draft.state != DraftState::Streaming;
        let more = match step {
            Step::Progress => {
                if done && self.phase != Phase::Idle {
                    self.finish(draft, *placed, restore, cx);
                }
                true
            }
            Step::Ended => {
                if !done && answer.accepted {
                    // Cut off: the server goes on writing.
                    self.wait(window, cx);
                } else if self.phase != Phase::Idle {
                    self.finish(draft, *placed, restore, cx);
                }
                false
            }
            Step::Failed(ApiError::Unauthorized) => {
                store::expire(cx);
                false
            }
            Step::Failed(ApiError::Network(_)) if answer.accepted => {
                if !done {
                    self.wait(window, cx);
                }
                false
            }
            Step::Failed(error) => {
                self.phase = Phase::Idle;
                self.error = Some(crate::errors::message(&error));
                if !*placed && let Some(before) = restore {
                    self.messages = before.clone();
                }
                false
            }
        };
        self.rebuild(window, cx);
        more
    }

    fn finish(
        &mut self,
        draft: &AssistantDraft,
        placed: bool,
        restore: Option<&Vec<ChatMessage>>,
        cx: &mut Context<Self>,
    ) {
        self.phase = Phase::Idle;
        if let Some(error) = &draft.error {
            self.error = Some(crate::errors::chat(error));
        }
        if !placed && let Some(before) = restore {
            self.messages = before.clone();
        }
        if draft.state == DraftState::Finished {
            let title = store(cx)
                .read(cx)
                .chat(&self.id)
                .and_then(|chat| chat.title.clone())
                .filter(|title| !title.trim().is_empty())
                .unwrap_or_else(|| tr("New Chat").to_string());
            crate::desktop::notify_reply(&title, cx);
        }
    }

    fn refresh_account(&self, cx: &mut Context<Self>) {
        store(cx).update(cx, |store, cx| {
            store.reload_chats(cx);
            store.reload_plan(cx);
        });
    }

    fn stop(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // The server ends the stream with `abort`; the reader then finishes.
        let (api, id) = (store::api(cx), self.id.clone());
        request(
            window,
            cx,
            async move { api.stop(&id).await },
            |this, result, window, cx| {
                if let Err(error) = result {
                    ui::error(crate::errors::message(&error), window, cx);
                } else if this.phase == Phase::Submitted {
                    // Nothing was written yet: there is no answer to wait for.
                    this.answer_task = None;
                    this.phase = Phase::Idle;
                    this.rebuild(window, cx);
                }
            },
        );
    }

    /// Notices what the assistant remembers from this message.
    fn watch_memory(&self, cx: &mut Context<Self>) -> Option<MemoryWatch> {
        if !store(cx).read(cx).features.memory {
            return None;
        }
        let api = store::api(cx);
        let before = io(cx, {
            let api = api.clone();
            async move { api.memory().await }
        });
        Some(MemoryWatch { api, before })
    }

    // ---- Rows -----------------------------------------------------------------------------

    /// Brings the rows and message views in line with the messages.
    fn rebuild(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let idle = self.phase == Phase::Idle && !self.loading;
        let blocked = self.is_blocked(cx);
        let writing = matches!(self.phase, Phase::Submitted | Phase::Streaming);
        let last = self.messages.len().saturating_sub(1);
        let mut known = HashSet::new();
        for index in 0..self.messages.len() {
            let message = self.messages[index].clone();
            known.insert(message.id.clone());
            let streaming =
                index == last && self.phase == Phase::Streaming && message.role == "assistant";
            let view = match self.views.get(&message.id) {
                Some(view) => {
                    view.update(cx, |view, cx| view.set(&message, streaming, cx));
                    view.clone()
                }
                None => {
                    // The answer's id can change once, from a placeholder.
                    let id = message.id.clone();
                    let view =
                        cx.new(|cx| MessageView::new(message.clone(), streaming, window, cx));
                    self._subscriptions
                        .push(cx.subscribe_in(&view, window, Self::on_message));
                    self._subscriptions.push(cx.observe(&view, Self::remeasure));
                    self.views.insert(id, view.clone());
                    view
                }
            };
            // A form that was answered in a message of its own is shown there.
            let next = self.messages.get(index + 1);
            let continued = (message.role == "assistant"
                && next.is_some_and(|next| {
                    next.role == "assistant"
                        && next.branch_group().is_none()
                        && message.branch_group().is_none()
                })
                && !message::form_titles(&message).is_empty())
            .then(|| next.map(message::form_titles).unwrap_or_default());
            let actions = if idle { Actions::All } else { Actions::None };
            let is_last = index == last && !writing;
            view.update(cx, |view, cx| {
                view.place(actions, blocked, is_last, continued, cx)
            });
        }
        self.views.retain(|id, _| known.contains(id));
        self.set_rows(self.build_rows(), cx);
        self.sync_composer(cx);
        cx.notify();
    }

    fn build_rows(&self) -> Vec<Row> {
        let mut rows = Vec::new();
        if self.has_more {
            rows.push(Row::Older);
        }
        let mut index = 0;
        while index < self.messages.len() {
            let message = &self.messages[index];
            let group = message
                .branch_group()
                .filter(|_| message.role == "assistant");
            let siblings = group.map_or(1, |group| {
                self.messages[index..]
                    .iter()
                    .take_while(|other| other.branch_group() == Some(group))
                    .count()
            });
            match group {
                Some(group) if siblings > 1 => rows.push(Row::Branch {
                    group: group.to_string(),
                    members: self.messages[index..index + siblings]
                        .iter()
                        .map(|message| message.id.clone())
                        .collect(),
                }),
                _ => rows.push(Row::Message(message.id.clone())),
            }
            index += siblings;
        }
        match self.phase {
            Phase::Submitted => rows.push(Row::Loader),
            Phase::Waiting => rows.push(Row::Waiting),
            _ => {}
        }
        if self.error.is_some() {
            rows.push(Row::Error);
        }
        rows
    }

    /// Replaces only the rows that changed, so the scroll position holds.
    fn set_rows(&mut self, rows: Vec<Row>, cx: &mut Context<Self>) {
        let same = |(a, b): &(&Row, &Row)| a == b;
        let head = self.rows.iter().zip(&rows).take_while(same).count();
        let tail = self.rows[head..]
            .iter()
            .rev()
            .zip(rows[head..].iter().rev())
            .take_while(same)
            .count();
        let (old, new) = (self.rows.len(), rows.len());
        self.rows = rows;
        if head + tail < old || head + tail < new {
            self.scroller.update(cx, |scroller, cx| {
                scroller.splice(head..old - tail, new - tail - head, cx);
            });
        }
    }

    fn remeasure(&mut self, view: Entity<MessageView>, cx: &mut Context<Self>) {
        let id = view.read(cx).message.id.clone();
        let row = self.rows.iter().position(|row| match row {
            Row::Message(message) => message == &id,
            Row::Branch { members, .. } => members.contains(&id),
            _ => false,
        });
        if let Some(row) = row {
            self.scroller.update(cx, |scroller, cx| {
                scroller.remeasure_items(row..row + 1, cx);
            });
        }
        cx.notify();
    }

    fn sync_composer(&self, cx: &mut Context<Self>) {
        let activity = match self.phase {
            Phase::Idle => Activity::Idle,
            Phase::Submitted => Activity::Submitted,
            Phase::Streaming | Phase::Waiting => Activity::Streaming,
        };
        let blocked = self.is_blocked(cx);
        self.composer.update(cx, |composer, cx| {
            composer.set_activity(activity, blocked, cx)
        });
    }

    fn on_message(
        &mut self,
        view: &Entity<MessageView>,
        event: &MessageEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            MessageEvent::Regenerate(redo) => {
                let id = view.read(cx).message.id.clone();
                self.regenerate(&id, redo.clone(), window, cx);
            }
            MessageEvent::Answered { call, output } => self.answer_form(call, output, window, cx),
        }
    }

    // ---- Export ----------------------------------------------------------------------------

    fn export(&mut self, format: Export, window: &mut Window, cx: &mut Context<Self>) {
        if self.exporting {
            return;
        }
        self.exporting = true;
        cx.notify();
        let title = store(cx)
            .read(cx)
            .chat(&self.id)
            .and_then(|chat| chat.title.clone());
        let (api, id, shown) = (store::api(cx), self.id.clone(), self.messages.clone());
        let complete = !self.has_more;
        let load = async move {
            if complete {
                return Ok(shown);
            }
            api.transcript(&id)
                .await
                .map(|transcript| transcript.messages)
        };
        request(window, cx, load, move |this, result, window, cx| {
            this.exporting = false;
            cx.notify();
            match result {
                Ok(messages) => {
                    crate::export::save(format, &messages, title.as_deref(), window, cx)
                }
                Err(error) => ui::error(crate::errors::message(&error), window, cx),
            }
        });
    }

    // ---- Rendering --------------------------------------------------------------------------

    fn render_header(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let project = self.project.as_ref().and_then(|(_, name)| name.clone());
        let weak = cx.weak_entity();
        let exporting = self.exporting;
        h_flex()
            .w_full()
            .flex_shrink_0()
            .min_h_7()
            .mb_3()
            .gap_2()
            .justify_between()
            .child(div().children(project.map(|name| {
                h_flex()
                    .gap_1p5()
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .border_1()
                    .border_color(p.border)
                    .text_12()
                    .medium()
                    .child(Icon::new(Lucide::FolderKanban).size_3p5())
                    .child(div().text_color(p.muted_foreground).child(tr("Projects")))
                    .child(div().max_w(px(260.)).truncate().child(name))
            })))
            .when(!self.messages.is_empty(), |this| {
                let trigger = ui::icon_button(
                    "export",
                    Kind::Ghost,
                    Scale::Sm,
                    Lucide::Download,
                    tr("Export chat"),
                    cx,
                )
                .size_7();
                this.child(ui::menu(
                    "export-menu",
                    Anchor::TopRight,
                    200.,
                    trigger,
                    move |menu, _, _| {
                        [
                            (Export::Markdown, Lucide::FileText, tr("Export as Markdown")),
                            (Export::Json, Lucide::FileBraces, tr("Export as JSON")),
                            (Export::Pdf, Lucide::Printer, tr("Export as PDF")),
                        ]
                        .into_iter()
                        .fold(menu, |menu, (format, icon, label)| {
                            let weak = weak.clone();
                            menu.item(
                                MenuItem::new(ui::id("export", &label), label)
                                    .icon(icon)
                                    .disabled(exporting)
                                    .on_click(move |window, cx| {
                                        _ = weak
                                            .update(cx, |this, cx| this.export(format, window, cx));
                                    }),
                            )
                        })
                    },
                ))
            })
    }

    fn render_row(&mut self, index: usize, cx: &mut Context<Self>) -> AnyElement {
        let p = Palette::current(cx);
        let Some(row) = self.rows.get(index).cloned() else {
            return div().into_any_element();
        };
        let last = index + 1 == self.rows.len();
        let content = match row {
            Row::Older => h_flex()
                .w_full()
                .justify_center()
                .py_2()
                .min_h_8()
                .when(self.loading_older, |this| this.child(ui::spinner(16.)))
                .into_any_element(),
            Row::Message(id) => div()
                .w_full()
                .children(self.views.get(&id).cloned())
                .into_any_element(),
            Row::Branch { group, members } => {
                let total = members.len();
                let shown = self
                    .branches
                    .get(&group)
                    .copied()
                    .unwrap_or(total - 1)
                    .min(total - 1);
                let step = |id: &'static str, icon: Lucide, label: SharedString, by: usize| {
                    let group = group.clone();
                    ui::icon_button(id, Kind::Ghost, Scale::Sm, icon, label, cx).on_click(
                        cx.listener(move |this, _, _, cx| {
                            this.branches.insert(group.clone(), (shown + by) % total);
                            this.scroller.update(cx, |scroller, cx| {
                                scroller.remeasure_items(index..index + 1, cx);
                            });
                            cx.notify();
                        }),
                    )
                };
                let previous = step(
                    "branch-previous",
                    Lucide::ChevronLeft,
                    tr("Previous"),
                    total - 1,
                );
                let next = step("branch-next", Lucide::ChevronRight, tr("Next"), 1);
                v_flex()
                    .id(ui::id("branch", &group))
                    .w_full()
                    .gap_2()
                    .child(
                        h_flex()
                            .child(previous)
                            .child(div().px_2().text_14().text_color(p.muted_foreground).child(
                                trf(
                                    "{current} of {total}",
                                    &[
                                        ("current", &(shown + 1).to_string()),
                                        ("total", &total.to_string()),
                                    ],
                                ),
                            ))
                            .child(next),
                    )
                    .children(self.views.get(&members[shown]).cloned())
                    .into_any_element()
            }
            Row::Loader => div().min_h_6().child(ui::spinner(16.)).into_any_element(),
            Row::Waiting => ui::card(p)
                .bg(p.muted.opacity(0.5))
                .p_6()
                .child(
                    h_flex()
                        .gap_2()
                        .text_16()
                        .medium()
                        .child(ui::spinner(16.))
                        .child(tr("Waiting for response...")),
                )
                .into_any_element(),
            Row::Error => ui::card(p)
                .bg(p.destructive.opacity(0.1))
                .p_6()
                .gap_1()
                .child(div().text_16().medium().child(tr("Error")))
                .child(div().text_14().children(self.error.clone()))
                .into_any_element(),
        };
        h_flex()
            .w_full()
            .justify_center()
            .child(
                div()
                    .w_full()
                    .max_w(px(CHAT_COLUMN))
                    .px(px(42.))
                    .when(index == 0, |this| this.pt_4())
                    .pb(px(if last { 16. } else { 32. }))
                    .child(content),
            )
            .into_any_element()
    }

    fn render_skeleton(&self, p: Palette) -> AnyElement {
        let bar = |width: f32| div().h_4().w(relative(width)).rounded(p.r_md()).bg(p.muted);
        let ask = |width: f32, height: f32| {
            h_flex().w_full().justify_end().child(
                div()
                    .w(px(width))
                    .h(px(height))
                    .rounded(p.r_2xl())
                    .bg(p.muted),
            )
        };
        let answer = |widths: &[f32]| {
            v_flex()
                .w(px(448.))
                .gap_2()
                .children(widths.iter().map(|width| bar(*width)))
        };
        v_flex()
            .flex_1()
            .w_full()
            .max_w(px(CHAT_COLUMN))
            .px_8()
            .py_4()
            .gap_4()
            .child(ask(320., 64.))
            .child(answer(&[1., 0.92, 0.8, 0.66]))
            .child(ask(256., 48.))
            .child(answer(&[1., 0.83, 0.5]))
            .into_any_element()
    }
}

/// The usage alert above the composer (`usage-alerts.tsx`).
pub fn usage_alert(p: Palette, cx: &App) -> Option<AnyElement> {
    let store = store(cx);
    let store = store.read(cx);
    let blocked = store.is_usage_blocked();
    if !blocked && !store.is_usage_low() {
        return None;
    }
    let plan = store.plan_name();
    let billing = store.features.billing;
    let can_max = blocked && store.plan.max_mode_available;
    let limited = store.plan.signup_limited && billing;
    let (tone, icon, title, text) = if can_max {
        (
            Tone::Info,
            Lucide::Zap,
            tr("Enable Max Mode to continue"),
            tr("You've reached your limit. Enable Max Mode to continue with your credits."),
        )
    } else if blocked {
        (
            Tone::Danger,
            Lucide::Ban,
            tr("Usage limit reached"),
            trf(
                "You've hit this month's usage limit on your {tier} plan.",
                &[("tier", &plan)],
            ),
        )
    } else {
        let left = store
            .plan
            .pool
            .as_ref()
            .map_or(0., |pool| pool.remaining_percent());
        (
            Tone::Warning,
            Lucide::TriangleAlert,
            tr("You are running low"),
            trf(
                "Only {percent}% of this month's usage is left on your {tier} plan.",
                &[
                    ("percent", &format!("{:.1}", left.max(0.1))),
                    ("tier", &plan),
                ],
            ),
        )
    };
    let billing_button = |id: &'static str, label: SharedString| {
        ui::button(id, Kind::Primary, Scale::Sm, None, label, cx)
            .on_click(|_, _, cx| open_web("/settings/billing", cx))
    };
    Some(
        div()
            .w_full()
            .mt_3()
            .child(ui::alert_with(
                tone,
                Some(icon),
                title,
                v_flex()
                    .gap_2()
                    .child(text)
                    .when(limited, |this| {
                        this.child(tr("Your free allowance is currently limited. Verify a payment method to lift the limit. It is not charged."))
                    })
                    .child(
                        h_flex()
                            .flex_wrap()
                            .gap_2()
                            .when(limited, |this| {
                                this.child(billing_button("verify", tr("Verify a card")))
                            })
                            .when(can_max, |this| {
                                this.child(billing_button("max-mode", tr("Enable Max Mode")))
                            })
                            .when(billing && !can_max, |this| {
                                this.child(billing_button("upgrade", tr("Upgrade plan")))
                            })
                            .child(
                                ui::button(
                                    "refresh-usage",
                                    Kind::Ghost,
                                    Scale::Sm,
                                    None,
                                    tr("Refresh usage"),
                                    cx,
                                )
                                .on_click(|_, _, cx| {
                                    crate::store::store(cx)
                                        .update(cx, |store, cx| store.reload_plan(cx));
                                }),
                            ),
                    ),
                p,
            ))
            .into_any_element(),
    )
}

impl Render for ChatView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        crate::rich::ui_block::set_can_send(!self.is_busy());
        let column = || div().w_full().max_w(px(CHAT_COLUMN)).px_4();
        let weak = cx.weak_entity();
        let list = if self.loading {
            self.render_skeleton(p)
        } else {
            MessageScroller::new(
                "conversation",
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
        v_flex()
            .size_full()
            .min_h_0()
            .items_center()
            .child(column().pt_4().child(self.render_header(p, cx)))
            .child(
                v_flex()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .items_center()
                    .child(list),
            )
            .child(
                column()
                    .flex_shrink_0()
                    .pb_4()
                    .children(usage_alert(p, cx))
                    .child(div().mt_4().child(self.composer.clone())),
            )
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Export {
    Markdown,
    Json,
    Pdf,
}

/// Compares the memories before and after an answer, to tell what was saved.
struct MemoryWatch {
    api: deni_api::ApiClient,
    before: Task<Option<Result<api::Memory, ApiError>>>,
}

impl MemoryWatch {
    async fn report(self, cx: &mut AsyncWindowContext) {
        let Some(Ok(before)) = self.before.await else {
            return;
        };
        if !before.profile.auto_memory {
            return;
        }
        let known: HashSet<String> = before.items.into_iter().map(|item| item.id).collect();
        // Memories are written after the answer ends.
        for delay in [2, 4, 6] {
            cx.background_executor()
                .timer(Duration::from_secs(delay))
                .await;
            let api = self.api.clone();
            let Ok(load) = cx.update(|_, cx| io(cx, async move { api.memory().await })) else {
                return;
            };
            let Some(Ok(memory)) = load.await else {
                return;
            };
            let saved: Vec<String> = memory
                .items
                .into_iter()
                .filter(|item| !known.contains(&item.id))
                .map(|item| item.content)
                .collect();
            if !saved.is_empty() {
                _ = cx.update(|window, cx| {
                    let notice = Notification::success(saved.join("\n"))
                        .title(tr("Saved to memory"))
                        .action(|_, _, cx| {
                            ui::button("view", Kind::Outline, Scale::Xs, None, tr("View"), cx)
                                .on_click(cx.listener(|notice, _, window, cx| {
                                    notice.dismiss(window, cx);
                                    navigate(Route::Settings(SettingsPage::Personalize), cx);
                                }))
                        })
                        .autohide(true);
                    window.push_notification(notice, cx);
                });
                return;
            }
        }
    }
}
