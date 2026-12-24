//! Deni AI Desktop (native, GPUI). See `docs/native-gpui-design.md`.

// The theme is one large `json!`.
#![recursion_limit = "512"]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod answer;
mod app;
mod chat;
mod config;
mod dates;
mod desktop;
mod errors;
mod export;
mod fonts;
#[cfg(feature = "frames")]
mod frames;
mod i18n;
mod motion;
mod pages;
mod palette;
mod read_aloud;
mod rich;
mod run;
mod runtime;
mod scroll;
mod services;
mod shell;
mod store;
mod theme;
mod tokens;
mod tracked_text;
mod ui;

use std::borrow::Cow;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

// Lucide icons beyond the component defaults, embedded one by one so the
// binary carries only what the UI uses.
gpui_kit::assets::icon_assets!(
    ExtraIcons,
    [
        Archive,
        ArchiveRestore,
        ArrowDownWideNarrow,
        ArrowLeft,
        ArrowRight,
        ArrowUp,
        ArrowUpDown,
        ArrowUpNarrowWide,
        ArrowUpRight,
        Ban,
        Bell,
        Book,
        Bot,
        Brain,
        CalendarClock,
        Check,
        CheckCheck,
        ChevronDown,
        ChevronLeft,
        ChevronRight,
        Circle,
        CircleAlert,
        CircleCheck,
        CircleDot,
        CircleQuestionMark,
        CircleX,
        CodeXml,
        Coins,
        Copy,
        CornerDownLeft,
        CreditCard,
        Download,
        Ellipsis,
        ExternalLink,
        Eye,
        FileBraces,
        FileText,
        Folder,
        FolderClosed,
        FolderKanban,
        FolderOpen,
        GitCompareArrows,
        Globe,
        Image,
        ImageOff,
        KeyRound,
        Lightbulb,
        ListFilter,
        LogOut,
        Maximize,
        Maximize2,
        Megaphone,
        MessageSquare,
        Mic,
        Minus,
        Monitor,
        MonitorOff,
        Moon,
        Palette,
        PanelLeft,
        Paperclip,
        Pencil,
        Pin,
        Plus,
        Printer,
        RefreshCcw,
        RotateCcw,
        Save,
        ScrollText,
        Search,
        Send,
        Settings,
        Shield,
        ShieldCheck,
        Sparkle,
        Sparkles,
        Square,
        Sun,
        Table,
        Terminal,
        TextAlignStart,
        Trash,
        TrendingDown,
        TrendingUp,
        TriangleAlert,
        Upload,
        User,
        Users,
        VideoOff,
        Volume2,
        X,
        Zap,
    ]
);

/// The Deni AI mark (deni-ai-new `apps/web/src/components/deni-ai-icon.tsx`).
pub const LOGO_PATH: &str = "brand/deni-ai.svg";
const LOGO_SVG: &[u8] = include_bytes!("../assets/icons/deni-ai.svg");

macro_rules! embedded {
    ($prefix:literal, $directory:literal, [$($name:literal),* $(,)?]) => {
        &[$((concat!($prefix, "/", $name), include_bytes!(concat!("../assets/", $directory, "/", $name)))),*]
    };
}

/// The marks of the model makers.
const BRANDS: &[(&str, &[u8])] = embedded!(
    "brands",
    "icons/brands",
    [
        "openai.svg",
        "anthropic.svg",
        "google.svg",
        "xai.svg",
        "deepseek.svg"
    ]
);

/// Run's teammates.
const CHARACTERS: &[(&str, &[u8])] = embedded!(
    "characters",
    "characters",
    [
        "navi.svg",
        "loupe.svg",
        "gear.svg",
        "quill.svg",
        "spark.svg",
        "tally.svg",
        "sprout.svg",
        "luna.svg"
    ]
);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == LOGO_PATH {
            return Ok(Some(Cow::Borrowed(LOGO_SVG)));
        }
        if let Some((_, bytes)) = BRANDS
            .iter()
            .chain(CHARACTERS)
            .find(|(name, _)| *name == path)
        {
            return Ok(Some(Cow::Borrowed(bytes)));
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

/// Every frame allocates its elements anew, which the Windows heap is slow at.
#[global_allocator]
static ALLOCATOR: mimalloc::MiMalloc = mimalloc::MiMalloc;

fn main() {
    let config = config::Config::from_env();
    // A second launch hands over to the running app (which comes forward) and exits.
    let instance = desktop::single_instance_or_exit();
    gpui_kit::application()
        .with_assets(AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            #[cfg(feature = "frames")]
            frames::watch(cx);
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
                // GPUI draws at 30 fps while another window is active, but this
                // one may be scrolled or stream an answer next to it.
                inactive_frame_interval: None,
                ..TitleBar::window_options()
            };
            gpui_kit::open_window(options, cx, move |window, cx| {
                // The title bar is drawn here; the task bar and Alt+Tab show this name.
                window.set_window_title(desktop::flavor().product_name());
                desktop::attach_window(window, cx);
                cx.new(|cx| app::DeniApp::new(config, window, cx))
            })
            .expect("failed to open the main window");
        });
}
