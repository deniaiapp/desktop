//! What only the desktop app has: launch at login, the tray, the global
//! shortcut, notifications and updates.

use desktop_shell::settings::{Channel, DesktopSettings, default_shortcut};
use gpui_kit::component::{h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::desktop::{self, Desktop, UpdateStatus, update_settings};
use crate::i18n::{tr, trf};
use crate::palette::Palette;
use crate::ui::{self, ButtonExt as _, Choice, Kind, Scale};

fn toggle(
    id: &'static str,
    label: SharedString,
    description: Option<SharedString>,
    checked: bool,
    set: fn(&mut DesktopSettings, bool),
    p: Palette,
) -> impl IntoElement {
    let control = ui::switch(
        id,
        label.clone(),
        checked,
        false,
        move |checked, _, cx| update_settings(cx, |settings| set(settings, checked)),
        p,
    );
    ui::setting(label, description, control, p)
}

pub fn render(cx: &App) -> impl IntoElement {
    let p = Palette::current(cx);
    let settings = desktop::settings(cx);
    let (update, shortcut_error) = cx.try_global::<Desktop>().map_or_else(
        || (UpdateStatus::Idle, None),
        |desktop| (desktop.update.clone(), desktop.shortcut_error.clone()),
    );
    let version = env!("CARGO_PKG_VERSION");

    let shortcut = settings
        .global_shortcut
        .clone()
        .unwrap_or_else(|| default_shortcut().to_string());
    let window = v_flex()
        .gap_4()
        .child(toggle(
            "launch-at-login",
            tr("Launch at login"),
            None,
            settings.launch_at_login,
            |settings, on| settings.launch_at_login = on,
            p,
        ))
        .child(toggle(
            "close-to-tray",
            tr("Close to the tray"),
            Some(tr("Closing the window keeps the app running in the tray.")),
            settings.close_to_tray,
            |settings, on| settings.close_to_tray = on,
            p,
        ))
        .child(toggle(
            "global-shortcut",
            tr("Global shortcut"),
            Some(match shortcut_error {
                Some(error) => trf(
                    "{shortcut} could not be registered ({error})",
                    &[("shortcut", &shortcut), ("error", &error)],
                ),
                None => trf(
                    "{shortcut} shows and hides the window from anywhere.",
                    &[("shortcut", &shortcut)],
                ),
            }),
            settings.global_shortcut.is_some(),
            |settings, on| settings.global_shortcut = on.then(|| default_shortcut().to_string()),
            p,
        ));
    let notifications = toggle(
        "notifications",
        tr("Reply notifications"),
        Some(tr(
            "Tells you when an answer arrives while the window is in the background.",
        )),
        settings.notifications,
        |settings, on| settings.notifications = on,
        p,
    );

    let busy = matches!(update, UpdateStatus::Checking | UpdateStatus::Downloading);
    let available = matches!(update, UpdateStatus::Available(_));
    let status = match &update {
        UpdateStatus::Idle => trf("Version {version}", &[("version", version)]),
        UpdateStatus::Checking => tr("Checking for updates…"),
        UpdateStatus::UpToDate => trf("Up to date ({version})", &[("version", version)]),
        UpdateStatus::Available(info) => trf(
            "Version {version} is available",
            &[("version", &info.version.to_string())],
        ),
        UpdateStatus::Downloading => tr("Downloading the update…"),
        UpdateStatus::Failed(error) => {
            trf("Couldn't check for updates ({error})", &[("error", error)])
        }
    };
    let action = if available {
        ui::button(
            "install-update",
            Kind::Primary,
            Scale::Sm,
            None,
            tr("Download and install"),
            cx,
        )
        .on_click(|_, _, cx| desktop::install_update(cx))
    } else {
        ui::button(
            "check-update",
            Kind::Outline,
            Scale::Sm,
            None,
            tr("Check for updates"),
            cx,
        )
        .off(busy)
        .on_click(|_, _, cx| desktop::check_for_updates(true, cx))
    };
    let updates = v_flex()
        .gap_4()
        .child(ui::setting(
            tr("Channel"),
            Some(tr("Canary gets new features early and may be unstable.")),
            ui::select(
                "channel",
                tr("Channel"),
                144.,
                vec![
                    Choice::new(Channel::Stable, tr("Stable")),
                    Choice::new(Channel::Canary, tr("Canary")),
                ],
                &settings.update_channel,
                |channel, _, cx| {
                    update_settings(cx, |settings| settings.update_channel = channel);
                    desktop::reset_update_status(cx);
                },
                cx,
            ),
            p,
        ))
        .child(ui::setting(
            status,
            None,
            h_flex()
                .gap_2()
                .when(busy, |this| this.child(ui::spinner(16.)))
                .child(action),
            p,
        ));

    v_flex()
        .w_full()
        .child(ui::page_header(tr("Desktop app"), None, Vec::new(), p))
        .child(ui::page_section(true, tr("Window"), None, window, p))
        .child(ui::page_section(
            false,
            tr("Notifications"),
            None,
            notifications,
            p,
        ))
        .child(ui::page_section(false, tr("App updates"), None, updates, p))
}
