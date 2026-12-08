//! Tokens in the OS keychain (Windows Credential Manager, macOS Keychain,
//! Secret Service on Linux), one entry per server so canary/stable and local
//! development do not overwrite each other.

use crate::oauth::{AuthError, TokenSet};

const SERVICE: &str = "app.deniai.desktop";

#[derive(Clone, Debug)]
pub struct TokenStore {
    account: String,
}

impl TokenStore {
    /// `account` names the server, e.g. its origin.
    pub fn new(account: impl Into<String>) -> Self {
        Self {
            account: account.into(),
        }
    }

    /// The keychain account for a server origin and an optional profile.
    pub fn account_for(base_url: &url::Url, profile: Option<&str>) -> String {
        let origin = base_url.origin().ascii_serialization();
        match profile.filter(|profile| !profile.is_empty()) {
            Some(profile) => format!("{origin}#{profile}"),
            None => origin,
        }
    }

    fn entry(&self) -> Result<keyring::Entry, AuthError> {
        keyring::Entry::new(SERVICE, &self.account)
            .map_err(|error| AuthError::Keychain(error.to_string()))
    }

    pub fn load(&self) -> Result<Option<TokenSet>, AuthError> {
        match self.entry()?.get_password() {
            Ok(json) => Ok(serde_json::from_str(&json).ok()),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(error) => Err(AuthError::Keychain(error.to_string())),
        }
    }

    pub fn save(&self, tokens: &TokenSet) -> Result<(), AuthError> {
        let json = serde_json::to_string(tokens)
            .map_err(|error| AuthError::Keychain(error.to_string()))?;
        self.entry()?
            .set_password(&json)
            .map_err(|error| AuthError::Keychain(error.to_string()))
    }

    pub fn clear(&self) -> Result<(), AuthError> {
        match self.entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(error) => Err(AuthError::Keychain(error.to_string())),
        }
    }
}
