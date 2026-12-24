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
    #[serde(default)]
    pub max_mode: bool,
    #[serde(default)]
    pub max_mode_available: bool,
    /// The free allowance is reduced until a payment method is verified.
    #[serde(default)]
    pub signup_limited: bool,
    /// The monthly usage pool; absent without a limit.
    #[serde(default)]
    pub pool: Option<Pool>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Pool {
    pub limit: f64,
    pub used: PoolUsage,
    pub period_end: String,
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct PoolUsage {
    pub chat: f64,
    pub flixa: f64,
    pub run: f64,
    pub one: f64,
}

impl PoolUsage {
    pub fn total(&self) -> f64 {
        self.chat + self.flixa + self.run + self.one
    }
}

impl Pool {
    /// The share still left, 0 to 100.
    pub fn remaining_percent(&self) -> f64 {
        if self.limit <= 0. {
            return 0.;
        }
        ((self.limit - self.used.total()) / self.limit * 100.).clamp(0., 100.)
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Features {
    pub web_search: bool,
    pub memory: bool,
    pub billing: bool,
    pub run: bool,
    /// Run only shows what is there: the server refuses every change.
    pub run_read_only: bool,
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
    #[serde(default)]
    pub supports_fast_mode: bool,
    #[serde(default)]
    pub description: Option<String>,
    /// How heavily the model's tokens count toward usage, 1 to 5.
    #[serde(default = "one")]
    pub usage_tier: u8,
    #[serde(default)]
    pub deprecation: Option<Deprecation>,
    #[serde(default)]
    pub promotion: Option<Promotion>,
    #[serde(default)]
    pub legacy: bool,
}

fn one() -> u8 {
    1
}

#[derive(Clone, Debug, Deserialize)]
pub struct Deprecation {
    /// `YYYY-MM-DD`.
    pub date: String,
    /// `retirement` or `shutdown`.
    pub kind: String,
    #[serde(default)]
    pub tentative: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Promotion {
    pub percent_off: u8,
    pub ends_at: String,
}

/// `GET /api/status/models` (public): the last health check of each model.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ModelHealthResponse {
    pub models: Vec<ModelHealth>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ModelHealth {
    pub model: String,
    pub available: bool,
    #[serde(default)]
    pub checked_at: Option<String>,
    #[serde(default)]
    pub stale_at: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatSummary {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub pinned: bool,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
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
#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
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

    fn metadata(&self, key: &str) -> Option<&serde_json::Value> {
        self.metadata.as_ref()?.get(key)
    }

    /// The server is still writing this answer.
    pub fn is_pending(&self) -> bool {
        self.role == "assistant" && self.metadata("pending").and_then(|v| v.as_bool()) == Some(true)
    }

    /// Answers to the same message share a group; the last one is current.
    pub fn branch_group(&self) -> Option<&str> {
        self.metadata("branchGroupId")?
            .as_str()
            .filter(|id| !id.is_empty())
    }

    pub fn set_branch_group(&mut self, group: &str) {
        let metadata = self
            .metadata
            .get_or_insert_with(|| serde_json::Value::Object(Default::default()));
        if let Some(map) = metadata.as_object_mut() {
            map.insert("branchGroupId".into(), group.into());
        }
    }
}

/// An uploaded file attached to a message.
#[derive(Clone, Debug, PartialEq)]
pub struct Attachment {
    pub filename: String,
    pub media_type: String,
    pub url: String,
    /// In bytes; 0 when not known.
    pub size: u64,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatDetail {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub project_id: Option<String>,
    #[serde(default)]
    pub project_name: Option<String>,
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
    pub field: Option<String>,
    pub metric: Option<String>,
}

/// The body of `POST /api/chat`.
#[derive(Clone, Debug, Default, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SendMessage {
    /// The chat id (created first with `POST /api/client/v1/chats`).
    pub id: String,
    /// The messages the client shows: the server lines them up with the stored
    /// transcript by id, so the last window is enough.
    pub messages: Vec<ChatMessage>,
    pub trigger: Trigger,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub message_id: Option<String>,
    pub model: String,
    #[serde(flatten)]
    pub options: ChatOptions,
    /// `rich` or `simple`.
    pub visual_layout: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub response_style: Option<ResponseStyle>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub force_web_search: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub additional_instruction: Option<String>,
    /// One side of a model comparison: nothing is stored.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub comparison: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub enabled_tools: Option<Vec<String>>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum Trigger {
    #[default]
    SubmitMessage,
    RegenerateMessage,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ResponseStyle {
    Retry,
    Detailed,
    Concise,
}

/// The switches of the composer.
#[derive(Clone, Debug, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ChatOptions {
    pub web_search: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub reasoning_effort: Option<String>,
    pub pro_mode: bool,
    pub fast_mode: bool,
    pub deep_research: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct Transcript {
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct DeletedChats {
    pub deleted_count: u64,
}

// ---- Projects -------------------------------------------------------------------

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Project {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub instructions: String,
    #[serde(default)]
    pub color: String,
    #[serde(default)]
    pub default_model: Option<String>,
    #[serde(default)]
    pub organization_id: Option<String>,
    #[serde(default)]
    pub organization_name: Option<String>,
    #[serde(default)]
    pub can_manage: bool,
    #[serde(default)]
    pub can_share: bool,
    #[serde(default)]
    pub archived_at: Option<String>,
    #[serde(default)]
    pub updated_at: String,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectTeam {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub can_share_projects: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProjectList {
    pub projects: Vec<Project>,
    pub teams: Vec<ProjectTeam>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ProjectChat {
    pub id: String,
    #[serde(default)]
    pub title: Option<String>,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ProjectChats {
    pub chats: Vec<ProjectChat>,
}

// ---- Personalization --------------------------------------------------------------

#[derive(Clone, Debug, Default, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MemoryProfile {
    pub instructions: String,
    pub tone: String,
    pub friendliness: String,
    pub warmth: String,
    pub emoji_style: String,
    pub auto_memory: bool,
}

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub struct MemoryItem {
    pub id: String,
    pub content: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Memory {
    pub profile: MemoryProfile,
    #[serde(default)]
    pub items: Vec<MemoryItem>,
    #[serde(default)]
    pub item_limit: usize,
}

// ---- Model comparisons --------------------------------------------------------------

#[derive(Clone, Debug, Deserialize, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonSettings {
    pub reasoning_effort: String,
    pub web_search: bool,
    pub deep_research: bool,
    pub pro_mode: bool,
    pub fast_mode: bool,
    pub enabled_tools: Vec<String>,
}

impl Default for ComparisonSettings {
    fn default() -> Self {
        Self {
            reasoning_effort: "high".into(),
            web_search: false,
            deep_research: false,
            pro_mode: false,
            fast_mode: false,
            enabled_tools: vec!["search".into(), "browse".into()],
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonSummary {
    pub id: String,
    pub title: String,
    pub left_name: String,
    pub right_name: String,
    pub updated_at: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct ComparisonList {
    pub comparisons: Vec<ComparisonSummary>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ComparisonDetail {
    pub id: String,
    pub title: String,
    pub left_name: String,
    pub right_name: String,
    pub left_model: String,
    pub right_model: String,
    #[serde(default)]
    pub left_settings: ComparisonSettings,
    #[serde(default)]
    pub right_settings: ComparisonSettings,
    pub left_messages: Vec<ChatMessage>,
    pub right_messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveComparison {
    pub left_model: String,
    pub right_model: String,
    pub left_settings: ComparisonSettings,
    pub right_settings: ComparisonSettings,
    pub left_messages: Vec<ChatMessage>,
    pub right_messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct CreatedId {
    pub id: String,
}
