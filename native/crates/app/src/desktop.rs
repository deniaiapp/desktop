//! OS integration, wired to the app: single instance, tray, global shortcut,
//! launch at login, window bounds, close to tray, reply notifications and
//! updates. State lives in the [`Desktop`] global; tray and shortcut are
//! created and polled on the main (UI) thread, as `desktop-shell` requires.

use std::path::PathBuf;
use std::time::Duration;

use desktop_shell::Flavor;
use desktop_shell::autostart::Autostart;
use desktop_shell::hotkey::{GlobalShortcut, ShortcutError};
use desktop_shell::settings::{
    DesktopSettings, SettingsStore, ThemePreference, ThemePreset, WindowState,
};
use desktop_shell::single_instance::{self, Instance, SingleInstanceError};
use desktop_shell::tray::{Tray, TrayEvent, TrayLabels};
use desktop_shell::updater::{self, UpdateInfo};
use gpui_kit::component::ThemeMode;
use gpui_kit::*;

use crate::config::Config;
use crate::i18n::{tr, trf};
use crate::runtime::io;
use crate::shell::NewChat;

/// Check for updates this often (and once shortly after launch).
const UPDATE_INTERVAL: Duration = Duration::from_secs(6 * 60 * 60);
/// Checklists whose ticks are remembered.
const MAX_CHECKLISTS: usize = 200;
const FIRST_UPDATE_CHECK: Duration = Duration::from_secs(15);

#[derive(Clone, Debug)]
pub enum UpdateStatus {
    Idle,
    Checking,
    UpToDate,
    Available(UpdateInfo),
    Downloading,
    Failed(String),
}

pub struct Desktop {
    pub flavor: Flavor,
    store: Option<SettingsStore>,
    pub settings: DesktopSettings,
    autostart: Option<Autostart>,
    tray: Option<Tray>,
    shortcut: Option<GlobalShortcut>,
    instance: Option<Instance>,
    window: Option<AnyWindowHandle>,
    pub update: UpdateStatus,
    /// Set when the shortcut could not be registered (taken by another app).
    pub shortcut_error: Option<String>,
}

impl Global for Desktop {}

/// Canary builds are compiled with `DENI_AI_CHANNEL=canary`.
pub fn flavor() -> Flavor {
    match option_env!("DENI_AI_CHANNEL") {
        Some("canary") => Flavor::Canary,
        _ => Flavor::Stable,
    }
}

fn tray_labels() -> TrayLabels {
    TrayLabels {
        open: trf("Open {name}", &[("name", flavor().product_name())]).into(),
        new_chat: tr("New Chat").into(),
        launch_at_login: tr("Launch at login").into(),
        quit: tr("Quit").into(),
    }
}

fn shortcut_error_text(error: &ShortcutError) -> String {
    match error {
        ShortcutError::InUse => tr("another app uses it").into(),
        other => other.to_string(),
    }
}

/// Becomes the only instance, or hands the launch to the running one and
/// exits. Call before the app starts.
pub fn single_instance_or_exit() -> Option<Instance> {
    let profile = Config::from_env().profile;
    let args = std::env::args().skip(1).collect();
    match single_instance::acquire(flavor(), profile.as_deref(), args) {
        Ok(instance) => Some(instance),
        Err(SingleInstanceError::AlreadyRunning) => std::process::exit(0),
        Err(error) => {
            eprintln!("[deni-ai] single instance unavailable: {error}");
            None
        }
    }
}

