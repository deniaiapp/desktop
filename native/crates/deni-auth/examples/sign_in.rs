//! Signs in against a server and saves the tokens to the keychain, printing
//! the authorize URL instead of opening a browser (for manual testing):
//!
//!   DENI_AI_BASE_URL=http://localhost:3000 DENI_AI_CLIENT_ID=... \
//!     cargo run -p deni-auth --example sign_in
//!
//! Tokens are never printed; the example calls `/api/client/v1/bootstrap`
//! with them and prints the signed-in email.

use deni_auth::{AuthConfig, TokenStore};

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base_url = url::Url::parse(&std::env::var("DENI_AI_BASE_URL")?)?;
    let client_id = std::env::var("DENI_AI_CLIENT_ID")?;
    let config = AuthConfig {
        base_url: base_url.clone(),
        client_id,
    };
    let http = deni_auth::http_client();
    let tokens = config
        .sign_in(&http, |url| {
            println!("AUTHORIZE_URL {url}");
            Ok(())
        })
        .await?;
    TokenStore::new(TokenStore::account_for(
        &base_url,
        std::env::var("DENI_AI_PROFILE").ok().as_deref(),
    ))
    .save(&tokens)?;
    println!(
        "signed in; refresh token: {}",
        tokens.refresh_token.is_some()
    );

    let response = http
        .get(base_url.join("/api/client/v1/bootstrap")?)
        .bearer_auth(&tokens.access_token)
        .send()
        .await?;
    let status = response.status();
    let body: serde_json::Value = response.json().await?;
    println!(
        "bootstrap HTTP {status}: user={} tier={}",
        body["user"]["email"], body["plan"]["tier"]
    );

    let refreshed = config.refresh(&http, &tokens).await?;
    TokenStore::new(TokenStore::account_for(
        &base_url,
        std::env::var("DENI_AI_PROFILE").ok().as_deref(),
    ))
    .save(&refreshed)?;
    println!(
        "refresh ok; rotated: {}",
        refreshed.refresh_token != tokens.refresh_token
    );
    Ok(())
}
