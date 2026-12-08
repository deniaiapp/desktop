use std::collections::VecDeque;
use std::sync::Arc;

use futures_util::StreamExt;
use futures_util::future::BoxFuture;
use futures_util::stream::BoxStream;
use reqwest::{Method, RequestBuilder, Response, StatusCode};
use serde::de::DeserializeOwned;
use url::Url;

use crate::stream::{Chunk, SseDecoder, decode_chunk};
use crate::types::{
    Bootstrap, ChatDetail, ChatList, ChatStatus, ErrorBody, MessageWindow, ModelsResponse,
    SendMessage, UploadedFile,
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
}

#[derive(Clone)]
pub struct ApiClient {
    http: reqwest::Client,
    base: Url,
    identity: ClientIdentity,
    tokens: Arc<dyn TokenSource>,
}

impl ApiClient {
    pub fn new(base: Url, identity: ClientIdentity, tokens: Arc<dyn TokenSource>) -> Self {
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
        let response = self.send(|http| http.get(url.clone())).await?;
        response
            .json()
            .await
            .map_err(|error| ApiError::Decode(error.to_string()))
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
        response
            .json()
            .await
            .map_err(|error| ApiError::Decode(error.to_string()))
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
    pub async fn create_chat(&self, id: &str) -> Result<ChatDetail, ApiError> {
        self.send_json(
            Method::POST,
            "/api/client/v1/chats",
            &serde_json::json!({ "id": id }),
        )
        .await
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
        let url = self.url("/api/upload-attachment");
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
        response
            .json()
            .await
            .map_err(|error| ApiError::Decode(error.to_string()))
    }

    /// Sends a message and returns the answer as a stream of chunks.
    pub async fn send_message(&self, body: &SendMessage) -> Result<ChunkStream, ApiError> {
        let url = self.url("/api/chat");
        let body =
            serde_json::to_value(body).map_err(|error| ApiError::Decode(error.to_string()))?;
        let response = self
            .send(|http| {
                http.post(url.clone())
                    .header("accept", "text/event-stream")
                    .json(&body)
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

fn encode(segment: &str) -> String {
    url::form_urlencoded::byte_serialize(segment.as_bytes()).collect()
}

/// Turns a non-2xx response into [`ApiError::Server`] with the body's code.
async fn check(response: Response) -> Result<Response, ApiError> {
    let status = response.status();
    if status.is_success() {
        return Ok(response);
    }
    let body: ErrorBody = response.json().await.unwrap_or_default();
    Err(ApiError::Server {
        status: status.as_u16(),
        code: body
            .code
            .or(body.error.clone())
            .unwrap_or_else(|| format!("http_{}", status.as_u16())),
        message: body.message.or(body.error).unwrap_or_default(),
    })
}
