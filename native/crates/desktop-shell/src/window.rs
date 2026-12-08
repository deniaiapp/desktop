//! Showing and hiding the app window for "close to tray". GPUI's
//! `App::hide`/`activate` do nothing on Windows, so this goes through the
//! native handle. Call from the UI thread.

use raw_window_handle::HasWindowHandle;

/// Hides (`visible == false`) or shows and focuses the window.
pub fn set_visible(window: &impl HasWindowHandle, visible: bool) {
    imp::set_visible(window, visible);
}

/// Whether the window is currently shown (not hidden to the tray).
pub fn is_visible(window: &impl HasWindowHandle) -> bool {
    imp::is_visible(window)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use windows_sys::Win32::Foundation::HWND;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        IsIconic, IsWindowVisible, SW_HIDE, SW_RESTORE, SW_SHOW, SetForegroundWindow, ShowWindow,
    };

    fn hwnd(window: &impl HasWindowHandle) -> Option<HWND> {
        match window.window_handle().ok()?.as_raw() {
            RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
            _ => None,
        }
    }

    pub fn set_visible(window: &impl HasWindowHandle, visible: bool) {
        let Some(hwnd) = hwnd(window) else { return };
        // SAFETY: `hwnd` is the live top-level window GPUI owns; these calls
        // only change its visibility and focus.
        unsafe {
            if visible {
                ShowWindow(
                    hwnd,
                    if IsIconic(hwnd) != 0 {
                        SW_RESTORE
                    } else {
                        SW_SHOW
                    },
                );
                SetForegroundWindow(hwnd);
            } else {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn is_visible(window: &impl HasWindowHandle) -> bool {
        // SAFETY: as above; a read-only query.
        hwnd(window).is_some_and(|hwnd| unsafe { IsWindowVisible(hwnd) } != 0)
    }
}

#[cfg(not(windows))]
mod imp {
    use raw_window_handle::HasWindowHandle;

    // macOS and Linux: the app keeps its window; GPUI's `App::hide` and
    // `activate` cover macOS. TODO: Linux hide via the platform window.
    pub fn set_visible(_window: &impl HasWindowHandle, _visible: bool) {}

    pub fn is_visible(_window: &impl HasWindowHandle) -> bool {
        true
    }
}
