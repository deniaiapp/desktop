//! Reading `UIMessage` parts into what the chat shows: the thought process
//! (reasoning and web tools in order), the text parts, sources, files and
//! questionnaires. Unknown parts are skipped.

use serde_json::Value;

use crate::stream::Source;
use crate::tools::{Questionnaire, QuestionnaireCall, ToolCall, ToolKind, ToolState};
use crate::types::{Attachment, ChatMessage};

/// One row of the thought process.
#[derive(Clone, Debug, PartialEq)]
pub enum Thought {
    /// A section of the model's reasoning. `title` is empty without a heading.
    Reasoning {
        title: String,
        body: String,
    },
    Tool(ToolCall),
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct MessageContent {
    pub texts: Vec<String>,
    pub thoughts: Vec<Thought>,
    /// `source-url` parts, listed under the answer.
    pub sources: Vec<Source>,
    /// Search results that `[cite:N]` markers name.
    pub citations: Vec<Source>,
    pub files: Vec<Attachment>,
    pub questionnaires: Vec<QuestionnaireCall>,
    /// Results of the retired image and video tools in old chats.
    pub image_result: bool,
    pub video_result: bool,
}

impl MessageContent {
    /// All text parts, separated by blank lines.
    pub fn text(&self) -> String {
        self.texts
            .iter()
            .map(String::as_str)
            .filter(|text| !text.is_empty())
            .collect::<Vec<_>>()
            .join("\n\n")
    }
}

pub fn read(message: &ChatMessage) -> MessageContent {
    let mut content = MessageContent::default();
    for part in &message.parts {
        let string = |key: &str| part.get(key).and_then(Value::as_str);
        let done = string("state") == Some("output-available");
        match string("type").unwrap_or_default() {
            "text" => content
                .texts
                .push(string("text").unwrap_or_default().to_string()),
            "reasoning" => content
                .thoughts
                .extend(reasoning_sections(string("text").unwrap_or_default())),
            "source-url" => {
                let Some(url) = string("url") else { continue };
                content.sources.push(Source {
                    id: string("sourceId").unwrap_or(url).to_string(),
                    url: url.to_string(),
                    title: string("title").map(str::to_string),
                    description: None,
                });
            }
            "file" => {
                let Some(url) = string("url") else { continue };
                content.files.push(Attachment {
                    filename: string("filename").unwrap_or("file").to_string(),
                    media_type: string("mediaType").unwrap_or_default().to_string(),
                    url: url.to_string(),
                    size: 0,
                });
            }
            "tool-image" => content.image_result |= done,
            "tool-video" => content.video_result |= done,
            "tool-questionnaire" => {
                if let Some(call) = QuestionnaireCall::from_part(part) {
                    content.questionnaires.push(call);
                }
            }
            "tool-search" | "tool-browse" => {
                let Some(call) = ToolCall::from_part(part) else {
                    continue;
                };
                if call.kind == ToolKind::Search && call.state == ToolState::Done {
                    for result in &call.results {
                        if !content.citations.iter().any(|known| known.id == result.id) {
                            content.citations.push(result.clone());
                        }
                    }
                }
                content.thoughts.push(Thought::Tool(call));
            }
            _ => {}
        }
    }
    content.questionnaires = unique_questionnaires(content.questionnaires);
    content
}

/// Continuations saved by older versions repeat a questionnaire: the last copy
/// of each title stays.
fn unique_questionnaires(calls: Vec<QuestionnaireCall>) -> Vec<QuestionnaireCall> {
    let title = |call: &QuestionnaireCall| {
        call.questionnaire
            .as_ref()
            .map(|form: &Questionnaire| form.title.clone())
    };
    let mut unique: Vec<QuestionnaireCall> = Vec::new();
    for call in calls {
        let name = title(&call);
        match unique
            .iter()
            .position(|known| known.id == call.id || (name.is_some() && title(known) == name))
        {
            Some(index) => unique[index] = call,
            None => unique.push(call),
        }
    }
    unique
}

/// Splits reasoning at lines that hold only a `**heading**`.
fn reasoning_sections(text: &str) -> Vec<Thought> {
    let text = text.replace("\r\n", "\n");
    let mut sections: Vec<(String, Vec<&str>)> = Vec::new();
    for line in text.split('\n') {
        let heading = line
            .trim()
            .strip_prefix("**")
            .and_then(|rest| rest.strip_suffix("**"))
            .filter(|title| !title.is_empty() && !title.contains("**"));
        match (heading, sections.last_mut()) {
            (Some(title), _) => sections.push((title.trim().to_string(), Vec::new())),
            (None, Some((_, lines))) => lines.push(line),
            (None, None) => sections.push((String::new(), vec![line])),
        }
    }
    sections
        .into_iter()
        .map(|(title, lines)| Thought::Reasoning {
            title,
            body: lines.join("\n").trim().to_string(),
        })
        // Blank lines before the first heading are not a section.
        .filter(|thought| {
            !matches!(thought, Thought::Reasoning { title, body } if title.is_empty() && body.is_empty())
        })
        .collect()
}

/// How `[cite:N]` markers are written out.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum CitationStyle {
    /// A link whose text is inline code, drawn as the web's pill.
    Pill,
    /// ` ([title](url))`, for copying and exports.
    Markdown,
    /// Dropped, for reading aloud.
    None,
}

