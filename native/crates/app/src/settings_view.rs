//! The settings dialog (Ctrl+,): appearance, desktop behaviour, updates and
//! the account. Everything the web app already manages (plan, billing, API
//! keys, security) opens in the browser instead.

use std::rc::Rc;

use desktop_shell::settings::{Channel, ThemePreference, default_shortcut};
use gpui_kit::component::{StyledExt as _, WindowExt as _, h_flex, switch::Switch, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::aizome::{Palette, radius};
use crate::desktop::{self, Desktop, UpdateStatus};

/// Signs out from the settings dialog.
pub type SignOut = Rc<dyn Fn(&mut Window, &mut App)>;

pub struct AccountInfo {
    pub email: SharedString,
    pub settings_url: String,
    pub on_sign_out: SignOut,
}

fn section(title: &'static str, p: Palette) -> Div {
    v_flex().gap_1().child(
        div()
            .pb_1()
            .text_xs()
            .line_height(px(16.))
            .font_medium()
            .text_color(p.muted_foreground)
            .child(title),
    )
}

fn row(
    label: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    p: Palette,
) -> impl IntoElement {
    h_flex()
        .gap_4()
        .py_2()
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .child(
                    div()
                        .text_sm()
                        .line_height(px(20.))
                        .text_color(p.foreground)
                        .child(label.into()),
                )
                .children(description.map(|description| {
                    div()
                        .text_xs()
                        .line_height(px(16.))
                        .text_color(p.muted_foreground)
                        .child(description)
                })),
        )
        .child(control)
}

fn segmented<T: Copy + PartialEq + 'static>(
    id: &'static str,
    options: &[(T, &'static str)],
    current: T,
    on_select: impl Fn(T, &mut App) + 'static,
    p: Palette,
) -> impl IntoElement {
    let on_select = Rc::new(on_select);
    h_flex()
        .p_0p5()
        .gap_0p5()
        .rounded(radius::BUTTON)
        .bg(p.muted)
        .children(options.iter().enumerate().map(|(index, (value, label))| {
            let value = *value;
            let selected = value == current;
            let on_select = on_select.clone();
            div()
                .id(ElementId::Name(format!("{id}-{index}").into()))
                .px_3()
                .py_1()
                .rounded(px(8.))
                .text_sm()
                .line_height(px(20.))
                .cursor_pointer()
                .map(|this| {
                    if selected {
                        this.bg(p.background)
                            .text_color(p.foreground)
                            .shadow(p.shadow_xs())
                    } else {
                        this.text_color(p.muted_foreground)
                    }
                })
                .child(*label)
                .on_click(move |_, _, cx| on_select(value, cx))
        }))
}

fn button(
    id: &'static str,
    label: impl Into<SharedString>,
    primary: bool,
    p: Palette,
) -> Stateful<Div> {
    h_flex()
        .id(id)
        .h_8()
        .px_3()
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
                this.border_1()
                    .border_color(p.border)
                    .text_color(p.foreground)
                    .hover(|style| style.bg(p.accent))
            }
        })
        .child(label.into())
}

