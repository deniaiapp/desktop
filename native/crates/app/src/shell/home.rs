//! The home screen (`chat/home.tsx`): a greeting and the composer.

use std::path::PathBuf;

use deni_api::types::Attachment;
use gpui_kit::component::v_flex;
use gpui_kit::*;

use crate::chat::composer::{Composer, ComposerEvent, Controls, Selection};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::store::store;
use crate::tracked_text::TrackedText;

/// `max-w-[46rem]`.
const COLUMN: f32 = 736.;

/// The first message of a new chat.
pub struct Start {
    pub project: Option<String>,
    pub selection: Selection,
    pub text: String,
    pub files: Vec<Attachment>,
}

pub struct Home {
    composer: Entity<Composer>,
    _subscription: Subscription,
}

impl EventEmitter<Start> for Home {}

impl Home {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (model, web_search) = {
            let store = store(cx).read(cx);
            (store.resolve_model(&[]), store.features.web_search)
        };
        let selection = Selection {
            model,
            web_search,
            ..Selection::default()
        };
        let composer = cx.new(|cx| {
            Composer::new(
                Controls::HOME,
                tr("Ask me anything..."),
                selection,
                window,
                cx,
            )
        });
        let subscription =
            cx.subscribe_in(&composer, window, |this, _, event, _, cx| match event {
                ComposerEvent::Submit { text, files } => {
                    this.start(text.clone(), files.clone(), cx)
                }
                ComposerEvent::ModelChanged(model) => {
                    store(cx).update(cx, |store, cx| store.prefer_model(model, cx));
                }
                ComposerEvent::ProjectChanged(Some(id)) => this.adopt_project_model(id, cx),
                _ => {}
            });
        Self {
            composer,
            _subscription: subscription,
        }
    }

    fn start(&self, text: String, files: Vec<Attachment>, cx: &mut Context<Self>) {
        let composer = self.composer.read(cx);
        cx.emit(Start {
            project: composer.project.clone(),
            selection: composer.selection.clone(),
            text,
            files,
        });
    }

    fn adopt_project_model(&self, id: &str, cx: &mut Context<Self>) {
        let default = {
            let store = store(cx).read(cx);
            store
                .project(id)
                .and_then(|project| project.default_model.clone())
                .filter(|model| store.model(model).is_some())
        };
        if let Some(model) = default {
            self.composer
                .update(cx, |composer, cx| composer.set_model(&model, cx));
        }
    }

    /// A new chat, in `project` if there is one. The draft stays.
    pub fn reset(&mut self, project: Option<String>, _: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, _| composer.project = project.clone());
        if let Some(id) = project {
            self.adopt_project_model(&id, cx);
        }
        cx.notify();
    }

    pub fn focus(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.focus(window, cx));
    }

    pub fn add_files(&self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.add_files(paths, cx));
    }

    #[cfg(debug_assertions)]
    pub fn send(&self, text: String, window: &mut Window, cx: &mut Context<Self>) {
        cx.defer_in(window, move |this, _, cx| this.start(text, Vec::new(), cx));
    }

    #[cfg(debug_assertions)]
    pub fn open_models(&self, window: &mut Window, cx: &mut Context<Self>) {
        self.composer
            .update(cx, |composer, cx| composer.open_models(window, cx));
    }
}

impl Render for Home {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let greeting = match store(cx).read(cx).first_name() {
            Some(name) => trf("What's on your mind, {name}?", &[("name", name)]),
            None => tr("What's on your mind?"),
        };
        v_flex()
            .id("home")
            .size_full()
            .items_center()
            .justify_center()
            .px_6()
            .py_4()
            .child(
                v_flex()
                    .w_full()
                    .max_w(px(COLUMN))
                    .gap_8()
                    .py_6()
                    .child(crate::motion::fade_in_up(
                        "greeting-shown",
                        div()
                            .flex()
                            .justify_center()
                            .text_center()
                            .font_family(if p.monospace {
                                crate::fonts::MONO
                            } else {
                                crate::fonts::DISPLAY
                            })
                            .text_size(px(30.))
                            .line_height(relative(1.1))
                            .font_weight(FontWeight::SEMIBOLD)
                            .child(TrackedText::new("greeting", greeting, -0.035)),
                    ))
                    .child(self.composer.clone()),
            )
    }
}
