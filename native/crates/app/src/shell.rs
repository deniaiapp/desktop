//! The signed-in chat screen, laid out like the web app (deni-ai-new
//! `app-shell.tsx`, `app-sidebar.tsx`, `chat/home.tsx`, `chat/composer.tsx`):
//! an indigo window with a full-height sidebar and a rounded paper sheet
//! inset by 8px whose 48px header carries the window controls.
//!
//! Data: the sidebar lists `/api/client/v1/chats`; opening a chat reads
//! `/api/client/v1/chats/:id` (older pages on scroll); sending creates the
//! chat if needed, uploads attachments, and reads the `/api/chat` stream into
//! the last assistant message.

use std::path::PathBuf;
use std::rc::Rc;

use chrono::{DateTime, Datelike as _, Local};
use deni_api::ApiError;
use deni_api::parts;
use deni_api::stream::{AssistantDraft, Chunk, DraftState};
use deni_api::types::{self as api, Attachment, ChatSummary, SendMessage};
use futures::StreamExt as _;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    ActiveTheme as _, Icon, StyledExt as _, TitleBar, WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::{DialogAction, DialogClose, DialogFooter},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    menu::{ContextMenuExt as _, PopupMenuItem},
    message_scroller::{MessageScroller, MessageScrollerState},
    text::TextViewState,
    tooltip::Tooltip,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::{Palette, radius};
use crate::app::Loaded;
use crate::messages::{CHAT_COLUMN, Message, render_message};
use crate::popup;
use crate::runtime::{io, io_stream};
use crate::services::Services;

actions!(deni_ai, [NewChat, SearchChats, OpenSettings]);

/// Keyboard shortcuts of the shell (the web's Ctrl+N / Ctrl+K).
pub fn bind_keys(cx: &mut App) {
    let (new_chat, search, settings) = if cfg!(target_os = "macos") {
        ("cmd-n", "cmd-k", "cmd-,")
    } else {
        ("ctrl-n", "ctrl-k", "ctrl-,")
    };
    cx.bind_keys([
        KeyBinding::new(new_chat, NewChat, None),
        KeyBinding::new(search, SearchChats, None),
        KeyBinding::new(settings, OpenSettings, None),
    ]);
}

/// `--sidebar-width` (272px) including the container's 8px padding.
const SIDEBAR_WIDTH: f32 = 272.;
/// The sheet's inset from the window (`m-2 ml-0`).
const FRAME: f32 = 8.;
/// Home column (`max-w-[46rem]`).
const HOME_COLUMN: f32 = 736.;
const HEADER_HEIGHT: f32 = 48.;
/// `/api/upload-attachment` refuses larger files.
const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
const OLDER_PAGE: usize = 50;

pub enum ShellEvent {
    SignOut,
    SessionExpired,
    OpenSettings,
}

impl EventEmitter<ShellEvent> for Shell {}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Menu {
    Model,
    Effort,
}

#[derive(Clone)]
enum Upload {
    Uploading,
    Ready(Attachment),
    Failed(SharedString),
}

#[derive(Clone)]
struct PendingFile {
    key: u64,
    filename: SharedString,
    upload: Upload,
}

/// Sidebar sections in the web's order.
#[derive(Clone, Copy, PartialEq, Eq)]
enum ChatGroup {
    Pinned,
    Today,
    Yesterday,
    ThisWeek,
    ThisMonth,
    Older,
}

impl ChatGroup {
    const ALL: [ChatGroup; 6] = [
        Self::Pinned,
        Self::Today,
        Self::Yesterday,
        Self::ThisWeek,
        Self::ThisMonth,
        Self::Older,
    ];

    fn label(self) -> &'static str {
        match self {
            Self::Pinned => "ピン留め済み",
            Self::Today => "今日",
            Self::Yesterday => "昨日",
            Self::ThisWeek => "今週",
            Self::ThisMonth => "今月",
            Self::Older => "過去",
        }
    }

    fn of(chat: &ChatSummary, now: DateTime<Local>) -> Self {
        if chat.pinned {
            return Self::Pinned;
        }
        let Ok(updated) = DateTime::parse_from_rfc3339(&chat.updated_at) else {
            return Self::Older;
        };
        let updated = updated.with_timezone(&Local);
        match now
            .date_naive()
            .signed_duration_since(updated.date_naive())
            .num_days()
        {
            ..=0 => Self::Today,
            1 => Self::Yesterday,
            2..=6 => Self::ThisWeek,
            _ if updated.month() == now.month() && updated.year() == now.year() => Self::ThisMonth,
            _ => Self::Older,
        }
    }
}

/// Labels of the reasoning efforts (the web's `reasoningEffortLabels`).
fn effort_label(effort: &str) -> &'static str {
    match effort {
        "none" => "なし",
        "minimal" => "最小",
        "low" => "ライト",
        "medium" => "中",
        "high" => "高",
        "xhigh" => "超高",
        "max" => "最大",
        _ => "標準",
    }
}

fn author_label(author: &str) -> &str {
    match author {
        "openai" => "OpenAI",
        "anthropic" => "Anthropic",
        "google" => "Google",
        "xai" => "xAI",
        other => other,
    }
}

/// Media type from the file name: the server checks the contents anyway.
fn media_type(path: &std::path::Path) -> &'static str {
    let extension = path
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "pdf" => "application/pdf",
        "csv" => "text/csv",
        "md" | "markdown" => "text/markdown",
        "json" => "application/json",
        "html" | "htm" => "text/html",
        _ => "text/plain",
    }
}

