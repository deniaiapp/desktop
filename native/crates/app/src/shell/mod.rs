//! The signed-in window (`app-shell.tsx`): the sidebar, and a rounded sheet
//! whose header carries the window controls and whose body is the current page.

pub mod dialogs;
mod header;
mod home;
mod search;
pub mod sidebar;

use gpui_kit::component::v_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::chat::view::ChatView;
use crate::pages;
use crate::palette::Palette;
use crate::run;
use crate::store::{Route, SettingsPage, Store, StoreEvent};
use header::Header;
use home::Home;
use sidebar::Sidebar;

actions!(deni_ai, [NewChat, SearchChats, OpenSettings, ToggleSidebar]);

/// Keyboard shortcuts of the shell (the web's Ctrl+N, Ctrl+K and Ctrl+B).
pub fn bind_keys(cx: &mut App) {
    macro_rules! key {
        ($key:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $key)
            } else {
                concat!("ctrl-", $key)
            }
        };
    }
    cx.bind_keys([
        KeyBinding::new(key!("n"), NewChat, None),
        KeyBinding::new(key!("k"), SearchChats, None),
        KeyBinding::new(key!(","), OpenSettings, None),
        KeyBinding::new(key!("b"), ToggleSidebar, None),
    ]);
}

/// The sheet's inset from the window (`m-2 ml-0`).
const FRAME: f32 = 8.;
/// Conversations kept in memory besides the ones being answered.
const OPEN_CHATS: usize = 5;

pub struct Shell {
    route: Route,
    sidebar: Entity<Sidebar>,
    header: Entity<Header>,
    home: Entity<Home>,
    /// Recently opened, the latest last.
    chats: Vec<Entity<ChatView>>,
    page: Option<AnyView>,
    sidebar_open: bool,
    focus: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl Shell {
    pub fn new(store: &Entity<Store>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let home = cx.new(|cx| Home::new(window, cx));
        let subscriptions = vec![
            cx.subscribe_in(store, window, |this, _, event, window, cx| match event {
                StoreEvent::Navigate(route) => this.go(route.clone(), window, cx),
                StoreEvent::Prompt(text) => {
                    let text = text.clone();
                    if let Some(chat) = this.current_chat() {
                        chat.update(cx, |chat, cx| chat.send(text, &[], window, cx));
                    }
                }
                StoreEvent::ChatsDeleted(ids) => this.forget(ids.as_deref(), window, cx),
                _ => {}
            }),
            // The page that had the focus is gone. Without any, shortcuts and
            // the sidebar button would reach nothing.
            cx.on_focus_lost(window, |this, window, cx| this.focus.focus(window, cx)),
            // Run can be switched off while its pages are open.
            cx.observe_in(store, window, |this, store, window, cx| {
                if matches!(this.route, Route::Run(_)) && !store.read(cx).features.run {
                    this.go(Route::Home { project: None }, window, cx);
                }
            }),
            cx.subscribe_in(&home, window, |this, _, event: &home::Start, window, cx| {
                let home::Start {
                    project,
                    selection,
                    text,
                    files,
                } = event;
                let chat = cx.new(|cx| {
                    ChatView::start(
                        project.clone(),
                        selection.clone(),
                        text.clone(),
                        files.clone(),
                        window,
                        cx,
                    )
                });
                let id = chat.read(cx).id.clone();
                this.chats.push(chat);
                this.go(Route::Chat(id), window, cx);
            }),
        ];
        let start = Route::Home { project: None };
        #[cfg_attr(not(debug_assertions), allow(unused_mut))]
        let mut shell = Self {
            sidebar: cx.new(|cx| Sidebar::new(start.clone(), window, cx)),
            header: cx.new(|cx| Header::new(window, cx)),
            route: start,
            home,
            chats: Vec::new(),
            page: None,
            sidebar_open: true,
            focus: cx.focus_handle(),
            _subscriptions: subscriptions,
        };
        shell.home.update(cx, |home, cx| home.focus(window, cx));
        #[cfg(debug_assertions)]
        shell.dev_start(window, cx);
        shell
    }

    /// Debug builds only: opens a page, the latest chat, or sends a message at
    /// startup, so those paths can be exercised without clicking or typing.
    #[cfg(debug_assertions)]
    fn dev_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::store::{RunRoute, store};
        if std::env::var_os("DENI_AI_DEV_OPEN_LATEST").is_some()
            && let Some(latest) = store(cx).read(cx).chats.first().map(|chat| chat.id.clone())
        {
            self.go(Route::Chat(latest), window, cx);
        }
        if let Ok(text) = std::env::var("DENI_AI_DEV_AUTOSEND") {
            self.home.update(cx, |home, cx| home.send(text, window, cx));
        }
        let Ok(show) = std::env::var("DENI_AI_DEV_SHOW") else {
            return;
        };
        let (name, key) = show.split_once(':').unwrap_or((&show, ""));
        let settings = |page| Some(Route::Settings(page));
        let route = match name {
            "search" => {
                search::open(window, cx);
                None
            }
            "model" => {
                self.home
                    .update(cx, |home, cx| home.open_models(window, cx));
                None
            }
            "account" => {
                self.sidebar
                    .update(cx, |sidebar, cx| sidebar.open_account(cx));
                None
            }
            "chat" => Some(Route::Chat(key.into())),
            "project" => Some(Route::Project(key.into())),
            "compare" => Some(Route::Compare(None)),
            "settings" | "appearance" => settings(SettingsPage::Appearance),
            "personalize" => settings(SettingsPage::Personalize),
            "projects" => settings(SettingsPage::Projects),
            "desktop" => settings(SettingsPage::Desktop),
            "run" => Some(Route::Run(match key.split_once('=').unwrap_or((key, "")) {
                ("thread", id) => RunRoute::Thread(id.into()),
                ("skills", _) => RunRoute::Skills,
                ("routines", _) => RunRoute::Routines,
                ("notifications", _) => RunRoute::Notifications,
                ("settings", _) => RunRoute::Settings,
                ("teammate", "") => RunRoute::NewTeammate,
                ("teammate", id) => RunRoute::EditTeammate(id.into()),
                ("group", _) => RunRoute::NewGroup,
                _ => RunRoute::Home,
            })),
            _ => None,
        };
        if let Some(route) = route {
            self.go(route, window, cx);
        }
    }

