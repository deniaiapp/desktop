//! Applies the colour theme: the light or dark side of one of the web's
//! presets. gpui-kit's components get a theme built from the same [`Palette`]
//! the app's own views read.

use std::sync::atomic::{AtomicUsize, Ordering};

use desktop_shell::settings::ThemePreset;
use gpui_kit::component::{Theme, ThemeMode, ThemeRegistry};
use gpui_kit::*;
use serde_json::json;

use crate::palette::Palette;

/// The presets in the order of the generated tokens (`tokens.rs`).
pub type Preset = ThemePreset;

static PRESET: AtomicUsize = AtomicUsize::new(0);

pub fn preset() -> Preset {
    Preset::ALL[PRESET.load(Ordering::Relaxed)]
}

/// Prefixed: the registry keeps its own "Default Light" over a second one.
fn theme_name(preset: Preset, dark: bool) -> String {
    format!("Deni {preset:?} {}", if dark { "Dark" } else { "Light" })
}

fn hex(color: Hsla) -> String {
    let rgba = color.to_rgb();
    let byte = |value: f32| (value.clamp(0., 1.) * 255.).round() as u8;
    format!(
        "#{:02x}{:02x}{:02x}{:02x}",
        byte(rgba.r),
        byte(rgba.g),
        byte(rgba.b),
        byte(rgba.a)
    )
}

/// The colours of code (`--sh-*` in the web's `globals.css`).
fn syntax(dark: bool) -> serde_json::Value {
    let groups: [(&str, &[&str]); 7] = if dark {
        [
            ("#ff7b72", KEYWORDS),
            ("#a5d6ff", STRINGS),
            ("#8b949e", COMMENTS),
            ("#79c0ff", PROPERTIES),
            ("#ffa657", TYPES),
            ("#8b949e", SIGNS),
            ("#e6edf3", NAMES),
        ]
    } else {
        [
            ("#cf222e", KEYWORDS),
            ("#0a3069", STRINGS),
            ("#6e7781", COMMENTS),
            ("#0550ae", PROPERTIES),
            ("#953800", TYPES),
            ("#656d76", SIGNS),
            ("#0a0a0a", NAMES),
        ]
    };
    groups
        .iter()
        .flat_map(|(color, names)| names.iter().map(move |name| (*name, *color)))
        .map(|(name, color)| (name.to_string(), json!({ "color": color })))
        .collect::<serde_json::Map<_, _>>()
        .into()
}

const KEYWORDS: &[&str] = &["keyword", "preproc", "variable.special", "tag.doctype"];
const STRINGS: &[&str] = &[
    "string",
    "string.escape",
    "string.regex",
    "string.special",
    "string.special.symbol",
    "text.literal",
    "link_uri",
];
const COMMENTS: &[&str] = &["comment", "comment.doc"];
const PROPERTIES: &[&str] = &["property", "attribute", "tag", "label", "title"];
const TYPES: &[&str] = &[
    "type",
    "enum",
    "constructor",
    "number",
    "boolean",
    "constant",
];
const SIGNS: &[&str] = &[
    "operator",
    "punctuation",
    "punctuation.bracket",
    "punctuation.delimiter",
    "punctuation.list_marker",
    "punctuation.special",
];
const NAMES: &[&str] = &["variable", "function", "variant", "embedded", "primary"];

