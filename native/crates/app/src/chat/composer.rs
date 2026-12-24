//! The composer (`chat/composer.tsx`, `chat-composer-controls.tsx`): the text
//! field with its plus menu, voice input and send button, and below them,
//! while it is in use, the model, reasoning and mode controls.

use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

use deni_api::ApiError;
use deni_api::types::{Attachment, ChatOptions};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{
    Icon,
    button::Button,
    h_flex,
    input::{Enter, IndentInline, InputEvent, MoveDown, MoveUp, Position, Textarea, TextareaState},
    speech::{SpeechEvent, SpeechState},
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chat::model_picker::{ModelPicked, ModelPicker};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::avatar;
use crate::store::{self, Route, SettingsPage, navigate, store};
use crate::ui::{self, ButtonExt as _, Kind, MenuItem, Scale, Type as _};

/// `/api/upload-attachment` refuses larger files.
const MAX_ATTACHMENT_BYTES: u64 = 10 * 1024 * 1024;
/// Height of the row that opens under the text.
const TOOLS_HEIGHT: f32 = 48.;

/// What the next message is sent with.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Selection {
    pub model: String,
    pub effort: Option<String>,
    pub web_search: bool,
    pub pro_mode: bool,
    pub fast_mode: bool,
    pub deep_research: bool,
}

impl Selection {
    pub fn options(&self) -> ChatOptions {
        ChatOptions {
            web_search: self.web_search,
            reasoning_effort: self.effort.clone(),
            pro_mode: self.pro_mode,
            fast_mode: self.fast_mode,
            deep_research: self.deep_research,
        }
    }
}

/// Which controls a composer has.
#[derive(Clone, Copy)]
pub struct Controls {
    pub attachments: bool,
    /// Web search, deep research and the Fast and Pro modes.
    pub modes: bool,
    /// The model and reasoning pickers.
    pub model: bool,
    /// The project select of the home screen.
    pub project: bool,
    /// Files go to the workspace of Run's teammates, and need a text.
    pub workspace: bool,
}

impl Controls {
    pub const CHAT: Self = Self {
        attachments: true,
        modes: true,
        model: true,
        project: false,
        workspace: false,
    };
    pub const HOME: Self = Self {
        project: true,
        ..Self::CHAT
    };
    pub const RUN: Self = Self {
        attachments: true,
        modes: false,
        model: true,
        project: false,
        workspace: true,
    };
    /// Only the text and the send button.
    pub const TEXT: Self = Self {
        attachments: false,
        modes: false,
        model: false,
        project: false,
        workspace: false,
    };

    /// One slim row (`compact`).
    fn is_compact(self) -> bool {
        !self.attachments && !self.modes && !self.model
    }
}

/// A name that `@` completes to.
#[derive(Clone, PartialEq)]
pub struct Mention {
    pub name: SharedString,
    pub icon: Option<String>,
    pub accent: String,
}

/// `@everyone`, which the server reads in any language.
const EVERYONE: &str = "everyone";

/// Something a page puts before the model picker.
type Slot = Rc<dyn Fn(&App) -> AnyElement>;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Activity {
    #[default]
    Idle,
    /// Sent; the answer has not started.
    Submitted,
    Streaming,
}

pub enum ComposerEvent {
    Submit {
        text: String,
        files: Vec<Attachment>,
    },
    Stop,
    ModelChanged(String),
    EffortChanged,
    ProjectChanged(Option<String>),
}

#[derive(Clone)]
enum Upload {
    Running,
    Ready(Attachment),
    Failed(SharedString),
}

#[derive(Clone)]
struct PendingFile {
    key: u64,
    name: SharedString,
    image: bool,
    upload: Upload,
}

