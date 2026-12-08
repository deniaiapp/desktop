//! The loopback redirect listener: binds `127.0.0.1` on a free port, waits
//! for the browser's `GET /callback?code=…&state=…`, answers with a small
//! page, and returns the query.

use std::collections::HashMap;
use std::time::Duration;

use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};
use tokio::net::TcpListener;

use crate::oauth::AuthError;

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

    /// Waits for the callback. Other requests (the browser's favicon probe)
    /// get a 404 and the wait continues.
    pub async fn wait(self, timeout: Duration) -> Result<HashMap<String, String>, AuthError> {
        tokio::time::timeout(timeout, async {
            loop {
                let (mut socket, _) = self
                    .listener
                    .accept()
                    .await
                    .map_err(|error| AuthError::Loopback(error.to_string()))?;
                let mut buffer = vec![0u8; 8192];
                let read = socket
                    .read(&mut buffer)
                    .await
                    .map_err(|error| AuthError::Loopback(error.to_string()))?;
                let request = String::from_utf8_lossy(&buffer[..read]);
                let target = request
                    .lines()
                    .next()
                    .and_then(|line| line.strip_prefix("GET "))
                    .and_then(|line| line.split(' ').next())
                    .unwrap_or_default();
                let Some(query) = target.strip_prefix("/callback?").or_else(|| {
                    (target == "/callback").then_some("")
                }) else {
                    let _ = socket
                        .write_all(b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n")
                        .await;
                    continue;
                };
                let params: HashMap<String, String> = url::form_urlencoded::parse(query.as_bytes())
                    .into_owned()
                    .collect();
                let ok = params.contains_key("code");
                let body = page(ok);
                let response = format!(
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n{}",
                    body.len(),
                    body
                );
                let _ = socket.write_all(response.as_bytes()).await;
                let _ = socket.shutdown().await;
                return Ok(params);
            }
        })
        .await
        .map_err(|_| AuthError::TimedOut)?
    }
}

fn page(ok: bool) -> String {
    let (title, body) = if ok {
        (
            "Deni AI Desktop にサインインしました",
            "このタブを閉じて、Deni AI Desktop に戻ってください。",
        )
    } else {
        (
            "サインインできませんでした",
            "Deni AI Desktop に戻って、もう一度お試しください。",
        )
    };
    format!(
        "<!doctype html><html lang=\"ja\"><meta charset=\"utf-8\"><title>{title}</title>\
<body style=\"font-family:system-ui,sans-serif;background:#f5f7fb;color:#13192f;display:grid;place-items:center;height:100vh;margin:0\">\
<main style=\"text-align:center\"><h1 style=\"font-size:22px\">{title}</h1><p>{body}</p></main></body></html>"
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;
    use tokio::net::TcpStream;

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
    }
}