/// The gpui-kit theme of one preset side.
fn theme_config(preset: Preset, dark: bool) -> serde_json::Value {
    let p = Palette::of(preset, dark);
    let clear = hex(p.background.opacity(0.));
    let selection = if dark {
        gpui_kit::white().opacity(0.2)
    } else {
        gpui_kit::black().opacity(0.12)
    };
    json!({
        "name": theme_name(preset, dark),
        "mode": if dark { "dark" } else { "light" },
        // The web root size (16px): gpui-kit uses it as the rem, so text_sm is
        // 14px and text_xs 12px as in Tailwind.
        "font.size": 16,
        "font.family": if p.monospace { crate::fonts::MONO } else { crate::fonts::SANS },
        "mono_font.family": crate::fonts::MONO,
        "mono_font.size": 13,
        "radius": p.radius as usize,
        "radius.lg": (p.radius * 1.8) as usize,
        "shadow": false,
        "colors": {
            "background": hex(p.background),
            "foreground": hex(p.foreground),
            "caret": hex(p.foreground),
            "border": hex(p.border),
            "input.border": hex(p.input),
            "ring": hex(p.ring),
            "selection.background": hex(selection),
            "popover.background": hex(p.popover),
            "popover.foreground": hex(p.popover_foreground),
            "primary.background": hex(p.primary),
            "primary.hover.background": hex(p.primary.opacity(0.88)),
            "primary.active.background": hex(p.primary.opacity(0.88)),
            "primary.foreground": hex(p.primary_foreground),
            "secondary.background": hex(p.secondary),
            "secondary.hover.background": hex(p.secondary_hover()),
            "secondary.active.background": hex(p.secondary_hover()),
            "secondary.foreground": hex(p.secondary_foreground),
            "muted.background": hex(p.muted),
            "muted.foreground": hex(p.muted_foreground),
            "accent.background": hex(p.accent),
            "accent.foreground": hex(p.accent_foreground),
            "danger.background": hex(p.destructive),
            "danger.foreground": "#ffffff",
            "success.background": hex(p.success),
            "success.foreground": "#ffffff",
            "warning.background": hex(p.amber()),
            "warning.foreground": hex(p.background),
            "link": hex(p.foreground),
            "link.hover": hex(p.foreground),
            "link.active": hex(p.foreground),
            "list.background": clear,
            "list.hover.background": hex(p.accent),
            "list.active.background": hex(p.accent),
            "list.active.border": clear,
            "group_box.background": hex(p.card),
            "group_box.foreground": hex(p.card_foreground),
            "switch.background": hex(p.input.opacity(0.9)),
            "switch.thumb.background": hex(p.background),
            "slider.background": hex(p.primary),
            "slider.thumb.background": hex(p.background),
            "progress.bar.background": hex(p.primary),
            "skeleton.background": hex(p.muted),
            "chart.1": hex(p.chart_1),
            "chart.2": hex(p.chart_2),
            "chart.3": hex(p.chart_3),
            "chart.4": hex(p.chart_4),
            "chart.5": hex(p.chart_5),
            "chart.grid": hex(p.border),
            "table.background": clear,
            "table.head.background": hex(p.muted.opacity(0.5)),
            "table.head.foreground": hex(p.muted_foreground),
            "table.row.border": hex(p.border),
            "sidebar.background": hex(p.sidebar),
            "sidebar.foreground": hex(p.sidebar_foreground),
            "sidebar.accent.background": hex(p.sidebar_accent),
            "sidebar.accent.foreground": hex(p.sidebar_accent_foreground),
            "sidebar.border": hex(p.sidebar_border),
            "sidebar.primary.background": hex(p.sidebar_primary),
            "sidebar.primary.foreground": hex(p.sidebar_primary_foreground),
            "title_bar.background": hex(p.sidebar),
            "title_bar.border": hex(p.sidebar),
            "window.border": hex(p.border),
            "overlay": hex(gpui_kit::black().opacity(0.3)),
            "scrollbar.background": clear,
            "scrollbar.thumb.background": hex(p.muted_foreground.opacity(0.35)),
            "scrollbar.thumb.hover.background": hex(p.muted_foreground.opacity(0.5)),
        },
        "highlight": { "syntax": syntax(dark) },
    })
}

/// Registers every preset and applies the saved one. The desktop settings
/// must be loaded already.
pub fn install(cx: &mut App) {
    let themes: Vec<_> = Preset::ALL
        .iter()
        .flat_map(|preset| [theme_config(*preset, false), theme_config(*preset, true)])
        .collect();
    let set = json!({ "name": "Deni AI", "author": "Deni AI", "themes": themes });
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(&set.to_string())
        .expect("the generated themes are valid");
    apply(crate::desktop::theme_preset(cx), None, cx);
}

/// Switches to `preset`, on the side the theme preference asks for.
pub fn apply(preset: Preset, window: Option<&mut Window>, cx: &mut App) {
    PRESET.store(preset as usize, Ordering::Relaxed);
    let themes = ThemeRegistry::global(cx).themes();
    let light = themes.get(theme_name(preset, false).as_str()).cloned();
    let dark = themes.get(theme_name(preset, true).as_str()).cloned();
    if let (Some(light), Some(dark)) = (light, dark) {
        Theme::update(cx, |theme| {
            theme.light_theme = light;
            theme.dark_theme = dark;
            // `duration-100`, of dialogs.
            theme.motion.duration_normal = std::time::Duration::from_millis(100);
        });
    }
    Theme::change(preferred_mode(cx.window_appearance(), cx), window, cx);
    cx.refresh_windows();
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
