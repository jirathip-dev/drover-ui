use uniffi::Lower;

use super::*;
use crate::UniFfiTag;

fn assert_sent<const N: usize>(error: FfiError, expected: [u8; N]) {
    let mut sent = Vec::with_capacity(16);
    <FfiError as Lower<UniFfiTag>>::write(error, &mut sent);
    assert!(sent.len() == N);
    let at: usize = kani::any();
    kani::assume(at < N);
    assert!(sent[at] == expected[at]);
}

#[kani::proof]
fn verify_ffi_error_preserves_variant_and_fields() {
    let text = || String::from("why");
    let status: u16 = kani::any();
    let [high, low] = status.to_be_bytes();
    let offline: bool = kani::any();

    assert_sent(
        FfiError::Http {
            status,
            message: text(),
        },
        [0, 0, 0, 1, high, low, 0, 0, 0, 3, b'w', b'h', b'y'],
    );
    assert_sent(
        FfiError::Network {
            message: text(),
            offline,
        },
        [0, 0, 0, 2, 0, 0, 0, 3, b'w', b'h', b'y', u8::from(offline)],
    );
    assert_sent(
        FfiError::Decode { message: text() },
        [0, 0, 0, 3, 0, 0, 0, 3, b'w', b'h', b'y'],
    );
    assert_sent(
        FfiError::BadUrl { url: text() },
        [0, 0, 0, 4, 0, 0, 0, 3, b'w', b'h', b'y'],
    );
    assert_sent(
        FfiError::Local { message: text() },
        [0, 0, 0, 5, 0, 0, 0, 3, b'w', b'h', b'y'],
    );
    assert_sent(
        FfiError::Cache { message: text() },
        [0, 0, 0, 6, 0, 0, 0, 3, b'w', b'h', b'y'],
    );
}
