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

pub(crate) fn local(message: impl Into<String>) -> FfiError {
    FfiError::Local {
        message: message.into(),
    }
}

/// User-facing text for a failed call.
#[uniffi::export]
#[must_use]
pub fn ffi_error_text(error: &FfiError) -> String {
    error.to_string()
}

#[cfg(test)]
mod tests {
    use uniffi::{Lift, LowerError, RustBuffer};

    use super::*;
    use crate::UniFfiTag;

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

    fn wire(variant: i32, text: &str, before: &[u8], after: &[u8]) -> Vec<u8> {
        let length = i32::try_from(text.len()).unwrap().to_be_bytes();
        [&variant.to_be_bytes(), before, &length, text.as_bytes(), after].concat()
    }

    #[test]
    fn every_error_crosses_uniffi_with_its_payload() {
        let text = || "ข้อผิดพลาด: disk \"full\"\n".to_owned();
        let mut cases = vec![
            (FfiError::Decode { message: text() }, wire(3, &text(), &[], &[])),
            (FfiError::BadUrl { url: text() }, wire(4, &text(), &[], &[])),
            (FfiError::Local { message: text() }, wire(5, &text(), &[], &[])),
            (FfiError::Cache { message: text() }, wire(6, &text(), &[], &[])),
        ];
        cases.extend([0, 404, 502, u16::MAX].map(|status| {
            let message = text();
            let sent = wire(1, &message, &status.to_be_bytes(), &[]);
            (FfiError::Http { status, message }, sent)
        }));
        cases.extend([false, true].map(|offline| {
            let message = text();
            let sent = wire(2, &message, &[], &[u8::from(offline)]);
            (FfiError::Network { message, offline }, sent)
        }));
        for (error, expected) in cases {
            let sent = <FfiError as LowerError<UniFfiTag>>::lower_error(error.clone()).destroy_into_vec();
            assert_eq!(sent, expected, "{error:?}");
            let received = <FfiError as Lift<UniFfiTag>>::try_lift(RustBuffer::from_vec(sent)).unwrap();
            assert_eq!(received, error);
        }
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