pub struct Composer {
    controls: Controls,
    pub text: Entity<TextareaState>,
    pub selection: Selection,
    pub project: Option<String>,
    picker: Entity<ModelPicker>,
    files: Vec<PendingFile>,
    next_file: u64,
    activity: Activity,
    /// Why nothing can be sent now (usage limit, an open form).
    blocked: bool,
    focused: bool,
    expanded: bool,
    /// The tools row moved at least once, so it may animate.
    moved: bool,
    menu_open: bool,
    speech: Entity<SpeechState>,
    /// The text before dictation started.
    dictated_after: Option<String>,
    /// The members of a group; `@` suggests them.
    mentions: Vec<Mention>,
    mention_index: usize,
    /// Escape closed the suggestions until the text changes.
    mentions_closed: bool,
    slot: Option<Slot>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ComposerEvent> for Composer {}

impl Composer {
    pub fn new(
        controls: Controls,
        placeholder: impl Into<SharedString>,
        selection: Selection,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let placeholder = placeholder.into();
        let text = cx.new(|cx| {
            TextareaState::new(window, cx)
                .auto_grow(1, 9)
                .submit_on_enter(true)
                .placeholder(placeholder)
        });
        let picker = cx.new(|cx| ModelPicker::new(selection.model.clone(), window, cx));
        let speech = cx.new(SpeechState::new);
        let subscriptions = vec![
            cx.subscribe_in(&text, window, |this, _, event, window, cx| match event {
                // Shift+Enter inserts a newline. While an IME composition is
                // open the platform consumes Enter to commit it.
                InputEvent::PressEnter { shift: false, .. } => this.submit(window, cx),
                InputEvent::Focus => {
                    this.focused = true;
                    this.expand(true, cx);
                }
                InputEvent::Blur => {
                    this.focused = false;
                    cx.notify();
                }
                InputEvent::Change => {
                    this.mention_index = 0;
                    this.mentions_closed = false;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&picker, |this, _, ModelPicked(model), cx| {
                this.change_model(model, cx);
                cx.emit(ComposerEvent::ModelChanged(model.clone()));
            }),
            cx.observe(&picker, |_, _, cx| cx.notify()),
            cx.subscribe_in(&speech, window, Self::on_speech),
            cx.observe(&speech, |_, _, cx| cx.notify()),
            cx.observe(&store(cx), |_, _, cx| cx.notify()),
        ];
        let mut composer = Self {
            controls,
            text,
            selection,
            project: None,
            picker,
            files: Vec::new(),
            next_file: 0,
            activity: Activity::Idle,
            blocked: false,
            focused: false,
            expanded: false,
            moved: false,
            menu_open: false,
            speech,
            dictated_after: None,
            mentions: Vec::new(),
            mention_index: 0,
            mentions_closed: false,
            slot: None,
            _subscriptions: subscriptions,
        };
        composer.settle_modes(cx);
        composer
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.text.update(cx, |text, cx| text.focus(window, cx));
    }

    #[cfg(debug_assertions)]
    pub fn open_models(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.expand(true, cx);
        self.picker
            .update(cx, |picker, cx| picker.set_open(true, window, cx));
    }

    pub fn value(&self, cx: &App) -> String {
        self.text.read(cx).value().to_string()
    }

    pub fn set_value(&self, value: &str, window: &mut Window, cx: &mut Context<Self>) {
        let value = value.to_string();
        self.text
            .update(cx, |text, cx| text.set_value(value, window, cx));
    }

    pub fn clear(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.set_value("", window, cx);
        self.files.clear();
        self.expand(false, cx);
        cx.notify();
    }

    pub fn set_placeholder(
        &self,
        placeholder: impl Into<SharedString>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let placeholder = if self.is_read_only(cx) {
            crate::run::read_only_text()
        } else {
            placeholder.into()
        };
        self.text
            .update(cx, |text, cx| text.set_placeholder(placeholder, window, cx));
    }

    pub fn set_activity(&mut self, activity: Activity, blocked: bool, cx: &mut Context<Self>) {
        if self.activity != activity || self.blocked != blocked {
            self.activity = activity;
            self.blocked = blocked;
            cx.notify();
        }
    }

    pub fn set_mentions(&mut self, mentions: Vec<Mention>, cx: &mut Context<Self>) {
        if self.mentions != mentions {
            self.mentions = mentions;
            cx.notify();
        }
    }

    pub fn set_slot(&mut self, slot: impl Fn(&App) -> AnyElement + 'static) {
        self.slot = Some(Rc::new(slot));
    }

    /// A menu of the slot opened or closed: the controls stay while it is open.
    pub fn set_menu_open(&mut self, open: bool) {
        self.menu_open = open;
    }

    /// Shows `model` as picked, without telling anyone.
    pub fn set_model(&mut self, model: &str, cx: &mut Context<Self>) {
        self.picker
            .update(cx, |picker, cx| picker.select(model, cx));
        self.change_model(model, cx);
    }

    pub fn set_effort(&mut self, effort: &str, cx: &mut Context<Self>) {
        self.selection.effort = Some(effort.to_string());
        self.settle_modes(cx);
        cx.notify();
    }

    fn change_model(&mut self, model: &str, cx: &mut Context<Self>) {
        self.selection.model = model.to_string();
        self.settle_modes(cx);
        cx.notify();
    }

    /// Drops what the picked model does not offer.
    fn settle_modes(&mut self, cx: &App) {
        let store = store(cx);
        let store = store.read(cx);
        let model = store.model(&self.selection.model);
        self.selection.effort = store::supported_effort(model, self.selection.effort.as_deref());
        self.selection.pro_mode &= model.is_some_and(|model| model.supports_pro_mode);
        self.selection.fast_mode &= model.is_some_and(|model| model.supports_fast_mode);
        if !store.features.web_search {
            self.selection.web_search = false;
            self.selection.deep_research = false;
        }
    }

    pub fn set_web_search(&mut self, on: bool, cx: &mut Context<Self>) {
        self.selection.web_search = on;
        self.selection.deep_research &= on;
        cx.notify();
    }

    fn set_deep_research(&mut self, on: bool, cx: &mut Context<Self>) {
        self.selection.deep_research = on;
        self.selection.web_search |= on;
        cx.notify();
    }

    fn expand(&mut self, expanded: bool, cx: &mut Context<Self>) {
        let has_tools = self.controls.model || self.controls.modes;
        if has_tools && self.expanded != expanded {
            self.expanded = expanded;
            self.moved = true;
            cx.notify();
        }
    }

    /// While Run is read-only, nothing new can be sent to teammates.
    fn is_read_only(&self, cx: &App) -> bool {
        self.controls.workspace && crate::run::read_only(cx)
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.blocked || self.is_read_only(cx) || self.activity != Activity::Idle {
            return;
        }
        if self
            .files
            .iter()
            .any(|file| matches!(file.upload, Upload::Running))
        {
            ui::info(
                tr("Wait for your attachments to finish uploading, then send again."),
                window,
                cx,
            );
            return;
        }
        let text = self.value(cx).trim().to_string();
        let files: Vec<Attachment> = self
            .files
            .iter()
            .filter_map(|file| match &file.upload {
                Upload::Ready(attachment) => Some(attachment.clone()),
                _ => None,
            })
            .collect();
        if text.is_empty() && (files.is_empty() || self.controls.workspace) {
            return;
        }
        self.speech.update(cx, |speech, cx| speech.cancel(cx));
        self.clear(window, cx);
        cx.emit(ComposerEvent::Submit { text, files });
    }

    // ---- Mentions -------------------------------------------------------------------

    /// Where the `@` being typed starts, and the names it can become.
    fn suggestions(&self, cx: &App) -> Option<(usize, Vec<Mention>)> {
        if self.mentions.is_empty() || self.mentions_closed || !self.focused {
            return None;
        }
        let text = self.text.read(cx);
        let value = text.value();
        let before = value.get(..text.cursor())?;
        let (start, typed) = mention_query(before)?;
        let typed = typed.to_lowercase();
        let everyone = Mention {
            name: EVERYONE.into(),
            icon: None,
            accent: String::new(),
        };
        let names: Vec<Mention> = std::iter::once(everyone)
            .chain(self.mentions.iter().cloned())
            .filter(|mention| mention.name.to_lowercase().starts_with(&typed))
            .collect();
        (!names.is_empty()).then_some((start, names))
    }

    fn mention(&mut self, name: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some((start, _)) = self.suggestions(cx) else {
            return;
        };
        let (value, cursor) = {
            let text = self.text.read(cx);
            (text.value().to_string(), text.cursor())
        };
        let before = format!("{}@{name} ", &value[..start]);
        let value = format!("{before}{}", &value[cursor..]);
        let line = before.matches('\n').count() as u32;
        let column = before
            .rsplit('\n')
            .next()
            .map_or(0, |line| line.encode_utf16().count()) as u32;
        self.text.update(cx, |text, cx| {
            text.set_value(value, window, cx);
            text.set_cursor_position(Position::new(line, column), window, cx);
        });
        self.mentions_closed = true;
        cx.notify();
    }

    fn move_mention(&mut self, by: isize, cx: &mut Context<Self>) {
        if let Some((_, names)) = self.suggestions(cx) {
            let count = names.len() as isize;
            self.mention_index = (self.mention_index as isize + by).rem_euclid(count) as usize;
            cx.stop_propagation();
            cx.notify();
        }
    }

    fn accept_mention(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, names)) = self.suggestions(cx) {
            let name = names[self.mention_index.min(names.len() - 1)].name.clone();
            self.mention(&name, window, cx);
            cx.stop_propagation();
        }
    }

