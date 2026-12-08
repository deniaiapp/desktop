//! Stage 0 spike for the native Deni AI Desktop (docs/native-gpui-design.md).
//!
//! It answers the UI risks in chapter 8 of the design: Japanese IME in a
//! multi-line composer, streaming Markdown cost, long-conversation scrolling,
//! the custom title bar (Windows snap layouts), and the Aizome theme in
//! light and dark. Nothing here talks to the network: replies are scripted.
//!
//! Environment:
//! - `DENI_SPIKE_MESSAGES=<n>` preloads n scripted messages (default 6).
//! - `DENI_SPIKE_CHUNK_MS=<ms>` sets the streaming interval (default 30).
//! - `DENI_SPIKE_THEME=light|dark` overrides the OS appearance at startup.
//! - `DENI_SPIKE_AUTOSEND=1` sends the first scripted prompt at startup.

mod aizome;
mod conversation;
mod fonts;
mod shell;
mod theme;
mod tracked_text;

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
        ChevronDown,
        CodeXml,
        Copy,
        CornerDownLeft,
        Ellipsis,
        FolderClosed,
        FolderKanban,
        GitCompareArrows,
        Globe,
        MessageSquare,
        Mic,
        PanelLeft,
        Pin,
        Plus,
        RefreshCcw,
        Square,
        X
    ]
);

/// The Deni AI mark (apps/web/src/components/deni-ai-icon.tsx).
pub const LOGO_PATH: &str = "brand/deni-ai.svg";
const LOGO_SVG: &[u8] = include_bytes!("../assets/icons/deni-ai.svg");

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if path == LOGO_PATH {
            return Ok(Some(std::borrow::Cow::Borrowed(LOGO_SVG)));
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
    let app = gpui_kit::application().with_assets(AppAssets);

    app.run(|cx| {
        gpui_kit::init(cx);
        fonts::register(cx);
        theme::install(cx);
        cx.activate(true);

        let options = WindowOptions {
            window_bounds: Some(WindowBounds::centered(size(px(1180.), px(780.)), cx)),
            window_min_size: Some(size(px(720.), px(480.))),
            ..TitleBar::window_options()
        };

        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| shell::Shell::new(window, cx))
        })
        .expect("failed to open the main window");
    });
}
