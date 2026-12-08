//! Best-effort desktop notifications (Windows toasts, macOS Notification
//! Center, freedesktop on Linux) through `notify-rust`. Failures are returned,
//! never panics; callers usually ignore them.
//!
//! On Windows, toasts are attributed to an AppUserModelID. Until the installer
//! registers one for Deni AI, notify-rust falls back to PowerShell's, so the
//! toast shows "Windows PowerShell" as the source. TODO: register
//! `app.deniai.desktop` as the AUMID on the Start menu shortcut and pass it.

use crate::Flavor;

#[derive(Debug, thiserror::Error)]
#[error("notification: {0}")]
pub struct NotifyError(String);

pub fn notify(flavor: Flavor, title: &str, body: &str) -> Result<(), NotifyError> {
    let mut notification = notify_rust::Notification::new();
    notification
        .appname(flavor.product_name())
        .summary(title)
        .body(body);
    notification
        .show()
        .map(|_| ())
        .map_err(|error| NotifyError(error.to_string()))
}
