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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn display_prefers_the_server_message_and_falls_back_to_the_status() {
        let http = |message: &str| FfiError::Http {
            status: 502,
            message: message.into(),
        };
        assert_eq!(http("").to_string(), "HTTP 502");
        assert_eq!(http("bad gateway").to_string(), "bad gateway");
        assert_eq!(FfiError::BadUrl { url: "x:".into() }.to_string(), "bad URL: x:");
        assert_eq!(FfiError::Cache { message: "disk".into() }.to_string(), "disk");
    }
}

#[cfg(kani)]
#[path = "error_kani.rs"]
mod kani_proofs;
