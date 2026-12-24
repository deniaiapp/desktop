//! Pictures of teammates and groups (`teammate-avatar.tsx`).

use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::Arc;

use gpui_kit::component::h_flex;
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::palette::Palette;

const CHARACTER: &str = "character:";
pub const CHARACTERS: [&str; 8] = [
    "navi", "loupe", "gear", "quill", "spark", "tally", "sprout", "luna",
];
/// What a group without an icon shows.
pub const GROUP_ICON: &str = "👥";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Size {
    /// 16px, in the teammate picker.
    Tiny,
    /// 20px, in the status chips.
    Chip,
    /// 24px
    Small,
    /// 36px
    Medium,
    /// 56px
    Large,
}

impl Size {
    fn metrics(self) -> (f32, f32, f32) {
        match self {
            Self::Tiny => (16., 10., 1.),
            Self::Chip => (20., 12., 2.),
            Self::Small => (24., 12., 2.),
            Self::Medium => (36., 14., 2.),
            Self::Large => (56., 20., 2.),
        }
    }
}

/// The icon value of a built-in character.
pub fn character(name: &str) -> String {
    format!("{CHARACTER}{name}")
}

enum Shown {
    Character(SharedString),
    Picture(Arc<Image>),
    Text(SharedString),
}

fn shown(name: &str, icon: Option<&str>) -> Shown {
    let initial = || {
        name.trim()
            .chars()
            .next()
            .map_or_else(|| "?".to_string(), |c| c.to_uppercase().collect())
    };
    let Some(icon) = icon.filter(|icon| !icon.is_empty()) else {
        return Shown::Text(initial().into());
    };
    if let Some(name) = icon.strip_prefix(CHARACTER)
        && CHARACTERS.contains(&name)
    {
        return Shown::Character(format!("characters/{name}.svg").into());
    }
    if icon.starts_with("data:") {
        return picture(icon).map_or_else(|| Shown::Text(initial().into()), Shown::Picture);
    }
    Shown::Text(icon.to_string().into())
}

/// An uploaded picture (`data:image/png;base64,...`), decoded once.
fn picture(url: &str) -> Option<Arc<Image>> {
    thread_local! {
        static KNOWN: RefCell<HashMap<String, Option<Arc<Image>>>> = RefCell::default();
    }
    KNOWN.with_borrow_mut(|known| {
        if let Some(image) = known.get(url) {
            return image.clone();
        }
        let image = decode(url);
        known.insert(url.to_string(), image.clone());
        image
    })
}

fn decode(url: &str) -> Option<Arc<Image>> {
    use base64::Engine as _;
    let (kind, data) = url.strip_prefix("data:image/")?.split_once(";base64,")?;
    let format = match kind {
        "png" => ImageFormat::Png,
        "jpeg" => ImageFormat::Jpeg,
        "webp" => ImageFormat::Webp,
        _ => return None,
    };
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(data)
        .ok()?;
    Some(Arc::new(Image::from_bytes(format, bytes)))
}

/// `#rrggbb`, the accent of a teammate.
fn accent_color(accent: &str) -> Option<Hsla> {
    let value = accent.strip_prefix('#').filter(|hex| hex.len() == 6)?;
    u32::from_str_radix(value, 16)
        .ok()
        .map(|value| rgb(value).into())
}

pub fn avatar(name: &str, icon: Option<&str>, accent: Option<&str>, size: Size, p: Palette) -> Div {
    ringed(
        name,
        icon,
        accent.and_then(accent_color).unwrap_or(p.border),
        size,
        p,
    )
}

pub fn ringed(name: &str, icon: Option<&str>, ring: Hsla, size: Size, p: Palette) -> Div {
    let (side, text, width) = size.metrics();
    h_flex()
        .size(px(side))
        .flex_shrink_0()
        .justify_center()
        .rounded_full()
        .bg(p.muted)
        .text_color(p.foreground)
        .text_size(px(text))
        .line_height(px(side))
        .font_weight(FontWeight::NORMAL)
        .shadow(vec![
            BoxShadow::new(px(0.), px(0.), ring).spread_radius(px(width)),
        ])
        .map(|this| match shown(name, icon) {
            Shown::Character(path) => this.child(img(path).size(px(side)).rounded_full()),
            Shown::Picture(image) => this.child(
                img(image)
                    .size(px(side))
                    .rounded_full()
                    .object_fit(ObjectFit::Cover),
            ),
            Shown::Text(text) => this.child(text),
        })
}

#[cfg(test)]
mod tests {
    use super::{Shown, shown};

    #[test]
    fn icons_are_characters_pictures_or_text() {
        let text = |icon| match shown("chief", icon) {
            Shown::Text(text) => text.to_string(),
            Shown::Character(path) => path.to_string(),
            Shown::Picture(_) => "picture".into(),
        };
        assert_eq!(text(None), "C");
        assert_eq!(text(Some("🦊")), "🦊");
        assert_eq!(text(Some("character:navi")), "characters/navi.svg");
        assert_eq!(text(Some("character:x")), "character:x");
        assert_eq!(text(Some("data:image/png;base64,AAAA")), "picture");
        assert_eq!(text(Some("data:text/html;base64,AAAA")), "C");
    }
}
