use super::*;

#[kani::proof]
#[kani::unwind(8)]
fn verify_safe_segment_blocks_traversal_and_injection() {
    let bytes: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let slice = &bytes[..len];

    if is_valid_segment_bytes(slice) {
        assert!(!slice.is_empty());
        assert_ne!(slice[0], b'.');
        for &b in slice {
            assert!(b < 128);
            assert!(b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
            assert!(!matches!(b, b'/' | b'\\' | b'?' | b'#' | b'%' | b' '));
            assert!(!b.is_ascii_control());
        }
    } else {
        let valid = !slice.is_empty()
            && slice[0] != b'.'
            && slice
                .iter()
                .all(|&b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.'));
        assert!(!valid);
    }
}

#[kani::proof]
fn verify_percent_escape_is_url_safe_and_lossless_for_every_byte() {
    let byte: u8 = kani::any();
    if is_unreserved_byte(byte) {
        assert!(byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte));
        assert!(!b"/\\?#% &=+\"<>".contains(&byte));
        return;
    }
    let [mark, high, low] = percent_escape(byte);
    assert_eq!(mark, '%');
    let nibble = |c: char| {
        assert!(matches!(c, '0'..='9' | 'A'..='F'));
        c.to_digit(16)
    };
    let (Some(high), Some(low)) = (nibble(high), nibble(low)) else {
        unreachable!();
    };
    assert_eq!(high * 16 + low, u32::from(byte));
}

#[kani::proof]
fn verify_optional_endpoint_absent_only_silences_unsupported_statuses() {
    let err = crate::error::kani_proofs::any_client_error();
    let absent = is_optional_endpoint_absent(&err);
    match &err {
        ClientError::Http { status, .. } => {
            assert_eq!(absent, matches!(*status, 404 | 405 | 501));
            if matches!(*status, 401 | 403 | 429 | 500 | 502 | 503) {
                assert!(!absent);
            }
        }
        _ => {
            assert!(!absent);
        }
    }
}

#[kani::proof]
#[kani::unwind(10)]
fn verify_truncate_chars_utf8_prefix_bound() {
    let choice: u8 = kani::any();
    kani::assume(choice < 4);
    let sample = match choice {
        0 => "abcdef",
        1 => "a\u{00E9}b\u{00E9}",
        2 => "\u{2713}ok\u{2713}",
        _ => "\u{1F680}x\u{1F680}",
    };
    let max_bytes: usize = kani::any();
    kani::assume(max_bytes <= 16);

    let out = truncate_chars(sample, max_bytes);
    assert!(out.len() <= max_bytes);
    assert!(sample.starts_with(&out));
    if sample.len() <= max_bytes {
        assert_eq!(out, sample);
    }
}