    fn render_mentions(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let (_, names) = self.suggestions(cx)?;
        let picked = self.mention_index.min(names.len() - 1);
        Some(
            ui::panel("mentions", p)
                .role(Role::ListBox)
                .aria_label(tr("Mention a teammate"))
                .absolute()
                .bottom_full()
                .left_0()
                .mb_1()
                .w(px(288.))
                .max_h(px(256.))
                .overflow_y_scroll()
                .p_1p5()
                .children(names.into_iter().enumerate().map(|(index, mention)| {
                    let everyone = index == 0 && mention.name == EVERYONE;
                    let name = mention.name.clone();
                    h_flex()
                        .id(("mention", index))
                        .role(Role::ListBoxOption)
                        .aria_label(name.clone())
                        .aria_selected(index == picked)
                        .w_full()
                        .gap_2()
                        .p_2()
                        .rounded(p.r_lg())
                        .text_14()
                        .map(|this| {
                            if index == picked {
                                this.bg(p.accent)
                            } else {
                                this.hover(|style| style.bg(p.accent.opacity(0.6)))
                            }
                        })
                        .child(if everyone {
                            h_flex()
                                .size_6()
                                .justify_center()
                                .rounded_full()
                                .bg(p.muted)
                                .child(Icon::new(Lucide::Users).size_3p5())
                        } else {
                            avatar::avatar(
                                &mention.name,
                                mention.icon.as_deref(),
                                Some(&mention.accent),
                                avatar::Size::Small,
                                p,
                            )
                        })
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .child(format!("@{}", mention.name)),
                        )
                        .when(everyone, |this| {
                            this.child(
                                div()
                                    .text_12()
                                    .text_color(p.muted_foreground)
                                    .child(tr("All teammates")),
                            )
                        })
                        // The text keeps the focus.
                        .on_mouse_down(MouseButton::Left, |_, window, _| window.prevent_default())
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.mention(&name, window, cx)),
                        )
                }))
                .into_any_element(),
        )
    }

    // ---- Voice ----------------------------------------------------------------------

    fn on_speech(
        &mut self,
        _: &Entity<SpeechState>,
        event: &SpeechEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SpeechEvent::Started => self.dictated_after = Some(self.value(cx)),
            SpeechEvent::Partial(text) | SpeechEvent::Final(text) => {
                let before = self.dictated_after.clone().unwrap_or_default();
                let before = before.trim();
                let value = if before.is_empty() || text.trim().is_empty() {
                    format!("{before}{}", text.trim())
                } else {
                    format!("{before} {}", text.trim())
                };
                self.set_value(&value, window, cx);
            }
            SpeechEvent::Error(_) => {
                self.dictated_after = None;
                ui::error(
                    tr(
                        "Voice input stopped. Check that the microphone and speech recognition are allowed in the system settings.",
                    ),
                    window,
                    cx,
                );
            }
            _ => self.dictated_after = None,
        }
        cx.notify();
    }

    // ---- Attachments ----------------------------------------------------------------

    fn pick_files(&mut self, cx: &mut Context<Self>) {
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(tr("Add photos or files")),
        });
        cx.spawn(async move |this, cx| {
            if let Ok(Ok(Some(paths))) = paths.await {
                _ = this.update(cx, |this, cx| this.add_files(paths, cx));
            }
        })
        .detach();
    }

    pub fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        if !self.controls.attachments {
            return;
        }
        for path in paths {
            if path.is_dir() {
                continue;
            }
            let name = path
                .file_name()
                .map_or_else(|| "file".into(), |name| name.to_string_lossy().to_string());
            let media_type = media_type(&path);
            self.upload(name, media_type.into(), cx, move || {
                let size = std::fs::metadata(&path).map_or(0, |meta| meta.len());
                if size > MAX_ATTACHMENT_BYTES {
                    return Err(tr("That file is too large to attach."));
                }
                std::fs::read(&path).map_err(|_| tr("Attachment upload failed."))
            });
        }
    }

    /// An image pasted from the clipboard.
    fn add_image(&mut self, image: &Image, cx: &mut Context<Self>) {
        let (extension, media_type) = match image.format() {
            ImageFormat::Jpeg => ("jpg", "image/jpeg"),
            ImageFormat::Webp => ("webp", "image/webp"),
            ImageFormat::Gif => ("gif", "image/gif"),
            _ => ("png", "image/png"),
        };
        let bytes = image.bytes().to_vec();
        self.upload(
            format!("image.{extension}"),
            media_type.into(),
            cx,
            move || {
                if bytes.len() as u64 > MAX_ATTACHMENT_BYTES {
                    return Err(tr("That file is too large to attach."));
                }
                Ok(bytes)
            },
        );
    }

    fn upload(
        &mut self,
        name: String,
        media_type: String,
        cx: &mut Context<Self>,
        read: impl FnOnce() -> Result<Vec<u8>, SharedString> + Send + 'static,
    ) {
        let key = self.next_file;
        self.next_file += 1;
        self.files.push(PendingFile {
            key,
            name: name.clone().into(),
            image: media_type.starts_with("image/"),
            upload: Upload::Running,
        });
        self.expand(true, cx);
        let api = store::api(cx);
        let workspace = self.controls.workspace;
        let upload = crate::runtime::io(cx, async move {
            let bytes = read()?;
            let size = bytes.len() as u64;
            if workspace {
                let saved = api
                    .run_upload(&name, &media_type, bytes)
                    .await
                    .map_err(|error| crate::run::error_text(&error))?
                    .attachment;
                return Ok(Attachment {
                    filename: saved.name,
                    media_type: saved.media_type,
                    url: saved.path,
                    size: saved.size,
                });
            }
            let uploaded = api
                .upload_attachment(&name, &media_type, bytes)
                .await
                .map_err(|error: ApiError| crate::errors::message(&error))?;
            Ok::<_, SharedString>(Attachment {
                filename: name,
                media_type: uploaded.media_type,
                url: uploaded.url,
                size,
            })
        });
        cx.spawn(async move |this, cx| {
            let result = upload.await;
            _ = this.update(cx, |this, cx| {
                if let Some(file) = this.files.iter_mut().find(|file| file.key == key) {
                    file.upload = match result {
                        Some(Ok(attachment)) => Upload::Ready(attachment),
                        Some(Err(message)) => Upload::Failed(message),
                        None => Upload::Failed(tr("Attachment upload failed.")),
                    };
                }
                cx.notify();
            });
        })
        .detach();
        cx.notify();
    }

    fn paste(&mut self, item: &ClipboardItem, cx: &mut Context<Self>) -> bool {
        if !self.controls.attachments {
            return false;
        }
        let mut taken = false;
        // Copied text can come with a picture of itself: text wins.
        let has_text = item.text().is_some_and(|text| !text.is_empty());
        for entry in item.entries() {
            match entry {
                ClipboardEntry::ExternalPaths(paths) => {
                    self.add_files(paths.paths().to_vec(), cx);
                    taken = true;
                }
                ClipboardEntry::Image(image) if !has_text => {
                    self.add_image(image, cx);
                    taken = true;
                }
                _ => {}
            }
        }
        taken
    }

    // ---- Rendering ---------------------------------------------------------------------

    fn render_files(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        if self.files.is_empty() {
            return None;
        }
        Some(
            h_flex()
                .flex_wrap()
                .gap_2()
                .px_3()
                .pt_3()
                .children(self.files.iter().map(|file| {
                    let key = file.key;
                    let failed = match &file.upload {
                        Upload::Failed(message) => Some(message.clone()),
                        _ => None,
                    };
                    h_flex()
                        .id(("file", key))
                        .h_8()
                        .gap_1p5()
                        .px_1p5()
                        .rounded(p.r_md())
                        .border_1()
                        .border_color(if failed.is_some() {
                            p.destructive.opacity(0.5)
                        } else {
                            p.border
                        })
                        .text_14()
                        .medium()
                        .child(
                            h_flex()
                                .size_5()
                                .justify_center()
                                .rounded(px(4.))
                                .bg(p.background)
                                .child(
                                    Icon::new(if file.image {
                                        Lucide::Image
                                    } else {
                                        Lucide::Paperclip
                                    })
                                    .size_3()
                                    .text_color(p.muted_foreground),
                                ),
                        )
                        .child(div().max_w(px(200.)).truncate().child(file.name.clone()))
                        .when(matches!(file.upload, Upload::Running), |this| {
                            this.child(ui::spinner(12.))
                        })
                        .when_some(failed, |this, message| {
                            this.tooltip(ui::tooltip(message)).child(
                                Icon::new(Lucide::TriangleAlert)
                                    .size_3()
                                    .text_color(p.destructive),
                            )
                        })
                        .child(
                            h_flex()
                                .id(("file-remove", key))
                                .role(Role::Button)
                                .aria_label(tr("Remove"))
                                .size_5()
                                .justify_center()
                                .rounded(px(4.))
                                .hover(|style| style.bg(p.accent))
                                .child(Icon::new(Lucide::X).size_2p5())
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.files.retain(|file| file.key != key);
                                    cx.notify();
                                })),
                        )
                }))
                .into_any_element(),
        )
    }

    fn render_menu(&self, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let opened = weak.clone();
        let controls = self.controls;
        let trigger = ui::icon_button("add", Kind::Ghost, Scale::Sm, Lucide::Plus, tr("Add"), cx)
            .text_color(Palette::current(cx).muted_foreground);
        ui::menu(
            "add-menu",
            Anchor::BottomLeft,
            224.,
            trigger,
            move |menu, _, cx| {
                let Some(this) = weak.upgrade() else {
                    return menu;
                };
                let this = this.read(cx);
                let selection = this.selection.clone();
                let store = store(cx);
                let store = store.read(cx);
                let model = store.model(&selection.model);
                let search = controls.modes && store.features.web_search;
                let fast = controls.modes && model.is_some_and(|model| model.supports_fast_mode);
                let pro = controls.modes && model.is_some_and(|model| model.supports_pro_mode);
                let toggle =
                    |label: &str,
                     icon: Lucide,
                     on: bool,
                     set: fn(&mut Composer, bool, &mut Context<Composer>)| {
                        let weak = weak.clone();
                        MenuItem::new(ui::id("mode", label), tr(label))
                            .icon(icon)
                            .checked(on)
                            .keep_open()
                            .on_click(move |_, cx| {
                                _ = weak.update(cx, |this, cx| set(this, !on, cx));
                            })
                    };
                use crate::i18n::msg;
                menu.when(controls.attachments, |menu| {
                    let weak = weak.clone();
                    menu.item(
                        MenuItem::new("add-files", tr("Add photos or files"))
                            .icon(Lucide::Image)
                            .on_click(move |_, cx| {
                                _ = weak.update(cx, |this, cx| this.pick_files(cx));
                            }),
                    )
                })
                .when(search || fast || pro, |menu| menu.separator())
                .when(search, |menu| {
                    menu.item(toggle(
                        msg("Search"),
                        Lucide::Globe,
                        selection.web_search,
                        Composer::set_web_search,
                    ))
                    .item(toggle(
                        msg("Deep Research"),
                        Lucide::Sparkle,
                        selection.deep_research,
                        Composer::set_deep_research,
                    ))
                })
                .when(fast, |menu| {
                    menu.item(toggle(
                        msg("Fast"),
                        Lucide::Zap,
                        selection.fast_mode,
                        |this, on, cx| {
                            this.selection.fast_mode = on;
                            cx.notify();
                        },
                    ))
                })
                .when(pro, |menu| {
                    menu.item(toggle(
                        msg("Pro"),
                        Lucide::Lightbulb,
                        selection.pro_mode,
                        |this, on, cx| {
                            this.selection.pro_mode = on;
                            cx.notify();
                        },
                    ))
                })
            },
        )
        .on_open_change(move |open, _, cx| {
            _ = opened.update(cx, |this, cx| {
                this.menu_open = *open;
                if *open {
                    this.expand(true, cx);
                }
                cx.notify();
            });
        })
        .into_any_element()
    }

    fn render_voice(&self, p: Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let speech = self.speech.read(cx);
        if self.controls.is_compact() || !speech.is_available(cx) {
            return None;
        }
        let active = speech.status().is_active();
        Some(
            ui::icon_button(
                "voice",
                if active {
                    Kind::Destructive
                } else {
                    Kind::Ghost
                },
                Scale::Sm,
                if active { Lucide::Square } else { Lucide::Mic },
                tr("Voice input"),
                cx,
            )
            .when(!active, |this| this.text_color(p.muted_foreground))
            .on_click(cx.listener(|this, _, _, cx| {
                this.speech.update(cx, |speech, cx| speech.toggle(cx));
            }))
            .into_any_element(),
        )
    }

    fn render_send(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let uploading = self
            .files
            .iter()
            .any(|file| matches!(file.upload, Upload::Running));
        let generating = self.activity != Activity::Idle;
        // Teammates need words; files alone say nothing about the task.
        let silent = (self.controls.workspace || self.controls.is_compact())
            && self.text.read(cx).value().trim().is_empty();
        let disabled =
            !generating && (self.blocked || self.is_read_only(cx) || uploading || silent);
        let label = if generating {
            tr("Stop")
        } else if uploading {
            tr("Uploading")
        } else {
            tr("Submit")
        };
        let icon = if uploading || self.activity == Activity::Submitted {
            ui::spinner(16.).into_any_element()
        } else if generating {
            Icon::new(Lucide::Square).size_4().into_any_element()
        } else {
            Icon::new(Lucide::CornerDownLeft)
                .size_4()
                .into_any_element()
        };
        Button::new("send")
            .fill(p.primary, p.primary_foreground, p.primary.opacity(0.88), cx)
            .rounded(p.r_button())
            .size(px(30.))
            .m(px(1.))
            .px_0()
            .flex_shrink_0()
            .accessibility_label(label)
            .child(icon)
            .when(disabled, |this| this.off(true))
            .on_click(cx.listener(|this, _, window, cx| {
                if this.activity == Activity::Idle {
                    this.submit(window, cx);
                } else {
                    cx.emit(ComposerEvent::Stop);
                }
            }))
            .into_any_element()
    }

    /// A mode that is on: its icon on a dark button, an X under the pointer.
    fn chip(
        &self,
        id: &'static str,
        icon: Lucide,
        label: SharedString,
        p: Palette,
        cx: &mut Context<Self>,
        off: fn(&mut Self, bool, &mut Context<Self>),
    ) -> AnyElement {
        let (fill, hover) = if p.is_dark() {
            (
                component::oklch(0.37, 0.013, 285.805),
                component::oklch(0.442, 0.017, 285.786),
            )
        } else {
            (
                component::oklch(0.274, 0.006, 286.033),
                component::oklch(0.37, 0.013, 285.805),
            )
        };
        let group = SharedString::from(id);
        h_flex()
            .id(id)
            .group(group.clone())
            .role(Role::Button)
            .aria_label(trf("Remove {label}", &[("label", &label)]))
            .tab_stop(true)
            .relative()
            .size_8()
            .flex_shrink_0()
            .justify_center()
            .rounded(p.r_button())
            .bg(fill)
            .text_color(gpui_kit::white())
            .hover(|style| style.bg(hover))
            .child(
                div()
                    .group_hover(group.clone(), |style| style.opacity(0.))
                    .child(Icon::new(icon).size_3p5()),
            )
            .child(
                h_flex()
                    .absolute()
                    .inset_0()
                    .justify_center()
                    .opacity(0.)
                    .group_hover(group, |style| style.opacity(1.))
                    .child(Icon::new(Lucide::X).size_3p5()),
            )
            .on_click(cx.listener(move |this, _, _, cx| off(this, false, cx)))
            .into_any_element()
    }

    fn mode_toggle(
        &self,
        id: &'static str,
        icon: Lucide,
        hint: SharedString,
        active: Option<(Hsla, Hsla)>,
        cx: &mut Context<Self>,
        toggle: fn(&mut Self),
    ) -> AnyElement {
        let p = Palette::current(cx);
        ui::icon_button(id, Kind::Ghost, Scale::Sm, icon, hint, cx)
            .map(|this| match active {
                Some((fill, text)) => this.bg(fill).text_color(text),
                None => this.text_color(p.muted_foreground),
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                toggle(this);
                cx.notify();
            }))
            .into_any_element()
    }

    fn render_tools(&self, p: Palette, cx: &mut Context<Self>) -> Div {
        let model = {
            let store = store(cx);
            let store = store.read(cx);
            store.model(&self.selection.model).cloned()
        };
        let modes = self.controls.modes;
        let supports_fast = modes && model.as_ref().is_some_and(|model| model.supports_fast_mode);
        let supports_pro = modes && model.as_ref().is_some_and(|model| model.supports_pro_mode);
        let selection = &self.selection;
        let mut row = h_flex().h(px(TOOLS_HEIGHT)).px_3().pb_1().gap_1();
        if let Some(slot) = &self.slot {
            row = row.child(slot(cx));
        }
        if modes && selection.web_search {
            row = row.child(self.chip(
                "search-chip",
                Lucide::Globe,
                tr("Search"),
                p,
                cx,
                Self::set_web_search,
            ));
        }
        if modes && selection.deep_research {
            row = row.child(self.chip(
                "research-chip",
                Lucide::Sparkle,
                tr("Deep Research"),
                p,
                cx,
                Self::set_deep_research,
            ));
        }
        if self.controls.model {
            row = row.child(self.picker.clone());
            if let Some(model) = &model
                && !model.efforts.is_empty()
            {
                row = row.child(self.render_effort(&model.efforts, p, cx));
            }
        }
        if supports_fast {
            let sky = if p.is_dark() {
                component::oklch(0.746, 0.16, 232.661)
            } else {
                component::oklch(0.5, 0.134, 242.749)
            };
            row = row.child(self.mode_toggle(
                "fast",
                Lucide::Zap,
                trf(
                    "Fast mode uses priority processing for lower latency ({multiplier}× usage)",
                    &[("multiplier", "2")],
                ),
                selection
                    .fast_mode
                    .then(|| (component::oklch(0.685, 0.169, 237.323).opacity(0.15), sky)),
                cx,
                |this| this.selection.fast_mode = !this.selection.fast_mode,
            ));
        }
        if supports_pro {
            row = row.child(self.mode_toggle(
                "pro",
                Lucide::Lightbulb,
                trf(
                    "Pro mode uses deeper multi-pass reasoning ({multiplier}× usage)",
                    &[("multiplier", "3")],
                ),
                selection.pro_mode.then(|| {
                    (
                        component::oklch(0.769, 0.188, 70.08).opacity(0.15),
                        p.amber(),
                    )
                }),
                cx,
                |this| this.selection.pro_mode = !this.selection.pro_mode,
            ));
        }
        row
    }

    fn render_effort(&self, efforts: &[String], p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let current = self.selection.effort.clone().unwrap_or_default();
        let trigger = ghost_trigger("effort", p, cx)
            .accessibility_label(effort_label(&current))
            .child(
                h_flex()
                    .gap_1p5()
                    .text_14()
                    .medium()
                    .child(Icon::new(Lucide::Brain).size_4())
                    .child(effort_label(&current))
                    .child(Icon::new(Lucide::ChevronDown).size_4().opacity(0.5)),
            );
        let (weak, opened) = (cx.weak_entity(), cx.weak_entity());
        let efforts = efforts.to_vec();
        ui::menu(
            "effort-menu",
            Anchor::BottomLeft,
            144.,
            trigger,
            move |menu, _, _| {
                efforts.iter().fold(menu, |menu, effort| {
                    let (weak, value) = (weak.clone(), effort.clone());
                    menu.item(
                        MenuItem::new(ui::id("effort", effort), effort_label(effort))
                            .checked(effort == &current)
                            .on_click(move |_, cx| {
                                let value = value.clone();
                                _ = weak.update(cx, |this, cx| {
                                    this.selection.effort = Some(value.clone());
                                    cx.emit(ComposerEvent::EffortChanged);
                                    cx.notify();
                                });
                            }),
                    )
                })
            },
        )
        .on_open_change(move |open, _, cx| {
            _ = opened.update(cx, |this, _| this.menu_open = *open);
        })
        .into_any_element()
    }

    fn render_project(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let weak = cx.weak_entity();
        let opened = weak.clone();
        let store = store(cx);
        let name = self
            .project
            .as_deref()
            .and_then(|id| store.read(cx).project(id))
            .map(|project| SharedString::from(project.name.clone()))
            .unwrap_or_else(|| tr("No project"));
        let trigger = Button::new("project")
            .fill(
                p.field(),
                if self.project.is_some() {
                    p.foreground
                } else {
                    p.muted_foreground
                },
                p.field(),
                cx,
            )
            .accessibility_label(name.clone())
            .rounded(p.r_field())
            .h_8()
            .min_w(px(176.))
            .px_3()
            .child(
                h_flex()
                    .w_full()
                    .gap_2()
                    .text_14()
                    .child(Icon::new(Lucide::FolderKanban).size_4())
                    .child(
                        div()
                            .flex_1()
                            .max_w(px(240.))
                            .truncate()
                            .text_left()
                            .child(name),
                    )
                    .child(
                        Icon::new(Lucide::ChevronDown)
                            .size_4()
                            .text_color(p.muted_foreground),
                    ),
            );
        let select = ui::menu(
            "project-menu",
            Anchor::TopLeft,
            220.,
            trigger,
            move |menu, _, cx| {
                let current = weak
                    .read_with(cx, |this, _| this.project.clone())
                    .unwrap_or_default();
                let choose = |id: Option<String>| {
                    let weak = weak.clone();
                    move |_: &mut Window, cx: &mut App| {
                        let id = id.clone();
                        _ = weak.update(cx, |this, cx| {
                            this.project = id.clone();
                            cx.emit(ComposerEvent::ProjectChanged(id));
                            cx.notify();
                        });
                    }
                };
                let store = store.read(cx);
                store.active_projects().fold(
                    menu.item(
                        MenuItem::new("no-project", tr("No project"))
                            .checked(current.is_none())
                            .on_click(choose(None)),
                    ),
                    |menu, project| {
                        menu.item(
                            MenuItem::new(ui::id("project", &project.id), project.name.clone())
                                .dot(project_color(&project.color))
                                .checked(current.as_deref() == Some(&project.id))
                                .when_some(project.organization_name.clone(), |item, name| {
                                    item.detail(
                                        div().text_12().text_color(p.muted_foreground).child(name),
                                    )
                                })
                                .on_click(choose(Some(project.id.clone()))),
                        )
                    },
                )
            },
        )
        .on_open_change(move |open, _, cx| {
            _ = opened.update(cx, |this, _| this.menu_open = *open);
        });
        h_flex()
            .w_full()
            .gap_2()
            .px_3()
            .pt(px(13.))
            .pb_3()
            .border_t_1()
            .border_color(p.border)
            .child(select)
            .child(
                ui::button(
                    "project-new",
                    Kind::Outline,
                    Scale::Sm,
                    Some(Lucide::Plus),
                    tr("New"),
                    cx,
                )
                .on_click(|_, _, cx| navigate(Route::Settings(SettingsPage::Projects), cx)),
            )
            .into_any_element()
    }
}