/// Loads settings and starts the tray, shortcut and polling. Call on the
/// main thread inside `application().run`, before opening the window.
pub fn init(instance: Option<Instance>, cx: &mut App) {
    let flavor = flavor();
    let store = SettingsStore::for_flavor(flavor);
    let settings = store
        .as_ref()
        .map(SettingsStore::load_settings)
        .unwrap_or_default();
    let autostart = Autostart::new(flavor).ok();
    // The OS is the source of truth for launch at login (the MSI or the user
    // may have changed it).
    let mut settings = settings;
    if let Some(autostart) = &autostart {
        settings.launch_at_login = autostart.is_enabled();
    }
    crate::i18n::set_language(settings.language);
    let tray = Tray::new(flavor, &tray_labels(), settings.launch_at_login)
        .map_err(|error| eprintln!("[deni-ai] tray unavailable: {error}"))
        .ok();
    let mut shortcut = GlobalShortcut::new().ok();
    let mut shortcut_error = None;
    if let Some(shortcut) = shortcut.as_mut()
        && let Err(error) = shortcut.set(settings.global_shortcut.as_deref())
    {
        shortcut_error = Some(shortcut_error_text(&error));
    }
    cx.set_global(Desktop {
        flavor,
        store,
        settings,
        autostart,
        tray,
        shortcut,
        instance,
        window: None,
        update: UpdateStatus::Idle,
        shortcut_error,
    });

    cx.spawn(async move |cx| {
        loop {
            cx.background_executor()
                .timer(Duration::from_millis(100))
                .await;
            cx.update(poll);
        }
    })
    .detach();

    if !cfg!(debug_assertions) {
        cx.spawn(async move |cx| {
            cx.background_executor().timer(FIRST_UPDATE_CHECK).await;
            loop {
                cx.update(|cx| check_for_updates(false, cx));
                cx.background_executor().timer(UPDATE_INTERVAL).await;
            }
        })
        .detach();
    }
}

/// The theme the settings ask for; `None` follows the OS.
pub fn theme_mode(cx: &App) -> Option<ThemeMode> {
    match cx.try_global::<Desktop>()?.settings.theme {
        ThemePreference::System => None,
        ThemePreference::Light => Some(ThemeMode::Light),
        ThemePreference::Dark => Some(ThemeMode::Dark),
    }
}

pub fn theme_preset(cx: &App) -> ThemePreset {
    cx.try_global::<Desktop>()
        .map(|desktop| desktop.settings.theme_preset)
        .unwrap_or_default()
}

/// The settings, or the defaults before [`init`] ran.
pub fn settings(cx: &App) -> DesktopSettings {
    cx.try_global::<Desktop>()
        .map(|desktop| desktop.settings.clone())
        .unwrap_or_default()
}

/// The saved window bounds, if any.
pub fn initial_bounds(cx: &App) -> Option<WindowBounds> {
    let state = cx
        .try_global::<Desktop>()?
        .store
        .as_ref()?
        .load_window_state()?;
    let bounds = Bounds {
        origin: point(px(state.x), px(state.y)),
        size: size(px(state.width), px(state.height)),
    };
    Some(if state.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    })
}

/// Remembers the main window: closing hides it to the tray (when enabled)
/// and otherwise quits; bounds are saved when they change.
pub fn attach_window(window: &mut Window, cx: &mut App) {
    let handle = window.window_handle();
    if let Some(desktop) = desktop_mut(cx) {
        desktop.window = Some(handle);
    }
    window.on_window_should_close(cx, |window, cx| {
        save_bounds(window, cx);
        let to_tray = cx
            .try_global::<Desktop>()
            .is_some_and(|desktop| desktop.settings.close_to_tray && desktop.tray.is_some());
        if to_tray {
            desktop_shell::window::set_visible(window, false);
            false
        } else {
            cx.quit();
            true
        }
    });
}

pub fn save_bounds(window: &Window, cx: &App) {
    let Some(store) = cx
        .try_global::<Desktop>()
        .and_then(|desktop| desktop.store.clone())
    else {
        return;
    };
    let (bounds, maximized) = match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (bounds, false),
        WindowBounds::Maximized(bounds) | WindowBounds::Fullscreen(bounds) => (bounds, true),
    };
    let state = WindowState {
        x: bounds.origin.x.as_f32(),
        y: bounds.origin.y.as_f32(),
        width: bounds.size.width.as_f32(),
        height: bounds.size.height.as_f32(),
        maximized,
    };
    let _ = store.save_window_state(&state);
}

fn desktop_mut(cx: &mut App) -> Option<&mut Desktop> {
    if cx.has_global::<Desktop>() {
        Some(cx.global_mut::<Desktop>())
    } else {
        None
    }
}

