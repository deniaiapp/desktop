//! Deni Run (`components/run/**`): AI teammates that work on tasks in their
//! own conversations. This file holds the frame of its pages; each page has a
//! file of its own.

pub mod avatar;
mod computer;
pub mod data;
mod home;
mod message;
mod notifications;
mod routines;
pub mod sidebar;
mod skills;
mod teammates;
mod thread;

use std::path::PathBuf;

use deni_api::ApiError;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{StyledExt as _, h_flex, v_flex};
use gpui_kit::*;

use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::run::data::run;
use crate::store::{Route, RunRoute, navigate, open_web};
use crate::ui::{self, Kind, Scale, Type as _};

/// Conversations kept open besides the current one.
const OPEN_THREADS: usize = 4;

/// Run mode: the page of `route`.
pub struct RunView {
    route: RunRoute,
    /// The page; built once the state is there.
    page: Option<AnyView>,
    home: Option<Entity<home::Home>>,
    /// Open conversations, the current one last. A working teammate's answer
    /// keeps arriving while another page shows.
    threads: Vec<Entity<thread::ThreadView>>,
    _data: Subscription,
}

impl RunView {
    pub fn new(route: RunRoute, window: &mut Window, cx: &mut Context<Self>) -> Self {
        // Whether Run is read-only, or gone, may have changed since the app started.
        crate::store::store(cx).update(cx, |store, cx| store.reload_plan(cx));
        let mut view = Self {
            route: RunRoute::Home,
            page: None,
            home: None,
            threads: Vec::new(),
            _data: cx.observe_in(&run(cx), window, |this, _, window, cx| {
                if this.page.is_none() {
                    this.build(window, cx);
                }
                cx.notify();
            }),
        };
        view.go(route, window, cx);
        view
    }

    pub fn go(&mut self, route: RunRoute, window: &mut Window, cx: &mut Context<Self>) {
        run(cx).update(cx, |data, cx| data.refresh(cx));
        for thread in &self.threads {
            thread.update(cx, |thread, cx| thread.hidden(cx));
        }
        self.route = route;
        self.page = None;
        self.build(window, cx);
        cx.notify();
    }

    fn build(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if run(cx).read(cx).state.is_none() {
            return;
        }
        self.page = Some(match self.route.clone() {
            RunRoute::Home => self
                .home
                .get_or_insert_with(|| cx.new(|cx| home::Home::new(window, cx)))
                .clone()
                .into(),
            RunRoute::Thread(id) => self.open_thread(id, window, cx).into(),
            RunRoute::Skills => cx.new(skills::Skills::new).into(),
            RunRoute::Routines => cx.new(routines::Routines::new).into(),
            RunRoute::Notifications => cx
                .new(|cx| notifications::Notifications::new(window, cx))
                .into(),
            RunRoute::NewTeammate => cx
                .new(|cx| teammates::TeammateForm::new(None, window, cx))
                .into(),
            RunRoute::EditTeammate(id) => cx
                .new(|cx| teammates::TeammateForm::new(Some(id), window, cx))
                .into(),
            RunRoute::NewGroup => cx.new(|cx| teammates::GroupForm::new(window, cx)).into(),
            RunRoute::Settings => cx.new(|_| Settings).into(),
        });
    }