pub struct Shell {
    services: Services,
    bootstrap: api::Bootstrap,
    models: api::ModelsResponse,
    model: String,
    effort: String,
    chats: Vec<ChatSummary>,
    chats_cursor: Option<String>,
    active_chat: Option<SharedString>,
    /// The active chat exists on the server (sending must create it otherwise).
    active_chat_saved: bool,
    messages: Vec<Message>,
    oldest_index: usize,
    has_more: bool,
    loading_chat: bool,
    loading_older: bool,
    scroller: Entity<MessageScrollerState>,
    composer: Entity<TextareaState>,
    composer_focused: bool,
    files: Vec<PendingFile>,
    next_file_key: u64,
    menu: Option<Menu>,
    sidebar_open: bool,
    announcement_open: bool,
    web_search: bool,
    focus: FocusHandle,
    stream_task: Option<Task<()>>,
    /// An answer is being written: from send until `finish`, `abort` or an
    /// error. The stream is read to its end (the chat title is ready only
    /// then), which can be later.
    generating: bool,
    load_task: Option<Task<()>>,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(
        services: Services,
        loaded: Loaded,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let composer = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 8)
                .submit_on_enter(true)
                .placeholder("何でも聞いてください...")
        });
        let scroller = cx.new(|cx| MessageScrollerState::new(0, cx));
        let mut subscriptions = vec![cx.observe(&scroller, |this, _, cx| {
            this.maybe_load_older(cx);
            cx.notify();
        })];
        subscriptions.push(
            cx.subscribe_in(&composer, window, |this, _, event, window, cx| {
                match event {
                    // Shift+Enter inserts a newline. While an IME composition is
                    // open the platform consumes Enter to commit it.
                    InputEvent::PressEnter { shift: false, .. } => this.send(window, cx),
                    InputEvent::Focus => {
                        this.composer_focused = true;
                        cx.notify();
                    }
                    InputEvent::Blur => {
                        this.composer_focused = false;
                        cx.notify();
                    }
                    _ => {}
                }
            }),
        );

        let Loaded {
            bootstrap,
            models,
            chats,
        } = loaded;
        let model = bootstrap
            .preferences
            .preferred_model
            .clone()
            .filter(|preferred| models.models.iter().any(|model| &model.id == preferred))
            .unwrap_or_else(|| models.default_model.clone());
        let web_search = bootstrap.features.web_search;
        let focus = cx.focus_handle();
        let mut shell = Self {
            services,
            bootstrap,
            models,
            model,
            effort: "high".into(),
            chats: chats.chats,
            chats_cursor: chats.next_cursor,
            active_chat: None,
            active_chat_saved: false,
            messages: Vec::new(),
            oldest_index: 0,
            has_more: false,
            loading_chat: false,
            loading_older: false,
            scroller,
            composer,
            composer_focused: false,
            files: Vec::new(),
            next_file_key: 0,
            menu: None,
            sidebar_open: true,
            announcement_open: true,
            web_search,
            focus,
            stream_task: None,
            generating: false,
            load_task: None,
            _subscriptions: subscriptions,
        };
        shell.effort = shell.supported_effort(&shell.effort.clone());
        shell
            .composer
            .update(cx, |state, cx| state.focus(window, cx));

        // Debug builds only: open the latest chat and/or send one message at
        // startup, so those paths can be exercised without clicking or typing.
        #[cfg(debug_assertions)]
        if std::env::var("DENI_AI_DEV_OPEN_LATEST").is_ok()
            && let Some(latest) = shell.chats.first().map(|chat| chat.id.clone())
        {
            shell.open_chat(latest.into(), cx);
        }
        #[cfg(debug_assertions)]
        if let Ok(text) = std::env::var("DENI_AI_DEV_AUTOSEND") {
            shell
                .composer
                .update(cx, |state, cx| state.set_value(text, window, cx));
            shell.send(window, cx);
        }
        shell
    }

    /// Debug builds only: open a panel for screenshots (`DENI_AI_DEV_SHOW`).
    #[cfg(debug_assertions)]
    pub fn dev_show(&mut self, panel: &str, window: &mut Window, cx: &mut Context<Self>) {
        match panel {
            "search" => self.search_chats(window, cx),
            "model" => self.menu = Some(Menu::Model),
            "effort" => self.menu = Some(Menu::Effort),
            _ => {}
        }
        cx.notify();
    }

    pub fn account_email(&self) -> String {
        self.bootstrap.user.email.clone()
    }

    fn current_model(&self) -> Option<&api::Model> {
        self.models
            .models
            .iter()
            .find(|model| model.id == self.model)
    }

    fn model_name(&self) -> SharedString {
        self.current_model()
            .map(|model| model.name.clone())
            .unwrap_or_else(|| self.model.clone())
            .into()
    }

    /// `effort` if the current model accepts it, else the closest one it does
    /// (high, medium, then its first), or "" when it has no effort control.
    fn supported_effort(&self, effort: &str) -> String {
        let efforts = self
            .current_model()
            .map(|model| model.efforts.clone())
            .unwrap_or_default();
        if efforts.is_empty() {
            return String::new();
        }
        for candidate in [effort, "high", "medium"] {
            if efforts.iter().any(|value| value == candidate) {
                return candidate.to_string();
            }
        }
        efforts[0].clone()
    }

    fn is_streaming(&self) -> bool {
        self.generating
    }

    fn handle_error(&mut self, error: &ApiError, cx: &mut Context<Self>) -> bool {
        if matches!(error, ApiError::Unauthorized) {
            cx.emit(ShellEvent::SessionExpired);
            return true;
        }
        false
    }

    fn notify_error(&mut self, error: &ApiError, window: &mut Window, cx: &mut Context<Self>) {
        if !self.handle_error(error, cx) {
            window.push_notification(format!("うまくいきませんでした（{error}）"), cx);
        }
    }

    // ---- Chats ----------------------------------------------------------------

    fn reload_chats(&mut self, cx: &mut Context<Self>) {
        let api = self.services.api.clone();
        let load = io(cx, async move { api.chats(None, 100).await });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = this.update(cx, |this, cx| match result {
                Some(Ok(list)) => {
                    this.chats = list.chats;
                    this.chats_cursor = list.next_cursor;
                    cx.notify();
                }
                Some(Err(error)) => {
                    this.handle_error(&error, cx);
                }
                None => {}
            });
        })
        .detach();
    }

    /// Loads the remaining pages of the chat list (for search).
    fn load_all_chats(&mut self, cx: &mut Context<Self>) {
        let Some(cursor) = self.chats_cursor.clone() else {
            return;
        };
        let api = self.services.api.clone();
        let load = io(cx, async move {
            let mut cursor = Some(cursor);
            let mut chats = Vec::new();
            while let Some(current) = cursor {
                let page = api.chats(Some(&current), 100).await?;
                chats.extend(page.chats);
                cursor = page.next_cursor;
            }
            Ok::<_, ApiError>(chats)
        });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = this.update(cx, |this, cx| {
                if let Some(Ok(more)) = result {
                    this.chats.extend(more);
                    this.chats_cursor = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn new_chat(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.stream_task = None;
        self.generating = false;
        self.load_task = None;
        self.messages.clear();
        self.active_chat = None;
        self.active_chat_saved = false;
        self.loading_chat = false;
        self.has_more = false;
        self.files.clear();
        self.scroller.update(cx, |state, cx| state.reset(0, cx));
        self.composer
            .update(cx, |state, cx| state.focus(window, cx));
        cx.notify();
    }

    fn open_chat(&mut self, id: SharedString, cx: &mut Context<Self>) {
        if self.active_chat.as_ref() == Some(&id) && !self.messages.is_empty() {
            return;
        }
        self.stream_task = None;
        self.generating = false;
        self.active_chat = Some(id.clone());
        self.active_chat_saved = true;
        self.loading_chat = true;
        self.has_more = false;
        self.messages.clear();
        self.scroller.update(cx, |state, cx| state.reset(0, cx));
        cx.notify();

        let api = self.services.api.clone();
        let chat_id = id.to_string();
        let load = io(cx, async move { api.chat(&chat_id).await });
        self.load_task = Some(cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = this.update(cx, |this, cx| {
                if this.active_chat.as_ref() != Some(&id) {
                    return;
                }
                this.loading_chat = false;
                match result {
                    Some(Ok(detail)) => {
                        if let Some(model) = detail.model.filter(|model| {
                            this.models.models.iter().any(|known| &known.id == model)
                        }) {
                            this.model = model;
                            this.effort = this.supported_effort(&this.effort.clone());
                        }
                        this.oldest_index = detail.oldest_index;
                        this.has_more = detail.has_more;
                        this.messages = detail
                            .messages
                            .iter()
                            .map(|message| Message::stored(message, cx))
                            .collect();
                        let total = this.messages.len();
                        this.scroller.update(cx, |state, cx| {
                            state.reset(total, cx);
                            state.scroll_to_end(cx);
                        });
                    }
                    Some(Err(error)) => {
                        this.handle_error(&error, cx);
                    }
                    None => {}
                }
                cx.notify();
            });
        }));
    }

    /// When the list is scrolled to its first row, fetch the page before it.
    fn maybe_load_older(&mut self, cx: &mut Context<Self>) {
        if !self.has_more || self.loading_older || self.loading_chat {
            return;
        }
        if self.scroller.read(cx).logical_scroll_top().item_ix != 0 || self.messages.is_empty() {
            return;
        }
        let Some(chat_id) = self.active_chat.clone() else {
            return;
        };
        self.loading_older = true;
        let api = self.services.api.clone();
        let before = self.oldest_index;
        let id = chat_id.to_string();
        let load = io(cx, async move {
            api.older_messages(&id, before, OLDER_PAGE).await
        });
        cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = this.update(cx, |this, cx| {
                this.loading_older = false;
                if this.active_chat.as_ref() != Some(&chat_id) {
                    return;
                }
                if let Some(Ok(window)) = result {
                    let older: Vec<Message> = window
                        .messages
                        .iter()
                        .map(|message| Message::stored(message, cx))
                        .collect();
                    let count = older.len();
                    this.oldest_index = window.oldest_index;
                    this.has_more = window.has_more && count > 0;
                    this.messages.splice(0..0, older);
                    this.scroller.update(cx, |state, cx| {
                        _ = state.prepend(count, cx);
                    });
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn set_pinned(
        &mut self,
        id: SharedString,
        pinned: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.patch_chat(id, serde_json::json!({ "pinned": pinned }), window, cx);
    }

    fn patch_chat(
        &mut self,
        id: SharedString,
        patch: serde_json::Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let api = self.services.api.clone();
        let chat_id = id.to_string();
        let update = io(cx, async move { api.update_chat(&chat_id, &patch).await });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = update.await;
            _ = cx.update_window(handle, |_, window, cx| {
                this.update(cx, |this, cx| match result {
                    Some(Ok(_)) => this.reload_chats(cx),
                    Some(Err(error)) => this.notify_error(&error, window, cx),
                    None => {}
                })
            });
        })
        .detach();
    }

    fn rename_chat(&mut self, id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let current = self
            .chats
            .iter()
            .find(|chat| chat.id == id.as_ref())
            .and_then(|chat| chat.title.clone())
            .unwrap_or_default();
        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .default_value(current)
                .placeholder("チャットの名前")
        });
        let weak = cx.entity().downgrade();
        let focus_input = input.clone();
        window.open_dialog(cx, move |dialog, window, cx| {
            if !focus_input.read(cx).focus_handle(cx).is_focused(window) {
                focus_input.update(cx, |state, cx| state.focus(window, cx));
            }
            let input = input.clone();
            let weak = weak.clone();
            let id = id.clone();
            dialog
                .title("名前を変更")
                .child(Input::new(&input))
                .footer(
                    DialogFooter::new()
                        .child(
                            DialogClose::new()
                                .child(Button::new("rename-cancel").label("キャンセル").outline()),
                        )
                        .child(
                            DialogAction::new()
                                .child(Button::new("rename-save").label("保存").primary()),
                        ),
                )
                .on_ok(move |_, window, cx| {
                    let title = input.read(cx).value().trim().to_string();
                    let id = id.clone();
                    _ = weak.update(cx, |this, cx| {
                        this.patch_chat(id, serde_json::json!({ "title": title }), window, cx)
                    });
                    true
                })
        });
    }

    fn delete_chat(&mut self, id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        let weak = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let weak = weak.clone();
            let id = id.clone();
            alert
                .title("このチャットを削除しますか？")
                .description("削除したチャットと添付ファイルは元に戻せません。")
                .show_cancel(true)
                .ok_text("削除")
                .cancel_text("キャンセル")
                .on_ok(move |_, window, cx| {
                    let id = id.clone();
                    _ = weak.update(cx, |this, cx| this.confirm_delete(id, window, cx));
                    true
                })
        });
    }

    fn confirm_delete(&mut self, id: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_chat.as_ref() == Some(&id) {
            self.new_chat(window, cx);
        }
        self.chats.retain(|chat| chat.id != id.as_ref());
        cx.notify();
        let api = self.services.api.clone();
        let chat_id = id.to_string();
        let delete = io(cx, async move { api.delete_chat(&chat_id).await });
        let handle = window.window_handle();
        cx.spawn(async move |this, cx| {
            let result = delete.await;
            _ = cx.update_window(handle, |_, window, cx| {
                this.update(cx, |this, cx| {
                    if let Some(Err(error)) = result {
                        this.notify_error(&error, window, cx);
                    }
                    this.reload_chats(cx);
                })
            });
        })
        .detach();
    }

    fn search_chats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.load_all_chats(cx);
        let input = cx.new(|cx| InputState::new(window, cx).placeholder("チャットを検索"));
        let weak = cx.entity().downgrade();
        let focus_input = input.clone();
        let subscription = cx.subscribe(&input, |_, _, event: &InputEvent, cx| {
            if matches!(event, InputEvent::Change) {
                cx.notify();
            }
        });
        self._subscriptions.push(subscription);
        window.open_dialog(cx, move |dialog, window, cx| {
            if !focus_input.read(cx).focus_handle(cx).is_focused(window) {
                focus_input.update(cx, |state, cx| state.focus(window, cx));
            }
            let query = input.read(cx).value().trim().to_lowercase();
            let p = Palette::current(cx);
            let matches: Vec<(SharedString, SharedString)> = weak
                .read_with(cx, |this, _| {
                    this.chats
                        .iter()
                        .filter_map(|chat| {
                            let title = chat.title.clone().unwrap_or_else(|| "無題".into());
                            (query.is_empty() || title.to_lowercase().contains(&query))
                                .then(|| (chat.id.clone().into(), title.into()))
                        })
                        .take(50)
                        .collect()
                })
                .unwrap_or_default();
            let empty = matches.is_empty();
            let weak = weak.clone();
            dialog
                .title("チャットを検索")
                .w(px(560.))
                .child(Input::new(&input).prefix(Icon::new(Lucide::Search).size_4()))
                .child(
                    v_flex()
                        .id("search-results")
                        .mt_2()
                        .max_h(px(360.))
                        .overflow_y_scroll()
                        .when(empty, |this| {
                            this.child(
                                div()
                                    .py_6()
                                    .text_center()
                                    .text_sm()
                                    .text_color(p.muted_foreground)
                                    .child("見つかりませんでした"),
                            )
                        })
                        .children(matches.into_iter().map(|(id, title)| {
                            let weak = weak.clone();
                            popup::item(
                                ElementId::Name(format!("found-{id}").into()),
                                title,
                                None,
                                false,
                                p,
                            )
                            .on_click(move |_, window, cx| {
                                let id = id.clone();
                                _ = weak.update(cx, |this, cx| this.open_chat(id, cx));
                                window.close_dialog(cx);
                            })
                        })),
                )
        });
    }

    // ---- Attachments ------------------------------------------------------------

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("添付".into()),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                _ = this.update(cx, |this, cx| this.add_files(paths, cx));
            }
        })
        .detach();
    }

    fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        for path in paths {
            let key = self.next_file_key;
            self.next_file_key += 1;
            let filename: SharedString = path
                .file_name()
                .map(|name| name.to_string_lossy().to_string())
                .unwrap_or_else(|| "file".into())
                .into();
            self.files.push(PendingFile {
                key,
                filename: filename.clone(),
                upload: Upload::Uploading,
            });
            let api = self.services.api.clone();
            let media_type = media_type(&path);
            let upload = io(cx, async move {
                let size = std::fs::metadata(&path).map(|meta| meta.len()).unwrap_or(0);
                if size > MAX_ATTACHMENT_BYTES {
                    return Err("10 MB を超えています".to_string());
                }
                let bytes = std::fs::read(&path).map_err(|error| error.to_string())?;
                let uploaded = api
                    .upload_attachment(&filename, media_type, bytes)
                    .await
                    .map_err(|error| match error {
                        ApiError::Server { message, .. } if !message.is_empty() => message,
                        other => other.to_string(),
                    })?;
                Ok(Attachment {
                    filename: filename.to_string(),
                    media_type: uploaded.media_type,
                    url: uploaded.url,
                })
            });
            cx.spawn(async move |this, cx| {
                let result = upload.await;
                _ = this.update(cx, |this, cx| {
                    if let Some(file) = this.files.iter_mut().find(|file| file.key == key) {
                        file.upload = match result {
                            Some(Ok(attachment)) => Upload::Ready(attachment),
                            Some(Err(message)) => Upload::Failed(message.into()),
                            None => Upload::Failed("中断されました".into()),
                        };
                    }
                    cx.notify();
                });
            })
            .detach();
        }
        cx.notify();
    }

    // ---- Sending ------------------------------------------------------------------

    fn send(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_streaming() || self.loading_chat {
            return;
        }
        if self
            .files
            .iter()
            .any(|file| matches!(file.upload, Upload::Uploading))
        {
            window.push_notification("添付ファイルのアップロードが終わるまでお待ちください。", cx);
            return;
        }
        let text = self.composer.read(cx).value().trim().to_string();
        let files: Vec<Attachment> = self
            .files
            .iter()
            .filter_map(|file| match &file.upload {
                Upload::Ready(attachment) => Some(attachment.clone()),
                _ => None,
            })
            .collect();
        if text.is_empty() && files.is_empty() {
            return;
        }
        self.composer
            .update(cx, |state, cx| state.set_value("", window, cx));
        self.files.clear();

        let chat_id: SharedString = self
            .active_chat
            .clone()
            .unwrap_or_else(|| uuid::Uuid::new_v4().to_string().into());
        let create_first = !self.active_chat_saved;
        self.active_chat = Some(chat_id.clone());
        self.active_chat_saved = true;

        let user_id = uuid::Uuid::new_v4().to_string();
        self.messages
            .push(Message::user(user_id.clone(), text.clone(), files.clone()));
        let assistant_id: SharedString = format!("pending-{user_id}").into();
        let body = cx.new(|cx| TextViewState::markdown("", cx));
        self.observe_body(assistant_id.clone(), &body, cx);
        self.messages.push(Message::pending_assistant(
            assistant_id.clone(),
            body.clone(),
        ));
        let total = self.messages.len();
        self.scroller.update(cx, |state, cx| {
            if state.item_count() + 2 == total {
                _ = state.append(2, cx);
            } else {
                state.reset(total, cx);
            }
            state.scroll_to_end(cx);
        });
        cx.notify();

        let api = self.services.api.clone();
        let request = SendMessage {
            id: chat_id.to_string(),
            messages: vec![api::ChatMessage::user(user_id, text, &files)],
            trigger: "submit-message",
            model: self.model.clone(),
            web_search: self.web_search,
            reasoning_effort: (!self.effort.is_empty()).then(|| self.effort.clone()),
        };
        let mut events = io_stream(move |tx| async move {
            if create_first && let Err(error) = api.create_chat(&request.id).await {
                let _ = tx.unbounded_send(StreamEvent::Failed(error));
                return;
            }
            match api.send_message(&request).await {
                Ok(mut stream) => {
                    while let Some(item) = stream.next().await {
                        if tx.is_closed() {
                            return;
                        }
                        let event = match item {
                            Ok(chunk) => StreamEvent::Chunk(chunk),
                            Err(error) => StreamEvent::Failed(error),
                        };
                        if tx.unbounded_send(event).is_err() {
                            return;
                        }
                    }
                    let _ = tx.unbounded_send(StreamEvent::Done);
                }
                Err(error) => {
                    let _ = tx.unbounded_send(StreamEvent::Failed(error));
                }
            }
        });

        self.generating = true;
        self.stream_task = Some(cx.spawn(async move |this, cx| {
            let mut draft = AssistantDraft::default();
            while let Some(event) = events.next().await {
                let keep_going = this
                    .update(cx, |this, cx| {
                        this.apply_stream_event(&assistant_id, &body, &mut draft, event, cx)
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
            _ = this.update(cx, |this, cx| {
                if this.generating {
                    this.finish_stream(&assistant_id, &draft, cx);
                }
                this.stream_task = None;
                // Only now: the server names the chat before closing the stream.
                this.reload_chats(cx);
            });
        }));
    }

    /// Returns whether to keep reading (until the stream ends).
    fn apply_stream_event(
        &mut self,
        message_id: &SharedString,
        body: &Entity<TextViewState>,
        draft: &mut AssistantDraft,
        event: StreamEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let chunk = match event {
            StreamEvent::Chunk(chunk) => chunk,
            StreamEvent::Done => return false,
            StreamEvent::Failed(error) => {
                if !self.handle_error(&error, cx) {
                    draft.error = Some(error_message(&error));
                    draft.state = DraftState::Failed;
                }
                return false;
            }
        };
        if !draft.apply(chunk) {
            return true;
        }
        let text = draft.text();
        let rendered = parts::render_citations(&text, &draft.sources);
        body.update(cx, |state, cx| state.set_text(&rendered, cx));
        let reasoning = draft.reasoning();
        let has_text = draft.has_text();
        if let Some(index) = self.messages.iter().position(|m| &m.id == message_id) {
            let message = &mut self.messages[index];
            message.text = text.into();
            message.reasoning = (!reasoning.is_empty()).then(|| reasoning.into());
            message.tools = Rc::new(draft.tools.clone());
            message.sources = Rc::new(draft.sources.clone());
            if has_text {
                // Collapse the chain of thought once the answer starts, like the web.
                message.thoughts_open = false;
            }
            self.scroller.update(cx, |state, cx| {
                _ = state.remeasure_items(index..index + 1, cx);
            });
        }
        if matches!(
            draft.state,
            DraftState::Finished | DraftState::Aborted | DraftState::Failed
        ) {
            self.finish_stream(message_id, draft, cx);
        }
        cx.notify();
        true
    }

    fn finish_stream(
        &mut self,
        message_id: &SharedString,
        draft: &AssistantDraft,
        cx: &mut Context<Self>,
    ) {
        if let Some(message) = self.messages.iter_mut().find(|m| &m.id == message_id) {
            message.streaming = false;
            message.thoughts_open = false;
            message.error = draft.error.clone().map(Into::into);
        }
        self.generating = false;
        if draft.state == DraftState::Finished {
            let title = self
                .active_chat
                .as_ref()
                .and_then(|id| self.chats.iter().find(|chat| chat.id == id.as_ref()))
                .and_then(|chat| chat.title.clone())
                .unwrap_or_else(|| "新しいチャット".into());
            crate::desktop::notify_reply(&title, cx);
        }
        cx.notify();
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        let Some(chat_id) = self.active_chat.clone() else {
            return;
        };
        // The server ends the stream with `abort`; the reader then finishes.
        let api = self.services.api.clone();
        io(cx, async move { api.stop(&chat_id).await }).detach();
    }

    fn observe_body(
        &mut self,
        id: SharedString,
        body: &Entity<TextViewState>,
        cx: &mut Context<Self>,
    ) {
        // Markdown parses on a background thread, so a row grows after the
        // parse lands: remeasure it whenever its state notifies.
        let subscription = cx.observe(body, move |this, _, cx| {
            if let Some(index) = this.messages.iter().position(|message| message.id == id) {
                this.scroller.update(cx, |state, cx| {
                    _ = state.remeasure_items(index..index + 1, cx);
                });
            }
        });
        self._subscriptions.push(subscription);
    }

    pub fn toggle_message(
        &mut self,
        id: &SharedString,
        cx: &mut Context<Self>,
        edit: impl FnOnce(&mut Message),
    ) {
        if let Some(index) = self.messages.iter().position(|message| &message.id == id) {
            edit(&mut self.messages[index]);
            self.scroller.update(cx, |state, cx| {
                _ = state.remeasure_items(index..index + 1, cx);
            });
            cx.notify();
        }
    }

    fn select_model(&mut self, id: String, cx: &mut Context<Self>) {
        self.menu = None;
        if self.model == id {
            cx.notify();
            return;
        }
        self.model = id.clone();
        self.effort = self.supported_effort(&self.effort.clone());
        cx.notify();
        // The account default for new chats, and this chat's model.
        let api = self.services.api.clone();
        let chat = self
            .active_chat_saved
            .then(|| self.active_chat.clone())
            .flatten();
        io(cx, async move {
            let _ = api.set_preferred_model(&id).await;
            if let Some(chat) = chat {
                let _ = api
                    .update_chat(&chat, &serde_json::json!({ "model": id }))
                    .await;
            }
        })
        .detach();
    }

    fn close_menu(&mut self, cx: &mut Context<Self>) {
        self.menu = None;
        cx.notify();
    }

    // ---- Sidebar --------------------------------------------------------------------

    fn render_sidebar(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let brand = h_flex()
            .id("brand")
            .h_8()
            .px_1p5()
            .gap_2()
            .rounded(radius::SIDEBAR_INNER)
            .window_control_area(WindowControlArea::Drag)
            .child(
                svg()
                    .path(crate::LOGO_PATH)
                    .size_6()
                    .text_color(p.sidebar_foreground),
            )
            .child(
                div()
                    .text_size(px(15.))
                    .font_semibold()
                    .text_color(p.sidebar_foreground)
                    .child("Deni AI"),
            )
            .child(
                div()
                    .px_1p5()
                    .rounded(radius::BADGE)
                    .border_1()
                    .border_color(p.sidebar_border)
                    .text_xs()
                    .line_height(px(20.))
                    .font_medium()
                    .text_color(p.island_muted_foreground)
                    .child("ベータ"),
            );

        let mode_item = |id: &'static str, icon: Lucide, label: &'static str, active: bool| {
            h_flex()
                .id(id)
                .h_8()
                .flex_1()
                .gap_1p5()
                .justify_center()
                .rounded(radius::SIDEBAR_INNER)
                .text_sm()
                .line_height(px(20.))
                .font_medium()
                .map(|this| {
                    if active {
                        this.bg(p.sidebar_primary)
                            .text_color(p.sidebar_primary_foreground)
                            .shadow(p.shadow_xs())
                    } else {
                        this.text_color(p.sidebar_foreground.opacity(0.8))
                            .hover(|style| style.bg(p.sidebar_accent))
                    }
                })
                .child(Icon::new(icon).size_4())
                .child(label)
        };
        let web = self.services.api.base().clone();
        let web_url = move |path: &str| {
            web.join(path)
                .map(|url| url.to_string())
                .unwrap_or_default()
        };
        let run_url = web_url("/run");
        let mode_switch = h_flex()
            .gap_1()
            .p_1()
            .rounded(radius::SIDEBAR_ITEM)
            .bg(p.switch_track)
            .border_1()
            .border_color(p.sidebar_border)
            .child(mode_item(
                "mode-chat",
                Lucide::MessageSquare,
                "チャット",
                true,
            ))
            .child(
                mode_item("mode-run", Lucide::Bot, "Run", false)
                    .cursor_pointer()
                    .tooltip(|window, cx| Tooltip::new("ブラウザで開く").build(window, cx))
                    .on_click(move |_, _, cx| cx.open_url(&run_url)),
            );

        let new_chat = h_flex()
            .id("new-chat")
            .h_9()
            .w_full()
            .px_3()
            .gap_2()
            .rounded(radius::BUTTON)
            .bg(p.island_primary)
            .text_color(p.island_primary_foreground)
            .text_sm()
            .line_height(px(20.))
            .font_medium()
            .cursor_pointer()
            .hover(|style| style.bg(p.island_primary.opacity(0.9)))
            .child(Icon::new(Lucide::Plus).size_4())
            .child(div().flex_1().child("新しいチャット"))
            .child(
                div()
                    .text_xs()
                    .line_height(px(16.))
                    .text_color(p.island_primary_foreground.opacity(0.7))
                    .child("Ctrl+N"),
            )
            .on_click(cx.listener(|this, _, window, cx| this.new_chat(window, cx)));

        let compare_url = web_url("/compare");
        let projects_url = web_url("/projects");
        let nav = v_flex()
            .mt_1()
            .gap_0p5()
            .child(
                sidebar_row(
                    "nav-search",
                    Some(Lucide::MessageSquare),
                    "チャット検索",
                    false,
                    p,
                )
                .child(
                    div()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(p.island_muted_foreground)
                        .child("Ctrl+K"),
                )
                .on_click(cx.listener(|this, _, window, cx| this.search_chats(window, cx))),
            )
            .child(
                sidebar_row(
                    "nav-compare",
                    Some(Lucide::GitCompareArrows),
                    "モデルを比較する",
                    false,
                    p,
                )
                .on_click(move |_, _, cx| cx.open_url(&compare_url)),
            )
            .child(
                sidebar_row(
                    "nav-projects",
                    Some(Lucide::FolderClosed),
                    "プロジェクト",
                    false,
                    p,
                )
                .on_click(move |_, _, cx| cx.open_url(&projects_url)),
            );

        let now = Local::now();
        let mut history = v_flex()
            .id("history")
            .flex_1()
            .min_h_0()
            .px_1()
            .overflow_y_scroll();
        if self.chats.is_empty() {
            history = history.child(
                div()
                    .pt_8()
                    .w_full()
                    .text_center()
                    .text_sm()
                    .line_height(px(20.))
                    .text_color(p.island_muted_foreground)
                    .child("チャットはまだありません"),
            );
        }
        let mut first = true;
        for group in ChatGroup::ALL {
            let items: Vec<&ChatSummary> = self
                .chats
                .iter()
                .filter(|chat| ChatGroup::of(chat, now) == group)
                .collect();
            if items.is_empty() {
                continue;
            }
            let mut section = v_flex().when(!first, |this| this.mt_4()).child(
                div()
                    .px_2()
                    .pt_2()
                    .pb_1()
                    .text_xs()
                    .line_height(px(16.))
                    .font_medium()
                    .text_color(p.island_muted_foreground)
                    .child(group.label()),
            );
            for chat in items {
                let id: SharedString = chat.id.clone().into();
                let title: SharedString = chat
                    .title
                    .clone()
                    .filter(|title| !title.trim().is_empty())
                    .unwrap_or_else(|| "無題".into())
                    .into();
                let pinned = chat.pinned;
                let weak = cx.entity().downgrade();
                let menu_id = id.clone();
                let open_id = id.clone();
                section = section.child(
                    sidebar_row(
                        ElementId::Name(format!("chat-{}", chat.id).into()),
                        None,
                        title,
                        self.active_chat.as_ref() == Some(&id),
                        p,
                    )
                    .when(pinned, |this| {
                        this.child(
                            Icon::new(Lucide::Pin)
                                .size_3p5()
                                .text_color(p.island_muted_foreground),
                        )
                    })
                    .on_click(
                        cx.listener(move |this, _, _, cx| this.open_chat(open_id.clone(), cx)),
                    )
                    .context_menu(move |menu, _, _| {
                        let (pin, rename, delete) = (weak.clone(), weak.clone(), weak.clone());
                        let (pin_id, rename_id, delete_id) =
                            (menu_id.clone(), menu_id.clone(), menu_id.clone());
                        menu.item(
                            PopupMenuItem::new(if pinned {
                                "ピンを外す"
                            } else {
                                "ピン留め"
                            })
                            .icon(Icon::new(Lucide::Pin))
                            .on_click(move |_, window, cx| {
                                let id = pin_id.clone();
                                _ = pin.update(cx, |this, cx| {
                                    this.set_pinned(id, !pinned, window, cx)
                                });
                            }),
                        )
                        .item(
                            PopupMenuItem::new("名前を変更")
                                .icon(Icon::new(Lucide::Pencil))
                                .on_click(move |_, window, cx| {
                                    let id = rename_id.clone();
                                    _ = rename
                                        .update(cx, |this, cx| this.rename_chat(id, window, cx));
                                }),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new("削除")
                                .icon(Icon::new(Lucide::Trash))
                                .on_click(move |_, window, cx| {
                                    let id = delete_id.clone();
                                    _ = delete
                                        .update(cx, |this, cx| this.delete_chat(id, window, cx));
                                }),
                        )
                    }),
                );
            }
            history = history.child(section);
            first = false;
        }

        let user = &self.bootstrap.user;
        let display_name: SharedString = if user.name.trim().is_empty() {
            user.email.clone().into()
        } else {
            user.name.clone().into()
        };
        let initial: SharedString = display_name
            .chars()
            .next()
            .map(|c| c.to_uppercase().to_string())
            .unwrap_or_default()
            .into();
        let footer_button = |id: &'static str, icon: Lucide, label: &'static str| {
            h_flex()
                .id(id)
                .size_8()
                .flex_shrink_0()
                .justify_center()
                .rounded(radius::BUTTON)
                .text_color(p.island_muted_foreground)
                .cursor_pointer()
                .hover(|style| style.bg(p.sidebar_accent).text_color(p.sidebar_foreground))
                .child(Icon::new(icon).size_4())
                .tooltip(move |window, cx| Tooltip::new(label).build(window, cx))
        };
        let footer = div()
            .px_1()
            .pt_2()
            .border_t_1()
            .border_color(p.sidebar_border)
            .child(
                h_flex()
                    .w_full()
                    .px_3()
                    .py_2()
                    .gap_2()
                    .child(
                        div()
                            .size_8()
                            .flex()
                            .flex_shrink_0()
                            .items_center()
                            .justify_center()
                            .rounded_full()
                            .bg(p.island_primary)
                            .text_color(p.island_primary_foreground)
                            .text_sm()
                            .line_height(px(20.))
                            .font_medium()
                            .child(initial),
                    )
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_sm()
                            .line_height(px(20.))
                            .text_color(p.sidebar_foreground)
                            .child(display_name),
                    )
                    .child(
                        footer_button("settings", Lucide::Settings, "設定 (Ctrl+,)")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ShellEvent::OpenSettings))),
                    )
                    .child(
                        footer_button("sign-out", Lucide::LogOut, "サインアウト")
                            .on_click(cx.listener(|_, _, _, cx| cx.emit(ShellEvent::SignOut))),
                    ),
            );

        v_flex()
            .w(px(SIDEBAR_WIDTH))
            .h_full()
            .flex_shrink_0()
            .p_2()
            .child(
                v_flex()
                    .size_full()
                    .px_1()
                    .pt_3()
                    .pb_2()
                    .child(
                        v_flex()
                            .px_1()
                            .pt_2()
                            .pb_2()
                            .gap_3()
                            .child(brand)
                            .child(mode_switch)
                            .child(v_flex().child(new_chat).child(nav)),
                    )
                    .child(history)
                    .child(footer),
            )
    }

    // ---- Sheet ---------------------------------------------------------------------

    fn render_header(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let announcement = self.announcement_open.then(|| {
            h_flex()
                .flex_1()
                .min_w_0()
                .gap_2()
                .text_sm()
                .line_height(px(20.))
                .child(
                    Icon::new(Lucide::CodeXml)
                        .size_4()
                        .text_color(p.muted_foreground),
                )
                .child(
                    div()
                        .truncate()
                        .text_color(p.muted_foreground)
                        .child("Flixa - 低コストで高性能なコーディングエージェント"),
                )
                .child(
                    h_flex()
                        .id("announcement-link")
                        .gap_1()
                        .flex_shrink_0()
                        .font_medium()
                        .text_color(p.primary)
                        .cursor_pointer()
                        .child("ダウンロード")
                        .child(Icon::new(Lucide::ArrowRight).size_3())
                        .on_click(|_, _, cx| cx.open_url("https://flixa.engineer")),
                )
                .child(div().flex_1())
                .child(
                    ghost_icon("announcement-close", Lucide::X, 24., 14., p).on_click(cx.listener(
                        |this, _, _, cx| {
                            this.announcement_open = false;
                            cx.notify();
                        },
                    )),
                )
        });

        // GPUI clips children to a rectangle, not to the sheet's rounded
        // corners, so the header rounds its own top corners. The window
        // controls sit 4px down and 8px in, inside the 18px curve.
        TitleBar::new()
            .h(px(HEADER_HEIGHT))
            .rounded_tl(radius::SHEET)
            .rounded_tr(radius::SHEET)
            .pt(px(4.))
            .pr(px(8.))
            .bg(p.background)
            .border_color(p.border)
            .child(
                h_flex()
                    .size_full()
                    .px_4()
                    .gap_2()
                    .child(
                        ghost_icon("toggle-sidebar", Lucide::PanelLeft, 32., 16., p)
                            .ml(px(-4.))
                            .tooltip(|window, cx| {
                                Tooltip::new("サイドバーを切り替え").build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.sidebar_open = !this.sidebar_open;
                                cx.notify();
                            })),
                    )
                    .children(announcement),
            )
    }

    fn render_home(&self, p: Palette, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let name = self.bootstrap.user.name.trim();
        let greeting: SharedString = if name.is_empty() {
            "今、何を考えていますか？".into()
        } else {
            format!("{name}さん、今、何を考えていますか？").into()
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .items_center()
            .justify_center()
            .px_6()
            .py_4()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(HOME_COLUMN))
                    .gap_8()
                    .py_6()
                    .child(
                        // 36px semibold, leading 1.1, tracking -0.035em (`chat/home.tsx`).
                        div()
                            .font_family(crate::fonts::DISPLAY)
                            .text_size(px(36.))
                            .line_height(relative(1.1))
                            .font_semibold()
                            .text_color(p.foreground)
                            .child(crate::tracked_text::TrackedText::new(
                                "greeting", greeting, -0.035,
                            )),
                    )
                    .child(self.render_composer(p, true, window, cx)),
            )
            .into_any_element()
    }

    fn render_conversation(
        &self,
        p: Palette,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let messages: Rc<Vec<Message>> = Rc::new(self.messages.clone());
        let weak = cx.entity().downgrade();
        let list = if self.loading_chat {
            v_flex()
                .flex_1()
                .items_center()
                .justify_center()
                .text_sm()
                .line_height(px(20.))
                .text_color(p.muted_foreground)
                .child("読み込んでいます…")
                .into_any_element()
        } else {
            MessageScroller::new(
                "conversation",
                self.scroller.clone(),
                move |index, _, cx| render_message(&messages[index], weak.clone(), cx),
            )
            .with_bottom_fade(p.background)
            .with_jump_button_label("最新へ")
            .flex_1()
            .into_any_element()
        };
        v_flex()
            .flex_1()
            .min_h_0()
            .when(self.loading_older, |this| {
                this.child(
                    div()
                        .w_full()
                        .py_1()
                        .text_center()
                        .text_xs()
                        .text_color(p.muted_foreground)
                        .child("以前のメッセージを読み込んでいます…"),
                )
            })
            .child(list)
            .child(
                h_flex().w_full().justify_center().child(
                    div()
                        .w_full()
                        .max_w(px(CHAT_COLUMN))
                        .px_4()
                        .pb_4()
                        .child(self.render_composer(p, false, window, cx)),
                ),
            )
            .into_any_element()
    }

    fn render_model_menu(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let mut panel = popup::panel(p, 320.)
            .max_h(px(420.))
            .overflow_y_scroll()
            .child(popup::heading("モデルを選択", p));
        let mut authors: Vec<&str> = Vec::new();
        for model in &self.models.models {
            if !authors.contains(&model.author.as_str()) {
                authors.push(&model.author);
            }
        }
        for author in authors {
            panel = panel.child(popup::heading(author_label(author).to_string(), p));
            for model in self
                .models
                .models
                .iter()
                .filter(|model| model.author == author)
            {
                let id = model.id.clone();
                let detail: Option<SharedString> = model.featured.then(|| "おすすめ".into());
                panel = panel.child(
                    popup::item(
                        ElementId::Name(format!("model-{}", model.id).into()),
                        model.name.clone(),
                        detail,
                        model.id == self.model,
                        p,
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.select_model(id.clone(), cx))),
                );
            }
        }
        panel
    }

    fn render_effort_menu(&self, p: Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let efforts = self
            .current_model()
            .map(|model| model.efforts.clone())
            .unwrap_or_default();
        popup::panel(p, 200.)
            .child(popup::heading("推論の強さ", p))
            .children(efforts.into_iter().map(|effort| {
                let selected = effort == self.effort;
                let value = effort.clone();
                popup::item(
                    ElementId::Name(format!("effort-{effort}").into()),
                    effort_label(&effort),
                    None,
                    selected,
                    p,
                )
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.effort = value.clone();
                    this.menu = None;
                    cx.notify();
                }))
            }))
    }

    fn render_composer(
        &self,
        p: Palette,
        home: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let streaming = self.is_streaming();
        let send = h_flex()
            .id("send")
            .size_8()
            .flex_shrink_0()
            .justify_center()
            .rounded(radius::BUTTON)
            .bg(p.primary)
            .text_color(p.primary_foreground)
            .cursor_pointer()
            .hover(|style| style.bg(p.primary.opacity(0.9)))
            .child(
                Icon::new(if streaming {
                    Lucide::Square
                } else {
                    Lucide::CornerDownLeft
                })
                .size_4(),
            )
            .tooltip(move |window, cx| {
                Tooltip::new(if streaming { "停止" } else { "送信" }).build(window, cx)
            })
            .on_click(cx.listener(move |this, _, window, cx| {
                if streaming {
                    this.stop(cx);
                } else {
                    this.send(window, cx);
                }
            }));

        let danger = gpui_kit::component::oklch(0.6, 0.2, 25.);
        let files_row = (!self.files.is_empty()).then(|| {
            h_flex()
                .flex_wrap()
                .gap_2()
                .px_3()
                .pt_3()
                .children(self.files.iter().map(|file| {
                    let key = file.key;
                    let (status, failed): (Option<SharedString>, bool) = match &file.upload {
                        Upload::Uploading => (Some("アップロード中…".into()), false),
                        Upload::Ready(_) => (None, false),
                        Upload::Failed(message) => (Some(message.clone()), true),
                    };
                    h_flex()
                        .id(ElementId::Name(format!("pending-file-{key}").into()))
                        .gap_2()
                        .pl_3()
                        .pr_1()
                        .py_1()
                        .rounded(radius::BUTTON)
                        .border_1()
                        .border_color(if failed { danger } else { p.border })
                        .bg(p.background)
                        .text_sm()
                        .line_height(px(20.))
                        .child(
                            Icon::new(Lucide::FileText)
                                .size_4()
                                .text_color(p.muted_foreground),
                        )
                        .child(
                            div()
                                .max_w(px(180.))
                                .truncate()
                                .child(file.filename.clone()),
                        )
                        .children(status.map(|status| {
                            div()
                                .text_xs()
                                .text_color(if failed { danger } else { p.muted_foreground })
                                .child(status)
                        }))
                        .child(
                            ghost_icon(
                                ElementId::Name(format!("remove-file-{key}").into()),
                                Lucide::X,
                                24.,
                                12.,
                                p,
                            )
                            .tooltip(|window, cx| Tooltip::new("削除").build(window, cx))
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.files.retain(|file| file.key != key);
                                    cx.notify();
                                },
                            )),
                        )
                }))
        });

        let main_row = h_flex()
            .items_center()
            .gap_1()
            .p_2()
            .child(
                ghost_icon("attach", Lucide::Plus, 32., 16., p)
                    .tooltip(|window, cx| Tooltip::new("写真やファイルを追加").build(window, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.pick_files(cx))),
            )
            .child(
                div().flex_1().min_w_0().px_1().child(
                    Textarea::new(&self.composer)
                        .appearance(false)
                        .aria_label("メッセージ"),
                ),
            )
            .child(
                ghost_icon("voice", Lucide::Mic, 32., 16., p)
                    .tooltip(|window, cx| Tooltip::new("音声入力（準備中）").build(window, cx)),
            )
            .child(send);

        let web_search = self.web_search;
        let search_available = self.bootstrap.features.web_search;
        let model_name = self.model_name();
        let effort = self.effort.clone();
        let menu = self.menu;
        let show_tools = self.composer_focused || !home || menu.is_some() || !self.files.is_empty();
        let weak = cx.entity().downgrade();
        let tools_row = show_tools.then(|| {
            let (close_model, close_effort) = (weak.clone(), weak.clone());
            h_flex()
                .flex_wrap()
                .gap_1()
                .px_3()
                .pb_3()
                .when(search_available, |this| {
                    this.child(
                        h_flex()
                            .id("search-chip")
                            .size_8()
                            .justify_center()
                            .rounded(radius::BUTTON)
                            .map(|this| {
                                if web_search {
                                    this.bg(gpui_kit::hsla(240. / 360., 0.04, 0.16, 1.))
                                        .text_color(gpui_kit::white())
                                } else {
                                    this.text_color(p.muted_foreground)
                                        .hover(|style| style.bg(p.accent))
                                }
                            })
                            .cursor_pointer()
                            .child(Icon::new(Lucide::Globe).size_3p5())
                            .tooltip(move |window, cx| {
                                Tooltip::new(if web_search {
                                    "検索（オン）"
                                } else {
                                    "検索（オフ）"
                                })
                                .build(window, cx)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.web_search = !this.web_search;
                                cx.notify();
                            })),
                    )
                })
                .child(
                    div()
                        .child(
                            h_flex()
                                .id("model-picker")
                                .h_8()
                                .px_2()
                                .gap_1p5()
                                .rounded(radius::BUTTON)
                                .when(p.is_dark(), |this| this.bg(p.input.opacity(0.3)))
                                .when(menu == Some(Menu::Model), |this| {
                                    this.bg(p.accent).text_color(p.foreground)
                                })
                                .text_sm()
                                .line_height(px(20.))
                                .font_medium()
                                .text_color(p.muted_foreground)
                                .cursor_pointer()
                                .hover(|style| style.bg(p.accent).text_color(p.foreground))
                                .child(Icon::new(Lucide::Bot).size_4())
                                .child(div().max_w(px(160.)).truncate().child(model_name))
                                .child(
                                    Icon::new(Lucide::ChevronDown)
                                        .size_3()
                                        .text_color(p.muted_foreground.opacity(0.5)),
                                )
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.menu =
                                        (this.menu != Some(Menu::Model)).then_some(Menu::Model);
                                    cx.notify();
                                })),
                        )
                        .when(menu == Some(Menu::Model), |this| {
                            this.child(popup::popup(
                                window,
                                self.render_model_menu(p, cx),
                                move |_, cx| {
                                    _ = close_model.update(cx, |this, cx| this.close_menu(cx));
                                },
                            ))
                        }),
                )
                .when(!effort.is_empty(), |this| {
                    this.child(
                        div()
                            .child(
                                h_flex()
                                    .id("effort")
                                    .h_8()
                                    .px_3()
                                    .gap_1p5()
                                    .rounded(radius::BUTTON)
                                    .when(menu == Some(Menu::Effort), |this| {
                                        this.bg(p.accent).text_color(p.foreground)
                                    })
                                    .text_sm()
                                    .line_height(px(20.))
                                    .font_medium()
                                    .text_color(p.muted_foreground)
                                    .cursor_pointer()
                                    .hover(|style| style.bg(p.accent).text_color(p.foreground))
                                    .child(Icon::new(Lucide::Brain).size_4())
                                    .child(effort_label(&effort))
                                    .child(
                                        Icon::new(Lucide::ChevronDown)
                                            .size_4()
                                            .text_color(p.muted_foreground.opacity(0.5)),
                                    )
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.menu = (this.menu != Some(Menu::Effort))
                                            .then_some(Menu::Effort);
                                        cx.notify();
                                    })),
                            )
                            .when(menu == Some(Menu::Effort), |this| {
                                this.child(popup::popup(
                                    window,
                                    self.render_effort_menu(p, cx),
                                    move |_, cx| {
                                        _ = close_effort.update(cx, |this, cx| this.close_menu(cx));
                                    },
                                ))
                            }),
                    )
                })
        });

        v_flex()
            .w_full()
            .rounded(radius::COMPOSER)
            .border_1()
            .border_color(if self.composer_focused {
                p.ring
            } else {
                p.border
            })
            .bg(p.card)
            .shadow(p.shadow_md())
            .children(files_row)
            .child(main_row)
            .children(tools_row)
    }
}

