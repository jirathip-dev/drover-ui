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

    #[test]
    fn bug_121_no_error_text_shows_the_enum_behind_it() {
        for message in ["", "error decoding response body", "HTTP 502"] {
            let message = message.to_owned();
            let mut errors = vec![
                FfiError::Decode {
                    message: message.clone(),
                },
                FfiError::BadUrl { url: message.clone() },
                FfiError::Local {
                    message: message.clone(),
                },
                FfiError::Cache {
                    message: message.clone(),
                },
            ];
            errors.extend([true, false].map(|offline| FfiError::Network {
                message: message.clone(),
                offline,
            }));
            errors.extend([400, 404, 502].map(|status| FfiError::Http {
                status,
                message: message.clone(),
            }));
            for error in &errors {
                let text = ffi_error_text(error);
                let raw = format!("{error:?}");
                let variant = raw.split(' ').next().unwrap();
                for leak in [variant, "FfiError", "ClientError", "message:", "offline:", "{"] {
                    assert!(!text.contains(leak), "{raw} reads {text}");
                }
            }
        }
        let swift = include_str!("../uniffi.toml").split("[bindings.swift]").nth(1).unwrap();
        assert!(swift.contains("\nomit_localized_error_conformance = true"));
    }
}

#[cfg(kani)]
#[path = "error_kani.rs"]
mod kani_proofs;
