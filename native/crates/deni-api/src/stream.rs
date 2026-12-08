//! The AI SDK UI message stream that `POST /api/chat` answers with:
//! server-sent events whose `data:` lines hold one JSON chunk each, ending
//! with `data: [DONE]`. [`SseDecoder`] splits bytes into events, [`Chunk`]
//! is one decoded chunk, and [`AssistantDraft`] folds chunks into the
//! assistant message being written.

use serde::Deserialize;

use crate::tools::{ToolCall, collect_sources};

/// Incremental server-sent events decoder: feed bytes as they arrive, take
/// the `data` payload of every complete event.
#[derive(Default)]
pub struct SseDecoder {
    buffer: String,
    /// Bytes of an incomplete UTF-8 sequence carried to the next chunk.
    pending: Vec<u8>,
}

impl SseDecoder {
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the data of each event completed by `bytes`. Multi-line data
    /// is joined with `\n`; comments and other fields are ignored.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<String> {
        self.pending.extend_from_slice(bytes);
        let valid_up_to = match std::str::from_utf8(&self.pending) {
            Ok(_) => self.pending.len(),
            Err(error) => error.valid_up_to(),
        };
        let rest = self.pending.split_off(valid_up_to);
        // Safe: checked above.
        self.buffer
            .push_str(std::str::from_utf8(&self.pending).unwrap_or_default());
        self.pending = rest;

        let mut events = Vec::new();
        loop {
            let normalized = self.buffer.replace("\r\n", "\n");
            if normalized.len() != self.buffer.len() {
                self.buffer = normalized;
            }
            let Some(end) = self.buffer.find("\n\n") else {
                break;
            };
            let block: String = self.buffer.drain(..end + 2).collect();
            let data: Vec<&str> = block
                .lines()
                .filter_map(|line| line.strip_prefix("data:"))
                .map(|value| value.strip_prefix(' ').unwrap_or(value))
                .collect();
            if !data.is_empty() {
                events.push(data.join("\n"));
            }
        }
        events
    }
}

/// One UI message chunk. Types this client does not use yet (tools, files,
/// custom data) decode as [`Chunk::Other`] and are skipped.
#[derive(Clone, Debug, Deserialize, PartialEq)]
#[serde(tag = "type", rename_all = "kebab-case")]
pub enum Chunk {
    Start {
        #[serde(rename = "messageId", default)]
        message_id: Option<String>,
    },
    StartStep,
    FinishStep,
    TextStart {
        id: String,
    },
    TextDelta {
        id: String,
        delta: String,
    },
    TextEnd {
        id: String,
    },
    ReasoningStart {
        id: String,
    },
    ReasoningDelta {
        id: String,
        delta: String,
    },
    ReasoningEnd {
        id: String,
    },
    ToolInputStart {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
    },
    ToolInputAvailable {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(rename = "toolName")]
        tool_name: String,
        #[serde(default)]
        input: serde_json::Value,
    },
    ToolOutputAvailable {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
        #[serde(default)]
        output: serde_json::Value,
    },
    ToolOutputError {
        #[serde(rename = "toolCallId")]
        tool_call_id: String,
    },
    SourceUrl {
        #[serde(rename = "sourceId")]
        source_id: String,
        url: String,
        #[serde(default)]
        title: Option<String>,
    },
    Finish {
        #[serde(rename = "finishReason", default)]
        finish_reason: Option<String>,
    },
    Error {
        #[serde(rename = "errorText")]
        error_text: String,
    },
    Abort {
        #[serde(default)]
        reason: Option<String>,
    },
    #[serde(other)]
    Other,
}

