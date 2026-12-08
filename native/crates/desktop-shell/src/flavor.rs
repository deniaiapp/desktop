//! Stable and canary builds install side by side, so every OS-visible name
//! (bundle id, product name, config folder, login item, single-instance pipe)
//! comes from the flavor. The values match the Tauri app's `tauri.conf.json`
//! and `tauri.canary.conf.json`, so updates carry settings and login items over.

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Flavor {
    Stable,
    Canary,
}

impl Flavor {
    /// Bundle identifier, also the config folder name.
    pub fn identifier(self) -> &'static str {
        match self {
            Self::Stable => "app.deniai.desktop",
            Self::Canary => "app.deniai.desktop.canary",
        }
    }

    /// Product name: window title, tray tooltip and the login item's name
    /// (`HKCU\...\Run` value on Windows, removed by the MSI on uninstall).
    pub fn product_name(self) -> &'static str {
        match self {
            Self::Stable => "Deni AI",
            Self::Canary => "Deni AI Canary",
        }
    }
}
