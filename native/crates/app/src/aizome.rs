//! Aizome roles that gpui-kit's theme has no slot for, with the exact OKLCH
//! values of deni-ai-new `apps/web/src/styles/globals.css` (the "next" UI).
//! gpui-kit components keep reading `assets/aizome.json`; the shell's own
//! elements (sidebar island, sheet, composer, messages) read this palette.

use gpui_kit::component::{ActiveTheme as _, oklch};
use gpui_kit::{App, BoxShadow, Hsla, px};

const HUE: f32 = 272.;

fn ink(l: f32, c: f32) -> Hsla {
    oklch(l, c, HUE)
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub background: Hsla,
    pub foreground: Hsla,
    pub card: Hsla,
    pub primary: Hsla,
    pub primary_foreground: Hsla,
    pub secondary: Hsla,
    pub secondary_foreground: Hsla,
    pub muted: Hsla,
    pub muted_foreground: Hsla,
    pub accent: Hsla,
    pub border: Hsla,
    pub input: Hsla,
    pub ring: Hsla,
    pub sidebar: Hsla,
    pub sidebar_foreground: Hsla,
    pub sidebar_primary: Hsla,
    pub sidebar_primary_foreground: Hsla,
    pub sidebar_accent: Hsla,
    pub sidebar_accent_foreground: Hsla,
    pub sidebar_border: Hsla,
    /// `primary` inside the inverted sidebar island (the New Chat button, avatar).
    pub island_primary: Hsla,
    pub island_primary_foreground: Hsla,
    pub island_muted_foreground: Hsla,
    /// Track behind the Chat / Run switch (`bg-black/15`, dark `bg-white/5`).
    pub switch_track: Hsla,
    shadow_tint: Hsla,
    dark: bool,
}

impl Palette {
    pub fn light() -> Self {
        Self {
            background: ink(0.975, 0.006),
            foreground: ink(0.22, 0.045),
            card: ink(0.995, 0.002),
            primary: ink(0.42, 0.15),
            primary_foreground: ink(0.99, 0.004),
            secondary: ink(0.935, 0.022),
            secondary_foreground: ink(0.28, 0.08),
            muted: ink(0.95, 0.012),
            muted_foreground: ink(0.47, 0.04),
            accent: ink(0.93, 0.026),
            border: ink(0.89, 0.016),
            input: ink(0.62, 0.04),
            ring: ink(0.5, 0.17),
            sidebar: ink(0.27, 0.09),
            sidebar_foreground: ink(0.96, 0.012),
            sidebar_primary: oklch(0.8, 0.15, 78.),
            sidebar_primary_foreground: ink(0.22, 0.045),
            sidebar_accent: ink(0.34, 0.1),
            sidebar_accent_foreground: ink(0.99, 0.004),
            sidebar_border: ink(0.37, 0.085),
            island_primary: ink(0.97, 0.01),
            island_primary_foreground: ink(0.27, 0.09),
            island_muted_foreground: ink(0.8, 0.04),
            switch_track: Hsla::black().opacity(0.15),
            shadow_tint: gpui_kit::hsla(272. / 360., 0.6, 0.12, 1.),
            dark: false,
        }
    }

    pub fn dark() -> Self {
        Self {
            background: ink(0.185, 0.03),
            foreground: ink(0.94, 0.012),
            card: ink(0.215, 0.034),
            primary: ink(0.78, 0.1),
            primary_foreground: ink(0.18, 0.05),
            secondary: ink(0.27, 0.045),
            secondary_foreground: ink(0.93, 0.016),
            muted: ink(0.245, 0.034),
            muted_foreground: ink(0.73, 0.03),
            accent: ink(0.29, 0.05),
            border: ink(0.31, 0.04),
            input: ink(0.5, 0.05),
            ring: ink(0.76, 0.12),
            sidebar: ink(0.14, 0.03),
            sidebar_foreground: ink(0.92, 0.014),
            sidebar_primary: oklch(0.83, 0.14, 80.),
            sidebar_primary_foreground: ink(0.2, 0.04),
            sidebar_accent: ink(0.23, 0.045),
            sidebar_accent_foreground: ink(0.97, 0.008),
            sidebar_border: ink(0.25, 0.04),
            island_primary: ink(0.92, 0.02),
            island_primary_foreground: ink(0.18, 0.05),
            island_muted_foreground: ink(0.72, 0.03),
            switch_track: Hsla::white().opacity(0.05),
            shadow_tint: gpui_kit::hsla(272. / 360., 0.6, 0.03, 1.),
            dark: true,
        }
    }

    pub fn is_dark(&self) -> bool {
        self.dark
    }

    pub fn current(cx: &App) -> Self {
        if cx.theme().is_dark() {
            Self::dark()
        } else {
            Self::light()
        }
    }

    /// Tailwind `shadow-xs` with the Aizome tint.
    pub fn shadow_xs(&self) -> Vec<BoxShadow> {
        vec![
            BoxShadow::new(
                px(0.),
                px(1.),
                self.shadow_tint.opacity(if self.dark { 0.4 } else { 0.05 }),
            )
            .blur_radius(px(2.)),
        ]
    }

    /// `shadow-sm`: the paper sheet.
    pub fn shadow_sm(&self) -> Vec<BoxShadow> {
        let (a, b) = if self.dark { (0.4, 0.4) } else { (0.06, 0.08) };
        vec![
            BoxShadow::new(px(0.), px(1.), self.shadow_tint.opacity(a)).blur_radius(px(2.)),
            BoxShadow::new(px(0.), px(2.), self.shadow_tint.opacity(b))
                .blur_radius(px(8.))
                .spread_radius(px(-2.)),
        ]
    }

    /// `shadow-md`: the composer.
    pub fn shadow_md(&self) -> Vec<BoxShadow> {
        let (a, b) = if self.dark { (0.4, 0.5) } else { (0.06, 0.12) };
        vec![
            BoxShadow::new(px(0.), px(2.), self.shadow_tint.opacity(a)).blur_radius(px(4.)),
            BoxShadow::new(px(0.), px(8.), self.shadow_tint.opacity(b))
                .blur_radius(px(20.))
                .spread_radius(px(-6.)),
        ]
    }
}

/// Fixed radii from globals.css.
pub mod radius {
    use gpui_kit::{Pixels, px};
    pub const SHEET: Pixels = px(18.);
    pub const COMPOSER: Pixels = px(20.);
    pub const BUTTON: Pixels = px(10.);
    pub const BADGE: Pixels = px(6.);
    /// `--radius` inside the sidebar (`rounded-lg` there).
    pub const SIDEBAR_ITEM: Pixels = px(14.);
    /// `rounded-md` inside the sidebar.
    pub const SIDEBAR_INNER: Pixels = px(12.);
}
