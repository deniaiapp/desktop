use std::collections::VecDeque;
use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use crate::run::SavedAttachment;
use crate::stream::{Chunk, SseDecoder, decode_chunk};
use crate::types::{
    Bootstrap, ChatDetail, ChatList, ChatStatus, ComparisonDetail, ComparisonList, CreatedId,
    DeletedChats, ErrorBody, Memory, MemoryProfile, MessageWindow, ModelHealthResponse,
    ModelsResponse, Project, ProjectChats, ProjectList, SaveComparison, SendMessage, Transcript,
    UploadedFile,
};

/// Supplies the bearer token. `refresh` is called once when a request comes
/// back 401, before giving up; it should return a new token or fail.
pub trait TokenSource: Send + Sync {
    fn token(&self) -> BoxFuture<'_, Result<String, String>>;
    fn refresh(&self) -> BoxFuture<'_, Result<String, String>>;
}

/// The `x-deni-client` value: `desktop/<version> (<os>; <arch>)`.
#[derive(Clone, Debug)]
pub struct ClientIdentity {
    pub version: String,
    pub os: String,
    pub arch: String,
}

impl ClientIdentity {
    pub fn current(version: impl Into<String>) -> Self {
        Self {
            version: version.into(),
            os: std::env::consts::OS.into(),
            arch: std::env::consts::ARCH.into(),
        }
    }

    pub fn header(&self) -> String {
        format!("desktop/{} ({}; {})", self.version, self.os, self.arch)
    }
}

#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    /// The token was refused even after a refresh: sign in again.
    #[error("sign-in required")]
    Unauthorized,
    #[error("{code}: {message} (HTTP {status})")]
    Server {
        status: u16,
        code: String,
        message: String,
        /// What it is about: a field of the request, or the limit reached.
        subject: Option<String>,
    },
    #[error("network error: {0}")]
    Network(String),
    #[error("unexpected response: {0}")]
    Decode(String),
}

impl ApiError {
    pub fn code(&self) -> Option<&str> {
        match self {
            Self::Server { code, .. } => Some(code),
            _ => None,
        }
    }

    /// The server's sentence for people, when it sent one.
    pub fn message(&self) -> Option<&str> {
        match self {
            Self::Server { message, .. } if !message.is_empty() => Some(message),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base: Url,
    identity: ClientIdentity,
    tokens: Arc<dyn TokenSource>,
    /// The `Accept-Language` header, read on every request.
    language: fn() -> &'static str,
}

impl ApiClient {
    pub fn new(
        base: Url,
        identity: ClientIdentity,
        tokens: Arc<dyn TokenSource>,
        language: fn() -> &'static str,
    ) -> Self {
        crate::install_crypto_provider();
        let http = reqwest::Client::builder()
            .user_agent(identity.header())
            .build()
            .expect("the HTTP client builds with static settings");
        Self {
            http,
            base,
            identity,
            tokens,
            language,
        }
    }

    pub fn base(&self) -> &Url {
        &self.base
    }

    fn url(&self, path: &str) -> Url {
        self.base
            .join(path)
            .expect("API paths are valid relative URLs")
    }

    /// Sends a request built by `build`, refreshing the token once on 401.
    async fn send(
        &self,
        build: impl Fn(&reqwest::Client) -> RequestBuilder,
    ) -> Result<Response, ApiError> {
        let mut token = self
            .tokens
            .token()
            .await
            .map_err(|_| ApiError::Unauthorized)?;
        for attempt in 0..2 {
            let response = build(&self.http)
                .bearer_auth(&token)
                .header("x-deni-client", self.identity.header())
                .header("accept-language", (self.language)())
                .send()
                .await
                .map_err(|error| ApiError::Network(error.to_string()))?;
            if response.status() != StatusCode::UNAUTHORIZED {
                return check(response).await;
            }
            if attempt == 0 {
                token = self
                    .tokens
                    .refresh()
                    .await
                    .map_err(|_| ApiError::Unauthorized)?;
            }
        }
        Err(ApiError::Unauthorized)
    }

    async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let url = self.url(path);
        decode(self.send(|http| http.get(url.clone())).await?).await
    }

    async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        let url = self.url(path);
        decode(self.send(|http| http.delete(url.clone())).await?).await
    }

    async fn send_json<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, ApiError> {
        let url = self.url(path);
        let response = self
            .send(|http| http.request(method.clone(), url.clone()).json(body))
            .await?;
        decode(response).await
    }