    fn current_chat(&self) -> Option<Entity<ChatView>> {
        match &self.route {
            Route::Chat(_) => self.chats.last().cloned(),
            _ => None,
        }
    }

    fn go(&mut self, route: Route, window: &mut Window, cx: &mut Context<Self>) {
        // Pages without a field to type in still answer to shortcuts.
        self.focus.focus(window, cx);
        // A page that shows several routes takes the new one itself.
        let same_page = std::mem::discriminant(&route) == std::mem::discriminant(&self.route)
            && self.page.is_some();
        match &route {
            Route::Home { project } => {
                let project = project.clone();
                self.page = None;
                self.home.update(cx, |home, cx| {
                    home.reset(project, window, cx);
                    home.focus(window, cx);
                });
            }
            Route::Chat(id) => {
                self.page = None;
                let known = self.chats.iter().position(|chat| &chat.read(cx).id == id);
                let chat = match known {
                    Some(index) => self.chats.remove(index),
                    None => cx.new(|cx| ChatView::open(id.clone(), window, cx)),
                };
                chat.read(cx)
                    .composer
                    .clone()
                    .update(cx, |composer, cx| composer.focus(window, cx));
                self.chats.push(chat);
                self.trim_chats(cx);
            }
            Route::Settings(page) => {
                let page = *page;
                self.page = Some(
                    cx.new(|cx| pages::settings::Settings::new(page, window, cx))
                        .into(),
                );
            }
            Route::Project(id) => {
                let id = id.clone();
                self.page = Some(
                    cx.new(|cx| pages::project::ProjectPage::new(id, window, cx))
                        .into(),
                );
            }
            Route::Compare(id) => {
                let id = id.clone();
                self.page = Some(
                    cx.new(|cx| pages::compare::Compare::new(id, window, cx))
                        .into(),
                );
            }
            Route::Run(page) => {
                let page = page.clone();
                if same_page
                    && let Some(view) = self
                        .page
                        .clone()
                        .and_then(|view| view.downcast::<run::RunView>().ok())
                {
                    view.update(cx, |view, cx| view.go(page, window, cx));
                } else {
                    self.page = Some(cx.new(|cx| run::RunView::new(page, window, cx)).into());
                }
            }
        }
        self.route = route.clone();
        let in_run = matches!(route, Route::Run(_));
        self.header
            .update(cx, |header, cx| header.set_run(in_run, cx));
        self.sidebar
            .update(cx, |sidebar, cx| sidebar.set_route(route, cx));
        cx.notify();
    }

