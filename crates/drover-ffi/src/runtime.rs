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

pub(crate) fn blocking<R>(f: impl FnOnce() -> R) -> R {
    if tokio::runtime::Handle::try_current().is_ok() {
        tokio::task::block_in_place(f)
    } else {
        f()
    }
}

#[cfg(test)]
#[allow(clippy::unwrap_used, reason = "unit tests fail loudly on unexpected errors")]
mod tests {
    use std::sync::mpsc;
    use std::time::Duration;

    use super::*;

    struct Signal(mpsc::Sender<()>);

    impl Drop for Signal {
        fn drop(&mut self) {
            self.0.send(()).ok();
        }
    }

    #[test]
    fn dropping_a_pending_call_aborts_its_runtime_task() {
        let (tx, rx) = mpsc::channel();
        let caller = Builder::new_current_thread().enable_time().build().unwrap();
        let outcome = caller.block_on(async move {
            let work = async move {
                let _signal = Signal(tx);
                std::future::pending::<Result<(), FfiError>>().await
            };
            tokio::time::timeout(Duration::from_millis(20), run(work)).await
        });
        assert!(outcome.is_err());
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}
