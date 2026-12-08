//! Reading stored transcript messages (`UIMessage` parts) into what the chat
//! view shows: text, reasoning and sources. Tool, file and data parts are
//! skipped for now.

use crate::stream::Source;
use crate::tools::{ToolCall, collect_sources};
use crate::types::{Attachment, ChatMessage};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageContent {
    pub text: String,
    pub reasoning: String,
    pub tools: Vec<ToolCall>,
    pub sources: Vec<Source>,
    pub files: Vec<Attachment>,
}

pub fn read(message: &ChatMessage) -> MessageContent {
    let mut texts = Vec::new();
    let mut reasonings = Vec::new();
    let mut sources = Vec::new();
    let mut tools = Vec::new();
    let mut files = Vec::new();
    for part in &message.parts {
        let kind = part
            .get("type")
            .and_then(|value| value.as_str())
            .unwrap_or_default();
        let text = || {
            part.get("text")
                .and_then(|value| value.as_str())
                .unwrap_or_default()
        };
        match kind {
            "text" => texts.push(text().to_string()),
            "reasoning" => reasonings.push(text().to_string()),
            "source-url" => {
                let id = part
                    .get("sourceId")
                    .and_then(|value| value.as_str())
                    .unwrap_or_default()
                    .to_string();
                let Some(url) = part.get("url").and_then(|value| value.as_str()) else {
                    continue;
                };
                if !sources.iter().any(|source: &Source| source.id == id) {
                    sources.push(Source {
                        id,
                        url: url.to_string(),
                        title: part
                            .get("title")
                            .and_then(|value| value.as_str())
                            .map(str::to_string),
                    });
                }
            }
            "file" => {
                if let Some(url) = part.get("url").and_then(|value| value.as_str()) {
                    files.push(Attachment {
                        filename: part
                            .get("filename")
                            .and_then(|value| value.as_str())
                            .unwrap_or("file")
                            .to_string(),
                        media_type: part
                            .get("mediaType")
                            .and_then(|value| value.as_str())
                            .unwrap_or_default()
                            .to_string(),
                        url: url.to_string(),
                    });
                }
            }
            kind if kind.starts_with("tool-") => {
                if let Some(call) = ToolCall::from_part(part) {
                    tools.push(call);
                }
            }
            _ => {}
        }
    }
    collect_sources(&tools, &mut sources);
    MessageContent {
        text: join(texts),
        reasoning: join(reasonings),
        tools,
        sources,
        files,
    }
}

fn join(parts: Vec<String>) -> String {
    parts
        .into_iter()
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// Rewrites the server's `[cite:N]` markers (the search result id `N`, or
/// else the N-th source) as
/// Markdown links whose text is the source's host in inline code, styled like
/// the web's citation pill. An incomplete marker at the end (mid-stream) is
/// held back until its closing bracket arrives.
pub fn render_citations(markdown: &str, sources: &[Source]) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(start) = rest.find("[cite:") {
        out.push_str(&rest[..start]);
        let after = &rest[start + "[cite:".len()..];
        match after.find(']') {
            Some(end)
                if end > 0 && after[..end].chars().all(|c| c.is_ascii_digit() || c == ',') =>
            {
                for n in after[..end].split(',') {
                    let n = n.trim();
                    let by_id = sources.iter().find(|source| source.id == n);
                    let by_index = n
                        .parse::<usize>()
                        .ok()
                        .and_then(|index| index.checked_sub(1))
                        .and_then(|index| sources.get(index));
                    if let Some(source) = by_id.or(by_index) {
                        out.push_str(&format!(" [`{}`]({})", host(&source.url), source.url));
                    }
                }
                rest = &after[end + 1..];
            }
            Some(_) => {
                out.push_str("[cite:");
                rest = after;
            }
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// `www.example.com/path` → `example.com`.
pub fn host(url: &str) -> String {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    let host = without_scheme
        .split(['/', '?', '#'])
        .next()
        .unwrap_or_default();
    host.strip_prefix("www.").unwrap_or(host).to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_text_reasoning_and_sources() {
        let message = ChatMessage {
            id: "m".into(),
            role: "assistant".into(),
            parts: vec![
                json!({"type": "step-start"}),
                json!({"type": "reasoning", "text": "think"}),
                json!({"type": "text", "text": "hello"}),
                json!({"type": "tool-search", "state": "output-available"}),
                json!({"type": "source-url", "sourceId": "s", "url": "https://www.rfc-editor.org/x"}),
            ],
            metadata: None,
        };
        let content = read(&message);
        assert_eq!(content.text, "hello");
        assert_eq!(content.reasoning, "think");
        assert_eq!(content.sources.len(), 1);
    }

    #[test]
    fn citations_become_host_pills() {
        let sources = vec![Source {
            id: "s".into(),
            url: "https://www.rfc-editor.org/rfc/rfc8252".into(),
            title: None,
        }];
        assert_eq!(
            render_citations("a[cite:1] b [cite:9]", &sources),
            "a [`rfc-editor.org`](https://www.rfc-editor.org/rfc/rfc8252) b "
        );
        assert_eq!(render_citations("text [cite:1", &sources), "text ");
    }
}