    /// Lets go of conversations not seen for a while, never of one whose
    /// answer is on its way.
    fn trim_chats(&mut self, cx: &App) {
        let mut extra = self.chats.len().saturating_sub(OPEN_CHATS);
        self.chats.retain(|chat| {
            if extra > 0 && !chat.read(cx).is_busy() {
                extra -= 1;
                return false;
            }
            true
        });
    }

    /// Leaves conversations that no longer exist (`None`: all of them).
    fn forget(&mut self, ids: Option<&[String]>, window: &mut Window, cx: &mut Context<Self>) {
        let gone = |id: &String| ids.is_none_or(|ids| ids.contains(id));
        self.chats.retain(|chat| !gone(&chat.read(cx).id));
        if matches!(&self.route, Route::Chat(id) if gone(id)) {
            self.go(Route::Home { project: None }, window, cx);
        }
    }

    fn drop_files(&mut self, paths: &ExternalPaths, cx: &mut Context<Self>) {
        let paths = paths.paths().to_vec();
        match &self.route {
            Route::Home { .. } => self.home.update(cx, |home, cx| home.add_files(paths, cx)),
            Route::Chat(_) => {
                if let Some(chat) = self.current_chat() {
                    chat.read(cx)
                        .composer
                        .clone()
                        .update(cx, |composer, cx| composer.add_files(paths, cx));
                }
            }
            Route::Run(_) => {
                if let Some(run) = self
                    .page
                    .clone()
                    .and_then(|view| view.downcast::<run::RunView>().ok())
                {
                    run.update(cx, |run, cx| run.add_files(paths, cx));
                }
            }
            _ => {}
        }
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        cx.notify();
    }
}

impl Render for Shell {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let body: AnyView = match (&self.page, &self.route) {
            (Some(page), _) => page.clone(),
            (None, Route::Chat(_)) => match self.chats.last() {
                Some(chat) => chat.clone().into(),
                None => self.home.clone().into(),
            },
            _ => self.home.clone().into(),
        };
        // In a narrow window the conversation needs the room.
        let open = self.sidebar_open && window.viewport_size().width > px(560.);
        let shown = crate::motion::sidebar(open, window, cx);
        let width = self.sidebar.read(cx).width(window, cx);
        // Neither changes while the page next to it scrolls or streams, so the
        // last picture is kept until they ask to be drawn again.
        let sidebar = self.sidebar.clone().cached(
            StyleRefinement::default()
                .w(px(width))
                .h_full()
                .flex_shrink_0(),
        );
        let header = self.header.clone().cached(
            StyleRefinement::default()
                .w_full()
                .h(px(header::HEIGHT))
                .flex_shrink_0(),
        );
        div()
            .id("shell")
            .key_context("Shell")
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .bg(p.sidebar)
            .on_action(cx.listener(|this, _: &NewChat, window, cx| {
                this.go(Route::Home { project: None }, window, cx)
            }))
            .on_action(cx.listener(|_, _: &SearchChats, window, cx| search::open(window, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, window, cx| {
                this.go(Route::Settings(SettingsPage::Appearance), window, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebar, _, cx| this.toggle_sidebar(cx)))
            .on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| this.drop_files(paths, cx)))
            // On its way in or out, it slides past the window's edge.
            .map(|this| {
                if shown <= 0. {
                    return this;
                }
                if shown >= 1. {
                    return this.child(sidebar);
                }
                this.child(
                    div()
                        .relative()
                        .flex_shrink_0()
                        .h_full()
                        .w(px(width * shown))
                        .overflow_hidden()
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .right_0()
                                .h_full()
                                .w(px(width))
                                .child(sidebar),
                        ),
                )
            })
            .child(
                // The frame is padding on this wrapper (`m-2 ml-0` on the web).
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .pt(px(FRAME))
                    .pr(px(FRAME))
                    .pb(px(FRAME))
                    .pl(px(FRAME * (1. - shown)))
                    .child(
                        v_flex()
                            .size_full()
                            .rounded(p.r_sheet())
                            .shadow(p.shadow_sm())
                            .bg(p.background)
                            .text_color(p.foreground)
                            .child(header)
                            .child(div().flex_1().min_h_0().w_full().child(body)),
                    ),
            )
    }
}
