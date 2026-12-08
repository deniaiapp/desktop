use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;

const AIZOME: &str = include_str!("../assets/aizome.json");
const LIGHT: &str = "Aizome Light";
const DARK: &str = "Aizome Dark";

/// Registers the Aizome light and dark themes and applies the one that
/// matches the OS appearance.
pub fn install(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(AIZOME)
        .expect("assets/aizome.json is a valid gpui-kit theme set");

    let themes = ThemeRegistry::global(cx).themes();
    let light = themes
        .get(LIGHT)
        .cloned()
        .expect("Aizome Light is registered");
    let dark = themes
        .get(DARK)
        .cloned()
        .expect("Aizome Dark is registered");

    Theme::update(cx, |theme| {
        theme.light_theme = light;
        theme.dark_theme = dark;
    });
    Theme::change(preferred_mode(cx.window_appearance(), cx), None, cx);
}

/// `DENI_AI_THEME` (testing), else the theme in settings, else the OS.
fn preferred_mode(appearance: WindowAppearance, cx: &App) -> ThemeMode {
    match std::env::var("DENI_AI_THEME").as_deref() {
        Ok("light") => ThemeMode::Light,
        Ok("dark") => ThemeMode::Dark,
        _ => crate::desktop::theme_mode(cx).unwrap_or_else(|| appearance.into()),
    }
}

/// Re-applies the theme when the OS switches between light and dark.
pub fn follow_appearance<V: 'static>(window: &mut Window, cx: &mut Context<V>) -> Subscription {
    cx.observe_window_appearance(window, |_, window, cx| {
        let mode = preferred_mode(window.appearance(), cx);
        Theme::change(mode, Some(window), cx);
    })
}
