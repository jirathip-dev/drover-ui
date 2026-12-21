//! Typed errors returned by [`crate::DroverClient`], [`crate::SnapshotCache`], and SSE streams.

use std::fmt;

/// Why a Drover client operation failed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ClientError {
    /// The Drover server answered with a non-2xx HTTP status.
    Http {
        /// HTTP status code (e.g. `400`, `404`, `502`).
        status: u16,
        /// Server-supplied error message, if any.
        message: String,
    },
    /// The request failed at the transport layer (DNS, refused, timeout, TLS).
    Network {
        /// Human-readable transport error description.
        message: String,
        /// `true` when the OS reported no local network connectivity.
        offline: bool,
    },
    /// A `2xx` response body failed JSON decoding or exceeded the safety cap.
    Decode {
        /// Decode failure description.
        message: String,
    },
    /// The configured server URL or an interpolated path segment was invalid.
    BadUrl {
        /// The rejected URL or path.
        url: String,
    },
    /// The request could not be built locally (e.g. invalid header value).
    Local {
        /// Local failure description.
        message: String,
    },
    /// Reading, writing, or parsing the offline snapshot cache failed.
    Cache {
        /// Cache failure description.
        message: String,
    },
}

impl fmt::Display for ClientError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Http { status, message } if message.is_empty() => write!(f, "HTTP {status}"),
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

impl From<reqwest::Error> for ClientError {
    fn from(err: reqwest::Error) -> Self {
        if err.is_builder() {
            return Self::Local {
                message: err.to_string(),
            };
        }
        Self::Network {
            offline: is_offline_error(&err),
            message: err.to_string(),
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

/// Inspects the error chain for `NetworkUnreachable` or `NetworkDown`.
fn is_offline_error(err: &(dyn std::error::Error + 'static)) -> bool {
    let mut current = Some(err);
    while let Some(source) = current {
        if let Some(io) = source.downcast_ref::<std::io::Error>() {
            return matches!(
                io.kind(),
                std::io::ErrorKind::NetworkUnreachable | std::io::ErrorKind::NetworkDown
            );
        }
        current = source.source();
    }
    false
}

#[cfg(kani)]
pub(crate) fn any_client_error() -> ClientError {
    let variant: u8 = kani::any();
    kani::assume(variant < 6);
    let status: u16 = kani::any();
    let offline: bool = kani::any();

    match variant {
        0 => ClientError::Http {
            status,
            message: String::new(),
        },
        1 => ClientError::Network {
            message: String::new(),
            offline,
        },
        2 => ClientError::Decode { message: String::new() },
        3 => ClientError::BadUrl { url: String::new() },
        4 => ClientError::Local { message: String::new() },
        _ => ClientError::Cache { message: String::new() },
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_client_error_retryable_and_stops_stream_disjoint() {
        let err = any_client_error();

        assert!(!(err.retryable() && err.stops_stream()));
        match &err {
            ClientError::Http { status, .. } => {
                assert_eq!(err.retryable(), *status >= 500 || *status == 429);
                assert_eq!(err.stops_stream(), matches!(*status, 401 | 403 | 404));
            }
            ClientError::Network { .. } | ClientError::Decode { .. } => {
                assert!(err.retryable());
                assert!(!err.stops_stream());
            }
            ClientError::BadUrl { .. } | ClientError::Local { .. } => {
                assert!(!err.retryable());
                assert!(err.stops_stream());
            }
            ClientError::Cache { .. } => {
                assert!(!err.retryable());
                assert!(!err.stops_stream());
            }
        }
    }
}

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
    fn offline_io_errors_are_detected() {
        let unreachable = std::io::Error::from(std::io::ErrorKind::NetworkUnreachable);
        assert!(is_offline_error(&unreachable));
        let refused = std::io::Error::from(std::io::ErrorKind::ConnectionRefused);
        assert!(!is_offline_error(&refused));
    }
}
