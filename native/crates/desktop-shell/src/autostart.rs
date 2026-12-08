//! Launch at login. Matches the Tauri app (`tauri-plugin-autostart`): the login
//! item is named after the product (`HKCU\Software\Microsoft\Windows\
//! CurrentVersion\Run\Deni AI` on Windows, which the MSI removes on uninstall,
//! see `src-tauri/windows/autostart-cleanup.wxs`) and starts the app with
//! `--autostart`, which tells it to start quietly in the tray.

use auto_launch::{AutoLaunch, AutoLaunchBuilder, MacOSLaunchMode, WindowsEnableMode};

use crate::Flavor;

/// Passed by the OS login item.
pub const AUTOSTART_ARG: &str = "--autostart";

/// Whether this process was started by the login item.
pub fn launched_by_autostart() -> bool {
    std::env::args().any(|arg| arg == AUTOSTART_ARG)
}

#[derive(Debug, thiserror::Error)]
#[error("launch at login: {0}")]
pub struct AutostartError(String);

pub struct Autostart {
    inner: AutoLaunch,
}

impl Autostart {
    /// For the running executable.
    pub fn new(flavor: Flavor) -> Result<Self, AutostartError> {
        let exe = std::env::current_exe().map_err(|error| AutostartError(error.to_string()))?;
        Self::with_path(flavor, &exe.to_string_lossy())
    }

    pub fn with_path(flavor: Flavor, app_path: &str) -> Result<Self, AutostartError> {
        let inner = AutoLaunchBuilder::new()
            .set_app_name(flavor.product_name())
            .set_app_path(app_path)
            .set_args(&[AUTOSTART_ARG])
            // The current user only, like the Tauri app; never asks for admin.
            .set_windows_enable_mode(WindowsEnableMode::CurrentUser)
            .set_macos_launch_mode(MacOSLaunchMode::LaunchAgent)
            .build()
            .map_err(|error| AutostartError(error.to_string()))?;
        Ok(Self { inner })
    }

    pub fn is_enabled(&self) -> bool {
        self.inner.is_enabled().unwrap_or(false)
    }

    /// Turns the login item on or off and returns the state the OS ended up in.
    pub fn set_enabled(&self, enabled: bool) -> Result<bool, AutostartError> {
        let result = if enabled {
            self.inner.enable()
        } else {
            self.inner.disable()
        };
        result.map_err(|error| AutostartError(error.to_string()))?;
        Ok(self.is_enabled())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Writes to the real login items, so it only runs on request:
    /// `cargo test -p desktop-shell -- --ignored autostart`.
    #[test]
    #[ignore]
    fn autostart_toggles_a_test_entry() {
        // A throwaway flavor name would be better; use the canary product and
        // restore its previous state afterwards.
        let autostart =
            Autostart::with_path(Flavor::Canary, "C:\\nonexistent\\deni-ai.exe").unwrap();
        let before = autostart.is_enabled();
        assert!(autostart.set_enabled(true).unwrap());
        assert!(!autostart.set_enabled(false).unwrap());
        autostart.set_enabled(before).unwrap();
    }
}
