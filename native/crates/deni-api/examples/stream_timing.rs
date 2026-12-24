//! Sends one message with the keychain token saved by `deni-auth`'s
//! `sign_in` example and prints when each stream chunk arrives (no content):
//!
//!   DENI_AI_BASE_URL=http://localhost:3000 cargo run -p deni-api --example stream_timing -- "question"

use std::sync::Arc;
use std::time::Instant;

use deni_api::types::{ChatMessage, ChatOptions, SendMessage};
use deni_api::{ApiClient, ClientIdentity, TokenSource};
use futures_util::future::BoxFuture;

struct Fixed(String);
impl TokenSource for Fixed {
    fn token(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move { Ok(self.0.clone()) })
    }
    fn refresh(&self) -> BoxFuture<'_, Result<String, String>> {
        Box::pin(async move { Err("no refresh in this example".into()) })
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base = url::Url::parse(&std::env::var("DENI_AI_BASE_URL")?)?;
    let tokens = deni_auth::TokenStore::new(deni_auth::TokenStore::account_for(
        &base,
        std::env::var("DENI_AI_PROFILE").ok().as_deref(),
    ))
    .load()?
    .ok_or("sign in first with deni-auth's sign_in example")?;
    let api = ApiClient::new(
        base,
        ClientIdentity::current("0.1.0"),
        Arc::new(Fixed(tokens.access_token)),
        || "en",
    );
    let question = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "Say hi in one word.".into());
    // CHAT_ID continues an existing chat (only the new message is sent).
    let chat_id = match std::env::var("CHAT_ID") {
        Ok(id) => id,
        Err(_) => {
            let id = uuid_v4();
            api.create_chat(&id, None).await?;
            id
        }
    };
    let start = Instant::now();
    let mut stream = api
        .send_message(&SendMessage {
            id: chat_id.clone(),
            messages: vec![ChatMessage::user(uuid_v4(), question, &[])],
            model: api.models().await?.default_model,
            options: ChatOptions {
                reasoning_effort: Some("high".into()),
                ..Default::default()
            },
            visual_layout: "simple",
            ..Default::default()
        })
        .await?;
    while let Some(chunk) = stream.next().await {
        let name = format!("{:?}", chunk?);
        let short: String = name
            .split(['{', '(', ' '])
            .next()
            .unwrap_or_default()
            .to_string();
        println!("{:>7.2}s {short}", start.elapsed().as_secs_f32());
    }
    println!("{:>7.2}s end of stream", start.elapsed().as_secs_f32());
    let detail = api.chat(&chat_id).await?;
    println!(
        "title after stream: {:?}; messages stored: {}",
        detail.title,
        detail.messages.len()
    );
    Ok(())
}

fn uuid_v4() -> String {
    uuid::Uuid::new_v4().to_string()
}