    pub async fn bootstrap(&self) -> Result<Bootstrap, ApiError> {
        self.get_json("/api/client/v1/bootstrap").await
    }

    pub async fn models(&self) -> Result<ModelsResponse, ApiError> {
        self.get_json("/api/client/v1/models").await
    }

    pub async fn chats(&self, cursor: Option<&str>, limit: usize) -> Result<ChatList, ApiError> {
        let mut path = format!("/api/client/v1/chats?limit={limit}");
        if let Some(cursor) = cursor {
            path.push_str("&cursor=");
            path.push_str(
                &url::form_urlencoded::byte_serialize(cursor.as_bytes()).collect::<String>(),
            );
        }
        self.get_json(&path).await
    }

    /// Creates the chat row (idempotent for a known id).
    pub async fn create_chat(
        &self,
        id: &str,
        project: Option<&str>,
    ) -> Result<ChatDetail, ApiError> {
        self.send_json(
            Method::POST,
            "/api/client/v1/chats",
            &serde_json::json!({ "id": id, "projectId": project }),
        )
        .await
    }

    pub async fn delete_all_chats(&self) -> Result<DeletedChats, ApiError> {
        self.delete_json("/api/client/v1/chats").await
    }

    /// Every message of a chat, for exports.
    pub async fn transcript(&self, id: &str) -> Result<Transcript, ApiError> {
        self.get_json(&format!("/api/client/v1/chats/{}/transcript", encode(id)))
            .await
    }

    /// The public health check of the models; needs no sign-in.
    pub async fn model_health(&self) -> Result<ModelHealthResponse, ApiError> {
        self.get_json("/api/status/models").await
    }

    /// The bytes behind an attachment URL of this site.
    pub async fn attachment(&self, url: &str) -> Result<Vec<u8>, ApiError> {
        let url = self.url(url);
        if url.origin() != self.base.origin() {
            return Err(ApiError::Decode("not an attachment of this site".into()));
        }
        read_bytes(self.send(|http| http.get(url.clone())).await?).await
    }

    // ---- Projects ---------------------------------------------------------------

    pub async fn projects(&self) -> Result<ProjectList, ApiError> {
        self.get_json("/api/client/v1/projects").await
    }

    pub async fn create_project(&self, body: &serde_json::Value) -> Result<Project, ApiError> {
        self.send_json(Method::POST, "/api/client/v1/projects", body)
            .await
    }

    pub async fn update_project(
        &self,
        id: &str,
        patch: &serde_json::Value,
    ) -> Result<Project, ApiError> {
        self.send_json(
            Method::PATCH,
            &format!("/api/client/v1/projects/{}", encode(id)),
            patch,
        )
        .await
    }

    pub async fn delete_project(&self, id: &str) -> Result<(), ApiError> {
        let url = self.url(&format!("/api/client/v1/projects/{}", encode(id)));
        self.send(|http| http.delete(url.clone())).await?;
        Ok(())
    }

    pub async fn project_chats(&self, id: &str) -> Result<ProjectChats, ApiError> {
        self.get_json(&format!("/api/client/v1/projects/{}/chats", encode(id)))
            .await
    }

    // ---- Personalization --------------------------------------------------------

    pub async fn memory(&self) -> Result<Memory, ApiError> {
        self.get_json("/api/client/v1/memory").await
    }

    pub async fn save_memory_profile(&self, profile: &MemoryProfile) -> Result<Memory, ApiError> {
        self.send_json(
            Method::PUT,
            "/api/client/v1/memory/profile",
            &to_json(profile)?,
        )
        .await
    }

    pub async fn add_memory(&self, content: &str) -> Result<Memory, ApiError> {
        self.send_json(
            Method::POST,
            "/api/client/v1/memory/items",
            &serde_json::json!({ "content": content }),
        )
        .await
    }

    pub async fn delete_memory(&self, id: &str) -> Result<Memory, ApiError> {
        self.delete_json(&format!("/api/client/v1/memory/items/{}", encode(id)))
            .await
    }

    pub async fn clear_memory(&self) -> Result<Memory, ApiError> {
        self.delete_json("/api/client/v1/memory/items").await
    }

    // ---- Model comparisons --------------------------------------------------------

    pub async fn comparisons(&self) -> Result<ComparisonList, ApiError> {
        self.get_json("/api/client/v1/comparisons").await
    }

    pub async fn comparison(&self, id: &str) -> Result<ComparisonDetail, ApiError> {
        self.get_json(&format!("/api/client/v1/comparisons/{}", encode(id)))
            .await
    }