enum StreamEvent {
    Chunk(Chunk),
    Failed(ApiError),
    Done,
}

fn error_message(error: &ApiError) -> String {
    match error {
        ApiError::Server { status: 429, .. } => {
            "リクエストが多すぎます。少し待ってからお試しください。".into()
        }
        ApiError::Server { message, code, .. } if !message.is_empty() => {
            format!("{message}（{code}）")
        }
        other => other.to_string(),
    }
}

/// A 36px sidebar row: icon, label, rounded 14px; the active row gets the
/// accent fill and the amber bar on its left edge.
fn sidebar_row(
    id: impl Into<ElementId>,
    icon: Option<Lucide>,
    label: impl Into<SharedString>,
    active: bool,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .relative()
        .h_9()
        .px_3()
        .gap_2()
        .rounded(radius::SIDEBAR_ITEM)
        .text_sm()
        .line_height(px(20.))
        .text_color(p.sidebar_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.sidebar_accent))
        .when(active, |this| {
            this.bg(p.sidebar_accent)
                .font_medium()
                .text_color(p.sidebar_accent_foreground)
                .child(
                    div()
                        .absolute()
                        .left_0()
                        .top_2()
                        .bottom_2()
                        .w(px(3.))
                        .rounded_full()
                        .bg(p.sidebar_primary),
                )
        })
        .children(icon.map(|icon| Icon::new(icon).size_4()))
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
}

