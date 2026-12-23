use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use drover_client::{BoardState, ClientError, ConnectionState, SseEvent, StreamCallbacks};

use super::BoardListener;
use crate::error::FfiError;
use crate::models::{FfiBoardState, FfiConnectionState, FfiStreamEvent};
use crate::runtime;

pub(super) struct Gate {
    inner: Arc<dyn BoardListener>,
    closed: AtomicBool,
}

impl Gate {
    pub(super) fn new(inner: Arc<dyn BoardListener>) -> Arc<Self> {
        Arc::new(Self {
            inner,
            closed: AtomicBool::new(false),
        })
    }

    pub(super) fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
    }

    fn call(&self, f: impl FnOnce(&dyn BoardListener)) {
        if !self.closed.load(Ordering::SeqCst) {
            runtime::blocking(|| f(&*self.inner));
        }
    }

    pub(super) fn notify_panic(&self, why: String) {
        self.call(|listener| listener.on_end(Some(FfiError::Local { message: why })));
        self.close();
    }
}

impl StreamCallbacks for Gate {
    fn on_state(&self, state: BoardState) {
        self.call(|listener| listener.on_state(FfiBoardState::from(state)));
    }

    fn on_connection(&self, state: ConnectionState) {
        self.call(|listener| listener.on_connection(FfiConnectionState::from(state)));
    }

    fn on_event(&self, event: SseEvent) {
        self.call(|listener| listener.on_event(FfiStreamEvent::from(event)));
    }

    fn on_end(&self, error: Option<ClientError>) {
        self.call(|listener| listener.on_end(error.map(FfiError::from)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::AtomicUsize;

    #[derive(Default)]
    struct CountingListener(AtomicUsize);

    impl BoardListener for CountingListener {
        fn on_state(&self, _: FfiBoardState) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn on_connection(&self, _: FfiConnectionState) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn on_event(&self, _: FfiStreamEvent) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
        fn on_end(&self, _: Option<FfiError>) {
            self.0.fetch_add(1, Ordering::SeqCst);
        }
    }

    #[test]
    fn closed_gate_drops_subsequent_callbacks() {
        let counter = Arc::new(CountingListener::default());
        let gate = Gate::new(counter.clone());
        gate.on_connection(ConnectionState::Live);
        gate.close();
        gate.on_connection(ConnectionState::Reconnecting);
        gate.on_event(SseEvent::Update {
            reason: "tick".into(),
            id: String::new(),
        });
        gate.on_end(None);
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    }

    #[test]
    fn panic_notice_ends_the_stream_once_and_closes_the_gate() {
        let counter = Arc::new(CountingListener::default());
        let gate = Gate::new(counter.clone());
        gate.notify_panic("boom".into());
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
        gate.on_connection(ConnectionState::Live);
        gate.notify_panic("again".into());
        assert_eq!(counter.0.load(Ordering::SeqCst), 1);
    }
}
