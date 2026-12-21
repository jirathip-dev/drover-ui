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

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    #[kani::proof]
    fn verify_ffi_error_preserves_variant_and_fields() {
        let kind: u8 = kani::any();
        kani::assume(kind < 6);
        let status: u16 = kani::any();
        let offline: bool = kani::any();

        match kind {
            0 => {
                let dst = FfiError::from(ClientError::Http {
                    status,
                    message: String::new(),
                });
                assert!(matches!(dst, FfiError::Http { status: s, .. } if s == status));
            }
            1 => {
                let dst = FfiError::from(ClientError::Network {
                    message: String::new(),
                    offline,
                });
                assert!(matches!(dst, FfiError::Network { offline: o, .. } if o == offline));
            }
            2 => {
                let dst = FfiError::from(ClientError::Decode { message: String::new() });
                assert!(matches!(dst, FfiError::Decode { .. }));
            }
            3 => {
                let dst = FfiError::from(ClientError::BadUrl { url: String::new() });
                assert!(matches!(dst, FfiError::BadUrl { .. }));
            }
            4 => {
                let dst = FfiError::from(ClientError::Local { message: String::new() });
                assert!(matches!(dst, FfiError::Local { .. }));
            }
            _ => {
                let dst = FfiError::from(ClientError::Cache { message: String::new() });
                assert!(matches!(dst, FfiError::Cache { .. }));
            }
        }
    }
}
