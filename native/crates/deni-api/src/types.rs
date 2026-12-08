//! Response and request bodies of `/api/client/v1`, mirroring
//! `@deniai/client-contract`. Unknown fields are ignored and optional ones
//! default, so the server can add fields without breaking this client.

use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub user: User,
    pub plan: Plan,
    pub features: Features,
    pub preferences: Preferences,
    pub client: ClientPolicy,
    pub links: Links,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct User {
    pub id: String,
    pub name: String,
    pub email: String,
    #[serde(default)]
    pub image: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Plan {
    pub tier: String,
    #[serde(default)]
    pub has_verified_payment_method: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Features {
    pub web_search: bool,
    pub memory: bool,
    pub billing: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Preferences {
    pub preferred_model: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ClientPolicy {
    pub min_version: Option<String>,
    pub update_required: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Links {
    pub web: String,
    pub settings: String,
    pub billing: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelsResponse {
    pub default_model: String,
    pub models: Vec<Model>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Model {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub efforts: Vec<String>,
    #[serde(default)]
    pub featured: bool,
    #[serde(default)]
    pub supports_pro_mode: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    /// ISO 8601.
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatList {
    pub chats: Vec<ChatSummary>,
    #[serde(default)]
    pub next_cursor: Option<String>,
}

/// A transcript message as the AI SDK's `UIMessage`; parts are kept as JSON
/// and read through [`crate::parts`], so unknown part types pass through.
#[derive(Clone, Debug, Deserialize, Serialize)]
pub struct ChatMessage {
    pub id: String,
    pub role: String,
    #[serde(default)]
    pub parts: Vec<serde_json::Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub metadata: Option<serde_json::Value>,
}

impl ChatMessage {
    /// A user message with attachments first, then the text (as the web sends it).
    pub fn user(id: impl Into<String>, text: impl Into<String>, files: &[Attachment]) -> Self {
        let mut parts: Vec<serde_json::Value> = files
            .iter()
            .map(|file| {
                serde_json::json!({
                    "type": "file",
                    "filename": file.filename,
                    "mediaType": file.media_type,
                    "url": file.url,
                })
            })
            .collect();
        let text = text.into();
        if !text.is_empty() {
            parts.push(serde_json::json!({ "type": "text", "text": text }));
        }
        Self {
            id: id.into(),
            role: "user".into(),
            parts,
            metadata: None,
        }
    }

    /// A user message with one text part, the shape `/api/chat` expects.
    pub fn user_text(id: impl Into<String>, text: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            role: "user".into(),
            parts: vec![serde_json::json!({ "type": "text", "text": text.into() })],
            metadata: None,
        }
    }
}

/// An uploaded file attached to a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub filename: String,
    pub media_type: String,
    pub url: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetail {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub model: Option<String>,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub oldest_index: usize,
    #[serde(default)]
    pub has_more: bool,
}

/// `GET /chats/:id/messages`: a page of older messages.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MessageWindow {
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
    #[serde(default)]
    pub oldest_index: usize,
    #[serde(default)]
    pub has_more: bool,
}

/// `POST /api/upload-attachment`: where the file is served from.
#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UploadedFile {
    pub url: String,
    pub media_type: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatStatus {
    pub generating: bool,
    pub updated_at: String,
}

/// The `{ error, code, message }` body of every non-2xx client API response.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ErrorBody {
    pub error: Option<String>,
    pub code: Option<String>,
    pub message: Option<String>,
}

/// The body of `POST /api/chat`.
#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    /// The chat id (created first with `POST /api/client/v1/chats`).
    pub id: String,
    /// Only the new message: the server appends it to the stored transcript.
    pub messages: Vec<ChatMessage>,
    pub trigger: &'static str,
    pub model: String,
    pub web_search: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
}
