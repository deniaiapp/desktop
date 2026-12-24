//! The signed-in session and the API client, wired together: the API asks the
//! session for tokens and for a refresh when the server says 401.

use std::sync::Arc;

use deni_api::{ApiClient, ClientIdentity, TokenSource};
use deni_auth::{AuthConfig, Session};
use futures::future::BoxFuture;

use crate::config::Config;

#[derive(Clone)]
pub struct Services {
    pub session: Session,
    pub api: ApiClient,
}

struct SessionTokens(Session);

impl TokenSource for SessionTokens {
    fn token(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move {
            self.0
                .access_token()
                .await
                .map_err(|error| error.to_string())
        })
    }

    fn refresh(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move {
            self.0
                .force_refresh()
                .await
                .map_err(|error| error.to_string())
        })
    }
}

impl Services {
    pub fn new(config: &Config, client_id: String) -> Self {
        let session = Session::with_profile(
            AuthConfig {
                base_url: config.base_url.clone(),
                client_id,
            },
            config.profile.as_deref(),
        );
        let api = ApiClient::new(
            config.base_url.clone(),
            ClientIdentity::current(env!("CARGO_PKG_VERSION")),
            Arc::new(SessionTokens(session.clone())),
            crate::i18n::accept_language,
        );
        Self { session, api }
    }
}
