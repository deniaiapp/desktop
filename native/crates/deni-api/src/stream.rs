//! The AI SDK UI message stream that `POST /api/chat` answers with:
//! server-sent events whose `data:` lines hold one JSON chunk each, ending
//! with `data: [DONE]`. [`SseDecoder`] splits bytes into events, [`Chunk`]
//! is one decoded chunk, and [`AssistantDraft`] folds chunks into the
//! assistant message being written.

use std::collections::HashMap;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

use crate::types::ChatMessage;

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

/// One UI message chunk as JSON (`{"type": "text-delta", ...}`).
pub type Chunk = Value;

/// Decodes the data of one event; `None` for `[DONE]` and anything that is not
/// a chunk.
pub fn decode_chunk(data: &str) -> Option<Chunk> {
    if data.trim() == "[DONE]" {
        return None;
    }
    let chunk: Value = serde_json::from_str(data).ok()?;
    chunk.get("type")?.as_str()?;
    Some(chunk)
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Source {
    pub id: String,
    pub url: String,
    pub title: Option<String>,
    /// What the page says, as Markdown.
    pub description: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DraftState {
    Streaming,
    Finished,
    Aborted,
    Failed,
}

/// The assistant message as it streams in, put together part by part the way
/// the AI SDK does (`processUIMessageStream`), so the result equals the stored
/// `UIMessage` and can be sent back as one.
#[derive(Clone, Debug)]
pub struct AssistantDraft {
    pub message: ChatMessage,
    /// Parts that still grow, by chunk id.
    texts: HashMap<String, usize>,
    reasonings: HashMap<String, usize>,
    /// Tool input as it streams, by call id.
    inputs: HashMap<String, String>,
    pub state: DraftState,
    pub error: Option<String>,
}

/// Answers the approval `id` in `message`; returns whether it asked for it.
pub fn respond(message: &mut ChatMessage, id: &str, approved: bool, reason: Option<&str>) -> bool {
    let part = message
        .parts
        .iter_mut()
        .find(|part| part.pointer("/approval/id").and_then(Value::as_str) == Some(id));
    let Some(part) = part else { return false };
    part["state"] = "approval-responded".into();
    part["approval"]["approved"] = approved.into();
    if let Some(reason) = reason {
        part["approval"]["reason"] = reason.into();
    }
    true
}

/// Whether every approval the last step of `message` asked for has its answer,
/// so the message can go back to the server (the SDK's
/// `lastAssistantMessageIsCompleteWithApprovalResponses`).
pub fn approvals_answered(message: &ChatMessage) -> bool {
    let text = |part: &'_ Value, key: &str| {
        part.get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let start = message
        .parts
        .iter()
        .rposition(|part| text(part, "type") == "step-start")
        .map_or(0, |index| index + 1);
    let states: Vec<(String, bool)> = message.parts[start..]
        .iter()
        .filter(|part| {
            let kind = text(part, "type");
            kind.starts_with("tool-") || kind == "dynamic-tool"
        })
        .map(|part| {
            let preliminary = part.get("preliminary") == Some(&Value::Bool(true));
            (text(part, "state"), preliminary)
        })
        .collect();
    message.role == "assistant"
        && states
            .iter()
            .any(|(state, _)| state == "approval-responded")
        && states
            .iter()
            .all(|(state, preliminary)| match state.as_str() {
                "output-available" => !preliminary,
                "output-error" | "output-denied" | "approval-responded" => true,
                _ => false,
            })
}

impl Default for AssistantDraft {
    fn default() -> Self {
        Self::continuing(ChatMessage {
            role: "assistant".into(),
            ..ChatMessage::default()
        })
    }
}

impl AssistantDraft {
    /// Continues `message`: a questionnaire answer or an approval resumes the
    /// message that asked.
    pub fn continuing(message: ChatMessage) -> Self {
        Self {
            message,
            texts: HashMap::new(),
            reasonings: HashMap::new(),
            inputs: HashMap::new(),
            state: DraftState::Streaming,
            error: None,
        }
    }

    /// Applies one chunk; returns whether the message or its state changed.
    pub fn apply(&mut self, chunk: &Chunk) -> bool {
        let text = |key: &str| chunk.get(key).and_then(Value::as_str).unwrap_or_default();
        let id = text("id");
        match text("type") {
            "start" => {
                if let Some(id) = chunk.get("messageId").and_then(Value::as_str) {
                    self.message.id = id.to_string();
                }
                self.merge_metadata(chunk);
                true
            }
            "text-start" => {
                self.start_text("text", id);
                false
            }
            "text-delta" => {
                self.append_text("text", id, text("delta"));
                true
            }
            "text-end" => {
                self.end_text("text", id);
                false
            }
            "reasoning-start" => {
                self.start_text("reasoning", id);
                true
            }
            "reasoning-delta" => {
                self.append_text("reasoning", id, text("delta"));
                true
            }
            "reasoning-end" => {
                self.end_text("reasoning", id);
                false
            }
            "tool-input-start" => {
                self.inputs
                    .insert(text("toolCallId").to_string(), String::new());
                self.tool(chunk, "input-streaming", |_| {});
                true
            }
            "tool-input-delta" => {
                if let Some(input) = self.inputs.get_mut(text("toolCallId")) {
                    input.push_str(text("inputTextDelta"));
                }
                false
            }
            "tool-input-available" => {
                self.tool(chunk, "input-available", |part| {
                    part.insert("input".into(), field(chunk, "input"));
                });
                true
            }
            "tool-input-error" => {
                self.tool(chunk, "output-error", |part| {
                    part.insert("input".into(), field(chunk, "input"));
                    part.insert("errorText".into(), field(chunk, "errorText"));
                });
                true
            }
            "tool-approval-request" => {
                self.tool(chunk, "approval-requested", |part| {
                    // The server checks all of this when the answer comes back.
                    let mut approval = Map::new();
                    for (from, to) in [
                        ("approvalId", "id"),
                        ("approvalDescriptor", "descriptor"),
                        ("inputSchemaInput", "inputSchemaInput"),
                        ("reason", "requestReason"),
                        ("signature", "signature"),
                    ] {
                        if let Some(value) = chunk.get(from) {
                            approval.insert(to.into(), value.clone());
                        }
                    }
                    if chunk.get("isAutomatic") == Some(&Value::Bool(true)) {
                        approval.insert("isAutomatic".into(), true.into());
                    }
                    part.insert("approval".into(), approval.into());
                });
                true
            }
            "tool-approval-response" => {
                let reason = chunk.get("reason").and_then(Value::as_str);
                let approved = chunk.get("approved").and_then(Value::as_bool) == Some(true);
                respond(&mut self.message, text("approvalId"), approved, reason)
            }
            "tool-output-available" => {
                let preliminary = chunk.get("preliminary").and_then(Value::as_bool) == Some(true);
                self.tool(chunk, "output-available", |part| {
                    part.insert("output".into(), field(chunk, "output"));
                    if preliminary {
                        part.insert("preliminary".into(), true.into());
                    } else {
                        part.remove("preliminary");
                    }
                });
                true
            }
            "tool-output-error" => {
                self.tool(chunk, "output-error", |part| {
                    part.insert("errorText".into(), field(chunk, "errorText"));
                });
                true
            }
            "tool-output-denied" => {
                self.tool(chunk, "output-denied", |_| {});
                true
            }
            "source-url" | "source-document" | "file" => {
                self.message.parts.push(chunk.clone());
                true
            }
            "start-step" => {
                self.message.parts.push(json!({ "type": "step-start" }));
                false
            }
            "finish-step" => {
                self.texts.clear();
                self.reasonings.clear();
                false
            }
            "message-metadata" => {
                self.merge_metadata(chunk);
                true
            }
            "finish" => {
                self.merge_metadata(chunk);
                self.state = DraftState::Finished;
                true
            }
            "abort" => {
                self.state = DraftState::Aborted;
                true
            }
            "error" => {
                self.state = DraftState::Failed;
                self.error = Some(text("errorText").to_string());
                true
            }
            kind if kind.starts_with("data-") => {
                if chunk.get("transient").and_then(Value::as_bool) == Some(true) {
                    return false;
                }
                // A data part with a known id replaces the earlier one.
                let existing = chunk.get("id").and_then(|id| {
                    self.message.parts.iter().position(|part| {
                        part.get("type") == chunk.get("type") && part.get("id") == Some(id)
                    })
                });
                match existing {
                    Some(index) => self.message.parts[index] = chunk.clone(),
                    None => self.message.parts.push(chunk.clone()),
                }
                true
            }
            _ => false,
        }
    }

    pub fn has_content(&self) -> bool {
        self.message
            .parts
            .iter()
            .any(|part| part.get("type").and_then(Value::as_str) != Some("step-start"))
    }

    fn open_parts(&mut self, kind: &str) -> &mut HashMap<String, usize> {
        if kind == "text" {
            &mut self.texts
        } else {
            &mut self.reasonings
        }
    }

    fn start_text(&mut self, kind: &str, id: &str) -> usize {
        let index = self.message.parts.len();
        self.message
            .parts
            .push(json!({ "type": kind, "text": "", "state": "streaming" }));
        self.open_parts(kind).insert(id.to_string(), index);
        index
    }

    fn append_text(&mut self, kind: &str, id: &str, delta: &str) {
        let index = match self.open_parts(kind).get(id) {
            Some(index) => *index,
            None => self.start_text(kind, id),
        };
        if let Some(Value::String(text)) = self
            .message
            .parts
            .get_mut(index)
            .and_then(|part| part.get_mut("text"))
        {
            text.push_str(delta);
        }
    }

    fn end_text(&mut self, kind: &str, id: &str) {
        if let Some(index) = self.open_parts(kind).remove(id)
            && let Some(part) = self.message.parts.get_mut(index)
        {
            part["state"] = "done".into();
        }
    }

    /// Creates or updates the `tool-<name>` part of the chunk's call.
    fn tool(&mut self, chunk: &Chunk, state: &str, edit: impl FnOnce(&mut Map<String, Value>)) {
        let call_id = field(chunk, "toolCallId");
        let index = self
            .message
            .parts
            .iter()
            .position(|part| part.get("toolCallId") == Some(&call_id));
        let index = match index {
            Some(index) => index,
            None => {
                let Some(name) = chunk.get("toolName").and_then(Value::as_str) else {
                    return;
                };
                let dynamic = chunk.get("dynamic").and_then(Value::as_bool) == Some(true);
                self.message.parts.push(if dynamic {
                    json!({ "type": "dynamic-tool", "toolName": name, "toolCallId": call_id })
                } else {
                    json!({ "type": format!("tool-{name}"), "toolCallId": call_id })
                });
                self.message.parts.len() - 1
            }
        };
        if let Some(part) = self.message.parts[index].as_object_mut() {
            part.insert("state".into(), state.into());
            for key in ["title", "providerExecuted"] {
                if let Some(value) = chunk.get(key) {
                    part.insert(key.into(), value.clone());
                }
            }
            edit(part);
        }
    }

    fn merge_metadata(&mut self, chunk: &Chunk) {
        let Some(Value::Object(incoming)) = chunk.get("messageMetadata") else {
            return;
        };
        let metadata = self.message.metadata.get_or_insert_with(|| json!({}));
        if let Some(metadata) = metadata.as_object_mut() {
            metadata.extend(incoming.clone());
        }
    }
}

fn field(chunk: &Chunk, key: &str) -> Value {
    chunk.get(key).cloned().unwrap_or(Value::Null)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn draft(chunks: &[Value]) -> AssistantDraft {
        let mut draft = AssistantDraft::default();
        for chunk in chunks {
            draft.apply(chunk);
        }
        draft
    }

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
            Some(json!({"type": "text-delta", "id": "t", "delta": "日本"}))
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
    fn only_typed_chunks_decode() {
        assert!(decode_chunk("[DONE]").is_none());
        assert!(decode_chunk("not json").is_none());
        assert!(decode_chunk("{}").is_none());
        assert!(decode_chunk(r#"{"type":"start-step"}"#).is_some());
    }

    #[test]
    fn a_stream_becomes_a_ui_message() {
        let draft = draft(&[
            json!({"type": "start", "messageId": "m1", "messageMetadata": {"a": 1}}),
            json!({"type": "start-step"}),
            json!({"type": "reasoning-start", "id": "r"}),
            json!({"type": "reasoning-delta", "id": "r", "delta": "hmm"}),
            json!({"type": "reasoning-end", "id": "r"}),
            json!({"type": "tool-input-start", "toolCallId": "c", "toolName": "search"}),
            json!({"type": "tool-input-available", "toolCallId": "c", "toolName": "search", "input": {"query": "q"}}),
            json!({"type": "tool-output-available", "toolCallId": "c", "output": []}),
            json!({"type": "text-start", "id": "t"}),
            json!({"type": "text-delta", "id": "t", "delta": "Hel"}),
            json!({"type": "text-delta", "id": "t", "delta": "lo"}),
            json!({"type": "text-end", "id": "t"}),
            json!({"type": "finish", "messageMetadata": {"b": 2}}),
        ]);
        assert_eq!(draft.state, DraftState::Finished);
        assert_eq!(draft.message.id, "m1");
        assert_eq!(draft.message.metadata, Some(json!({"a": 1, "b": 2})));
        assert_eq!(
            draft.message.parts,
            vec![
                json!({"type": "step-start"}),
                json!({"type": "reasoning", "text": "hmm", "state": "done"}),
                json!({"type": "tool-search", "toolCallId": "c", "state": "output-available", "input": {"query": "q"}, "output": []}),
                json!({"type": "text", "text": "Hello", "state": "done"}),
            ]
        );
    }

    #[test]
    fn approvals_and_data_parts() {
        let draft = draft(&[
            json!({"type": "tool-input-available", "toolCallId": "c", "toolName": "send", "input": {}}),
            json!({"type": "tool-approval-request", "toolCallId": "c", "approvalId": "a"}),
            json!({"type": "data-status", "id": "s", "data": 1}),
            json!({"type": "data-status", "id": "s", "data": 2}),
            json!({"type": "data-note", "transient": true, "data": 3}),
        ]);
        assert_eq!(draft.message.parts[0]["state"], "approval-requested");
        assert_eq!(draft.message.parts[0]["approval"]["id"], "a");
        assert_eq!(draft.message.parts.len(), 2);
        assert_eq!(draft.message.parts[1]["data"], 2);
    }

    #[test]
    fn errors_are_recorded() {
        let draft = draft(&[json!({"type": "error", "errorText": "model_error"})]);
        assert_eq!(draft.state, DraftState::Failed);
        assert_eq!(draft.error.as_deref(), Some("model_error"));
        assert!(!draft.has_content());
    }

    #[test]
    fn approvals_keep_what_the_server_signed() {
        let mut draft = AssistantDraft::default();
        for chunk in [
            json!({ "type": "start-step" }),
            json!({ "type": "tool-input-available", "toolCallId": "c", "toolName": "runCommand", "input": {} }),
            json!({ "type": "tool-approval-request", "toolCallId": "c", "approvalId": "a", "signature": "s", "reason": "why" }),
        ] {
            draft.apply(&chunk);
        }
        let mut message = draft.message;
        assert!(!approvals_answered(&message));
        assert!(!respond(&mut message, "other", true, None));
        assert!(respond(&mut message, "a", false, None));
        assert!(approvals_answered(&message));
        assert_eq!(
            message.parts[1]["approval"],
            json!({ "id": "a", "signature": "s", "requestReason": "why", "approved": false })
        );
        // The next step starts over.
        message.parts.push(json!({ "type": "step-start" }));
        assert!(!approvals_answered(&message));
    }
}
