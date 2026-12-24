//! HTTP client for the Deni AI v8 web app, as used by Deni AI Desktop.
//!
//! - `/api/client/v1/*`: the native client API (shapes from
//!   `deni-ai-new/packages/client-contract`, `schema/client-api-v1.json`).
//! - `/api/chat`: sending a message, answered with the AI SDK UI message
//!   stream (server-sent events), parsed by [`stream`].
//! - `/api/chat/stop`: stopping a generation.
//!
//! Every request carries `Authorization: Bearer <token>` from a
//! [`TokenSource`] and the `x-deni-client` header. Independent of GPUI so it
//! can be tested on its own and reused by other clients.

mod client;
pub mod parts;
pub mod run;
pub mod stream;
pub mod tools;
pub mod types;

pub use client::{ApiClient, ApiError, ChunkStream, ClientIdentity, TokenSource, encode};
pub use reqwest::Method;

/// reqwest is built without its bundled crypto provider (aws-lc, whose C
/// build takes about a minute and a half); rustls' ring provider is installed
/// once before the first client instead.
pub(crate) fn install_crypto_provider() {
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        // Fails only when another provider is already installed, which is fine.
        let _ = rustls::crypto::ring::default_provider().install_default();
    });
}
