//! The interface language: Japanese or English, like the web app. Source
//! strings are the English ones; `messages.rs` (generated from the web app's
//! catalogs, `tools/gen-i18n.mjs`) holds the Japanese text of each.

mod messages;

use std::sync::atomic::{AtomicBool, Ordering};

use desktop_shell::settings::Language;
use gpui_kit::SharedString;

static JAPANESE: AtomicBool = AtomicBool::new(false);

/// Applies the language preference; `System` follows the OS.
pub fn set_language(language: Language) {
    JAPANESE.store(resolves_to_japanese(language), Ordering::Relaxed);
}

/// `DENI_AI_LANGUAGE` (testing) wins over the preference.
fn resolves_to_japanese(language: Language) -> bool {
    match std::env::var("DENI_AI_LANGUAGE").as_deref() {
        Ok("ja") => return true,
        Ok("en") => return false,
        _ => {}
    }
    match language {
        Language::Japanese => true,
        Language::English => false,
        Language::System => sys_locale::get_locale()
            .is_some_and(|locale| locale.to_ascii_lowercase().starts_with("ja")),
    }
}

pub fn is_japanese() -> bool {
    JAPANESE.load(Ordering::Relaxed)
}

/// The value of the `Accept-Language` header: the server localizes Run's
/// messages and default teammates with it.
pub fn accept_language() -> &'static str {
    if is_japanese() { "ja" } else { "en" }
}

/// `english` in the current language; text without a translation stays as is.
pub fn tr(english: &str) -> SharedString {
    if is_japanese()
        && let Ok(index) = messages::JA.binary_search_by(|(key, _)| (*key).cmp(english))
    {
        return SharedString::new_static(messages::JA[index].1);
    }
    english.to_string().into()
}

/// Marks `english` for translation where [`tr`] gets it from a variable.
pub const fn msg(english: &'static str) -> &'static str {
    english
}

/// [`tr`] with `{name}` placeholders filled.
pub fn trf(english: &str, values: &[(&str, &str)]) -> SharedString {
    let mut text = tr(english).to_string();
    for (name, value) in values {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text.into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_table_is_sorted_and_keeps_placeholders() {
        assert!(messages::JA.windows(2).all(|pair| pair[0].0 < pair[1].0));
        for (english, japanese) in messages::JA {
            let mut rest = *english;
            while let Some(start) = rest.find('{') {
                let end = start + rest[start..].find('}').expect("closed placeholder");
                let placeholder = &rest[start..=end];
                assert!(japanese.contains(placeholder), "{english}: {placeholder}");
                rest = &rest[end + 1..];
            }
        }
    }
}
