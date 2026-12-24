//! What the user reads when a request fails. The server answers in English;
//! known sentences are translated like the web app does, others are shown only
//! when they were written for people.

use deni_api::ApiError;
use gpui_kit::SharedString;

use crate::i18n::{tr, trf};

pub fn message(error: &ApiError) -> SharedString {
    if let Some(text) = error.message()
        && let Some(known) = sentence(text)
    {
        return known;
    }
    match error {
        ApiError::Unauthorized => tr("You need to sign in to do that"),
        ApiError::Network(_) => {
            tr("Couldn't reach the server. Check your connection and try again.")
        }
        ApiError::Decode(_) => tr("Something went wrong on our side. Please try again."),
        ApiError::Server {
            status, message, ..
        } => match status {
            _ if is_sentence(message) => message.clone().into(),
            400 | 422 => tr("The request was invalid"),
            403 => tr("You don't have permission to do that"),
            404 => tr("Not found"),
            409 => tr("That conflicts with the current state. Refresh and try again."),
            413 => tr("The data is too large"),
            429 => tr("Too many requests. Please try again later."),
            _ => tr("Something went wrong on our side. Please try again."),
        },
    }
}

/// The error of a chat answer, sent as text inside the stream.
pub fn chat(text: &str) -> SharedString {
    let text = serde_json::from_str::<serde_json::Value>(text)
        .ok()
        .and_then(|value| {
            ["message", "error"]
                .iter()
                .find_map(|key| value.get(key)?.as_str().map(str::to_string))
        })
        .unwrap_or_else(|| text.to_string());
    let text = text.trim();
    sentence(text).unwrap_or_else(|| {
        if is_sentence(text) {
            text.to_string().into()
        } else {
            tr("An unexpected error occurred.")
        }
    })
}

/// Written for people: a sentence, not a code or a stack trace.
fn is_sentence(text: &str) -> bool {
    text.len() <= 300 && text.contains(' ') && text.ends_with('.') && !text.contains(['{', '\n'])
}

fn sentence(text: &str) -> Option<SharedString> {
    let around = |suffix: &str| text.strip_suffix(suffix).filter(|rest| !rest.is_empty());
    if let Some(provider) = around(" models are currently unavailable. Please try again later.") {
        return Some(trf(
            "{provider} models are currently unavailable. Please try again later.",
            &[("provider", provider)],
        ));
    }
    if let Some(provider) =
        around(" models are experiencing high demand right now. Please try again later.")
    {
        return Some(trf(
            "{provider} models are experiencing high demand right now. Please try again later.",
            &[("provider", provider)],
        ));
    }
    let long = " Start a new chat or trim earlier messages/files.";
    if let Some((model, rest)) = text.split_once(" exceeded its context window")
        && let Some(detail) = rest.strip_suffix(long)
    {
        let tokens = detail
            .trim()
            .strip_prefix('(')
            .and_then(|detail| detail.strip_suffix(" tokens)."));
        return Some(match tokens {
            Some(tokens) => trf(
                "{model} exceeded its context window ({tokens} tokens). Start a new chat or trim earlier messages/files.",
                &[("model", model), ("tokens", tokens)],
            ),
            None => trf(
                "{model} exceeded its context window. Start a new chat or trim earlier messages/files.",
                &[("model", model)],
            ),
        });
    }
    Some(match text {
        "You've hit the usage limit for your plan." | "Usage limit reached for your plan." => {
            tr("You've hit the usage limit for your plan.")
        }
        "This model is not available on your plan. Upgrade to Plus or higher to use it." => {
            tr("This model is not available on your plan. Upgrade to Plus or higher to use it.")
        }
        "This model is available on the Pro plan. Upgrade to Pro to use it." => {
            tr("This model is available on the Pro plan. Upgrade to Pro to use it.")
        }
        "Pro mode is not available on your plan. Upgrade to Plus or higher to use it." => {
            tr("Pro mode is not available on your plan. Upgrade to Plus or higher to use it.")
        }
        "Invalid or oversized attachment" => tr(
            "An attachment in this chat can't be used. It may be too large, unsupported, or unavailable.",
        ),
        "The model provider's content filter blocked this request. Change your message or attachments and try again." => {
            tr(
                "The model provider's content filter blocked this request. Change your message or attachments and try again.",
            )
        }
        "Too many requests. Please slow down." => tr("Too many requests. Please slow down."),
        "Chat not found" => tr("This chat couldn't be found. It may have been deleted."),
        "Too many uploads. Please slow down." => tr("Too many uploads. Please slow down."),
        "Text file is too large (max 2 MB)." => tr("Text file is too large (max 2 MB)."),
        "Attachment is too large." => tr("Attachment is too large."),
        "Unsupported attachment type." => tr("Unsupported attachment type."),
        "Attachment upload failed." => tr("Attachment upload failed."),
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stream_errors_read_as_sentences() {
        assert_eq!(
            chat("Anthropic models are currently unavailable. Please try again later."),
            "Anthropic models are currently unavailable. Please try again later."
        );
        assert_eq!(chat("TypeError: x\n at y"), "An unexpected error occurred.");
        assert_eq!(
            chat(r#"{"error":"Too many requests. Please slow down."}"#),
            "Too many requests. Please slow down."
        );
    }
}