fn window(cx: &App) -> Option<AnyWindowHandle> {
    cx.try_global::<Desktop>()?.window
}

pub fn show_window(cx: &mut App) {
    if let Some(handle) = window(cx) {
        let _ = handle.update(cx, |_, window, _| {
            desktop_shell::window::set_visible(window, true);
            window.activate_window();
        });
    }
}

/// The global shortcut: bring the window forward, or put it away when it is
/// already in front.
fn toggle_window(cx: &mut App) {
    let Some(handle) = window(cx) else { return };
    let close_to_tray = cx
        .try_global::<Desktop>()
        .is_some_and(|desktop| desktop.settings.close_to_tray && desktop.tray.is_some());
    let _ = handle.update(cx, |_, window, _| {
        let visible = desktop_shell::window::is_visible(window);
        if visible && window.is_window_active() {
            if close_to_tray {
                desktop_shell::window::set_visible(window, false);
            } else {
                window.minimize_window();
            }
        } else {
            desktop_shell::window::set_visible(window, true);
            window.activate_window();
        }
    });
}

fn poll(cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    let tray_events = desktop.tray.as_ref().map(Tray::poll).unwrap_or_default();
    let pressed = desktop.shortcut.as_ref().is_some_and(GlobalShortcut::poll);
    let activations = desktop
        .instance
        .as_ref()
        .map(Instance::poll)
        .unwrap_or_default();

    for event in tray_events {
        match event {
            TrayEvent::Open | TrayEvent::IconClicked => show_window(cx),
            TrayEvent::NewChat => {
                show_window(cx);
                if let Some(handle) = window(cx) {
                    let _ = handle.update(cx, |_, window, cx| {
                        window.dispatch_action(Box::new(NewChat), cx)
                    });
                }
            }
            TrayEvent::ToggleLaunchAtLogin(enabled) => {
                update_settings(cx, |settings| settings.launch_at_login = enabled)
            }
            TrayEvent::Quit => cx.quit(),
        }
    }
    if pressed {
        toggle_window(cx);
    }
    if !activations.is_empty() {
        show_window(cx);
    }
}

/// The saved ticks of an answer's checklist.
pub fn checklist(key: &str, cx: &App) -> Option<Vec<bool>> {
    let store = cx.try_global::<Desktop>()?.store.as_ref()?;
    let mut lists = store.load_checklists();
    let at = lists.iter().position(|(known, _)| known == key)?;
    Some(lists.swap_remove(at).1)
}

/// Keeps the ticks of a checklist on this computer, as the web keeps them in
/// the browser.
pub fn save_checklist(key: &str, checked: &[bool], cx: &App) {
    let Some(store) = cx
        .try_global::<Desktop>()
        .and_then(|desktop| desktop.store.as_ref())
    else {
        return;
    };
    let mut lists = store.load_checklists();
    lists.retain(|(known, _)| known != key);
    lists.push((key.into(), checked.into()));
    // The oldest go first.
    let extra = lists.len().saturating_sub(MAX_CHECKLISTS);
    lists.drain(..extra);
    let _ = store.save_checklists(&lists);
}

/// Changes settings, saves them, and applies the side effects (launch at
/// login, shortcut, tray check, theme).
pub fn update_settings(cx: &mut App, edit: impl FnOnce(&mut DesktopSettings)) {
    let Some(desktop) = desktop_mut(cx) else {
        return;
    };
    let before = desktop.settings.clone();
    edit(&mut desktop.settings);
    let after = desktop.settings.clone();

    if before.launch_at_login != after.launch_at_login {
        if let Some(autostart) = &desktop.autostart
            && let Err(error) = autostart.set_enabled(after.launch_at_login)
        {
            eprintln!("[deni-ai] launch at login: {error}");
            desktop.settings.launch_at_login = autostart.is_enabled();
        }
        if let Some(tray) = &desktop.tray {
            tray.set_launch_at_login(desktop.settings.launch_at_login);
        }
    }
    if before.global_shortcut != after.global_shortcut
        && let Some(shortcut) = desktop.shortcut.as_mut()
    {
        desktop.shortcut_error = shortcut
            .set(after.global_shortcut.as_deref())
            .err()
            .map(|error| shortcut_error_text(&error));
    }
    if let Some(store) = &desktop.store {
        let _ = store.save_settings(&desktop.settings);
    }
    if before.language != after.language {
        crate::i18n::set_language(after.language);
        if let Some(tray) = desktop_mut(cx).and_then(|desktop| desktop.tray.as_ref()) {
            tray.set_labels(&tray_labels());
        }
    }
    if before.theme != after.theme || before.theme_preset != after.theme_preset {
        crate::theme::apply(after.theme_preset, None, cx);
    }
    cx.refresh_windows();
}

