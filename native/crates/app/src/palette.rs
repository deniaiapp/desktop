//! The web app's design tokens as GPUI colours, radii and shadows. Every view
//! reads [`Palette::current`]; the values come from `tokens.rs`, which is
//! generated from the web's stylesheets. gpui-kit's own components read the
//! theme that `theme.rs` builds from the same palette.

use std::sync::OnceLock;

use gpui_kit::component::{ActiveTheme as _, oklch};
use gpui_kit::{App, BoxShadow, Hsla, Pixels, hsla, px};

use crate::theme::{self, Preset};
use crate::tokens::{Oklch, Shadow, THEMES, Tokens};

macro_rules! palette {
    ($($name:ident),* $(,)?) => {
        #[derive(Clone, Copy)]
        pub struct Palette {
            $(pub $name: Hsla,)*
            /// `--radius` in px; the named radii below derive from it.
            pub radius: f32,
            pub monospace: bool,
            dark: bool,
            tokens: &'static Tokens,
        }

        impl Palette {
            fn from_tokens(tokens: &'static Tokens, dark: bool) -> Self {
                Self {
                    $($name: color(tokens.$name),)*
                    radius: tokens.radius,
                    monospace: tokens.monospace,
                    dark,
                    tokens,
                }
            }
        }
    };
}

palette! {
    background, foreground, card, card_foreground, popover, popover_foreground,
    primary, primary_foreground, secondary, secondary_foreground, muted,
    muted_foreground, accent, accent_foreground, highlight, success, destructive, border,
    input, ring, chart_1, chart_2, chart_3, chart_4, chart_5, usage_track,
    usage_chat, usage_flixa, usage_run, usage_one, sidebar, sidebar_foreground,
    sidebar_primary, sidebar_primary_foreground, sidebar_accent,
    sidebar_accent_foreground, sidebar_border,
}

fn color([l, c, h, a]: Oklch) -> Hsla {
    oklch(l, c, h).opacity(a)
}

fn shadows(list: &[Shadow]) -> Vec<BoxShadow> {
    list.iter()
        .filter(|shadow| shadow[7] > 0.)
        .map(|&[x, y, blur, spread, h, s, l, a]| {
            BoxShadow::new(px(x), px(y), hsla(h, s, l, a))
                .blur_radius(px(blur))
                .spread_radius(px(spread))
        })
        .collect()
}

impl Palette {
    pub fn of(preset: Preset, dark: bool) -> Self {
        static ALL: OnceLock<Vec<[Palette; 2]>> = OnceLock::new();
        ALL.get_or_init(|| {
            THEMES
                .iter()
                .map(|[light, dark]| {
                    [
                        Self::from_tokens(light, false),
                        Self::from_tokens(dark, true),
                    ]
                })
                .collect()
        })[preset as usize][dark as usize]
    }

    pub fn current(cx: &App) -> Self {
        Self::of(theme::preset(), cx.theme().is_dark())
    }

    pub fn is_dark(&self) -> bool {
        self.dark
    }

    /// The hover fill of a secondary button: 5% of the text colour mixed in.
    pub fn secondary_hover(&self) -> Hsla {
        self.secondary.blend(self.foreground.opacity(0.05))
    }

    /// Fill of text fields and selects (`bg-input/50`).
    pub fn field(&self) -> Hsla {
        self.input.opacity(0.5)
    }

    /// Amber text on amber tint (tier badges, warnings).
    pub fn amber(&self) -> Hsla {
        if self.dark {
            oklch(0.828, 0.189, 84.429)
        } else {
            oklch(0.555, 0.163, 48.998)
        }
    }

    pub fn emerald(&self) -> Hsla {
        if self.dark {
            oklch(0.765, 0.177, 163.223)
        } else {
            oklch(0.508, 0.118, 165.612)
        }
    }

    pub fn orange(&self) -> Hsla {
        if self.dark {
            oklch(0.75, 0.183, 55.934)
        } else {
            oklch(0.553, 0.195, 38.402)
        }
    }

    pub fn shadow_xs(&self) -> Vec<BoxShadow> {
        shadows(self.tokens.shadow_xs)
    }

    pub fn shadow_sm(&self) -> Vec<BoxShadow> {
        shadows(self.tokens.shadow_sm)
    }

    pub fn shadow_md(&self) -> Vec<BoxShadow> {
        shadows(self.tokens.shadow_md)
    }

    pub fn shadow_lg(&self) -> Vec<BoxShadow> {
        shadows(self.tokens.shadow_lg)
    }

    pub fn shadow_xl(&self) -> Vec<BoxShadow> {
        shadows(self.tokens.shadow_xl)
    }

    // Radii (`globals.css`): fixed ones, then those that scale with `--radius`.

    pub fn r_sheet(&self) -> Pixels {
        px(16.)
    }

    pub fn r_sm(&self) -> Pixels {
        px((self.radius - 4.).max(0.))
    }

    pub fn r_md(&self) -> Pixels {
        px((self.radius - 2.).max(0.))
    }

    pub fn r_lg(&self) -> Pixels {
        px(self.radius)
    }

    pub fn r_xl(&self) -> Pixels {
        px(self.radius + 4.)
    }

    pub fn r_2xl(&self) -> Pixels {
        px(self.radius + 8.)
    }

    pub fn r_menu(&self) -> Pixels {
        px(self.radius + 8.)
    }

    /// Rows inside a menu.
    pub fn r_menu_item(&self) -> Pixels {
        px(self.radius + 2.)
    }

    pub fn r_field(&self) -> Pixels {
        px(self.radius * 2.2)
    }

    pub fn r_badge(&self) -> Pixels {
        px(self.radius * 2.2)
    }

    pub fn r_card(&self) -> Pixels {
        px(self.radius * 2.6)
    }

    pub fn r_button(&self) -> Pixels {
        px(self.radius * 2.6)
    }
}