/// Decodes the data of one event; `None` for `[DONE]` and for data that is
/// not a chunk this client understands at all.
pub fn decode_chunk(data: &str) -> Option<Chunk> {
    if data.trim() == "[DONE]" {
        return None;
    }
    serde_json::from_str(data).ok()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Source {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftState {
    Streaming,
    Finished,
    Aborted,
    Failed,
}

/// The assistant message as it streams in: text and reasoning in arrival
/// order of their parts, and the sources the answer cites.
#[derive(Clone, Debug)]
pub struct AssistantDraft {
    pub message_id: Option<String>,
    texts: Vec<(String, String)>,
    reasonings: Vec<(String, String)>,
    /// Server tools (search, browse) in call order.
    pub tools: Vec<ToolCall>,
    pub sources: Vec<Source>,
    pub state: DraftState,
    pub error: Option<String>,
}

impl Default for AssistantDraft {
    fn default() -> Self {
        Self {
            message_id: None,
            texts: Vec::new(),
            reasonings: Vec::new(),
            tools: Vec::new(),
            sources: Vec::new(),
            state: DraftState::Streaming,
            error: None,
        }
    }
}

impl AssistantDraft {
    /// Applies one chunk; returns whether the visible content changed.
    pub fn apply(&mut self, chunk: Chunk) -> bool {
        match chunk {
            Chunk::Start { message_id } => {
                self.message_id = message_id;
                false
            }
            Chunk::TextStart { id } => {
                upsert(&mut self.texts, id);
                false
            }
            Chunk::TextDelta { id, delta } => {
                upsert(&mut self.texts, id).push_str(&delta);
                true
            }
            Chunk::ReasoningStart { id } => {
                upsert(&mut self.reasonings, id);
                false
            }
            Chunk::ReasoningDelta { id, delta } => {
                upsert(&mut self.reasonings, id).push_str(&delta);
                true
            }
            Chunk::ToolInputStart {
                tool_call_id,
                tool_name,
            } => {
                self.tool(&tool_call_id, &tool_name);
                true
            }
            Chunk::ToolInputAvailable {
                tool_call_id,
                tool_name,
                input,
            } => {
                self.tool(&tool_call_id, &tool_name).set_input(&input);
                true
            }
            Chunk::ToolOutputAvailable {
                tool_call_id,
                output,
            } => {
                if let Some(call) = self.tools.iter_mut().find(|call| call.id == tool_call_id) {
                    call.set_output(&output);
                }
                collect_sources(&self.tools, &mut self.sources);
                true
            }
            Chunk::ToolOutputError { tool_call_id } => {
                if let Some(call) = self.tools.iter_mut().find(|call| call.id == tool_call_id) {
                    call.state = crate::tools::ToolState::Failed;
                }
                true
            }
            Chunk::SourceUrl {
                source_id,
                url,
                title,
            } => {
                if !self.sources.iter().any(|source| source.id == source_id) {
                    self.sources.push(Source {
                        id: source_id,
                        url,
                        title,
                    });
                }
                true
            }
            Chunk::Finish { .. } => {
                self.state = DraftState::Finished;
                true
            }
            Chunk::Abort { .. } => {
                self.state = DraftState::Aborted;
                true
            }
            Chunk::Error { error_text } => {
                self.state = DraftState::Failed;
                self.error = Some(error_text);
                true
            }
            Chunk::TextEnd { .. }
            | Chunk::ReasoningEnd { .. }
            | Chunk::StartStep
            | Chunk::FinishStep
            | Chunk::Other => false,
        }
    }

    /// All text parts, separated by blank lines.
    pub fn text(&self) -> String {
        join_parts(&self.texts)
    }

    pub fn reasoning(&self) -> String {
        join_parts(&self.reasonings)
    }

    fn tool(&mut self, id: &str, name: &str) -> &mut ToolCall {
        if let Some(index) = self.tools.iter().position(|call| call.id == id) {
            &mut self.tools[index]
        } else {
            self.tools.push(ToolCall::new(id, name));
            self.tools.last_mut().expect("just pushed")
        }
    }

    pub fn has_text(&self) -> bool {
        self.texts.iter().any(|(_, text)| !text.is_empty())
    }
}

fn upsert(parts: &mut Vec<(String, String)>, id: String) -> &mut String {
    if let Some(index) = parts.iter().position(|(part_id, _)| *part_id == id) {
        &mut parts[index].1
    } else {
        parts.push((id, String::new()));
        &mut parts.last_mut().expect("just pushed").1
    }
}

fn join_parts(parts: &[(String, String)]) -> String {
    parts
        .iter()
        .map(|(_, text)| text.as_str())
        .filter(|text| !text.is_empty())
        .collect::<Vec<_>>()
        .join("\n\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_events_across_chunks_and_utf8_boundaries() {
        let mut decoder = SseDecoder::new();
        let payload = "data: {\"type\":\"text-delta\",\"id\":\"t\",\"delta\":\"日本\"}\n\n";
        let bytes = payload.as_bytes();
        // Split inside the multi-byte character.
        let cut = payload.find('日').unwrap() + 1;
        assert!(decoder.push(&bytes[..cut]).is_empty());
        let events = decoder.push(&bytes[cut..]);
        assert_eq!(events.len(), 1);
        assert_eq!(
            decode_chunk(&events[0]),
            Some(Chunk::TextDelta {
                id: "t".into(),
                delta: "日本".into()
            })
        );
    }

    #[test]
    fn handles_crlf_comments_and_done() {
        let mut decoder = SseDecoder::new();
        let events =
            decoder.push(b": keepalive\r\n\r\ndata: {\"type\":\"start\"}\r\n\r\ndata: [DONE]\n\n");
        assert_eq!(
            events,
            vec!["{\"type\":\"start\"}".to_string(), "[DONE]".to_string()]
        );
        assert_eq!(decode_chunk(&events[1]), None);
    }

    #[test]
    fn unknown_chunks_are_skipped() {
        assert_eq!(
            decode_chunk(r#"{"type":"tool-input-delta","toolCallId":"x","inputTextDelta":"{"}"#),
            Some(Chunk::Other)
        );
        assert_eq!(
            decode_chunk(r#"{"type":"data-usage","data":{}}"#),
            Some(Chunk::Other)
        );
    }

    #[test]
    fn draft_folds_a_stream() {
        let stream = [
            r#"{"type":"start","messageId":"m1"}"#,
            r#"{"type":"start-step"}"#,
            r#"{"type":"reasoning-start","id":"r"}"#,
            r#"{"type":"reasoning-delta","id":"r","delta":"考え"}"#,
            r#"{"type":"reasoning-end","id":"r"}"#,
            r#"{"type":"text-start","id":"a"}"#,
            r#"{"type":"text-delta","id":"a","delta":"こん"}"#,
            r#"{"type":"text-delta","id":"a","delta":"にちは"}"#,
            r#"{"type":"source-url","sourceId":"s1","url":"https://example.com","title":"Ex"}"#,
            r#"{"type":"source-url","sourceId":"s1","url":"https://example.com"}"#,
            r#"{"type":"text-end","id":"a"}"#,
            r#"{"type":"finish","finishReason":"stop"}"#,
        ];
        let mut draft = AssistantDraft::default();
        for data in stream {
            draft.apply(decode_chunk(data).unwrap());
        }
        assert_eq!(draft.message_id.as_deref(), Some("m1"));
        assert_eq!(draft.reasoning(), "考え");
        assert_eq!(draft.text(), "こんにちは");
        assert_eq!(draft.sources.len(), 1);
        assert_eq!(draft.state, DraftState::Finished);
    }

    #[test]
    fn draft_tracks_search_tools_and_their_sources() {
        let mut draft = AssistantDraft::default();
        for data in [
            r#"{"type":"tool-input-start","toolCallId":"c1","toolName":"search"}"#,
            r#"{"type":"tool-input-available","toolCallId":"c1","toolName":"search","input":{"query":"rust"}}"#,
            r#"{"type":"tool-output-available","toolCallId":"c1","output":[{"id":1,"url":"https://a.dev","title":"A"}]}"#,
        ] {
            draft.apply(decode_chunk(data).unwrap());
        }
        assert_eq!(draft.tools.len(), 1);
        assert_eq!(draft.tools[0].target.as_deref(), Some("rust"));
        assert_eq!(draft.tools[0].state, crate::tools::ToolState::Done);
        assert_eq!(draft.sources[0].id, "1");
    }

    #[test]
    fn draft_records_errors() {
        let mut draft = AssistantDraft::default();
        draft.apply(decode_chunk(r#"{"type":"error","errorText":"quota"}"#).unwrap());
        assert_eq!(draft.state, DraftState::Failed);
        assert_eq!(draft.error.as_deref(), Some("quota"));
    }
}
