//! Deni AI Desktop (native, GPUI). See `docs/native-gpui-design.md`.

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod aizome;
mod app;
mod config;
mod desktop;
mod fonts;
mod messages;
mod popup;
mod runtime;
mod services;
mod settings_view;
mod shell;
mod theme;
mod tracked_text;

use std::borrow::Cow;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

// Lucide icons beyond the component defaults, embedded one by one so the
// binary carries only what the UI uses.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        ArrowRight,
        Book,
        Bot,
        Brain,
        Check,
        Dot,
        FileText,
        Image,
        Pencil,
        Search,
        Settings,
        Trash,
        Wrench,
        ChevronDown,
        CodeXml,
        Copy,
        CornerDownLeft,
        FolderClosed,
        GitCompareArrows,
        Globe,
        LogOut,
        MessageSquare,
        Mic,
        PanelLeft,
        Pin,
        Plus,
        Square,
        X
    ]
);

/// The Deni AI mark (deni-ai-new `apps/web/src/components/deni-ai-icon.tsx`).
pub const LOGO_PATH: &str = "brand/deni-ai.svg";
const LOGO_SVG: &[u8] = include_bytes!("../assets/icons/deni-ai.svg");

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO_PATH {
            return Ok(Some(Cow::Borrowed(LOGO_SVG)));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut items = ExtraIcons.list(path)?;
        items.extend(gpui_kit::assets::Assets.list(path)?);
        Ok(items)
    }
}

fn main() {
    let config = config::Config::from_env();
    // A second launch hands over to the running app (which comes forward) and exits.
    let instance = desktop::single_instance_or_exit();
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            fonts::register(cx);
            desktop::init(instance, cx);
            theme::install(cx);
            shell::bind_keys(cx);
            // Debug builds only: `DENI_AI_DEV_BACKGROUND` opens the window
            // without activating it, so test launches never take the focus.
            let background =
                cfg!(debug_assertions) && std::env::var_os("DENI_AI_DEV_BACKGROUND").is_some();
            if !background {
                cx.activate(true);
            }

            let options = WindowOptions {
                window_bounds: Some(
                    desktop::initial_bounds(cx)
                        .unwrap_or_else(|| WindowBounds::centered(size(px(1180.), px(780.)), cx)),
                ),
                window_min_size: Some(size(px(720.), px(480.))),
                focus: !background,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                desktop::attach_window(window, cx);
                cx.new(|cx| app::DeniApp::new(config, window, cx))
            })
            .expect("failed to open the main window");
        });
}
