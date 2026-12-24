//! The root view: restores the session, shows the sign-in screen when there
//! is none, loads the account, then hands over to the [`Shell`].

use deni_api::ApiError;
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{StyledExt as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::config::Config;
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::runtime::io;
use crate::services::Services;
use crate::shell::Shell;
use crate::store::{Loaded, Store, StoreEvent};
use crate::ui::{self, Kind, Scale, Type as _};

enum State {
    Starting,
    SignedOut { notice: Option<SharedString> },
    SigningIn,
    Loading,
    Ready(Entity<Shell>),
    Failed(SharedString),
    Misconfigured(SharedString),
}

pub struct DeniApp {
    config: Config,
    window: AnyWindowHandle,
    services: Option<Services>,
    state: State,
    task: Option<Task<()>>,
    bounds_task: Option<Task<()>>,
    /// The signed-in account's events; replaced with each sign-in.
    account: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl DeniApp {
    pub fn new(config: Config, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let mut subscriptions = vec![crate::theme::follow_appearance(window, cx)];
        // Remember the window's bounds (debounced: resizing fires many times).
        subscriptions.push(cx.observe_window_bounds(window, |this, window, cx| {
            let handle = window.window_handle();
            this.bounds_task = Some(cx.spawn(async move |_, cx| {
                cx.background_executor()
                    .timer(std::time::Duration::from_millis(500))
                    .await;
                _ = cx.update_window(handle, |_, window, cx| {
                    crate::desktop::save_bounds(window, cx)
                });
            }));
        }));
        let Some(client_id) = config.client_id.clone() else {
            return Self {
                config,
                window: window.window_handle(),
                services: None,
                state: State::Misconfigured(tr(
                    "DENI_AI_CLIENT_ID is not set. See the README on development.",
                )),
                task: None,
                bounds_task: None,
                account: None,
                _subscriptions: subscriptions,
            };
        };
        let services = Services::new(&config, client_id);
        let mut app = Self {
            config,
            window: window.window_handle(),
            services: Some(services),
            state: State::Starting,
            task: None,
            bounds_task: None,
            account: None,
            _subscriptions: subscriptions,
        };
        app.restore(cx);
        app
    }

    fn services(&self) -> Services {
        self.services
            .clone()
            .expect("services exist outside Misconfigured")
    }

    fn restore(&mut self, cx: &mut Context<Self>) {
        let session = self.services().session;
        let restore = io(cx, async move { session.restore().await });
        self.task = Some(cx.spawn(async move |this, cx| {
            let found = matches!(restore.await, Some(Ok(true)));
            _ = this.update(cx, |this, cx| {
                if found {
                    this.load(cx);
                } else {
                    this.state = State::SignedOut { notice: None };
                    cx.notify();
                }
            });
        }));
    }

    fn sign_in(&mut self, cx: &mut Context<Self>) {
        let session = self.services().session;
        self.state = State::SigningIn;
        cx.notify();
        let sign_in = io(cx, async move { session.sign_in().await });
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = sign_in.await;
            _ = this.update(cx, |this, cx| match result {
                Some(Ok(())) => this.load(cx),
                Some(Err(error)) => {
                    this.state = State::SignedOut {
                        notice: Some(trf(
                            "Couldn't sign in ({error})",
                            &[("error", &error.to_string())],
                        )),
                    };
                    cx.notify();
                }
                None => {}
            });
        }));
    }

    fn sign_out(&mut self, notice: Option<SharedString>, cx: &mut Context<Self>) {
        let session = self.services().session;
        let sign_out = io(cx, async move { session.sign_out().await });
        self.state = State::SignedOut { notice };
        cx.notify();
        self.task = Some(cx.spawn(async move |_, _| {
            let _ = sign_out.await;
        }));
    }

    /// Bootstrap, models and the first page of chats, together.
    fn load(&mut self, cx: &mut Context<Self>) {
        let api = self.services().api;
        self.state = State::Loading;
        cx.notify();
        let load = io(cx, async move {
            let (bootstrap, models, chats) =
                futures::try_join!(api.bootstrap(), api.models(), api.chats(None, 100))?;
            Ok::<_, ApiError>(Loaded {
                bootstrap,
                models,
                chats,
            })
        });
        let handle = self.window;
        self.task = Some(cx.spawn(async move |this, cx| {
            let result = load.await;
            _ = cx.update_window(handle, |_, window, cx| {
                this.update(cx, |this, cx| this.finish_load(result, window, cx))
            });
        }));
    }

    fn finish_load(
        &mut self,
        result: Option<Result<Loaded, ApiError>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let this = self;
        match result {
            Some(Ok(loaded)) => this.show_shell(loaded, window, cx),
            Some(Err(ApiError::Unauthorized)) => {
                this.sign_out(Some(tr("Sign in again to continue.")), cx)
            }
            Some(Err(error)) if error.code() == Some("beta_access_required") => {
                this.state = State::Failed(tr(
                    "Deni AI v8 is in private beta. This account has not been invited yet.",
                ));
                cx.notify();
            }
            Some(Err(error)) => {
                eprintln!("[deni-ai] loading the account: {error}");
                this.state = State::Failed(crate::errors::message(&error));
                cx.notify();
            }
            None => {}
        }
    }

    fn show_shell(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let store = Store::install(self.services(), loaded, cx);
        self.account = Some(cx.subscribe(&store, |this, _, event, cx| match event {
            StoreEvent::SignOut => this.sign_out(None, cx),
            // Several requests may notice at once.
            StoreEvent::SessionExpired if matches!(this.state, State::Ready(_)) => {
                this.sign_out(Some(tr("Your session has ended. Sign in again.")), cx)
            }
            _ => {}
        }));
        self.state = State::Ready(cx.new(|cx| Shell::new(&store, window, cx)));
        cx.notify();
    }

    fn render_gate(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let (title, body, action) = match &self.state {
            State::Starting | State::Loading => (tr("Loading…"), None, None),
            State::SignedOut { notice } => (
                tr("Sign in to Deni AI"),
                Some(notice.clone().unwrap_or_else(|| {
                    tr("Your browser opens. Approve with your Deni AI account to return here.")
                })),
                Some(tr("Sign in with your browser")),
            ),
            State::SigningIn => (
                tr("Continue in your browser"),
                Some(tr(
                    "This app continues by itself once you approve. If you closed the browser, open it again.",
                )),
                Some(tr("Open the browser again")),
            ),
            State::Failed(message) => (
                tr("Something went wrong"),
                Some(message.clone()),
                Some(tr("Try again")),
            ),
            State::Misconfigured(message) => {
                (tr("Setup is incomplete"), Some(message.clone()), None)
            }
            State::Ready(_) => unreachable!("the shell renders itself"),
        };
        let signed_out = matches!(self.state, State::SignedOut { .. } | State::SigningIn);
        let busy = matches!(self.state, State::Starting | State::Loading);

        let card = ui::card(p)
            .w(px(420.))
            .p_8()
            .gap_4()
            .child(
                h_flex()
                    .gap_2()
                    .child(
                        svg()
                            .path(crate::LOGO_PATH)
                            .size_6()
                            .text_color(p.foreground),
                    )
                    .child(div().text_size(px(15.)).font_semibold().child("Deni AI")),
            )
            .child(
                h_flex()
                    .gap_2()
                    .text_20()
                    .font_semibold()
                    .when(busy, |this| this.child(ui::spinner(20.)))
                    .child(title),
            )
            .children(body.map(|body| div().text_14().text_color(p.muted_foreground).child(body)))
            .children(action.map(|label| {
                ui::button(
                    "gate-action",
                    if signed_out {
                        Kind::Primary
                    } else {
                        Kind::Outline
                    },
                    Scale::Normal,
                    signed_out.then_some(Lucide::Globe),
                    label,
                    cx,
                )
                .w_full()
                .on_click(cx.listener(move |this, _, _, cx| {
                    if signed_out {
                        this.sign_in(cx);
                    } else {
                        this.load(cx);
                    }
                }))
            }))
            .when(matches!(self.state, State::Failed(_)), |this| {
                this.child(
                    ui::link(
                        "gate-sign-out",
                        tr("Sign in with another account"),
                        cx.listener(|this, _, _, cx| this.sign_out(None, cx)),
                    )
                    .text_14()
                    .text_color(p.muted_foreground),
                )
            })
            .child(
                div()
                    .text_12()
                    .text_color(p.muted_foreground)
                    .child(self.config.base_url.origin().ascii_serialization()),
            );
        v_flex()
            .size_full()
            .child(TitleBar::new().bg(p.sidebar).border_color(p.sidebar))
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_8()
                    .child(card),
            )
            .into_any_element()
    }
}

impl Render for DeniApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = Palette::current(cx);
        let content = match &self.state {
            State::Ready(shell) => shell.clone().into_any_element(),
            _ => self.render_gate(p, cx),
        };
        div()
            .size_full()
            .bg(p.sidebar)
            .text_color(p.foreground)
            .font(crate::fonts::with_fallbacks(cx.theme_font_family()))
            .child(crate::scroll::smooth_wheel(window, cx))
            .child(content)
    }
}

/// The theme's UI font family (Inter).
trait ThemeFontFamily {
    fn theme_font_family(&self) -> SharedString;
}

impl ThemeFontFamily for App {
    fn theme_font_family(&self) -> SharedString {
        use gpui_kit::component::ActiveTheme as _;
        self.theme().font_family.clone()
    }
}