/// Tells the user an answer arrived while the window was in the background.
pub fn notify_reply(title: &str, cx: &mut App) {
    let Some(desktop) = cx.try_global::<Desktop>() else {
        return;
    };
    if !desktop.settings.notifications {
        return;
    }
    let flavor = desktop.flavor;
    let active = window(cx)
        .and_then(|handle| {
            handle
                .update(cx, |_, window, _| {
                    window.is_window_active() && desktop_shell::window::is_visible(window)
                })
                .ok()
        })
        .unwrap_or(false);
    if !active {
        let _ = desktop_shell::notify::notify(
            flavor,
            "Deni AI",
            &trf("A reply arrived in \"{title}\"", &[("title", title)]),
        );
    }
}

fn set_update(status: UpdateStatus, cx: &mut App) {
    if let Some(desktop) = desktop_mut(cx) {
        desktop.update = status;
    }
    cx.refresh_windows();
}

/// Checks the update feed. Versions before 1.0.0 in the feed are the Tauri
/// app's: the native app never offers them.
pub fn check_for_updates(manual: bool, cx: &mut App) {
    if cx.try_global::<Desktop>().is_none() {
        return;
    }
    if manual {
        set_update(UpdateStatus::Checking, cx);
    }
    let check = io(cx, async move {
        updater::check(flavor(), env!("CARGO_PKG_VERSION")).await
    });
    cx.spawn(async move |cx| {
        let result = check.await;
        cx.update(|cx| {
            let status = match result {
                Some(Ok(Some(info))) if info.version.major >= 1 => UpdateStatus::Available(info),
                Some(Ok(_)) => UpdateStatus::UpToDate,
                Some(Err(error)) => UpdateStatus::Failed(error.to_string()),
                None => UpdateStatus::Failed(tr("Interrupted").into()),
            };
            if manual || matches!(status, UpdateStatus::Available(_)) {
                set_update(status, cx);
            }
        });
    })
    .detach();
}

/// Downloads the update, verifies its signature and starts the installer,
/// then quits so it can replace the app.
pub fn install_update(cx: &mut App) {
    let Some(UpdateStatus::Available(info)) = cx
        .try_global::<Desktop>()
        .map(|desktop| desktop.update.clone())
    else {
        return;
    };
    set_update(UpdateStatus::Downloading, cx);
    let dir: PathBuf = std::env::temp_dir().join("deni-ai-update");
    let download = io(cx, async move {
        std::fs::create_dir_all(&dir).map_err(|error| error.to_string())?;
        let path = updater::download_and_verify(&info, &dir)
            .await
            .map_err(|error| error.to_string())?;
        updater::install(&path).map_err(|error| error.to_string())
    });
    cx.spawn(async move |cx| {
        let result = download.await;
        cx.update(|cx| match result {
            Some(Ok(())) => cx.quit(),
            Some(Err(error)) => set_update(UpdateStatus::Failed(error), cx),
            None => set_update(UpdateStatus::Failed(tr("Interrupted").into()), cx),
        });
    })
    .detach();
}

pub fn reset_update_status(cx: &mut App) {
    if let Some(desktop) = desktop_mut(cx)
        && !matches!(desktop.update, UpdateStatus::Downloading)
    {
        desktop.update = UpdateStatus::Idle;
    }
}
