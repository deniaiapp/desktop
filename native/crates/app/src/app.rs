//! The root view: restores the session, shows the sign-in screen when there
//! is none, loads the account, then hands over to the chat [`Shell`].

use deni_api::ApiError;
use deni_api::types::{Bootstrap, ChatList, ModelsResponse};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, StyledExt as _, TitleBar, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::{Palette, radius};
use crate::config::Config;
use crate::runtime::io;
use crate::services::Services;
use crate::shell::{Shell, ShellEvent};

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
    _subscriptions: Vec<Subscription>,
}

pub struct Loaded {
    pub bootstrap: Bootstrap,
    pub models: ModelsResponse,
    pub chats: ChatList,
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
                state: State::Misconfigured(
                    "DENI_AI_CLIENT_ID が設定されていません。README の「開発」を参照してください。"
                        .into(),
                ),
                task: None,
                bounds_task: None,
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
                        notice: Some(format!("サインインできませんでした（{error}）").into()),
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
                this.sign_out(Some("もう一度サインインしてください。".into()), cx)
            }
            Some(Err(error)) if error.code() == Some("beta_access_required") => {
                this.state = State::Failed(
                        "Deni AI v8 はプライベートベータ中です。このアカウントはまだ招待されていません。".into(),
                    );
                cx.notify();
            }
            Some(Err(error)) => {
                this.state = State::Failed(format!("読み込めませんでした（{error}）").into());
                cx.notify();
            }
            None => {}
        }
    }

    fn show_shell(&mut self, loaded: Loaded, window: &mut Window, cx: &mut Context<Self>) {
        let services = self.services();
        let shell = cx.new(|cx| Shell::new(services, loaded, window, cx));
        self._subscriptions
            .push(cx.subscribe(&shell, |this, _, event, cx| match event {
                ShellEvent::SignOut => this.sign_out(None, cx),
                ShellEvent::OpenSettings => this.open_settings(cx),
                ShellEvent::SessionExpired => this.sign_out(
                    Some("セッションが切れました。もう一度サインインしてください。".into()),
                    cx,
                ),
            }));
        self.state = State::Ready(shell.clone());
        cx.notify();
        // Debug builds only: open a panel at startup for screenshots.
        #[cfg(debug_assertions)]
        match std::env::var("DENI_AI_DEV_SHOW").as_deref() {
            Ok("settings") => self.open_settings(cx),
            Ok(panel) => {
                let panel = panel.to_string();
                shell.update(cx, |shell, cx| shell.dev_show(&panel, window, cx));
            }
            Err(_) => {}
        }
    }

    fn open_settings(&mut self, cx: &mut Context<Self>) {
        let State::Ready(shell) = &self.state else {
            return;
        };
        let email: SharedString = shell.read(cx).account_email().into();
        let settings_url = self
            .config
            .base_url
            .join("/settings")
            .map(|url| url.to_string())
            .unwrap_or_default();
        let weak = cx.entity().downgrade();
        let handle = self.window;
        cx.defer(move |cx| {
            let account = crate::settings_view::AccountInfo {
                email,
                settings_url,
                on_sign_out: std::rc::Rc::new(move |_, cx| {
                    _ = weak.update(cx, |this, cx| this.sign_out(None, cx));
                }),
            };
            _ = handle.update(cx, |_, window, cx| {
                crate::settings_view::open(account, window, cx)
            });
        });
    }

    fn render_gate(&self, p: Palette, cx: &mut Context<Self>) -> AnyElement {
        let (title, body, action): (&str, Option<SharedString>, Option<(&str, bool)>) = match &self.state {
            State::Starting | State::Loading => ("読み込んでいます…", None, None),
            State::SignedOut { notice } => (
                "Deni AI にサインイン",
                Some(notice.clone().unwrap_or_else(|| {
                    "ブラウザが開きます。Deni AI のアカウントで承認すると、このアプリに戻ります。".into()
                })),
                Some(("ブラウザでサインイン", true)),
            ),
            State::SigningIn => (
                "ブラウザで続けてください",
                Some("承認が終わると自動で戻ります。ブラウザを閉じてしまった場合は、もう一度お試しください。".into()),
                Some(("もう一度ブラウザを開く", true)),
            ),
            State::Failed(message) => ("問題が発生しました", Some(message.clone()), Some(("再読み込み", false))),
            State::Misconfigured(message) => ("設定が足りません", Some(message.clone()), None),
            State::Ready(_) => unreachable!("the shell renders itself"),
        };
        let signed_out = matches!(self.state, State::SignedOut { .. } | State::SigningIn);

        v_flex()
            .size_full()
            .child(TitleBar::new().bg(p.sidebar).border_color(p.sidebar))
            .child(
                v_flex()
                    .flex_1()
                    .items_center()
                    .justify_center()
                    .p_8()
                    .child(
                        v_flex()
                            .w(px(420.))
                            .p_8()
                            .gap_4()
                            .rounded(radius::SHEET)
                            .bg(p.background)
                            .shadow(p.shadow_md())
                            .child(
                                h_flex()
                                    .gap_2()
                                    .child(
                                        svg()
                                            .path(crate::LOGO_PATH)
                                            .size_6()
                                            .text_color(p.foreground),
                                    )
                                    .child(
                                        div().text_size(px(15.)).font_semibold().child("Deni AI"),
                                    ),
                            )
                            .child(
                                div()
                                    .text_size(px(22.))
                                    .line_height(px(30.))
                                    .font_semibold()
                                    .child(title),
                            )
                            .children(body.map(|body| {
                                div()
                                    .text_sm()
                                    .line_height(px(20.))
                                    .text_color(p.muted_foreground)
                                    .child(body)
                            }))
                            .children(action.map(|(label, primary)| {
                                h_flex()
                                    .id("gate-action")
                                    .h_9()
                                    .px_4()
                                    .gap_2()
                                    .justify_center()
                                    .rounded(radius::BUTTON)
                                    .text_sm()
                                    .line_height(px(20.))
                                    .font_medium()
                                    .cursor_pointer()
                                    .map(|this| {
                                        if primary {
                                            this.bg(p.primary).text_color(p.primary_foreground)
                                        } else {
                                            this.border_1().border_color(p.border)
                                        }
                                    })
                                    .when(signed_out, |this| {
                                        this.child(Icon::new(Lucide::Globe).size_4())
                                    })
                                    .child(label)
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
                                    div()
                                        .id("gate-sign-out")
                                        .text_sm()
                                        .text_color(p.muted_foreground)
                                        .cursor_pointer()
                                        .child("別のアカウントでサインイン")
                                        .on_click(
                                            cx.listener(|this, _, _, cx| this.sign_out(None, cx)),
                                        ),
                                )
                            })
                            .child(
                                div()
                                    .text_xs()
                                    .line_height(px(16.))
                                    .text_color(p.muted_foreground)
                                    .child(format!(
                                        "接続先: {}",
                                        self.config.base_url.origin().ascii_serialization()
                                    )),
                            ),
                    ),
            )
            .into_any_element()
    }
}

impl Render for DeniApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
