//! Shared Tokio runtime powering async `UniFFI` calls and background SSE subscriptions.

use std::future::Future;
use std::sync::OnceLock;

use tokio::runtime::{Builder, Runtime};
use tokio::task::{AbortHandle, JoinHandle};

use crate::error::FfiError;

static RUNTIME: OnceLock<Result<Runtime, String>> = OnceLock::new();

fn runtime() -> Result<&'static Runtime, FfiError> {
    RUNTIME
        .get_or_init(|| {
            Builder::new_multi_thread()
                .worker_threads(2)
                .thread_name("drover-ffi")
                .enable_all()
                .build()
                .map_err(|err| err.to_string())
        })
        .as_ref()
        .map_err(|message| FfiError::Local {
            message: message.clone(),
        })
}

/// Spawns `work` onto the bridge runtime.
pub(crate) fn spawn<F>(work: F) -> Result<JoinHandle<F::Output>, FfiError>
where
    F: Future + Send + 'static,
    F::Output: Send + 'static,
{
    Ok(runtime()?.spawn(work))
}

struct AbortOnDrop(AbortHandle);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Runs `work` on the bridge runtime and awaits it from Swift's executor; dropping the future aborts `work`.
pub(crate) async fn run<T, F>(work: F) -> Result<T, FfiError>
where
    F: Future<Output = Result<T, FfiError>> + Send + 'static,
    T: Send + 'static,
{
    let handle = spawn(work)?;
    let _abort = AbortOnDrop(handle.abort_handle());
    handle.await.map_err(|err| FfiError::Local {
        message: err.to_string(),
    })?
}

/// Executes a potentially blocking foreign listener callback without stalling the two Tokio worker threads.
pub(crate) fn blocking<R>(f: impl FnOnce() -> R) -> R {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::block_in_place(f)
    } else {
        f()
    }
}
