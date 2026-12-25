use super::*;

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
