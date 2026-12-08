//! The tokio runtime the agent runs on: rig's HTTP transport and MCP child processes need it,
//! GPUI's executors do not provide it. Created on first use, so a session that never opens the
//! agent pays nothing for it.

use std::future::Future;
use std::sync::OnceLock;

use futures::channel::oneshot;

/// Two workers: one agent run streams while another lists models or connects an MCP server.
const WORKER_THREADS: usize = 2;

pub fn get() -> &'static tokio::runtime::Runtime {
    static RUNTIME: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RUNTIME.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(WORKER_THREADS)
            .thread_name("flexypad-ai")
            .enable_all()
            .build()
            .expect("the AI runtime starts")
    })
}

/// Cancels its task when dropped: a closed tab or a stopped run must not keep working.
pub struct AbortOnDrop(tokio::task::AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Run `future` on the AI runtime; the receiver yields its output, or an error if the task
/// was cancelled.
pub fn spawn<F, T>(future: F) -> (AbortOnDrop, oneshot::Receiver<T>)
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    let handle = get().spawn(async move {
        sender.send(future.await).ok();
    });
    (AbortOnDrop(handle.abort_handle()), receiver)
}

/// Run `future` on the AI runtime without a way to cancel it; for short requests whose result
/// still matters if the requester goes away (listing models, saving a secret).
pub fn detached<F, T>(future: F) -> oneshot::Receiver<T>
where
    F: Future<Output = T> + Send + 'static,
    T: Send + 'static,
{
    let (sender, receiver) = oneshot::channel();
    get().spawn(async move {
        sender.send(future.await).ok();
    });
    receiver
}