    /// Saves a comparison, over the one with `id` if given.
    pub async fn save_comparison(
        &self,
        id: Option<&str>,
        body: &SaveComparison,
    ) -> Result<CreatedId, ApiError> {
        let body = to_json(body)?;
        match id {
            Some(id) => {
                let path = format!("/api/client/v1/comparisons/{}", encode(id));
                self.send_json(Method::PUT, &path, &body).await
            }
            None => {
                self.send_json(Method::POST, "/api/client/v1/comparisons", &body)
                    .await
            }
        }
    }

    pub async fn delete_comparison(&self, id: &str) -> Result<(), ApiError> {
        let url = self.url(&format!("/api/client/v1/comparisons/{}", encode(id)));
        self.send(|http| http.delete(url.clone())).await?;
        Ok(())
    }

    /// Turns one side of a comparison into an ordinary chat; returns its id.
    pub async fn continue_comparison(
        &self,
        messages: &[crate::types::ChatMessage],
    ) -> Result<CreatedId, ApiError> {
        self.send_json(
            Method::POST,
            "/api/client/v1/comparisons/continue",
            &serde_json::json!({ "messages": messages }),
        )
        .await
    }

    // ---- Run ------------------------------------------------------------------------

    pub async fn run_get<T: DeserializeOwned>(&self, path: &str) -> Result<T, ApiError> {
        self.get_json(&run_path(path)).await
    }

