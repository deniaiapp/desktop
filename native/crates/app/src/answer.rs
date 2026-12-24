//! Reading a streamed answer. The network side runs on tokio; views read the
//! result a batch at a time, so a fast answer redraws at a steady rate.

use std::future::Future;
use std::time::Duration;

use deni_api::stream::{AssistantDraft, Chunk, DraftState};
use deni_api::{ApiError, ChunkStream};
use futures::StreamExt as _;
use futures::channel::mpsc;
use gpui_kit::AsyncApp;

use crate::runtime::io_stream;

/// Redraw a growing answer at most this often. Pieces arrive about every 20 ms;
/// holding them back for longer makes the text move in visible steps.
const BATCH: Duration = Duration::from_millis(16);

enum Event {
    /// The server took the request.
    Accepted,
    Chunk(Chunk),
    Failed(ApiError),
}

#[derive(Debug)]
pub enum Step {
    /// The draft changed (or the request was accepted); keep reading.
    Progress,
    /// The stream ended. `draft.state` tells how.
    Ended,
    Failed(ApiError),
}

pub struct Answer {
    events: mpsc::UnboundedReceiver<Event>,
    pub draft: AssistantDraft,
    /// The server took the request: whatever happens next, it has the message.
    pub accepted: bool,
}

impl Answer {
    /// Starts `request` and reads its stream into `draft`.
    pub fn start(
        draft: AssistantDraft,
        request: impl Future<Output = Result<ChunkStream, ApiError>> + Send + 'static,
    ) -> Self {
        let events = io_stream(move |tx| async move {
            let mut stream = match request.await {
                Ok(stream) => stream,
                Err(error) => {
                    let _ = tx.unbounded_send(Event::Failed(error));
                    return;
                }
            };
            let _ = tx.unbounded_send(Event::Accepted);
            while let Some(item) = stream.next().await {
                let event = match item {
                    Ok(chunk) => Event::Chunk(chunk),
                    Err(error) => Event::Failed(error),
                };
                // The reader is gone: dropping the stream closes the request.
                if tx.unbounded_send(event).is_err() {
                    return;
                }
            }
        });
        Self {
            events,
            draft,
            accepted: false,
        }
    }

    /// Waits for news and applies everything that arrived.
    pub async fn next(&mut self, cx: &mut AsyncApp) -> Step {
        loop {
            let Some(event) = self.events.next().await else {
                return Step::Ended;
            };
            let mut changed = match self.apply(event) {
                Ok(changed) => changed,
                Err(error) => return Step::Failed(error),
            };
            if self.draft.state == DraftState::Streaming {
                cx.background_executor().timer(BATCH).await;
            }
            while let Ok(event) = self.events.try_recv() {
                match self.apply(event) {
                    Ok(more) => changed |= more,
                    Err(error) => return Step::Failed(error),
                }
            }
            if changed {
                return Step::Progress;
            }
        }
    }

    fn apply(&mut self, event: Event) -> Result<bool, ApiError> {
        match event {
            Event::Accepted => {
                self.accepted = true;
                Ok(true)
            }
            Event::Chunk(chunk) => Ok(self.draft.apply(&chunk)),
            Event::Failed(error) => Err(error),
        }
    }
}
