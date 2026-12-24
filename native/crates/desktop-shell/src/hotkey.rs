//! The global shortcut that shows and hides the window from anywhere. Create
//! [`GlobalShortcut`] on the main thread and call [`GlobalShortcut::poll`]
//! from the UI thread.

use global_hotkey::hotkey::{HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};

#[derive(Debug, thiserror::Error)]
pub enum ShortcutError {
    #[error("{0} is not a shortcut")]
    Invalid(String),
    #[error("{0} needs Ctrl, Alt, Shift or Cmd")]
    NoModifier(String),
    #[error("another app uses it")]
    InUse,
    #[error("{0}")]
    Register(String),
}

fn register_error(error: global_hotkey::Error) -> ShortcutError {
    match error {
        global_hotkey::Error::AlreadyRegistered(_) => ShortcutError::InUse,
        other => ShortcutError::Register(other.to_string()),
    }
}

/// Parses `Ctrl+Shift+Space`, `Cmd+Alt+K` and the like (case-insensitive;
/// `CmdOrCtrl` maps per platform). A modifier is required so a plain key is
/// never captured system-wide.
pub fn parse(accelerator: &str) -> Result<HotKey, ShortcutError> {
    let hotkey: HotKey = accelerator
        .trim()
        .parse()
        .map_err(|_| ShortcutError::Invalid(accelerator.to_string()))?;
    let modifiers = Modifiers::CONTROL | Modifiers::ALT | Modifiers::SHIFT | Modifiers::META;
    if !hotkey.mods.intersects(modifiers) {
        return Err(ShortcutError::NoModifier(accelerator.to_string()));
    }
    Ok(hotkey)
}

pub struct GlobalShortcut {
    manager: GlobalHotKeyManager,
    current: Option<HotKey>,
}

impl GlobalShortcut {
    /// Main thread only.
    pub fn new() -> Result<Self, ShortcutError> {
        Ok(Self {
            manager: GlobalHotKeyManager::new()
                .map_err(|error| ShortcutError::Register(error.to_string()))?,
            current: None,
        })
    }

    /// Replaces the registered shortcut; `None` unregisters it. On failure
    /// (another app owns the combination) nothing stays registered.
    pub fn set(&mut self, accelerator: Option<&str>) -> Result<(), ShortcutError> {
        if let Some(previous) = self.current.take() {
            let _ = self.manager.unregister(previous);
        }
        let Some(accelerator) = accelerator else {
            return Ok(());
        };
        let hotkey = parse(accelerator)?;
        self.manager.register(hotkey).map_err(register_error)?;
        self.current = Some(hotkey);
        Ok(())
    }

    /// Whether the shortcut was pressed since the last call.
    pub fn poll(&self) -> bool {
        let mut pressed = false;
        while let Ok(event) = GlobalHotKeyEvent::receiver().try_recv() {
            if Some(event.id) == self.current.map(|hotkey| hotkey.id())
                && event.state == HotKeyState::Pressed
            {
                pressed = true;
            }
        }
        pressed
    }
}

impl Drop for GlobalShortcut {
    fn drop(&mut self) {
        if let Some(hotkey) = self.current.take() {
            let _ = self.manager.unregister(hotkey);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_shortcuts() {
        for accelerator in [
            "Ctrl+Shift+Space",
            "ctrl+shift+space",
            "Alt+K",
            "Cmd+Shift+Space",
            "CmdOrCtrl+Shift+D",
        ] {
            assert!(parse(accelerator).is_ok(), "{accelerator}");
        }
        assert_eq!(
            parse("Ctrl+Shift+Space").unwrap(),
            parse(" ctrl+shift+space ").unwrap()
        );
    }

    #[test]
    fn rejects_invalid_and_unmodified_shortcuts() {
        assert!(matches!(parse("Space"), Err(ShortcutError::NoModifier(_))));
        assert!(matches!(parse("Ctrl+Nope"), Err(ShortcutError::Invalid(_))));
        assert!(matches!(parse(""), Err(ShortcutError::Invalid(_))));
    }
}
