//! Best-effort desktop notifications (Windows toasts, macOS Notification
//! Center, freedesktop on Linux) through `notify-rust`. Failures are returned,
//! never panics; callers usually ignore them.
//!
//! On Windows, toasts are attributed to an AppUserModelID, which the installer
//! sets on the Start menu shortcut (the bundle identifier). Windows drops toasts
//! of an unknown one, so a build that is not installed uses notify-rust's
//! default, and its toasts say "Windows PowerShell".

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
    #[cfg(windows)]
    if has_start_menu_shortcut(flavor) {
        notification.app_id(flavor.identifier());
    }
    notification
        .show()
        .map(|_| ())
        .map_err(|error| NotifyError(error.to_string()))
}

/// The installer puts the shortcut in a folder named after the product, or in
/// the Start menu itself when it ran without questions.
#[cfg(windows)]
fn has_start_menu_shortcut(flavor: Flavor) -> bool {
    let Some(programs) =
        dirs::config_dir().map(|dir| dir.join("Microsoft/Windows/Start Menu/Programs"))
    else {
        return false;
    };
    let name = flavor.product_name();
    let shortcut = format!("{name}.lnk");
    programs.join(name).join(&shortcut).exists() || programs.join(shortcut).exists()
}