    fn open_thread(
        &mut self,
        id: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<thread::ThreadView> {
        let known = self
            .threads
            .iter()
            .position(|thread| thread.read(cx).id == id);
        let thread = match known {
            Some(index) => self.threads.remove(index),
            None => cx.new(|cx| thread::ThreadView::new(id, window, cx)),
        };
        thread.update(cx, |thread, cx| thread.shown(window, cx));
        self.threads.push(thread.clone());
        let mut extra = self.threads.len().saturating_sub(OPEN_THREADS);
        self.threads.retain(|thread| {
            let drop = extra > 0 && !thread.read(cx).is_busy();
            extra -= drop as usize;
            !drop
        });
        thread
    }

    pub fn add_files(&mut self, paths: Vec<PathBuf>, cx: &mut Context<Self>) {
        match (&self.route, &self.home, self.threads.last()) {
            (RunRoute::Home, Some(home), _) => {
                home.update(cx, |home, cx| home.add_files(paths, cx));
            }
            (RunRoute::Thread(_), _, Some(thread)) => {
                thread.update(cx, |thread, cx| thread.add_files(paths, cx));
            }
            _ => {}
        }
    }
}

impl Render for RunView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let data = run(cx);
        let (configured, failed) = {
            let data = data.read(cx);
            (data.configured, data.failed)
        };
        let center = || h_flex().size_full().justify_center();
        match &self.page {
            Some(page) => page.clone().into_any_element(),
            // Shown only while Run is not set up on this server.
            None if configured == Some(false) => center()
                .child(
                    ui::empty(
                        Some(Lucide::Bot),
                        tr("Deni Run is not configured on this server"),
                        Some(tr("Hand work to AI teammates that finish it on their own computer. Ask an administrator to configure Run on this server.")),
                        p,
                    )
                    .child(
                        ui::button("back", Kind::Outline, Scale::Normal, None, tr("Back to Chat"), cx)
                            .on_click(|_, _, cx| navigate(Route::Home { project: None }, cx)),
                    ),
                )
                .into_any_element(),
            None if failed => center()
                .child(
                    ui::empty(Some(Lucide::Bot), tr("Run is unavailable"), None, p).child(
                        ui::button("retry", Kind::Outline, Scale::Normal, None, tr("Try again"), cx)
                            .on_click(|_, _, cx| data::reload(cx)),
                    ),
                )
                .into_any_element(),
            None => center().child(ui::spinner(20.)).into_any_element(),
        }
    }
}

/// The frame of a page: its title, actions and content in one column.
fn page(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    actions: Vec<AnyElement>,
    body: impl IntoElement,
    p: Palette,
) -> impl IntoElement {
    div().id("run-page").size_full().overflow_y_scroll().child(
        v_flex()
            .mx_auto()
            .w_full()
            .max_w(px(896. + 40.))
            .px_5()
            .py(px(28.))
            .gap_6()
            .child(
                h_flex()
                    .items_start()
                    .justify_between()
                    .gap_3()
                    .child(
                        v_flex()
                            .min_w_0()
                            .gap_1()
                            .child(
                                div()
                                    .text_size(px(24.))
                                    .line_height(px(24.))
                                    .pb_1()
                                    .font_semibold()
                                    .child(title.into()),
                            )
                            .children(description.map(|text| {
                                div().text_14().text_color(p.muted_foreground).child(text)
                            })),
                    )
                    .child(h_flex().flex_shrink_0().gap_2().children(actions)),
            )
            .child(body),
    )
}

/// A muted line, where a page has nothing to list.
fn quiet(text: impl Into<SharedString>, p: Palette) -> Div {
    div()
        .text_14()
        .text_color(p.muted_foreground)
        .child(text.into())
}

/// A labelled control of a form.
fn field(label: impl Into<SharedString>, control: impl IntoElement, p: Palette) -> Div {
    ui::field(label, control, None, p).gap_3()
}

/// The first `lines` lines of `text`, muted.
fn excerpt(text: &str, lines: usize, p: Palette) -> Div {
    let mut shown = text.lines().take(lines).collect::<Vec<_>>().join("\n");
    if text.lines().count() > lines {
        shown.push('…');
    }
    // Clamping counts only the lines that wrap.
    quiet(shown, p)
        .max_h(px(20. * lines as f32))
        .overflow_hidden()
        .line_clamp(lines)
}

