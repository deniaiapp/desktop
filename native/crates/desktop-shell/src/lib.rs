//! OS integration for the native Deni AI Desktop, kept free of GPUI so it can
//! be tested on its own: settings and window state on disk, the tray icon and
//! its menu, a global shortcut, launch at login, single-instance activation,
//! notifications, and the updater.
//!
//! # Threading
//!
//! - [`tray::Tray`] and [`hotkey::GlobalShortcut`] must be created **on the main
//!   thread**, the one that runs the platform event loop (GPUI's thread: on
//!   Windows the tray window and `WM_HOTKEY` are delivered through its Win32
//!   message loop; on macOS AppKit requires the main thread). Both are `!Send`.
//!   Their events arrive on global channels; call `poll()` from the UI thread,
//!   e.g. on a 100 ms GPUI timer.
//! - Everything else ([`settings`], [`autostart`], [`single_instance`],
//!   [`notify`], [`updater`]) can be used from any thread. Network calls in
//!   [`updater`] are async (tokio + reqwest); run them on the app's I/O runtime.

pub mod autostart;
pub mod flavor;
pub mod hotkey;
mod icon;
pub mod notify;
pub mod settings;
pub mod single_instance;
pub mod tray;
pub mod updater;
pub mod window;

pub use flavor::Flavor;

/// reqwest is built without its bundled crypto provider (aws-lc, whose C
/// build takes about a minute and a half); rustls' ring provider is installed
/// once before the first client instead.
pub(crate) fn install_crypto_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Fails only when another provider is already installed, which is fine.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
