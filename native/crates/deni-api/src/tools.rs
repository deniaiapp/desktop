//! The chat's server tools as the UI shows them: `search` (web search, whose
//! numbered results the answer cites as `[cite:N]`) and `browse` (opening a
//! page). Built from stored `tool-*` parts and from streamed `tool-*` chunks.

use serde_json::Value;

use crate::stream::Source;

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolKind {
    Search,
    Browse,
    Other(String),
}

impl ToolKind {
    pub fn from_name(name: &str) -> Self {
        match name {
            "search" => Self::Search,
            "browse" => Self::Browse,
            other => Self::Other(other.to_string()),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ToolState {
    Running,
    Done,
    Failed,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ToolCall {
    pub id: String,
    pub kind: ToolKind,
    pub state: ToolState,
    /// The search query, or the page URL for `browse`.
    pub target: Option<String>,
    /// Search results, or the opened page for `browse`.
    pub results: Vec<Source>,
}

impl ToolCall {
    pub fn new(id: impl Into<String>, name: &str) -> Self {
        Self {
            id: id.into(),
            kind: ToolKind::from_name(name),
            state: ToolState::Running,
            target: None,
            results: Vec::new(),
        }
    }

    /// A stored `tool-<name>` part (`state`, `input`, `output`, `toolCallId`).
    pub fn from_part(part: &Value) -> Option<Self> {
        let kind = part.get("type")?.as_str()?.strip_prefix("tool-")?;
        let id = part
            .get("toolCallId")
            .and_then(Value::as_str)
            .unwrap_or_default();
        let mut call = Self::new(id, kind);
        if let Some(input) = part.get("input") {
            call.set_input(input);
        }
        match part.get("state").and_then(Value::as_str) {
            Some("output-available") => {
                if let Some(output) = part.get("output") {
                    call.set_output(output);
                }
            }
            Some("output-error") => call.state = ToolState::Failed,
            _ => {}
        }
        Some(call)
    }

    pub fn set_input(&mut self, input: &Value) {
        let input = parse_json_string(input);
        let field = match self.kind {
            ToolKind::Search => "query",
            ToolKind::Browse => "url",
            ToolKind::Other(_) => return,
        };
        self.target = input.get(field).and_then(Value::as_str).map(str::to_string);
    }

    pub fn set_output(&mut self, output: &Value) {
        let output = parse_json_string(output);
        self.state = ToolState::Done;
        match self.kind {
            ToolKind::Search => {
                self.results = output
                    .as_array()
                    .map(|items| items.iter().filter_map(source_from_result).collect())
                    .unwrap_or_default();
            }
            ToolKind::Browse => {
                let url = output
                    .get("url")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| self.target.clone());
                let failed = output.get("error").is_some() && output.get("content").is_none();
                if failed {
                    self.state = ToolState::Failed;
                }
                if let Some(url) = url {
                    self.results = vec![Source {
                        id: self.id.clone(),
                        url,
                        title: output
                            .get("title")
                            .and_then(Value::as_str)
                            .map(str::trim)
                            .filter(|title| !title.is_empty())
                            .map(str::to_string),
                    }];
                }
            }
            ToolKind::Other(_) => {}
        }
    }
}

/// Inputs and outputs may arrive as JSON or as a JSON string.
fn parse_json_string(value: &Value) -> Value {
    match value {
        Value::String(text) => serde_json::from_str(text).unwrap_or_else(|_| value.clone()),
        other => other.clone(),
    }
}

/// One search result: `{ id, url, title, content }`; `id` is what `[cite:N]` names.
fn source_from_result(result: &Value) -> Option<Source> {
    let url = result.get("url")?.as_str()?.to_string();
    let id = match result.get("id") {
        Some(Value::Number(number)) => number.to_string(),
        Some(Value::String(text)) => text.clone(),
        _ => url.clone(),
    };
    Some(Source {
        id,
        url,
        title: result
            .get("title")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Adds the results of finished searches to `sources`, skipping URLs already there.
pub fn collect_sources(tools: &[ToolCall], sources: &mut Vec<Source>) {
    for call in tools {
        if call.kind != ToolKind::Search {
            continue;
        }
        for result in &call.results {
            if !sources.iter().any(|source| source.url == result.url) {
                sources.push(result.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn reads_a_stored_search_part() {
        let part = json!({
            "type": "tool-search",
            "toolCallId": "call_1",
            "state": "output-available",
            "input": "{\"query\":\"rust ownership\"}",
            "output": [
                {"id": 1, "url": "https://doc.rust-lang.org/book/ch04-01.html", "title": "What is Ownership?", "content": "..."},
                {"id": 2, "url": "https://example.com", "title": "Example"}
            ]
        });
        let call = ToolCall::from_part(&part).unwrap();
        assert_eq!(call.kind, ToolKind::Search);
        assert_eq!(call.state, ToolState::Done);
        assert_eq!(call.target.as_deref(), Some("rust ownership"));
        assert_eq!(call.results.len(), 2);
        assert_eq!(call.results[0].id, "1");
    }

    #[test]
    fn running_and_failed_parts() {
        let running = ToolCall::from_part(&json!({"type": "tool-browse", "state": "input-available", "input": {"url": "https://a.dev"}})).unwrap();
        assert_eq!(running.state, ToolState::Running);
        assert_eq!(running.target.as_deref(), Some("https://a.dev"));
        let failed =
            ToolCall::from_part(&json!({"type": "tool-search", "state": "output-error"})).unwrap();
        assert_eq!(failed.state, ToolState::Failed);
        assert!(ToolCall::from_part(&json!({"type": "text"})).is_none());
    }
}
