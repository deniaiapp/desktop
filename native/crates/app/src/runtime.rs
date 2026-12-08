//! Network I/O runs on one tokio runtime on background threads (reqwest
//! needs tokio); GPUI's own executors drive the UI. These helpers hand work to
//! tokio and bring results back to the UI as GPUI tasks, the same split Zed
//! uses for its HTTP client.

use std::future::Future;
use std::sync::OnceLock;

use futures::channel::{mpsc, oneshot};
use gpui_kit::{App, Task};

fn runtime() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .thread_name("deni-io")
            .enable_all()
            .build()
            .expect("the I/O runtime starts")
    })
}

/// Runs `future` on the I/O runtime; the returned task resolves on the UI side.
pub fn io<T, F>(cx: &App, future: F) -> Task<Option<T>>
where
    T: Send + 'static,
    F: Future<Output = T> + Send + 'static,
{
    let (tx, rx) = oneshot::channel();
    runtime().spawn(async move {
        let _ = tx.send(future.await);
    });
    cx.background_executor().spawn(async move { rx.await.ok() })
}

/// Runs a producer on the I/O runtime that sends items to the UI through an
/// unbounded channel (used for streamed chat chunks).
pub fn io_stream<T, F, Fut>(producer: F) -> mpsc::UnboundedReceiver<T>
where
    T: Send + 'static,
    F: FnOnce(mpsc::UnboundedSender<T>) -> Fut + Send + 'static,
    Fut: Future<Output = ()> + Send + 'static,
{
    let (tx, rx) = mpsc::unbounded();
    runtime().spawn(producer(tx));
    rx
}