/// Rewrites `[cite:3]` and `[cite:3,5]`. Unknown ids are dropped, and an
/// incomplete marker at the end (mid-stream) is held back.
pub fn render_citations(markdown: &str, sources: &[Source], style: CitationStyle) -> String {
    let mut out = String::with_capacity(markdown.len());
    let mut rest = markdown;
    while let Some(start) = rest.find("[cite:") {
        let after = &rest[start + "[cite:".len()..];
        let is_id_list = |body: &str| {
            !body.trim().is_empty()
                && body
                    .chars()
                    .all(|c| c.is_ascii_digit() || c == ',' || c == ' ')
        };
        match after.find(']') {
            Some(end) if is_id_list(&after[..end]) => {
                out.push_str(rest[..start].trim_end_matches([' ', '\t']));
                let mut cited: Vec<&Source> = Vec::new();
                for id in after[..end].split(',').map(str::trim) {
                    if let Some(source) = sources.iter().find(|source| source.id == id)
                        && !cited.contains(&source)
                    {
                        cited.push(source);
                    }
                }
                match style {
                    CitationStyle::Pill if !cited.is_empty() => {
                        let label = label(cited[0]).replace('`', "'");
                        let (url, title) = (link(&cited[0].url), cite_title(&cited));
                        out.push_str(&format!("[`{label}`]({url} \"{title}\")"));
                    }
                    CitationStyle::Markdown if !cited.is_empty() => {
                        let links: Vec<String> = cited
                            .iter()
                            .map(|source| {
                                let title = label(source)
                                    .replace('\\', "\\\\")
                                    .replace('[', "\\[")
                                    .replace(']', "\\]");
                                format!("[{title}]({})", link(&source.url))
                            })
                            .collect();
                        out.push_str(&format!(" ({})", links.join(", ")));
                    }
                    _ => {}
                }
                rest = &after[end + 1..];
            }
            Some(_) => {
                out.push_str(&rest[..start]);
                out.push_str("[cite:");
                rest = after;
            }
            None => {
                out.push_str(&rest[..start]);
                return out;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The sources of a citation as the title of its link, so that the view can
/// tell it from other links and show what is behind it.
fn cite_title(sources: &[&Source]) -> String {
    let json = serde_json::to_string(sources).unwrap_or_default();
    let encoded: String = url::form_urlencoded::byte_serialize(json.as_bytes()).collect();
    format!("{CITE}{encoded}")
}

/// Reads the sources back from the title of a link.
pub fn cited_sources(title: &str) -> Option<Vec<Source>> {
    let encoded = title.strip_prefix(CITE)?;
    let query = format!("s={encoded}");
    let (_, json) = url::form_urlencoded::parse(query.as_bytes()).next()?;
    serde_json::from_str(&json)
        .ok()
        .filter(|sources: &Vec<Source>| !sources.is_empty())
}

const CITE: &str = "cite=";

/// The name a source goes by: its title, or else its host.
pub fn label(source: &Source) -> String {
    source
        .title
        .as_deref()
        .map(str::trim)
        .filter(|title| !title.is_empty())
        .map(str::to_string)
        .unwrap_or_else(|| host(&source.url))
}

fn link(url: &str) -> String {
    if url.contains([' ', '(', ')', '<', '>']) {
        format!(
            "<{}>",
            url.replace(' ', "%20")
                .replace('<', "%3C")
                .replace('>', "%3E")
        )
    } else {
        url.to_string()
    }
}

/// `www.example.com/path` → `www.example.com`, as `URL.hostname` gives it.
pub fn host(url: &str) -> String {
    let without_scheme = url.split("://").nth(1).unwrap_or(url);
    without_scheme
        .split(['/', '?', '#', ':'])
        .next()
        .unwrap_or_default()
        .to_string()
}

/// Whether a link from a message may open in the browser.
pub fn is_web_url(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https" | "mailto"))
}

/// The chat as a Markdown document.
pub fn export_markdown(messages: &[ChatMessage], title: Option<&str>) -> String {
    let mut lines: Vec<String> = Vec::new();
    if let Some(title) = title {
        lines.extend([format!("# {title}"), String::new()]);
    }
    for message in messages {
        let text = export_text(message);
        let heading = match message.role.as_str() {
            "user" => "**User**",
            "assistant" => "**Assistant**",
            _ => continue,
        };
        if text.trim().is_empty() {
            continue;
        }
        lines.extend([heading.into(), String::new(), text, String::new()]);
    }
    lines.join("\n")
}

/// The text of a message with its citations written out.
pub fn export_text(message: &ChatMessage) -> String {
    let content = read(message);
    content
        .texts
        .iter()
        .map(|text| render_citations(text, &content.citations, CitationStyle::Markdown))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn assistant(parts: Vec<Value>) -> ChatMessage {
        ChatMessage {
            id: "m".into(),
            role: "assistant".into(),
            parts,
            metadata: None,
        }
    }

    fn source(id: &str, url: &str, title: Option<&str>) -> Source {
        Source {
            description: None,
            id: id.into(),
            url: url.into(),
            title: title.map(str::to_string),
        }
    }

    #[test]
    fn reads_parts_in_order() {
        let content = read(&assistant(vec![
            json!({"type": "step-start"}),
            json!({"type": "reasoning", "text": "**Plan**\nlook it up\n**Check**\ncompare"}),
            json!({"type": "tool-search", "toolCallId": "c", "state": "output-available", "output": [{"id": 1, "url": "https://a.dev", "title": "A"}]}),
            json!({"type": "text", "text": "one"}),
            json!({"type": "text", "text": "two"}),
            json!({"type": "source-url", "sourceId": "s", "url": "https://www.rfc-editor.org/x"}),
        ]));
        assert_eq!(content.text(), "one\n\ntwo");
        assert_eq!(content.thoughts.len(), 3);
        assert_eq!(
            content.thoughts[0],
            Thought::Reasoning {
                title: "Plan".into(),
                body: "look it up".into()
            }
        );
        assert_eq!(content.citations.len(), 1);
        assert_eq!(content.sources.len(), 1);
    }

    #[test]
    fn citations() {
        let sources = [
            source("1", "https://a.dev/x", Some("Title [1]")),
            source("2", "https://b.dev", None),
        ];
        let render = |text, style| render_citations(text, &sources, style);
        let pill = render("a [cite:1, 2] b [cite:9].", CitationStyle::Pill);
        let (link, title) = pill.split_once(" \"").unwrap();
        assert_eq!(link, "a[`Title [1]`](https://a.dev/x");
        let (title, rest) = title.split_once("\")").unwrap();
        assert_eq!(rest, " b.");
        assert_eq!(super::cited_sources(title), Some(sources.to_vec()));
        assert_eq!(super::cited_sources("A title"), None);
        assert_eq!(
            render("a[cite:1]", CitationStyle::Markdown),
            "a ([Title \\[1\\]](https://a.dev/x))"
        );
        assert_eq!(render("a [cite:1].", CitationStyle::None), "a.");
        assert_eq!(render("text [cite:1", CitationStyle::Pill), "text ");
        assert_eq!(render("[cite:x]", CitationStyle::Pill), "[cite:x]");
    }

    #[test]
    fn only_web_links_open() {
        assert!(is_web_url("https://deniai.app"));
        assert!(!is_web_url("file:///c:/windows"));
        assert!(!is_web_url("javascript:alert(1)"));
    }

    #[test]
    fn exports_markdown() {
        let messages = [
            ChatMessage::user("u", "hi", &[]),
            assistant(vec![json!({"type": "text", "text": "hello"})]),
        ];
        assert_eq!(
            export_markdown(&messages, Some("T")),
            "# T\n\n**User**\n\nhi\n\n**Assistant**\n\nhello\n"
        );
    }
}