/// A ghost button in the muted text colour (`PromptInputSelectTrigger`).
fn ghost_trigger(id: &'static str, p: Palette, cx: &App) -> Button {
    Button::new(id)
        .fill(p.background.opacity(0.), p.muted_foreground, p.accent, cx)
        .rounded(p.r_field())
        .h_8()
        .px_3()
}

/// The dot of a project (`projectAccentMap`).
pub fn project_color(color: &str) -> Hsla {
    match color {
        "rose" => component::oklch(0.645, 0.246, 16.439),
        "sky" => component::oklch(0.685, 0.169, 237.323),
        "emerald" => component::oklch(0.696, 0.17, 162.48),
        "violet" => component::oklch(0.606, 0.25, 292.717),
        _ => component::oklch(0.769, 0.188, 70.08),
    }
}

pub fn effort_label(effort: &str) -> SharedString {
    match effort {
        "none" => tr("None"),
        "minimal" => tr("Minimal"),
        "low" => tr("Light"),
        "medium" => tr("Medium"),
        "high" => tr("High"),
        "xhigh" => tr("Extra High"),
        "max" => tr("Max"),
        other => other.to_string().into(),
    }
}

/// Where the `@` before the cursor starts, and what follows it.
fn mention_query(before: &str) -> Option<(usize, &str)> {
    let start = before.rfind('@')?;
    let typed = &before[start + 1..];
    let apart = before[..start]
        .chars()
        .next_back()
        .is_none_or(char::is_whitespace);
    (apart && !typed.contains('\n') && typed.chars().count() <= 48).then_some((start, typed))
}