    pub async fn run_send<T: DeserializeOwned>(
        &self,
        method: Method,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<T, ApiError> {
        self.send_json(method, &run_path(path), body).await
    }

    pub async fn run_delete(&self, path: &str) -> Result<(), ApiError> {
        let url = self.url(&run_path(path));
        self.send(|http| http.delete(url.clone())).await?;
        Ok(())
    }

    pub async fn run_bytes(&self, path: &str) -> Result<Vec<u8>, ApiError> {
        self.attachment(&run_path(path)).await
    }

    /// Posts `body` and reads a file back (a zip of the workspace).
    pub async fn run_post_bytes(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<Vec<u8>, ApiError> {
        let url = self.url(&run_path(path));
        read_bytes(self.send(|http| http.post(url.clone()).json(body)).await?).await
    }

    /// Saves a file to the teammates' workspace.
    pub async fn run_upload(
        &self,
        filename: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<SavedAttachment, ApiError> {
        self.upload(&run_path("attachments"), filename, media_type, bytes)
            .await
    }

    /// Posts a message to a teammate or group and reads the answer as chunks.
    pub async fn run_stream(
        &self,
        path: &str,
        body: &serde_json::Value,
    ) -> Result<ChunkStream, ApiError> {
        self.stream(&run_path(path), body).await
    }

    pub async fn chat(&self, id: &str) -> Result<ChatDetail, ApiError> {
        self.get_json(&format!("/api/client/v1/chats/{}", encode(id)))
            .await
    }

    pub async fn chat_status(&self, id: &str) -> Result<ChatStatus, ApiError> {
        self.get_json(&format!("/api/client/v1/chats/{}/status", encode(id)))
            .await
    }

    /// Older messages before `before` (an `oldest_index`), oldest first.
    pub async fn older_messages(
        &self,
        id: &str,
        before: usize,
        limit: usize,
    ) -> Result<MessageWindow, ApiError> {
        self.get_json(&format!(
            "/api/client/v1/chats/{}/messages?before={before}&limit={limit}",
            encode(id)
        ))
        .await
    }

    /// Renames, pins or sets the model of a chat; returns the updated chat.
    pub async fn update_chat(
        &self,
        id: &str,
        patch: &serde_json::Value,
    ) -> Result<ChatDetail, ApiError> {
        self.send_json(
            Method::PATCH,
            &format!("/api/client/v1/chats/{}", encode(id)),
            patch,
        )
        .await
    }

    pub async fn delete_chat(&self, id: &str) -> Result<(), ApiError> {
        let url = self.url(&format!("/api/client/v1/chats/{}", encode(id)));
        self.send(|http| http.delete(url.clone())).await?;
        Ok(())
    }

    /// The account's default model for new chats.
    pub async fn set_preferred_model(&self, model: &str) -> Result<(), ApiError> {
        let url = self.url("/api/client/v1/preferences/model");
        let body = serde_json::json!({ "model": model });
        self.send(|http| http.put(url.clone()).json(&body)).await?;
        Ok(())
    }

    /// Uploads a file for a message (`/api/upload-attachment`, 10 MB).
    pub async fn upload_attachment(
        &self,
        filename: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<UploadedFile, ApiError> {
        self.upload("/api/upload-attachment", filename, media_type, bytes)
            .await
    }

    async fn upload<T: DeserializeOwned>(
        &self,
        path: &str,
        filename: &str,
        media_type: &str,
        bytes: Vec<u8>,
    ) -> Result<T, ApiError> {
        let url = self.url(path);
        let response = self
            .send(|http| {
                let part = reqwest::multipart::Part::bytes(bytes.clone())
                    .file_name(filename.to_string())
                    .mime_str(media_type)
                    .unwrap_or_else(|_| {
                        reqwest::multipart::Part::bytes(bytes.clone())
                            .file_name(filename.to_string())
                    });
                http.post(url.clone())
                    .multipart(reqwest::multipart::Form::new().part("file", part))
            })
            .await?;
        decode(response).await
    }

    /// Sends a message and returns the answer as a stream of chunks.
    pub async fn send_message(&self, body: &SendMessage) -> Result<ChunkStream, ApiError> {
        self.stream("/api/chat", &to_json(body)?).await
    }

    async fn stream(&self, path: &str, body: &serde_json::Value) -> Result<ChunkStream, ApiError> {
        let url = self.url(path);
        let response = self
            .send(|http| {
                http.post(url.clone())
                    .header("accept", "text/event-stream")
                    .json(body)
            })
            .await?;
        Ok(ChunkStream {
            bytes: response.bytes_stream().boxed(),
            decoder: SseDecoder::new(),
            queue: VecDeque::new(),
            done: false,
        })
    }

    /// Stops the generation running in a chat.
    pub async fn stop(&self, chat_id: &str) -> Result<(), ApiError> {
        let url = self.url("/api/chat/stop");
        let body = serde_json::json!({ "id": chat_id });
        self.send(|http| http.post(url.clone()).json(&body)).await?;
        Ok(())
    }
}

/// The chunks of one `/api/chat` answer, read as they arrive.
pub struct ChunkStream {
    bytes: BoxStream<'static, reqwest::Result<bytes::Bytes>>,
    decoder: SseDecoder,
    queue: VecDeque<Chunk>,
    done: bool,
}

impl ChunkStream {
    /// The next chunk; `None` once the stream ends (`[DONE]` or EOF).
    pub async fn next(&mut self) -> Option<Result<Chunk, ApiError>> {
        loop {
            if let Some(chunk) = self.queue.pop_front() {
                return Some(Ok(chunk));
            }
            if self.done {
                return None;
            }
            match self.bytes.next().await {
                Some(Ok(bytes)) => {
                    for data in self.decoder.push(&bytes) {
                        if data.trim() == "[DONE]" {
                            self.done = true;
                        } else if let Some(chunk) = decode_chunk(&data) {
                            self.queue.push_back(chunk);
                        }
                    }
                }
                Some(Err(error)) => {
                    self.done = true;
                    return Some(Err(ApiError::Network(error.to_string())));
                }
                None => self.done = true,
            }
        }
    }
}

fn run_path(path: &str) -> String {
    format!("/api/client/v1/run/{path}")
}

fn to_json<T: serde::Serialize>(value: &T) -> Result<serde_json::Value, ApiError> {
    serde_json::to_value(value).map_err(|error| ApiError::Decode(error.to_string()))
}

async fn read_bytes(response: Response) -> Result<Vec<u8>, ApiError> {
    response
        .bytes()
        .await
        .map(|bytes| bytes.to_vec())
        .map_err(|error| ApiError::Network(error.to_string()))
}

async fn decode<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    response
        .json()
        .await
        .map_err(|error| ApiError::Decode(error.to_string()))
}

pub fn encode(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes()).collect()
}

/// Turns a non-2xx response into [`ApiError::Server`] with the body's code.
async fn check(response: Response) -> Result<Response, ApiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let text = response.text().await.unwrap_or_default();
    let body: ErrorBody = serde_json::from_str(&text).unwrap_or_else(|_| ErrorBody {
        // Run answers some conflicts with a plain sentence.
        message: Some(text).filter(|text| !text.contains('<') && text.chars().count() <= 300),
        ..ErrorBody::default()
    });
    Err(ApiError::Server {
        status: status.as_u16(),
        code: body
            .code
            .or(body.error.clone())
            .unwrap_or_else(|| format!("http_{}", status.as_u16())),
        message: body.message.or(body.error).unwrap_or_default(),
        subject: body.field.or(body.metric),
    })
}
