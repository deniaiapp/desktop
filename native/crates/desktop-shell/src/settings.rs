//! Desktop settings and the main window's last position, as JSON files in the
//! OS config folder (`%APPDATA%\app.deniai.desktop`, `~/Library/Application
//! Support/app.deniai.desktop`, `~/.config/app.deniai.desktop`; `.canary` for
//! canary). Every field has a default, so files from older or newer versions
//! load; a missing or corrupt file yields the defaults. Writes are atomic
//! (temporary file, then rename).

use std::fs;
use std::io;
use std::path::{Path, PathBuf};

use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};

use crate::Flavor;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ThemePreference {
    #[default]
    System,
    Light,
    Dark,
}

/// Which updater feed to follow (`/stable/latest.json` or `/canary/latest.json`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Channel {
    #[default]
    Stable,
    Canary,
}

impl Channel {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Canary => "canary",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct DesktopSettings {
    pub launch_at_login: bool,
    /// Closing the window hides it to the tray instead of quitting.
    pub close_to_tray: bool,
    /// Shows and hides the window from anywhere; `None` turns it off.
    pub global_shortcut: Option<String>,
    /// Notify when an answer finishes while the window is in the background.
    pub notifications: bool,
    pub theme: ThemePreference,
    pub update_channel: Channel,
}

/// `Ctrl+Shift+Space`, or `Cmd+Shift+Space` on macOS.
pub fn default_shortcut() -> &'static str {
    if cfg!(target_os = "macos") {
        "Cmd+Shift+Space"
    } else {
        "Ctrl+Shift+Space"
    }
}

impl Default for DesktopSettings {
    fn default() -> Self {
        Self {
            launch_at_login: false,
            close_to_tray: true,
            global_shortcut: Some(default_shortcut().to_string()),
            notifications: true,
            theme: ThemePreference::System,
            update_channel: Channel::Stable,
        }
    }
}

/// The main window's last bounds in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WindowState {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    #[serde(default)]
    pub maximized: bool,
}

const SETTINGS_FILE: &str = "settings.json";
const WINDOW_FILE: &str = "window-state.json";

#[derive(Clone, Debug)]
pub struct SettingsStore {
    dir: PathBuf,
}

impl SettingsStore {
    /// The store in the OS config folder for `flavor`. `None` when the OS has
    /// no config folder (should not happen on desktop platforms).
    pub fn for_flavor(flavor: Flavor) -> Option<Self> {
        dirs::config_dir().map(|base| Self::at(base.join(flavor.identifier())))
    }

    /// A store in an explicit folder (tests, portable mode).
    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn load_settings(&self) -> DesktopSettings {
        read_json(&self.dir.join(SETTINGS_FILE)).unwrap_or_default()
    }

    pub fn save_settings(&self, settings: &DesktopSettings) -> io::Result<()> {
        write_json_atomic(&self.dir, SETTINGS_FILE, settings)
    }

    pub fn load_window_state(&self) -> Option<WindowState> {
        read_json::<WindowState>(&self.dir.join(WINDOW_FILE))
            .filter(|state| state.width >= 200. && state.height >= 150.)
    }

    pub fn save_window_state(&self, state: &WindowState) -> io::Result<()> {
        write_json_atomic(&self.dir, WINDOW_FILE, state)
    }
}

fn read_json<T: DeserializeOwned>(path: &Path) -> Option<T> {
    let text = fs::read_to_string(path).ok()?;
    serde_json::from_str(&text).ok()
}

fn write_json_atomic<T: Serialize>(dir: &Path, name: &str, value: &T) -> io::Result<()> {
    fs::create_dir_all(dir)?;
    let json = serde_json::to_vec_pretty(value).map_err(io::Error::other)?;
    let temp = dir.join(format!(".{name}.tmp"));
    fs::write(&temp, json)?;
    fs::rename(&temp, dir.join(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_round_trip() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(dir.path().join("nested"));
        assert_eq!(store.load_settings(), DesktopSettings::default());

        let settings = DesktopSettings {
            launch_at_login: true,
            close_to_tray: false,
            global_shortcut: None,
            notifications: false,
            theme: ThemePreference::Dark,
            update_channel: Channel::Canary,
        };
        store.save_settings(&settings).unwrap();
        assert_eq!(store.load_settings(), settings);
        assert!(!dir.path().join("nested/.settings.json.tmp").exists());
    }

    #[test]
    fn corrupt_or_partial_files_fall_back_to_defaults() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(dir.path());
        fs::write(dir.path().join(SETTINGS_FILE), "{ not json").unwrap();
        assert_eq!(store.load_settings(), DesktopSettings::default());

        // Unknown fields are ignored and missing ones default.
        fs::write(
            dir.path().join(SETTINGS_FILE),
            r#"{ "theme": "light", "futureField": 1 }"#,
        )
        .unwrap();
        let loaded = store.load_settings();
        assert_eq!(loaded.theme, ThemePreference::Light);
        assert!(loaded.close_to_tray);
    }

    #[test]
    fn window_state_round_trip_and_rejects_tiny_windows() {
        let dir = tempfile::tempdir().unwrap();
        let store = SettingsStore::at(dir.path());
        assert_eq!(store.load_window_state(), None);
        let state = WindowState {
            x: 10.,
            y: 20.,
            width: 1180.,
            height: 780.,
            maximized: true,
        };
        store.save_window_state(&state).unwrap();
        assert_eq!(store.load_window_state(), Some(state));
        store
            .save_window_state(&WindowState {
                width: 10.,
                ..state
            })
            .unwrap();
        assert_eq!(store.load_window_state(), None);
    }
}