/// Connected apps and the Discord link. An app token cannot reach them (they
/// hold credentials of other services), so they open in the browser.
struct Settings;

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let section =
            |id: &'static str, title: SharedString, text: SharedString, path: &'static str| {
                ui::card(p).p_6().child(
                    h_flex()
                        .items_start()
                        .justify_between()
                        .gap_4()
                        .child(
                            v_flex()
                                .min_w_0()
                                .gap_1p5()
                                .child(div().text_16().medium().child(title))
                                .child(div().text_14().text_color(p.muted_foreground).child(text)),
                        )
                        .child(
                            ui::button(
                                id,
                                Kind::Outline,
                                Scale::Normal,
                                Some(Lucide::ExternalLink),
                                tr("Open in browser"),
                                cx,
                            )
                            .on_click(move |_, _, cx| open_web(path, cx)),
                        ),
                )
            };
        page(
            tr("Run settings"),
            None,
            Vec::new(),
            v_flex()
                .gap_6()
                .child(section(
                    "connectors",
                    tr("Connectors (MCP)"),
                    tr("Connect remote MCP servers. Teammates ask for approval before using a tool unless you always allow it."),
                    "/run/connectors",
                ))
                .child(section(
                    "discord",
                    tr("Discord"),
                    tr("Talk to your teammates in Discord direct messages."),
                    "/run/settings",
                )),
            p,
        )
    }
}

/// Whether Run only shows what is there, ahead of its end.
pub fn read_only(cx: &App) -> bool {
    crate::store::store(cx).read(cx).features.run_read_only
}

pub fn read_only_text() -> SharedString {
    tr("Deni Run is read-only and no longer takes new requests.")
}

/// What the user reads when a request to Run fails (`run-error-text.ts`).
pub fn error_text(error: &ApiError) -> SharedString {
    let ApiError::Server {
        code,
        message,
        subject,
        ..
    } = error
    else {
        return crate::errors::message(error);
    };
    // Without a message of its own, the response repeats the code.
    let message = Some(message.as_str()).filter(|text| !text.is_empty() && text != code);
    let subject = subject.as_deref();
    match code.as_str() {
        "guest_account" => tr("Guest accounts cannot use Run. Create an account to continue."),
        "run_read_only" => read_only_text(),
        "run_unconfigured" => tr("Run is not set up on this server yet."),
        "llm_unconfigured" => tr("No AI model is configured for Run on this server yet."),
        "usage_limit" if subject == Some("teammates") => {
            tr("You have reached your plan's teammate limit. Upgrade your plan to add more.")
        }
        "usage_limit" => tr("This month's usage is used up. Upgrade your plan to keep going."),
        "rate_limited" => tr("Too many requests. Please wait a moment."),
        "name_required" => tr("Name is required."),
        "invalid_icon" => tr("Invalid icon."),
        "default_teammate" => tr("Default teammates cannot be deleted."),
        "invalid_group" => tr("Choose at least two teammates."),
        "thread_not_found" => tr("Conversation not found."),
        "thread_busy" => tr("Stop or finish the current task first."),
        "job_not_cancellable" => tr("This task can no longer be stopped."),
        "job_not_retryable" => tr("This task cannot be retried."),
        "invalid_skill" => tr("Name and instructions are required."),
        "duplicate_skill" => tr("A skill with this name already exists."),
        "invalid_routine" => match (subject, message) {
            (Some("name"), _) => tr("Name is required."),
            (Some("instructions"), _) => tr("Instructions are required."),
            (Some("cron"), Some(message)) => {
                trf("Invalid schedule: {message}", &[("message", message)])
            }
            (Some("cron"), None) => tr("Invalid schedule."),
            _ => tr("Invalid routine."),
        },
        "invalid_timezone" => tr("Unknown time zone."),
        "browser_unconfigured" => tr("The browser is not set up on this server."),
        "computer_busy" => tr("Another task currently owns the computer"),
        "invalid_input" => tr("Invalid input"),
        "computer_input_failed" => tr("The computer did not accept the input"),
        "zip_empty" => tr("No files to download"),
        "zip_too_many" => tr("Too many files to download at once."),
        "zip_too_large" => tr("These files are too large to download together."),
        "file_required" => tr("Choose a file to attach."),
        "file_too_large" => tr("This file is too large to attach (maximum 10 MB)."),
        _ => message.map_or_else(
            || tr("Something went wrong. Please try again."),
            |message| message.to_string().into(),
        ),
    }
}
