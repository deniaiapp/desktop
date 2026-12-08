use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::loopback::Loopback;
use crate::pkce;

/// Scopes the desktop client asks for: `chat` reaches the client API,
/// `offline_access` gets a refresh token. No `openid`: id tokens need a client
/// secret on this server, which a public client has not.
pub const SCOPES: &str = "profile email offline_access chat";

/// How long to wait for the user to finish in the browser.
const SIGN_IN_TIMEOUT: Duration = Duration::from_secs(10 * 60);

#[derive(Clone, Debug)]
pub struct AuthConfig {
    /// The web app's origin, e.g. `https://beta.deniai.app`.
    pub base_url: Url,
    /// The public client registered with `tools:register-oauth-client --native`.
    pub client_id: String,
}

#[derive(Debug, thiserror::Error)]
pub enum AuthError {
    #[error("could not listen for the sign-in callback: {0}")]
    Loopback(String),
    #[error("could not open the browser: {0}")]
    Browser(String),
    #[error("sign-in timed out")]
    TimedOut,
    #[error("the sign-in response did not match this request")]
    StateMismatch,
    #[error("sign-in was refused: {0}")]
    Denied(String),
    #[error("network error: {0}")]
    Network(String),
    #[error("the server refused the token request: {0}")]
    Token(String),
    #[error("keychain error: {0}")]
    Keychain(String),
    #[error("not signed in")]
    SignedOut,
}

/// Tokens from `/oauth2/token`, with the absolute expiry of the access token.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct TokenSet {
    pub access_token: String,
    pub refresh_token: Option<String>,
    /// Seconds since the Unix epoch.
    pub expires_at: u64,
    #[serde(default)]
    pub scope: Option<String>,
}

impl TokenSet {
    /// Expired, or expiring within `margin`.
    pub fn is_expired(&self, margin: Duration) -> bool {
        now() + margin.as_secs() >= self.expires_at
    }
}

#[derive(Deserialize)]
struct TokenResponse {
    access_token: String,
    #[serde(default)]
    refresh_token: Option<String>,
    #[serde(default)]
    expires_in: Option<u64>,
    #[serde(default)]
    scope: Option<String>,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct OAuthErrorBody {
    error: Option<String>,
    error_description: Option<String>,
}

pub(crate) fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

impl AuthConfig {
    fn endpoint(&self, path: &str) -> Url {
        self.base_url.join(path).expect("OAuth paths are valid")
    }

    pub fn authorize_url(&self, redirect_uri: &str, challenge: &str, state: &str) -> Url {
        let mut url = self.endpoint("/api/auth/oauth2/authorize");
        url.query_pairs_mut()
            .append_pair("response_type", "code")
            .append_pair("client_id", &self.client_id)
            .append_pair("redirect_uri", redirect_uri)
            .append_pair("scope", SCOPES)
            .append_pair("state", state)
            .append_pair("code_challenge", challenge)
            .append_pair("code_challenge_method", "S256");
        url
    }

    /// The whole browser round trip: listen on loopback, open the browser,
    /// wait for the code, exchange it. `open_browser` is injectable for tests
    /// and for printing the URL instead.
    pub async fn sign_in(
        &self,
        http: &reqwest::Client,
        open_browser: impl FnOnce(&Url) -> Result<(), String>,
    ) -> Result<TokenSet, AuthError> {
        let loopback = Loopback::bind().await?;
        let verifier = pkce::verifier();
        let state = pkce::state();
        let redirect_uri = loopback.redirect_uri.clone();
        let url = self.authorize_url(&redirect_uri, &pkce::challenge(&verifier), &state);
        open_browser(&url).map_err(AuthError::Browser)?;

        let params = loopback.wait(SIGN_IN_TIMEOUT).await?;
        if params.get("state") != Some(&state) {
            return Err(AuthError::StateMismatch);
        }
        if let Some(error) = params.get("error") {
            let description = params.get("error_description").cloned().unwrap_or_default();
            return Err(AuthError::Denied(
                format!("{error} {description}").trim().to_string(),
            ));
        }
        let code = params
            .get("code")
            .ok_or_else(|| AuthError::Denied("no code".into()))?;
        self.token_request(
            http,
            &[
                ("grant_type", "authorization_code"),
                ("code", code),
                ("redirect_uri", &redirect_uri),
                ("client_id", &self.client_id),
                ("code_verifier", &verifier),
            ],
            None,
        )
        .await
    }

    /// Trades the refresh token for new tokens. The server rotates refresh
    /// tokens; a response without one keeps the old.
    pub async fn refresh(
        &self,
        http: &reqwest::Client,
        tokens: &TokenSet,
    ) -> Result<TokenSet, AuthError> {
        let refresh_token = tokens
            .refresh_token
            .as_deref()
            .ok_or(AuthError::SignedOut)?;
        self.token_request(
            http,
            &[
                ("grant_type", "refresh_token"),
                ("refresh_token", refresh_token),
                ("client_id", &self.client_id),
            ],
            tokens.refresh_token.clone(),
        )
        .await
    }

    async fn token_request(
        &self,
        http: &reqwest::Client,
        form: &[(&str, &str)],
        previous_refresh: Option<String>,
    ) -> Result<TokenSet, AuthError> {
        let response = http
            .post(self.endpoint("/api/auth/oauth2/token"))
            .form(form)
            .send()
            .await
            .map_err(|error| AuthError::Network(error.to_string()))?;
        if !response.status().is_success() {
            let status = response.status();
            let body: OAuthErrorBody = response.json().await.unwrap_or_default();
            return Err(AuthError::Token(format!(
                "HTTP {} {} {}",
                status.as_u16(),
                body.error.unwrap_or_default(),
                body.error_description.unwrap_or_default()
            )));
        }
        let body: TokenResponse = response
            .json()
            .await
            .map_err(|error| AuthError::Token(error.to_string()))?;
        Ok(TokenSet {
            access_token: body.access_token,
            refresh_token: body.refresh_token.or(previous_refresh),
            expires_at: now() + body.expires_in.unwrap_or(3600),
            scope: body.scope,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authorize_url_carries_pkce_and_loopback() {
        let config = AuthConfig {
            base_url: Url::parse("http://localhost:3000").unwrap(),
            client_id: "desktop".into(),
        };
        let url = config.authorize_url("http://127.0.0.1:53682/callback", "chal", "st");
        let pairs: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(url.path(), "/api/auth/oauth2/authorize");
        assert_eq!(pairs["client_id"], "desktop");
        assert_eq!(pairs["redirect_uri"], "http://127.0.0.1:53682/callback");
        assert_eq!(pairs["code_challenge_method"], "S256");
        assert_eq!(pairs["scope"], SCOPES);
    }

    #[test]
    fn expiry_respects_the_margin() {
        let tokens = TokenSet {
            access_token: "a".into(),
            refresh_token: None,
            expires_at: now() + 30,
            scope: None,
        };
        assert!(tokens.is_expired(Duration::from_secs(60)));
        assert!(!tokens.is_expired(Duration::from_secs(5)));
    }
}
