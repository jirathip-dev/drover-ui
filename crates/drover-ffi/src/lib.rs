uniffi::setup_scaffolding!();

#[macro_use]
pub mod wire;
#[macro_use]
pub mod models;
pub mod bundles;
pub mod calls;
pub mod client;
pub mod error;
pub mod events;
pub mod links;
pub mod look;
pub mod overview;
pub mod pet_settings;
pub mod presentation;
pub mod push;
pub mod repos;
pub mod sse;
pub mod stream;
pub mod toast;

mod runtime;
#[cfg(test)]
mod sample_tests;
#[cfg(test)]
mod wire_props;

pub use client::DroverFfiClient;
pub use error::FfiError;
pub use models::{FfiBoardState, FfiConnectionState, FfiServerConfig, FfiStreamEvent};
pub use sse::SseDecoder;
pub use stream::{BoardListener, Subscription};

/// Returns the crate version so Swift apps can verify Rust library and generated bindings match.
#[uniffi::export]
#[must_use]
pub fn ffi_version() -> String {
    env!("CARGO_PKG_VERSION").to_owned()
}

/// Match the desktop event groups, retaining exact matches for raw kind filters.
#[uniffi::export]
#[must_use]
pub fn event_in_group(kind: &str, data_json: &str, group: &str) -> bool {
    let data = (kind == "verdict")
        .then(|| serde_json::from_str::<serde_json::Value>(data_json).ok())
        .flatten();
    let body = data.as_ref().and_then(|d| d.get("body")?.as_str()).unwrap_or_default();
    drover_client::event_in_group(kind, body, group)
}

/// Icon, title and reference of one event, shared by list rows and detail views.
#[must_use]
pub fn event_row(event: models::FfiEventRecord, issue_title: &str) -> models::FfiEventRow {
    drover_presentation::signal::event_row(&event.into(), Some(issue_title)).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn verdict_importance_reads_the_body_from_event_json() {
        assert!(event_in_group("verdict", r#"{"body":"FAIL: clippy"}"#, "important"));
        assert!(!event_in_group("verdict", r#"{"body":"PASS"}"#, "important"));
        assert!(!event_in_group("verdict", "not json", "important"));
        assert!(event_in_group("verdict", r#"{"body":"PASS"}"#, "checks"));
        assert!(event_in_group("merged", "{}", "important"));
        assert!(!event_in_group("spawn-impl", r#"{"body":"FAIL"}"#, "important"));
    }

    #[test]
    fn native_event_rows_keep_words_only_for_what_is_not_normal() {
        let row = |kind: &str, data: &str| {
            let event = models::FfiEventRecord {
                seq: 1,
                ts: 1,
                repo: "atlas".into(),
                issue: Some(7),
                kind: kind.into(),
                actor: "drover".into(),
                data_json: data.into(),
            };
            event_row(event, "Align the refresh")
        };
        let merged = row("merged", r#"{"pr":69}"#);
        assert_eq!((merged.title.as_str(), merged.pr), ("Align the refresh", Some(69)));
        assert_eq!((merged.signal.icon, merged.signal.word), (models::FfiIcon::Merge, None));
        let failed = row("checks-fail", "{}").signal;
        assert_eq!(
            (failed.tone, failed.word.as_deref()),
            (models::FfiTone::Bad, Some("Checks failed"))
        );
    }
}
