use std::fmt;

use crate::client::extract_error_message;

/// Why a Drover client operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    Http { status: u16, message: String },
    Network { message: String, offline: bool },
    Decode { message: String },
    BadUrl { url: String },
    Local { message: String },
    Cache { message: String },
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { status, message } if message.is_empty() => write!(f, "HTTP {status}"),
            Self::Network { offline: true, .. } => f.write_str("Offline — unable to reach server"),
            Self::Http { message, .. }
            | Self::Network { message, .. }
            | Self::Decode { message }
            | Self::Local { message }
            | Self::Cache { message } => f.write_str(message),
            Self::BadUrl { url } => write!(f, "bad URL: {url}"),
        }
    }
}

impl std::error::Error for ClientError {}

impl ClientError {
    pub(crate) fn refused(status: u16, body: &[u8]) -> Self {
        Self::Http {
            status,
            message: extract_error_message(body),
        }
    }

    /// Whether retrying the same request or stream attempt may succeed.
    #[must_use]
    pub const fn retryable(&self) -> bool {
        match self {
            Self::Http { status, .. } => *status >= 500 || *status == 429,
            Self::Network { .. } | Self::Decode { .. } => true,
            Self::BadUrl { .. } | Self::Local { .. } | Self::Cache { .. } => false,
        }
    }

    /// Whether the SSE reconnect loop should stop permanently on this error.
    #[must_use]
    pub const fn stops_stream(&self) -> bool {
        match self {
            Self::Http { status, .. } => matches!(*status, 401 | 403 | 404),
            Self::BadUrl { .. } | Self::Local { .. } => true,
            Self::Network { .. } | Self::Decode { .. } | Self::Cache { .. } => false,
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
impl From<reqwest::Error> for ClientError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_builder() {
            return Self::Local {
                message: err.to_string(),
            };
        }
        Self::Network {
            offline: is_offline_error(&err),
            message: transport_message(&err),
        }
    }
}

impl From<serde_json::Error> for ClientError {
    fn from(err: serde_json::Error) -> Self {
        Self::Decode {
            message: err.to_string(),
        }
    }
}

#[cfg(not(target_arch = "wasm32"))]
fn transport_message(err: &reqwest::Error) -> String {
    let cause = std::error::Error::source(err)
        .filter(|_| err.is_decode() || err.is_body())
        .and_then(|source| causes(source).last());
    cause.map_or_else(|| err.to_string(), |cause| format!("{err}: {cause}"))
}

#[cfg(not(target_arch = "wasm32"))]
fn causes<'a>(
    err: &'a (dyn std::error::Error + 'static),
) -> impl Iterator<Item = &'a (dyn std::error::Error + 'static)> {
    std::iter::successors(Some(err), |err| err.source())
}

#[cfg(not(target_arch = "wasm32"))]
fn is_offline_error(err: &(dyn std::error::Error + 'static)) -> bool {
    causes(err)
        .find_map(|err| err.downcast_ref::<std::io::Error>())
        .is_some_and(|io| {
            matches!(
                io.kind(),
                std::io::ErrorKind::NetworkUnreachable | std::io::ErrorKind::NetworkDown
            )
        })
}

#[cfg(kani)]
#[path = "error_kani.rs"]
pub(crate) mod kani_proofs;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn http_error_formats_message_or_status_and_retryability() {
        let with_msg = ClientError::Http {
            status: 400,
            message: "choice is required".into(),
        };
        assert_eq!(with_msg.to_string(), "choice is required");
        assert!(!with_msg.retryable());
        assert!(!with_msg.stops_stream());

        let bare_503 = ClientError::Http {
            status: 503,
            message: String::new(),
        };
        assert_eq!(bare_503.to_string(), "HTTP 503");
        assert!(bare_503.retryable());
        assert!(!bare_503.stops_stream());

        for status in [401, 403, 404] {
            let terminal = ClientError::Http {
                status,
                message: "refused".into(),
            };
            assert!(!terminal.retryable());
            assert!(terminal.stops_stream());
        }
    }

    #[test]
    fn network_errors_name_the_offline_state_or_keep_the_transport_message() {
        let network = |offline| ClientError::Network {
            message: "connection reset".into(),
            offline,
        };
        assert_eq!(network(true).to_string(), "Offline — unable to reach server");
        assert_eq!(network(false).to_string(), "connection reset");
    }

    #[test]
    fn offline_io_errors_are_detected() {
        let unreachable = std::io::Error::from(std::io::ErrorKind::NetworkUnreachable);
        assert!(is_offline_error(&unreachable));
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert!(!is_offline_error(&refused));
    }
}
