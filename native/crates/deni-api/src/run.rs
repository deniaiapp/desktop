//! Types of the Run API (`/api/client/v1/run/*`; deni-ai-new
//! `packages/run/src/types.ts`). Only what the app reads is listed.

use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;

use crate::types::{Attachment, ChatMessage};

/// Reads `null` as the default value.
fn or_default<'de, D, T>(deserializer: D) -> Result<T, D::Error>
where
    D: Deserializer<'de>,
    T: Deserialize<'de> + Default,
{
    Ok(Option::deserialize(deserializer)?.unwrap_or_default())
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunCapabilities {
    pub llm: bool,
    pub web_search: bool,
    pub sandbox: bool,
    pub browser: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
pub struct RunStatus {
    pub configured: bool,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct RunState {
    pub ready: bool,
    pub capabilities: Option<RunCapabilities>,
    pub timezone: String,
    #[serde(deserialize_with = "or_default")]
    pub run_mode: String,
    pub bots: Vec<Bot>,
    pub threads: Vec<Thread>,
    pub skills: Vec<Skill>,
    pub routines: Vec<Routine>,
    pub computer: Computer,
    pub teammate_limit: TeammateLimit,
    pub unread_notifications: usize,
    pub jobs: Vec<Job>,
}

impl RunState {
    pub fn bot(&self, id: &str) -> Option<&Bot> {
        self.bots.iter().find(|bot| bot.id == id)
    }

    pub fn thread(&self, id: &str) -> Option<&Thread> {
        self.threads.iter().find(|thread| thread.id == id)
    }

    /// The direct conversation with a teammate.
    pub fn dm(&self, bot: &str) -> Option<&Thread> {
        self.threads
            .iter()
            .find(|thread| !thread.is_group() && thread.bot_ids.first().is_some_and(|id| id == bot))
    }

    pub fn members<'a>(&'a self, thread: &'a Thread) -> impl Iterator<Item = &'a Bot> {
        thread.bot_ids.iter().filter_map(|id| self.bot(id))
    }

    /// The visible groups, latest first.
    pub fn groups(&self) -> Vec<&Thread> {
        let mut groups: Vec<&Thread> = self
            .threads
            .iter()
            .filter(|thread| thread.is_group() && !thread.hidden)
            .collect();
        groups.sort_by(|a, b| b.updated_at.cmp(&a.updated_at));
        groups
    }
}

#[derive(Clone, Copy, Debug, Default, Deserialize)]
#[serde(default)]
pub struct TeammateLimit {
    pub limit: usize,
}

/// A teammate.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Bot {
    pub id: String,
    pub name: String,
    pub icon: Option<String>,
    pub job: String,
    pub instructions: String,
    pub accent: String,
    pub memory: Vec<MemoryEntry>,
    /// The tool groups it may use; `None` means all of them.
    pub tools: Option<Vec<String>>,
    /// Whether it may use the shared computer; not set means yes.
    pub computer_access: Option<bool>,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct MemoryEntry {
    pub id: String,
    pub text: String,
}

#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Thread {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub icon: Option<String>,
    pub bot_ids: Vec<String>,
    pub updated_at: String,
    pub last_preview: String,
    pub pinned: bool,
    pub unread: bool,
    pub hidden: bool,
}

impl Thread {
    pub fn is_group(&self) -> bool {
        self.kind == "group"
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct ThreadDetail {
    pub thread: Thread,
    #[serde(default)]
    pub messages: Vec<ChatMessage>,
}

/// The messages left after a conversation was reset or cleared.
#[derive(Clone, Debug, Deserialize)]
pub struct ThreadMessages {
    pub messages: Vec<ChatMessage>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Skill {
    pub id: String,
    pub name: String,
    pub body: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Routine {
    pub id: String,
    pub bot_id: String,
    pub name: String,
    pub instructions: String,
    pub cron: String,
    pub timezone: String,
    pub enabled: bool,
    pub next_run_at: Option<String>,
    pub last_error: Option<String>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Job {
    pub id: String,
    pub thread_id: String,
    pub status: String,
}

impl Job {
    /// Queued, running, or waiting for the user.
    pub fn is_active(&self) -> bool {
        self.is_running() || self.is_waiting()
    }

    pub fn is_running(&self) -> bool {
        matches!(self.status.as_str(), "queued" | "running" | "finalizing")
    }

    pub fn is_waiting(&self) -> bool {
        matches!(
            self.status.as_str(),
            "waiting_approval" | "waiting_takeover"
        )
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct JobList {
    pub jobs: Vec<Job>,
}

/// The computer the teammates share.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Computer {
    pub status: String,
    pub url: Option<String>,
    pub last_error: Option<String>,
    pub screenshot_at: Option<String>,
    pub steel_session_id: Option<String>,
    /// The live view of the remote browser, a web page.
    pub steel_debug_url: Option<String>,
    pub browser_live: bool,
    pub sandbox_live: bool,
    pub activity: Vec<Activity>,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Activity {
    pub at: String,
    pub title: String,
    pub detail: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Shell {
    pub id: String,
    pub command: String,
    pub stdout: String,
    pub stderr: String,
}

/// A file or directory of the workspace.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct WorkspaceNode {
    pub name: String,
    pub path: String,
    #[serde(rename = "type")]
    pub kind: String,
    pub children: Vec<WorkspaceNode>,
}

impl WorkspaceNode {
    pub fn is_dir(&self) -> bool {
        self.kind == "dir"
    }

    /// `nodes` and everything below them, parents first.
    pub fn flatten(nodes: &[Self]) -> Vec<&Self> {
        nodes
            .iter()
            .flat_map(|node| {
                let mut all = vec![node];
                all.extend(Self::flatten(&node.children));
                all
            })
            .collect()
    }
}

#[derive(Clone, Debug, Deserialize)]
pub struct ComputerSnapshot {
    pub computer: Computer,
    #[serde(default)]
    pub files: Vec<WorkspaceNode>,
    #[serde(default)]
    pub shells: Vec<Shell>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct WorkspaceFile {
    pub path: String,
    pub content: String,
}

/// A file a teammate delivered.
#[derive(Clone, Debug, Default, Deserialize)]
#[serde(default)]
pub struct Artifact {
    pub id: String,
    pub path: String,
    pub title: String,
    pub description: Option<String>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ArtifactList {
    pub artifacts: Vec<Artifact>,
}

#[derive(Clone, Debug, Deserialize)]
pub struct ArtifactContent {
    pub content: String,
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Notification {
    pub id: String,
    pub job_id: Option<String>,
    pub kind: String,
    pub title: String,
    pub body: String,
    pub read_at: Option<String>,
    pub created_at: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct NotificationList {
    pub notifications: Vec<Notification>,
}

/// A new teammate or group comes with its conversation.
#[derive(Clone, Debug, Deserialize)]
pub struct CreatedThread {
    pub thread: Thread,
}

/// A file saved in the workspace and sent with a message.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct WorkspaceAttachment {
    pub path: String,
    pub name: String,
    #[serde(default)]
    pub size: u64,
    pub media_type: String,
}

#[derive(Clone, Debug, Deserialize)]
pub struct SavedAttachment {
    pub attachment: WorkspaceAttachment,
}

/// The teammate that wrote a message of a group.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
pub struct Author {
    pub id: String,
    pub name: String,
}

/// How far a teammate is with its answer to a group message.
#[derive(Clone, Debug, Default, Deserialize, PartialEq)]
#[serde(default)]
pub struct GroupStatus {
    pub author: Author,
    pub status: String,
    pub error: Option<String>,
}

impl GroupStatus {
    pub fn is_working(&self) -> bool {
        matches!(
            self.status.as_str(),
            "working" | "finalizing" | "queued" | "running"
        )
    }
}

/// A user message to a teammate: the files stay in the workspace, and the
/// message names them.
pub fn user_message(id: String, text: &str, files: &[Attachment]) -> ChatMessage {
    let mut message = ChatMessage::user(id, text, &[]);
    if !files.is_empty() {
        let files: Vec<WorkspaceAttachment> = files
            .iter()
            .map(|file| WorkspaceAttachment {
                path: file.url.clone(),
                name: file.filename.clone(),
                size: file.size,
                media_type: file.media_type.clone(),
            })
            .collect();
        message.metadata = Some(serde_json::json!({ "attachments": files }));
    }
    message
}

/// The names of the files sent with `message`.
pub fn file_names(message: &ChatMessage) -> Vec<String> {
    let text = |value: &Value, key: &str| value.get(key).and_then(Value::as_str).map(String::from);
    let saved = message
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get("attachments"))
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|file| {
            let path = text(file, "path")?;
            Some(text(file, "name").unwrap_or(path))
        });
    let parts = message
        .parts
        .iter()
        .filter(|part| part.get("type").and_then(Value::as_str) == Some("file"))
        .map(|part| text(part, "filename").unwrap_or_default());
    saved.chain(parts).collect()
}

pub fn author(message: &ChatMessage) -> Option<Author> {
    serde_json::from_value(message.metadata.as_ref()?.get("author")?.clone()).ok()
}

/// How long the teammate worked on an answer, in milliseconds.
pub fn worked_ms(message: &ChatMessage) -> Option<f64> {
    message
        .metadata
        .as_ref()?
        .get("workedMs")?
        .as_f64()
        .filter(|ms| *ms >= 0.)
}

/// What a system message marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mark {
    /// The model no longer sees what is above.
    Reset,
    /// What is above was summarized.
    Compacted,
}

pub fn mark(message: &ChatMessage) -> Option<Mark> {
    if message.role != "system" {
        return None;
    }
    match message.metadata.as_ref()?.get("kind")?.as_str()? {
        "context-reset" => Some(Mark::Reset),
        "compaction" => Some(Mark::Compacted),
        _ => None,
    }
}

const BUBBLE_BREAK: &str = "<!-- split -->";

/// The bubbles of an answer's text part (`splitBubbleBreaks`): it is cut at
/// lines that hold only the break marker, outside code fences.
pub fn bubbles(message: &ChatMessage, text: &str) -> Vec<String> {
    let marked = message
        .metadata
        .as_ref()
        .and_then(|metadata| metadata.get("bubbles"))
        .and_then(Value::as_str)
        == Some("breaks");
    if message.role == "user" || !marked {
        let text = text.trim();
        return (!text.is_empty())
            .then(|| text.to_string())
            .into_iter()
            .collect();
    }
    split_breaks(text)
}

fn split_breaks(text: &str) -> Vec<String> {
    let text = text.replace("\r\n", "\n");
    let mut lines: Vec<&str> = text.split('\n').collect();
    // A marker still streaming in.
    if lines
        .last()
        .map(|line| line.trim())
        .is_some_and(|tail| tail.len() >= 2 && BUBBLE_BREAK.starts_with(tail))
    {
        lines.pop();
    }
    let mut bubbles = Vec::new();
    let mut current: Vec<&str> = Vec::new();
    let mut fence: Option<(char, usize)> = None;
    let mut flush = |current: &mut Vec<&str>| {
        let content = current.join("\n").trim().to_string();
        if !content.is_empty() {
            bubbles.push(content);
        }
        current.clear();
    };
    for line in lines {
        if let Some((marker, length, rest)) = fence_of(line) {
            match fence {
                None => fence = Some((marker, length)),
                Some((open, size)) if marker == open && length >= size && rest.is_empty() => {
                    fence = None;
                }
                _ => {}
            }
        } else if fence.is_none() && line.trim() == BUBBLE_BREAK {
            flush(&mut current);
            continue;
        }
        current.push(line);
    }
    flush(&mut current);
    bubbles
}

/// The marker, its length and the rest of a line that opens or closes a fence.
fn fence_of(line: &str) -> Option<(char, usize, &str)> {
    let body = line.trim_start_matches(' ');
    if line.len() - body.len() > 3 {
        return None;
    }
    let marker = body.chars().next().filter(|c| matches!(c, '`' | '~'))?;
    let length = body.chars().take_while(|c| *c == marker).count();
    (length >= 3).then(|| (marker, length, body[length..].trim()))
}

/// `gpt-6@high` as the model and its reasoning effort.
pub fn split_mode(mode: &str) -> (String, Option<String>) {
    match mode.rsplit_once('@') {
        Some((model, effort)) => (model.into(), Some(effort.into())),
        None => (mode.into(), None),
    }
}

pub fn join_mode(model: &str, effort: Option<&str>) -> String {
    match effort {
        Some(effort) => format!("{model}@{effort}"),
        None => model.into(),
    }
}

/// When a routine runs, read from its cron line (`readRoutineSchedule`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Schedule {
    Daily {
        time: String,
    },
    Weekdays {
        time: String,
    },
    /// 0 is Sunday.
    Weekly {
        weekday: usize,
        time: String,
    },
    Monthly {
        day: u32,
        time: String,
    },
    Custom,
}

impl Schedule {
    pub fn read(cron: &str) -> Self {
        let parts: Vec<&str> = cron.split_whitespace().collect();
        let [minute, hour, day, "*", weekday] = parts[..] else {
            return Self::Custom;
        };
        let number = |text: &str, max: u32| {
            text.bytes()
                .all(|byte| byte.is_ascii_digit())
                .then(|| text.parse::<u32>().ok())
                .flatten()
                .filter(|value| *value <= max)
        };
        let (Some(minute), Some(hour)) = (number(minute, 59), number(hour, 23)) else {
            return Self::Custom;
        };
        let time = format!("{hour:02}:{minute:02}");
        match (day, weekday) {
            ("*", "*") => Self::Daily { time },
            ("*", "1-5") => Self::Weekdays { time },
            ("*", weekday) => match number(weekday, 7) {
                Some(weekday) if parts[4].len() == 1 => Self::Weekly {
                    weekday: weekday as usize % 7,
                    time,
                },
                _ => Self::Custom,
            },
            (day, "*") => match number(day, 31) {
                Some(day) if day >= 1 => Self::Monthly { day, time },
                _ => Self::Custom,
            },
            _ => Self::Custom,
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn answer(metadata: Value) -> ChatMessage {
        ChatMessage {
            id: "a".into(),
            role: "assistant".into(),
            parts: Vec::new(),
            metadata: Some(metadata),
        }
    }

    #[test]
    fn answers_split_into_bubbles_outside_code() {
        let marked = answer(json!({ "bubbles": "breaks" }));
        let text =
            "One\n<!-- split -->\n```html\n<!-- split -->\n```\n<!-- split -->\nThree\n<!-- sp";
        assert_eq!(
            bubbles(&marked, text),
            ["One", "```html\n<!-- split -->\n```", "Three"]
        );
        assert_eq!(
            bubbles(&answer(json!({})), " a\n<!-- split -->\nb ").len(),
            1
        );
        assert!(bubbles(&marked, "  ").is_empty());
    }

    #[test]
    fn schedules_read_like_the_web() {
        let time = || "09:05".to_string();
        assert_eq!(
            Schedule::read("5 9 * * *"),
            Schedule::Daily { time: time() }
        );
        assert_eq!(
            Schedule::read("5 9 * * 1-5"),
            Schedule::Weekdays { time: time() }
        );
        assert_eq!(
            Schedule::read("5 9 * * 7"),
            Schedule::Weekly {
                weekday: 0,
                time: time()
            }
        );
        assert_eq!(
            Schedule::read("5 9 31 * *"),
            Schedule::Monthly {
                day: 31,
                time: time()
            }
        );
        for custom in [
            "*/5 * * * *",
            "0 9 * 1 *",
            "0 24 * * *",
            "0 9 1 * 1",
            "0 9 * *",
        ] {
            assert_eq!(Schedule::read(custom), Schedule::Custom, "{custom}");
        }
    }

    #[test]
    fn files_travel_in_the_metadata() {
        let file = Attachment {
            filename: "a.csv".into(),
            media_type: "text/csv".into(),
            url: "/inbox/web/a.csv".into(),
            size: 12,
        };
        let message = user_message("m".into(), "Look", &[file]);
        assert_eq!(message.parts.len(), 1);
        assert_eq!(file_names(&message), ["a.csv"]);
        assert_eq!(
            message.metadata.unwrap()["attachments"][0],
            json!({ "path": "/inbox/web/a.csv", "name": "a.csv", "size": 12, "mediaType": "text/csv" })
        );
    }

    #[test]
    fn state_tolerates_missing_and_null_fields() {
        let state: RunState = serde_json::from_value(json!({
            "ready": true,
            "capabilities": null,
            "timezone": "Asia/Tokyo",
            "runMode": null,
            "bots": [{ "id": "chief", "name": "Chief", "job": "", "instructions": "", "accent": "#fff",
                       "memory": [], "tools": null, "icon": null }],
            "threads": [
                { "id": "t", "kind": "dm", "title": "Chief", "botIds": ["chief"], "updatedAt": "", "lastPreview": "" },
                { "id": "g", "kind": "group", "title": "G", "botIds": ["chief"], "updatedAt": "", "lastPreview": "" }
            ]
        }))
        .unwrap();
        assert_eq!(state.dm("chief").unwrap().id, "t");
        assert_eq!(state.groups().len(), 1);
    }
}
