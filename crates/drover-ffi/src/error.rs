use drover_client::ClientError;

/// Why a `drover-ffi` call failed.
pub type FfiError = ClientError;

#[uniffi::remote(Error)]
pub enum FfiError {
    Http { status: u16, message: String },
    Network { message: String, offline: bool },
    Decode { message: String },
    BadUrl { url: String },
    Local { message: String },
    Cache { message: String },
}

/// User-facing text for a failed call.
#[uniffi::export]
#[must_use]
pub fn ffi_error_text(error: &FfiError) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_prefers_the_server_message_and_falls_back_to_the_status() {
        let http = |message: &str| FfiError::Http {
            status: 502,
            message: message.into(),
        };
        assert_eq!(ffi_error_text(&http("")), "HTTP 502");
        assert_eq!(ffi_error_text(&http("bad gateway")), "bad gateway");
        assert_eq!(ffi_error_text(&FfiError::BadUrl { url: "x:".into() }), "bad URL: x:");
        assert_eq!(ffi_error_text(&FfiError::Cache { message: "disk".into() }), "disk");
    }
}

#[cfg(kani)]
#[path = "error_kani.rs"]
mod kani_proofs;