/// Media type from the file name: the server checks the contents anyway.
fn media_type(path: &Path) -> &'static str {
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

impl Render for Composer {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let has_menu = self.controls.attachments || self.controls.modes;
        let has_tools = self.controls.model || self.controls.modes;
        let paste = cx.weak_entity();
        let main = h_flex()
            .w_full()
            .min_w_0()
            .gap_1()
            .p_2()
            .map(|this| {
                if self.controls.is_compact() {
                    this.py(px(1.))
                } else if self.expanded {
                    this.pb_0()
                } else {
                    this
                }
            })
            .when(has_menu, |this| this.child(self.render_menu(cx)))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    // The text area pads itself more than the web's.
                    .ml(px(-6.))
                    .my(px(-2.))
                    .text_14()
                    .child(
                        Textarea::new(&self.text)
                            .appearance(false)
                            .aria_label(tr("Message"))
                            .on_paste(move |item, _, cx| {
                                paste
                                    .update(cx, |this, cx| this.paste(item, cx))
                                    .unwrap_or(false)
                            }),
                    ),
            )
            .children(self.render_voice(p, cx))
            .child(self.render_send(p, cx));

        let tools = has_tools.then(|| {
            let expanded = self.expanded;
            let row = self.render_tools(p, cx);
            let holder = div().w_full().overflow_hidden().child(row);
            if self.moved {
                holder
                    .with_animation(
                        if expanded {
                            "tools-open"
                        } else {
                            "tools-close"
                        },
                        Animation::new(Duration::from_millis(200)).with_easing(ease_out_quint()),
                        move |this, delta| {
                            let shown = if expanded { delta } else { 1. - delta };
                            this.h(px(TOOLS_HEIGHT * shown)).opacity(shown)
                        },
                    )
                    .into_any_element()
            } else {
                holder
                    .h(px(if expanded { TOOLS_HEIGHT } else { 0. }))
                    .into_any_element()
            }
        });

        let mentions = self.render_mentions(p, cx);
        let field = v_flex()
            .id("composer")
            .w_full()
            .rounded(p.r_field())
            .border_1()
            .border_color(if self.focused {
                p.ring
            } else {
                p.ring.opacity(0.)
            })
            .bg(p.field())
            .when(self.focused, |this| this.shadow(ui::focus_ring(p)))
            .on_action(
                cx.listener(|this, _: &component::input::Escape, window, cx| {
                    this.expand(false, cx);
                    window.blur(cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| this.expand(true, cx)),
            )
            .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                if !this.menu_open && !this.picker.read(cx).is_open() {
                    this.expand(false, cx);
                }
            }))
            .children(self.render_files(p, cx))
            .child(main)
            .children(tools)
            .when(self.controls.project, |this| {
                this.child(self.render_project(p, cx))
            });
        div()
            .relative()
            .w_full()
            .capture_action(cx.listener(|this, _: &MoveUp, _, cx| this.move_mention(-1, cx)))
            .capture_action(cx.listener(|this, _: &MoveDown, _, cx| this.move_mention(1, cx)))
            .capture_action(
                cx.listener(|this, _: &Enter, window, cx| this.accept_mention(window, cx)),
            )
            .capture_action(
                cx.listener(|this, _: &IndentInline, window, cx| this.accept_mention(window, cx)),
            )
            .capture_action(cx.listener(|this, _: &component::input::Escape, _, cx| {
                if this.suggestions(cx).is_some() {
                    this.mentions_closed = true;
                    cx.stop_propagation();
                    cx.notify();
                }
            }))
            .child(field)
            .children(mentions)
    }
}

#[cfg(test)]
mod tests {
    use super::mention_query;

    #[test]
    fn a_mention_starts_after_a_space() {
        assert_eq!(mention_query("Hi @Ch"), Some((3, "Ch")));
        assert_eq!(mention_query("@"), Some((0, "")));
        assert_eq!(mention_query("r@deni"), None);
        assert_eq!(mention_query("@a\nb"), None);
    }
}
