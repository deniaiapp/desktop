//! Where the app connects and as which OAuth client.
//!
//! - `DENI_AI_BASE_URL`: the web app's origin. Default per build: canary
//!   builds talk to `https://beta.deniai.app` while v8 is in beta.
//! - `DENI_AI_CLIENT_ID`: the public OAuth client. Release builds get it at
//!   compile time (`DENI_AI_CLIENT_ID=… cargo build`); the environment
//!   overrides it for local development against `http://localhost:3000`.

use url::Url;

const DEFAULT_BASE_URL: &str = "https://beta.deniai.app";

#[derive(Clone, Debug)]
pub struct Config {
    pub base_url: Url,
    pub client_id: Option<String>,
    /// `DENI_AI_PROFILE`: a separate keychain entry, for testing a second account.
    pub profile: Option<String>,
}

impl Config {
    pub fn from_env() -> Self {
        let base_url = std::env::var("DENI_AI_BASE_URL")
            .ok()
            .and_then(|value| Url::parse(value.trim()).ok())
            .unwrap_or_else(|| Url::parse(DEFAULT_BASE_URL).expect("default URL is valid"));
        let client_id = std::env::var("DENI_AI_CLIENT_ID")
            .ok()
            .or_else(|| option_env!("DENI_AI_CLIENT_ID").map(str::to_string))
            .map(|value| value.trim().to_string())
            .filter(|value| !value.is_empty());
        let profile = std::env::var("DENI_AI_PROFILE")
            .ok()
            .filter(|value| !value.is_empty());
        Self {
            base_url,
            client_id,
            profile,
        }
    }
}
