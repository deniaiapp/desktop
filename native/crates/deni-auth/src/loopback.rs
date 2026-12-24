//! The loopback redirect listener: binds `127.0.0.1` on a free port, waits
//! for the browser's `GET /callback?code=…&state=…`, answers with a small
//! page, and returns the query.

use std::collections::HashMap;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::mpsc;

use crate::oauth::AuthError;

/// How long the page is served after the callback arrived.
const LINGER: Duration = Duration::from_secs(5);

pub struct Loopback {
    listener: TcpListener,
    pub redirect_uri: String,
}

impl Loopback {
    pub async fn bind() -> Result<Self, AuthError> {
        let listener = TcpListener::bind(("127.0.0.1", 0))
            .await
            .map_err(|error| AuthError::Loopback(error.to_string()))?;
        let port = listener
            .local_addr()
            .map_err(|error| AuthError::Loopback(error.to_string()))?
            .port();
        Ok(Self {
            listener,
            redirect_uri: format!("http://127.0.0.1:{port}/callback"),
        })
    }

    /// Waits for the callback. Other requests (the browser's favicon probe) get
    /// a 404 and the wait continues. Every connection is served on its own: a
    /// browser may open one ahead of time and send nothing on it. The page stays
    /// available for a moment afterwards, for a browser that asks twice.
    pub async fn wait(self, timeout: Duration) -> Result<HashMap<String, String>, AuthError> {
        let (sender, mut callbacks) = mpsc::channel(1);
        let listener = self.listener;
        let server = StopOnDrop(tokio::spawn(async move {
            while let Ok((socket, _)) = listener.accept().await {
                let sender = sender.clone();
                tokio::spawn(async move {
                    if let Some(params) = serve(socket).await {
                        let _ = sender.try_send(params);
                    }
                });
            }
        }));
        let received = tokio::time::timeout(timeout, callbacks.recv()).await;
        if received.is_ok() {
            tokio::spawn(async move {
                tokio::time::sleep(LINGER).await;
                drop(server);
            });
        }
        received
            .map_err(|_| AuthError::TimedOut)?
            .ok_or_else(|| AuthError::Loopback("the listener stopped".into()))
    }
}

/// Stops listening when the wait ends, also when the sign-in is given up.
struct StopOnDrop(tokio::task::JoinHandle<()>);

impl Drop for StopOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Answers one request; the query when it was the callback.
async fn serve(mut socket: TcpStream) -> Option<HashMap<String, String>> {
    let mut buffer = vec![0u8; 8192];
    let read = socket.read(&mut buffer).await.ok()?;
    let request = String::from_utf8_lossy(&buffer[..read]);
    let target = request
        .lines()
        .next()
        .and_then(|line| line.strip_prefix("GET "))
        .and_then(|line| line.split(' ').next())
        .unwrap_or_default();
    let Some(query) = target
        .strip_prefix("/callback?")
        .or_else(|| (target == "/callback").then_some(""))
    else {
        let _ = socket
            .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
            .await;
        return None;
    };
    let params: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect();
    let body = page(params.contains_key("code"), prefers_japanese(&request));
    let response = format!(
        "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{body}",
        body.len(),
    );
    let _ = socket.write_all(response.as_bytes()).await;
    let _ = socket.shutdown().await;
    Some(params)
}

/// The browser's first language, from its `Accept-Language` header.
fn prefers_japanese(request: &str) -> bool {
    request
        .lines()
        .filter_map(|line| line.split_once(':'))
        .find(|(name, _)| name.eq_ignore_ascii_case("accept-language"))
        .is_some_and(|(_, value)| value.trim().to_ascii_lowercase().starts_with("ja"))
}

fn page(ok: bool, japanese: bool) -> String {
    let (title, body) = match (ok, japanese) {
        (true, false) => (
            "You are signed in to Deni AI Desktop",
            "Close this tab and go back to Deni AI Desktop.",
        ),
        (true, true) => (
            "Deni AI Desktop にサインインしました",
            "このタブを閉じて、Deni AI Desktop に戻ってください。",
        ),
        (false, false) => (
            "Couldn't sign in",
            "Go back to Deni AI Desktop and try again.",
        ),
        (false, true) => (
            "サインインできませんでした",
            "Deni AI Desktop に戻って、もう一度お試しください。",
        ),
    };
    let lang = if japanese { "ja" } else { "en" };
    format!(
        "<!doctype html><html lang=\"{lang}\"><meta charset=\"utf-8\"><title>{title}</title>\
<body style=\"font-family:system-ui,sans-serif;background:#f5f7fb;color:#13192f;display:grid;place-items:center;height:100vh;margin:0\">\
<main style=\"text-align:center\"><h1 style=\"font-size:22px\">{title}</h1><p>{body}</p></main></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_page_speaks_the_browser_language() {
        let request = |languages: &str| {
            format!(
                "GET /callback?code=a HTTP/1.1\r\nHost: x\r\naccept-language: {languages}\r\n\r\n"
            )
        };
        assert!(prefers_japanese(&request("ja,en-US;q=0.9")));
        assert!(!prefers_japanese(&request("en-US,ja;q=0.8")));
        assert!(!prefers_japanese(
            "GET /callback HTTP/1.1\r\nHost: x\r\n\r\n"
        ));
        assert!(page(true, false).contains("lang=\"en\""));
    }

    #[tokio::test]
    async fn receives_the_callback_and_ignores_other_paths() {
        let loopback = Loopback::bind().await.unwrap();
        let uri = loopback.redirect_uri.clone();
        let addr = uri
            .strip_prefix("http://")
            .and_then(|rest| rest.strip_suffix("/callback"))
            .unwrap()
            .to_string();
        let waiter = tokio::spawn(loopback.wait(Duration::from_secs(5)));

        // Opened ahead of time, never used.
        let _idle = TcpStream::connect(&addr).await.unwrap();
        let mut favicon = TcpStream::connect(&addr).await.unwrap();
        favicon
            .write_all(b"GET /favicon.ico HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut callback = TcpStream::connect(&addr).await.unwrap();
        callback
            .write_all(b"GET /callback?code=abc&state=xyz&iss=http%3A%2F%2Flocalhost HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();

        let params = waiter.await.unwrap().unwrap();
        assert_eq!(params.get("code").map(String::as_str), Some("abc"));
        assert_eq!(params.get("state").map(String::as_str), Some("xyz"));
        assert_eq!(
            params.get("iss").map(String::as_str),
            Some("http://localhost")
        );

        let mut again = TcpStream::connect(&addr).await.unwrap();
        again
            .write_all(b"GET /callback?code=abc&state=xyz HTTP/1.1\r\nHost: x\r\n\r\n")
            .await
            .unwrap();
        let mut page = String::new();
        again.read_to_string(&mut page).await.unwrap();
        assert!(page.starts_with("HTTP/1.1 200 OK"));
    }
}
