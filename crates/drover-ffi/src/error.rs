//! Typed error enum exported across `UniFFI` to Swift 6.

use drover_client::ClientError;

/// Why a `drover-ffi` call failed.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    /// Drover returned a non-2xx HTTP status.
    #[error("{}", if message.is_empty() { format!("HTTP {status}") } else { message.clone() })]
    Http { status: u16, message: String },
    /// Transport failure (timeout, refused, DNS, TLS).
    #[error("{message}")]
    Network { message: String, offline: bool },
    /// Response failed JSON decoding or exceeded the body cap.
    #[error("{message}")]
    Decode { message: String },
    /// Server URL or interpolated path segment was invalid.
    #[error("bad URL: {url}")]
    BadUrl { url: String },
    /// Local request/runtime failure that will not succeed on retry.
    #[error("{message}")]
    Local { message: String },
    /// Offline snapshot cache read/write failure.
    #[error("{message}")]
    Cache { message: String },
}

impl From<ClientError> for FfiError {
    fn from(err: ClientError) -> Self {
        match err {
            ClientError::Http { status, message } => Self::Http { status, message },
            ClientError::Network { message, offline } => Self::Network { message, offline },
            ClientError::Decode { message } => Self::Decode { message },
            ClientError::BadUrl { url } => Self::BadUrl { url },
            ClientError::Local { message } => Self::Local { message },
            ClientError::Cache { message } => Self::Cache { message },
        }
    }
}
