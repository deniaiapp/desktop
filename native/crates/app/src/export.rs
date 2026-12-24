//! Saving a chat: Markdown and JSON as files, PDF through the browser's print
//! dialog (the web app prints the same plain transcript).

use std::future::Future;
use std::path::PathBuf;
use std::time::Duration;

use deni_api::ApiError;
use deni_api::parts::{export_markdown, export_text};
use deni_api::types::ChatMessage;
use gpui_kit::*;

use crate::chat::view::Export;
use crate::i18n::tr;
use crate::ui;

/// How long the page for printing stays on disk.
const PRINT_PAGE_LIFE: Duration = Duration::from_secs(60);

pub fn save(
    format: Export,
    messages: &[ChatMessage],
    title: Option<&str>,
    window: &mut Window,
    cx: &mut App,
) {
    let (text, extension) = match format {
        Export::Markdown => (export_markdown(messages, title), "md"),
        Export::Json => (
            serde_json::to_string_pretty(messages).unwrap_or_default(),
            "json",
        ),
        Export::Pdf => return print(messages, title, window, cx),
    };
    let directory = downloads();
    let name = format!("{}.{extension}", file_name(title));
    let chosen = cx.prompt_for_new_path(&directory, Some(&name));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = cx
                .background_executor()
                .spawn(async move { std::fs::write(path, text) })
                .await;
            if written.is_err() {
                _ = cx.update(failed);
            }
        })
        .detach();
}

/// Asks where to put `name`, then fetches it and writes it there.
pub fn download(
    name: &str,
    file: impl Future<Output = Result<Vec<u8>, ApiError>> + Send + 'static,
    window: &mut Window,
    cx: &mut App,
) {
    let chosen = cx.prompt_for_new_path(&downloads(), Some(name));
    window
        .spawn(cx, async move |cx| {
            let Ok(Ok(Some(path))) = chosen.await else {
                return;
            };
            let written = cx.update(|_, cx| {
                crate::runtime::io(cx, async move {
                    let bytes = file.await.map_err(|error| crate::run::error_text(&error))?;
                    std::fs::write(path, bytes)
                        .map_err(|_| tr("Something went wrong on our side. Please try again."))
                })
            });
            let Ok(written) = written else { return };
            if let Some(Err(message)) = written.await {
                _ = cx.update(|window, cx| ui::error(message, window, cx));
            }
        })
        .detach();
}

/// Opens the transcript in the browser, which prints it or saves it as PDF.
fn print(messages: &[ChatMessage], title: Option<&str>, window: &mut Window, cx: &mut App) {
    open_page(print_page(messages, title), window, cx);
}

/// Runs the HTML of an answer in the browser, closed in a sandboxed frame.
pub fn preview(html: &str, window: &mut Window, cx: &mut App) {
    open_page(preview_page(html), window, cx);
}

/// The page around untrusted HTML (`artifact-preview-document.ts`): scripts in
/// the frame have no origin, so they cannot reach files or other sites' data.
fn preview_page(html: &str) -> String {
    format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><meta name="referrer" content="no-referrer"><title>{}</title><style>html,body,iframe{{width:100%;height:100%;margin:0;border:0;display:block}}</style></head><body><iframe sandbox="allow-scripts" referrerpolicy="no-referrer" srcdoc="{}"></iframe></body></html>"#,
        escape(&tr("Preview")),
        escape(html).replace('"', "&quot;"),
    )
}

/// Shows `page` in the browser from a file that is removed soon after.
fn open_page(page: String, window: &mut Window, cx: &mut App) {
    let path = std::env::temp_dir().join(format!("deni-ai-{}.html", uuid::Uuid::new_v4()));
    let Some(url) = std::fs::write(&path, page)
        .ok()
        .and_then(|_| url::Url::from_file_path(&path).ok())
    else {
        return failed(window, cx);
    };
    cx.open_url(url.as_str());
    cx.background_executor()
        .spawn({
            let timer = cx.background_executor().timer(PRINT_PAGE_LIFE);
            async move {
                timer.await;
                _ = std::fs::remove_file(path);
            }
        })
        .detach();
}

fn failed(window: &mut Window, cx: &mut App) {
    ui::error(
        tr("Something went wrong on our side. Please try again."),
        window,
        cx,
    );
}

fn downloads() -> PathBuf {
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(PathBuf::from)
        .unwrap_or_default();
    let downloads = home.join("Downloads");
    if downloads.is_dir() { downloads } else { home }
}

/// The title without what file names may not contain.
fn file_name(title: Option<&str>) -> String {
    let name: String = title
        .unwrap_or("chat")
        .chars()
        .map(|c| {
            if c.is_control() || r#"\/:*?"<>|"#.contains(c) {
                '-'
            } else {
                c
            }
        })
        .take(80)
        .collect();
    let name = name.trim().trim_end_matches('.');
    if name.is_empty() {
        "chat".into()
    } else {
        name.into()
    }
}

fn escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn print_page(messages: &[ChatMessage], title: Option<&str>) -> String {
    let title = title.map_or_else(|| tr("Export chat").to_string(), str::to_string);
    let mut body = String::new();
    for message in messages {
        let label = match message.role.as_str() {
            "user" => tr("User"),
            "assistant" => "Deni AI".into(),
            _ => continue,
        };
        let text = export_text(message);
        if !text.trim().is_empty() {
            body.push_str(&format!(
                "<section><h2>{}</h2><p>{}</p></section>\n",
                escape(&label),
                escape(&text)
            ));
        }
    }
    let title = escape(&title);
    format!(
        r#"<!doctype html>
<meta charset="utf-8">
<title>{title}</title>
<style>
body {{ color: #000; background: #fff; font: 12pt/1.5 system-ui, sans-serif; max-width: 48rem; margin: 2rem auto; padding: 0 1rem; }}
h1 {{ font-size: 20pt; }}
h2 {{ font-size: 12pt; break-after: avoid; }}
p {{ white-space: pre-wrap; overflow-wrap: anywhere; }}
</style>
<h1>{title}</h1>
{body}<script>window.addEventListener("load", () => window.print());</script>
"#
    )
}

#[cfg(test)]
mod tests {
    use deni_api::types::ChatMessage;

    use super::{file_name, preview_page, print_page};

    #[test]
    fn the_print_page_keeps_message_html_inert() {
        let messages = [ChatMessage::user("1", "<script>alert(1)</script>", &[])];
        let page = print_page(&messages, Some("a < b"));
        assert!(page.contains("&lt;script&gt;alert(1)&lt;/script&gt;"));
        assert!(page.contains("<h1>a &lt; b</h1>"));
        assert_eq!(page.matches("<script>").count(), 1);
    }

    #[test]
    fn previews_stay_in_their_sandbox() {
        let page = preview_page(r#"" onload="x"><script>alert("&")</script>"#);
        assert!(page.contains(r#"<iframe sandbox="allow-scripts" "#));
        assert!(page.contains("srcdoc=\"&quot; onload=&quot;x&quot;&gt;&lt;script&gt;"));
        assert!(!page.contains("<script>"));
    }

    #[test]
    fn titles_become_safe_file_names() {
        assert_eq!(file_name(Some("a/b: c?")), "a-b- c-");
        assert_eq!(file_name(Some(" . ")), "chat");
        assert_eq!(file_name(None), "chat");
    }
}
