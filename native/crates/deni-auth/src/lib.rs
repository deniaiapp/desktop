//! Sign-in for Deni AI Desktop: OAuth 2.1 authorization code with PKCE and a
//! loopback redirect (RFC 8252), against the Deni AI OAuth provider
//! (`/api/auth/oauth2/*` on the v8 web app). The desktop app is a public
//! client: no secret, PKCE required, `http://127.0.0.1:<any port>/callback`.
//!
//! The user approves in the system browser with their existing web session
//! (passkeys, Google, magic links all work there); the app never sees a
//! password. Tokens are kept in the OS keychain.

mod loopback;
mod oauth;
mod pkce;
mod session;
mod store;

pub use oauth::{AuthConfig, AuthError, TokenSet};
pub use session::Session;
pub use store::TokenStore;

/// An HTTP client for the auth endpoints. reqwest is built without its
/// bundled crypto provider (aws-lc, whose C build takes about a minute and a
/// half), so this installs rustls' ring provider first.
pub fn http_client() -> reqwest::Client {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Fails only when another provider is already installed, which is fine.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
    reqwest::Client::new()
}
