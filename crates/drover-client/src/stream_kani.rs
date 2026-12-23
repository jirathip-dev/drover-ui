use super::*;

#[kani::proof]
fn verify_setup_clock_monotonic_high_water_mark() {
    let clock = SetupClock::default();
    let s1 = clock.begin();
    let s2 = clock.begin();
    let s3 = clock.begin();
    assert!(s1 < s2 && s2 < s3);
    assert!(!clock.is_stale(s1));

    let a: u64 = kani::any();
    let b: u64 = kani::any();
    let c: u64 = kani::any();

    let ok_a = clock.try_commit(a);
    assert_eq!(ok_a, a > 0);
    let high_a = a;
    assert!(clock.is_stale(a));

    let ok_b = clock.try_commit(b);
    assert_eq!(ok_b, b > high_a);
    let high_b = high_a.max(b);
    assert!(clock.is_stale(b));

    let ok_c = clock.try_commit(c);
    assert_eq!(ok_c, c > high_b);
    let high_c = high_b.max(c);
    assert!(clock.is_stale(c));

    let probe: u64 = kani::any();
    assert_eq!(clock.is_stale(probe), probe <= high_c);
}
