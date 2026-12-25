use super::*;

#[kani::proof]
#[kani::unwind(10)]
fn verify_constant_time_eq_matches_slice_eq() {
    let a: [u8; 8] = kani::any();
    let b: [u8; 8] = kani::any();
    let len_a: usize = kani::any();
    let len_b: usize = kani::any();
    kani::assume(len_a <= a.len() && len_b <= b.len());

    let sa = &a[..len_a];
    let sb = &b[..len_b];
    assert_eq!(constant_time_eq(sa, sb), sa == sb);
}

#[kani::proof]
#[kani::unwind(10)]
fn verify_normalize_url_idempotent_and_no_trailing_slash() {
    let bytes: [u8; 8] = kani::any();
    let len: usize = kani::any();
    kani::assume(len <= bytes.len());
    let raw = &bytes[..len];

    let once = trim_trailing_slashes(raw);
    let twice = trim_trailing_slashes(once);
    assert_eq!(once, twice);
    assert!(once.last() != Some(&b'/'));
    assert!(once.len() <= raw.len());
    assert_eq!(&raw[..once.len()], once);
    for &b in &raw[once.len()..] {
        assert_eq!(b, b'/');
    }
}
