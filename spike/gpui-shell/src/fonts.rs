//! Bundled fonts, the same families as the web app (`globals.css`): Inter for
//! UI and chat text, Inter Display for large headings (the web's Inter
//! Variable switches to it through the optical-size axis), JetBrains Mono for
//! code. Static weights only: the four the UI uses, plus italic for Markdown.
//! Licenses: `assets/fonts/*-LICENSE.txt` / `*-OFL.txt` (SIL OFL 1.1).
//!
//! The TTFs are the official static builds with one change: their `gasp`
//! table no longer asks for grid fitting (`tools/patch-gasp.mjs`). Hinted, they
//! render with caps snapped a pixel taller than the web's unhinted Inter
//! Variable, which makes text look tall and narrow.
//!
//! Japanese has no glyphs in these fonts, so the fallback is named explicitly
//! in the web's order (Hiragino Sans, Noto Sans JP, Yu Gothic UI). Windows 11
//! ships Noto Sans JP, which Chrome picks from that stack; left to itself,
//! DirectWrite would use Yu Gothic UI, whose kana are narrower.

use std::borrow::Cow;

use gpui_kit::{App, Font, FontFallbacks, TextRenderingMode, font};

/// Family name of the bundled Inter Display face (the theme names Inter and
/// JetBrains Mono in `assets/aizome.json`).
pub const DISPLAY: &str = "Inter Display";

const FILES: &[&[u8]] = &[
    include_bytes!("../assets/fonts/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/Inter-Italic.ttf"),
    include_bytes!("../assets/fonts/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/Inter-Bold.ttf"),
    include_bytes!("../assets/fonts/InterDisplay-SemiBold.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Regular.ttf"),
    include_bytes!("../assets/fonts/JetBrainsMono-Bold.ttf"),
];

/// Registers the bundled fonts and matches the web's text rendering. Call
/// before the theme is installed.
///
/// - No `cv11` / `ss01`: globals.css asks for them, but the web's Inter
///   Variable (fontsource) renders the default double-storey a and closed
///   digits, and that is what users see.
/// - Grayscale antialiasing, like the web (`-webkit-font-smoothing:
///   antialiased`), instead of ClearType's colored fringes.
/// - Letter spacing (`-0.006em` body, `-0.035em` headings) has no GPUI
///   equivalent; the body value is under 0.1px at 14px.
pub fn register(cx: &mut App) {
    cx.set_text_rendering_mode(TextRenderingMode::Grayscale);
    let fonts = FILES.iter().map(|bytes| Cow::Borrowed(*bytes)).collect();
    if let Err(error) = cx.text_system().add_fonts(fonts) {
        eprintln!("[spike] failed to register bundled fonts: {error:#}");
    }
}

/// Japanese faces in the web's order (`globals.css`), per platform.
fn japanese_fallbacks() -> FontFallbacks {
    let families: &[&str] = if cfg!(target_os = "macos") {
        &["Hiragino Sans"]
    } else if cfg!(target_os = "windows") {
        &["Noto Sans JP", "Yu Gothic UI"]
    } else {
        &["Noto Sans JP", "Noto Sans CJK JP"]
    };
    FontFallbacks::from_fonts(families.iter().map(|family| family.to_string()).collect())
}

/// A family with the Japanese fallbacks, for `Styled::font` at the root.
pub fn with_fallbacks(family: impl Into<gpui_kit::SharedString>) -> Font {
    let mut font = font(family);
    font.fallbacks = Some(japanese_fallbacks());
    font
}
