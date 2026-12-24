//! The tray icon and its menu. Create it on the main thread (see the crate
//! docs) and call [`Tray::poll`] from the UI thread to receive [`TrayEvent`]s.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Flavor;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    Open,
    NewChat,
    /// "Launch at login" was toggled; the value is the new checked state.
    ToggleLaunchAtLogin(bool),
    Quit,
    /// A left click (or double click on Windows) on the icon itself.
    IconClicked,
}

#[derive(Debug, thiserror::Error)]
pub enum TrayError {
    #[error("tray menu: {0}")]
    Menu(String),
    #[error("tray icon: {0}")]
    Icon(String),
}

const ID_OPEN: &str = "deni.open";
const ID_NEW_CHAT: &str = "deni.new-chat";
const ID_LAUNCH_AT_LOGIN: &str = "deni.launch-at-login";
const ID_QUIT: &str = "deni.quit";
const ICON_SIZE: u32 = 32;

/// The texts of the menu, in the app's language.
#[derive(Clone, Debug)]
pub struct TrayLabels {
    pub open: String,
    pub new_chat: String,
    pub launch_at_login: String,
    pub quit: String,
}

pub struct Tray {
    _icon: TrayIcon,
    open: MenuItem,
    new_chat: MenuItem,
    quit: MenuItem,
    launch_at_login: CheckMenuItem,
}

impl Tray {
    /// Creates the tray icon. Main thread only.
    pub fn new(
        flavor: Flavor,
        labels: &TrayLabels,
        launch_at_login: bool,
    ) -> Result<Self, TrayError> {
        let menu = Menu::new();
        let launch_item = CheckMenuItem::with_id(
            ID_LAUNCH_AT_LOGIN,
            &labels.launch_at_login,
            true,
            launch_at_login,
            None,
        );
        let menu_error = |error: tray_icon::menu::Error| TrayError::Menu(error.to_string());
        let open = MenuItem::with_id(ID_OPEN, &labels.open, true, None);
        let new_chat = MenuItem::with_id(ID_NEW_CHAT, &labels.new_chat, true, None);
        let quit = MenuItem::with_id(ID_QUIT, &labels.quit, true, None);
        menu.append(&open).map_err(menu_error)?;
        menu.append(&new_chat).map_err(menu_error)?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(menu_error)?;
        menu.append(&launch_item).map_err(menu_error)?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(menu_error)?;
        menu.append(&quit).map_err(menu_error)?;

        let icon = Icon::from_rgba(crate::icon::rgba(ICON_SIZE), ICON_SIZE, ICON_SIZE)
            .map_err(|error| TrayError::Icon(error.to_string()))?;
        let tray = TrayIconBuilder::new()
            .with_id("deni.tray")
            .with_tooltip(flavor.product_name())
            .with_icon(icon)
            .with_menu(Box::new(menu))
            // Left click opens the window; the menu is on the right button.
            .with_menu_on_left_click(false)
            .build()
            .map_err(|error| TrayError::Icon(error.to_string()))?;
        Ok(Self {
            _icon: tray,
            open,
            new_chat,
            quit,
            launch_at_login: launch_item,
        })
    }

    /// After the app's language changed.
    pub fn set_labels(&self, labels: &TrayLabels) {
        self.open.set_text(&labels.open);
        self.new_chat.set_text(&labels.new_chat);
        self.launch_at_login.set_text(&labels.launch_at_login);
        self.quit.set_text(&labels.quit);
    }

    /// Keeps the check mark in sync when the setting changes elsewhere.
    pub fn set_launch_at_login(&self, enabled: bool) {
        self.launch_at_login.set_checked(enabled);
    }

    /// Events since the last call, oldest first.
    pub fn poll(&self) -> Vec<TrayEvent> {
        let mut events = Vec::new();
        while let Ok(event) = MenuEvent::receiver().try_recv() {
            match event.id.as_ref() {
                ID_OPEN => events.push(TrayEvent::Open),
                ID_NEW_CHAT => events.push(TrayEvent::NewChat),
                ID_LAUNCH_AT_LOGIN => events.push(TrayEvent::ToggleLaunchAtLogin(
                    self.launch_at_login.is_checked(),
                )),
                ID_QUIT => events.push(TrayEvent::Quit),
                _ => {}
            }
        }
        while let Ok(event) = TrayIconEvent::receiver().try_recv() {
            match event {
                TrayIconEvent::Click {
                    button: MouseButton::Left,
                    button_state: MouseButtonState::Up,
                    ..
                }
                | TrayIconEvent::DoubleClick {
                    button: MouseButton::Left,
                    ..
                } => events.push(TrayEvent::IconClicked),
                _ => {}
            }
        }
        events
    }
}
