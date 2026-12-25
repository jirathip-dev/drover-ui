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
