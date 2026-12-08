//! The tray icon and its menu. Create it on the main thread (see the crate
//! docs) and call [`Tray::poll`] from the UI thread to receive [`TrayEvent`]s.

use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::Flavor;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// 「Deni AI を開く」.
    Open,
    /// 「新しいチャット」.
    NewChat,
    /// 「ログイン時に起動」 was toggled; the value is the new checked state.
    ToggleLaunchAtLogin(bool),
    /// 「終了」.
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

pub struct Tray {
    _icon: TrayIcon,
    launch_at_login: CheckMenuItem,
}

impl Tray {
    /// Creates the tray icon. Main thread only.
    pub fn new(flavor: Flavor, launch_at_login: bool) -> Result<Self, TrayError> {
        let menu = Menu::new();
        let launch_item = CheckMenuItem::with_id(
            ID_LAUNCH_AT_LOGIN,
            "ログイン時に起動",
            true,
            launch_at_login,
            None,
        );
        let menu_error = |error: tray_icon::menu::Error| TrayError::Menu(error.to_string());
        menu.append(&MenuItem::with_id(
            ID_OPEN,
            format!("{} を開く", flavor.product_name()),
            true,
            None,
        ))
        .map_err(menu_error)?;
        menu.append(&MenuItem::with_id(
            ID_NEW_CHAT,
            "新しいチャット",
            true,
            None,
        ))
        .map_err(menu_error)?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(menu_error)?;
        menu.append(&launch_item).map_err(menu_error)?;
        menu.append(&PredefinedMenuItem::separator())
            .map_err(menu_error)?;
        menu.append(&MenuItem::with_id(ID_QUIT, "終了", true, None))
            .map_err(menu_error)?;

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
            launch_at_login: launch_item,
        })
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
