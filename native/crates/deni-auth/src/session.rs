//! The signed-in session: current tokens, refreshed before they expire and
//! persisted to the keychain on every change. Implements
//! [`deni_api::TokenSource`]-shaped methods without depending on that crate
//! (the app wires them together).

use std::sync::Arc;
use std::time::Duration;

use tokio::sync::Mutex;
use url::Url;

use crate::oauth::{AuthConfig, AuthError, TokenSet};
use crate::store::TokenStore;

/// Refresh this long before the access token expires.
const REFRESH_MARGIN: Duration = Duration::from_secs(60);

#[derive(Clone)]
pub struct Session {
    config: AuthConfig,
    store: TokenStore,
    http: reqwest::Client,
    tokens: Arc<Mutex<Option<TokenSet>>>,
}

impl Session {
    pub fn new(config: AuthConfig) -> Self {
        Self::with_profile(config, None)
    }

    /// Like [`Session::new`], keeping the tokens under a separate keychain
    /// entry named by `profile` (several accounts against one server).
    pub fn with_profile(config: AuthConfig, profile: Option<&str>) -> Self {
        let store = TokenStore::new(TokenStore::account_for(&config.base_url, profile));
        Self {
            config,
            store,
            http: crate::http_client(),
            tokens: Arc::new(Mutex::new(None)),
        }
    }

    pub fn base_url(&self) -> &Url {
        &self.config.base_url
    }

    /// Loads tokens saved by an earlier launch. Returns whether there were any.
    pub async fn restore(&self) -> Result<bool, AuthError> {
        let saved = self.store.load()?;
        let found = saved.is_some();
        *self.tokens.lock().await = saved;
        Ok(found)
    }

    /// Signs in through the system browser and saves the tokens.
    pub async fn sign_in(&self) -> Result<(), AuthError> {
        let tokens = self
            .config
            .sign_in(&self.http, |url| {
                open::that(url.as_str()).map_err(|error| error.to_string())
            })
            .await?;
        self.store.save(&tokens)?;
        *self.tokens.lock().await = Some(tokens);
        Ok(())
    }

    pub async fn sign_out(&self) -> Result<(), AuthError> {
        *self.tokens.lock().await = None;
        self.store.clear()
    }

    /// A usable access token, refreshing first when it is about to expire.
    pub async fn access_token(&self) -> Result<String, AuthError> {
        let mut guard = self.tokens.lock().await;
        let tokens = guard.as_ref().ok_or(AuthError::SignedOut)?;
        if !tokens.is_expired(REFRESH_MARGIN) {
            return Ok(tokens.access_token.clone());
        }
        let refreshed = self.config.refresh(&self.http, tokens).await?;
        self.store.save(&refreshed)?;
        let token = refreshed.access_token.clone();
        *guard = Some(refreshed);
        Ok(token)
    }

    /// Refreshes now (after the server refused the current token). On failure
    /// the session is cleared: the user has to sign in again.
    pub async fn force_refresh(&self) -> Result<String, AuthError> {
        let mut guard = self.tokens.lock().await;
        let tokens = guard.as_ref().ok_or(AuthError::SignedOut)?;
        match self.config.refresh(&self.http, tokens).await {
            Ok(refreshed) => {
                self.store.save(&refreshed)?;
                let token = refreshed.access_token.clone();
                *guard = Some(refreshed);
                Ok(token)
            }
            Err(error) => {
                *guard = None;
                let _ = self.store.clear();
                Err(error)
            }
        }
    }
}
