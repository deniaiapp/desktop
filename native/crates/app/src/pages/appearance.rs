//! Mode, language, visual layout and colour theme (`settings/appearance.tsx`).

use desktop_shell::settings::{Language, ThemePreference, ThemePreset, VisualLayout};
use gpui_kit::assets::IconName as Lucide;
use gpui_kit::component::{Icon, h_flex, v_flex};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::desktop::{settings, update_settings};
use crate::i18n::{msg, tr};
use crate::palette::Palette;
use crate::ui::{self, Choice, Type as _};

struct Preset {
    value: ThemePreset,
    title: &'static str,
    description: &'static str,
    colors: [u32; 3],
}

const PRESETS: [Preset; 6] = [
    Preset {
        value: ThemePreset::Default,
        title: msg("Default"),
        description: msg("Clean, neutral gray tones"),
        colors: [0x171717, 0x737373, 0xf5f5f5],
    },
    Preset {
        value: ThemePreset::T3Chat,
        title: msg("T3 Chat"),
        description: msg("Pink & violet inspired chat vibe"),
        colors: [0xec4899, 0xa855f7, 0xfce7f3],
    },
    Preset {
        value: ThemePreset::Tangerine,
        title: msg("Tangerine"),
        description: msg("Bright, warm, and friendly"),
        colors: [0xfb923c, 0xf97316, 0xfef3e2],
    },
    Preset {
        value: ThemePreset::Mono,
        title: msg("Mono"),
        description: msg("Neutral grayscale, minimal distractions"),
        colors: [0x0b0b0f, 0x52525b, 0xa1a1aa],
    },
    Preset {
        value: ThemePreset::DeepDark,
        title: msg("Deep Dark"),
        description: msg("Pure black surfaces with crisp OLED contrast"),
        colors: [0x000000, 0x0a0a0f, 0x1f2937],
    },
    Preset {
        value: ThemePreset::DeepDarkHighContrast,
        title: msg("Deep Dark (high contrast)"),
        description: msg("Absolute black with maximum contrast for OLED screens"),
        colors: [0x000000, 0x525252, 0xffffff],
    },
];

/// A card of a group: an icon before the text and a round check after it.
fn choice(
    id: impl Into<ElementId>,
    selected: bool,
    icon: Option<Lucide>,
    title: SharedString,
    description: Option<SharedString>,
    preview: Option<[u32; 3]>,
    p: Palette,
) -> Stateful<Div> {
    ui::choice_card(id, selected, "", None, p)
        .aria_label(title.clone())
        .flex_row()
        .items_start()
        .gap_3()
        .rounded(p.r_card())
        .children(icon.map(|icon| div().pt_0p5().child(Icon::new(icon).size_4())))
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(div().text_14().medium().child(title))
                .children(
                    description
                        .map(|text| div().text_12().text_color(p.muted_foreground).child(text)),
                )
                .children(preview.map(|colors| {
                    h_flex().mt_1().w_full().gap_1().children(
                        colors.map(|color| div().h_1p5().flex_1().rounded_full().bg(rgb(color))),
                    )
                })),
        )
        .child(
            h_flex()
                .size_5()
                .flex_shrink_0()
                .justify_center()
                .rounded_full()
                .map(|this| {
                    if selected {
                        this.bg(p.foreground)
                            .text_color(p.background)
                            .child(Icon::new(Lucide::Check).size_3())
                    } else {
                        this.border_1().border_color(p.input)
                    }
                }),
        )
}

fn group(columns: u16) -> Div {
    div().w_full().grid().grid_cols(columns).gap_2()
}

pub fn render(cx: &App) -> impl IntoElement {
    let p = Palette::current(cx);
    let settings = settings(cx);
    let modes = group(3).children(
        [
            (ThemePreference::Light, tr("Light"), Lucide::Sun),
            (ThemePreference::Dark, tr("Dark"), Lucide::Moon),
            (ThemePreference::System, tr("System"), Lucide::Monitor),
        ]
        .map(|(value, title, icon)| {
            choice(
                ui::id("mode", format!("{value:?}")),
                settings.theme == value,
                Some(icon),
                title,
                None,
                None,
                p,
            )
            .on_click(move |_, _, cx| update_settings(cx, |settings| settings.theme = value))
        }),
    );
    let languages = ui::select(
        "language",
        tr("Language"),
        144.,
        vec![
            Choice::new(Language::System, tr("System")),
            Choice::new(Language::English, "English"),
            Choice::new(Language::Japanese, "日本語"),
        ],
        &settings.language,
        |language, _, cx| {
            update_settings(cx, |settings| settings.language = language);
        },
        cx,
    );
    let layouts = group(2).children(
        [
            (
                VisualLayout::Rich,
                Lucide::Sparkles,
                tr("Rich"),
                tr(
                    "Answers can include charts, checklists, calculators, and other interactive elements when they help",
                ),
            ),
            (
                VisualLayout::Simple,
                Lucide::TextAlignStart,
                tr("Simple"),
                tr("Mostly text. Visual elements appear only when you ask for them"),
            ),
        ]
        .map(|(value, icon, title, description)| {
            choice(
                ui::id("layout", value.as_str()),
                settings.visual_layout == value,
                Some(icon),
                title,
                Some(description),
                None,
                p,
            )
            .on_click(move |_, _, cx| {
                update_settings(cx, |settings| settings.visual_layout = value)
            })
        }),
    );
    let presets = group(2).children(PRESETS.iter().map(|preset| {
        let value = preset.value;
        choice(
            ui::id("preset", format!("{value:?}")),
            settings.theme_preset == value,
            None,
            tr(preset.title),
            Some(tr(preset.description)),
            Some(preset.colors),
            p,
        )
        .on_click(move |_, _, cx| update_settings(cx, |settings| settings.theme_preset = value))
    }));
    v_flex()
        .w_full()
        .child(ui::page_header(tr("Appearance"), None, Vec::new(), p))
        .child(ui::page_section(true, tr("Mode"), None, modes, p))
        .child(ui::page_section(false, tr("Language"), None, languages, p))
        .child(ui::page_section(
            false,
            tr("Layout and visuals"),
            Some(tr(
                "Choose how much answers use visual and interactive elements",
            )),
            layouts,
            p,
        ))
        .child(ui::page_section(false, tr("Color Theme"), None, presets, p))
}