fn ghost_icon(
    id: impl Into<ElementId>,
    icon: Lucide,
    size: f32,
    icon_size: f32,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .size(px(size))
        .flex_shrink_0()
        .justify_center()
        .rounded(radius::BUTTON)
        .text_color(p.muted_foreground)
        .cursor_pointer()
        .hover(|style| style.bg(p.accent).text_color(p.foreground))
        .child(Icon::new(icon).size(px(icon_size)))
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let _ = cx.theme();
        let body = if self.messages.is_empty() && !self.loading_chat {
            self.render_home(p, window, cx)
        } else {
            self.render_conversation(p, window, cx)
        };
        h_flex()
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .size_full()
            .bg(p.sidebar)
            .on_action(cx.listener(|this, _: &NewChat, window, cx| this.new_chat(window, cx)))
            .on_action(
                cx.listener(|this, _: &SearchChats, window, cx| this.search_chats(window, cx)),
            )
            .on_action(cx.listener(|_, _: &OpenSettings, _, cx| cx.emit(ShellEvent::OpenSettings)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
                this.add_files(paths.paths().to_vec(), cx);
            }))
            .when(self.sidebar_open, |this| {
                this.child(self.render_sidebar(p, cx))
            })
            .child(
                // The indigo frame is padding on this wrapper (`m-2 ml-0` on the web).
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pt(px(FRAME))
                    .pr(px(FRAME))
                    .pb(px(FRAME))
                    .when(!self.sidebar_open, |this| this.pl(px(FRAME)))
                    .child(
                        v_flex()
                            .size_full()
                            .rounded(radius::SHEET)
                            .shadow(p.shadow_sm())
                            .overflow_hidden()
                            .bg(p.background)
                            .text_color(p.foreground)
                            .child(self.render_header(p, cx))
                            .child(body),
                    ),
            )
    }
}