pub fn open(account: AccountInfo, window: &mut Window, cx: &mut App) {
    desktop::reset_update_status(cx);
    let account = Rc::new(account);
    window.open_dialog(cx, move |dialog, _, cx| {
        let p = Palette::current(cx);
        let Some(state) = cx.try_global::<Desktop>() else {
            return dialog.title("設定");
        };
        let settings = state.settings.clone();
        let update = state.update.clone();
        let shortcut_error = state.shortcut_error.clone();
        let account = account.clone();

        let appearance = section("外観", p).child(row(
            "テーマ",
            None,
            segmented(
                "theme",
                &[
                    (ThemePreference::System, "システム"),
                    (ThemePreference::Light, "ライト"),
                    (ThemePreference::Dark, "ダーク"),
                ],
                settings.theme,
                |theme, cx| desktop::update_settings(cx, |settings| settings.theme = theme),
                p,
            ),
            p,
        ));

        let shortcut_label: SharedString = settings
            .global_shortcut
            .clone()
            .unwrap_or_else(|| default_shortcut().to_string())
            .into();
        let desktop_section = section("デスクトップ", p)
            .child(row(
                "ログイン時に起動",
                None,
                Switch::new("launch-at-login")
                    .checked(settings.launch_at_login)
                    .on_click(|checked, _, cx| {
                        let checked = *checked;
                        desktop::update_settings(cx, |settings| settings.launch_at_login = checked)
                    }),
                p,
            ))
            .child(row(
                "閉じたらトレイに格納",
                Some("ウィンドウを閉じてもアプリは終了せず、トレイから開けます。".into()),
                Switch::new("close-to-tray")
                    .checked(settings.close_to_tray)
                    .on_click(|checked, _, cx| {
                        let checked = *checked;
                        desktop::update_settings(cx, |settings| settings.close_to_tray = checked)
                    }),
                p,
            ))
            .child(row(
                "グローバルショートカット",
                Some(match &shortcut_error {
                    Some(error) => {
                        format!("{shortcut_label} を登録できませんでした（{error}）").into()
                    }
                    None => {
                        format!("{shortcut_label} でどこからでもウィンドウを開閉します。").into()
                    }
                }),
                Switch::new("global-shortcut")
                    .checked(settings.global_shortcut.is_some())
                    .on_click(|checked, _, cx| {
                        let checked = *checked;
                        desktop::update_settings(cx, |settings| {
                            settings.global_shortcut =
                                checked.then(|| default_shortcut().to_string())
                        })
                    }),
                p,
            ))
            .child(row(
                "返信の通知",
                Some("ウィンドウが裏にあるとき、返信が届いたら通知します。".into()),
                Switch::new("notifications")
                    .checked(settings.notifications)
                    .on_click(|checked, _, cx| {
                        let checked = *checked;
                        desktop::update_settings(cx, |settings| settings.notifications = checked)
                    }),
                p,
            ));

        let status: SharedString = match &update {
            UpdateStatus::Idle => format!("バージョン {}", env!("CARGO_PKG_VERSION")).into(),
            UpdateStatus::Checking => "確認しています…".into(),
            UpdateStatus::UpToDate => format!("最新です（{}）", env!("CARGO_PKG_VERSION")).into(),
            UpdateStatus::Available(info) => {
                format!("バージョン {} があります", info.version).into()
            }
            UpdateStatus::Downloading => "ダウンロードしています…".into(),
            UpdateStatus::Failed(error) => format!("確認できませんでした（{error}）").into(),
        };
        let available = matches!(update, UpdateStatus::Available(_));
        let busy = matches!(update, UpdateStatus::Checking | UpdateStatus::Downloading);
        let updates = section("更新", p)
            .child(row(
                "チャネル",
                Some("カナリアは新しい機能を早く試せる代わりに、不安定なことがあります。".into()),
                segmented(
                    "channel",
                    &[(Channel::Stable, "安定版"), (Channel::Canary, "カナリア")],
                    settings.update_channel,
                    |channel, cx| {
                        desktop::update_settings(cx, |settings| settings.update_channel = channel)
                    },
                    p,
                ),
                p,
            ))
            .child(row(
                status,
                None,
                h_flex()
                    .gap_2()
                    .when(available, |this| {
                        this.child(
                            button("install-update", "ダウンロードしてインストール", true, p)
                                .on_click(|_, _, cx| desktop::install_update(cx)),
                        )
                    })
                    .when(!available && !busy, |this| {
                        this.child(
                            button("check-update", "更新を確認", false, p)
                                .on_click(|_, _, cx| desktop::check_for_updates(true, cx)),
                        )
                    }),
                p,
            ));

        let settings_url = account.settings_url.clone();
        let sign_out = account.on_sign_out.clone();
        let account_section = section("アカウント", p).child(row(
            account.email.clone(),
            Some("プラン、請求、API キー、セキュリティの設定は Web で行います。".into()),
            h_flex()
                .gap_2()
                .child(
                    button("open-web-settings", "Web の設定を開く", false, p)
                        .on_click(move |_, _, cx| cx.open_url(&settings_url)),
                )
                .child(
                    button("settings-sign-out", "サインアウト", false, p).on_click(
                        move |_, window, cx| {
                            window.close_dialog(cx);
                            sign_out(window, cx);
                        },
                    ),
                ),
            p,
        ));

        dialog.title("設定").w(px(600.)).child(
            v_flex()
                .id("settings-body")
                .gap_5()
                .max_h(px(560.))
                .overflow_y_scroll()
                .child(appearance)
                .child(desktop_section)
                .child(updates)
                .child(account_section),
        )
    });
}
