use super::*;

#[kani::proof]
#[kani::unwind(8)]
fn verify_parse_tx_id_strict_canonical_format() {
    let bytes: [u8; 6] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let slice = &bytes[..len];
    if is_canonical_decimal_bytes(slice) {
        assert!(!slice.is_empty());
        for &b in slice {
            assert!(b.is_ascii_digit());
        }
        if slice.len() > 1 {
            assert_ne!(slice[0], b'0');
        }
    } else {
        let canonical =
            !slice.is_empty() && slice.iter().all(u8::is_ascii_digit) && (slice.len() == 1 || slice[0] != b'0');
        assert!(!canonical);
    }
}

#[kani::proof]
#[kani::unwind(6)]
fn verify_parse_tx_id_reads_exact_pid_and_seq() {
    let digit = |b: u8| b.is_ascii_digit();
    let (p0, p1, s0): (u8, u8, u8) = (kani::any(), kani::any(), kani::any());
    kani::assume(p0.is_ascii() && p1.is_ascii() && s0.is_ascii());
    kani::assume(p0 != b'-' && p1 != b'-' && s0 != b'-');
    let source = [p0, p1, b'-', s0];
    let Ok(raw) = std::str::from_utf8(&source) else {
        return;
    };
    let canonical = digit(p0) && digit(p1) && digit(s0) && p0 != b'0';
    let expected = canonical.then(|| (u32::from(p0 - b'0') * 10 + u32::from(p1 - b'0'), u64::from(s0 - b'0')));
    assert_eq!(parse_tx_id(raw), expected);
}
