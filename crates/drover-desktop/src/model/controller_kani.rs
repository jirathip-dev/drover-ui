use super::*;

#[kani::proof]
fn verify_lightbox_step_wraps_safely() {
    let len: usize = kani::any();
    let init_idx: usize = kani::any();
    let delta: isize = kani::any();
    if len == 0 {
        kani::assume(init_idx == 0);
        assert_eq!(step_index(init_idx, 0, delta), 0);
    } else {
        kani::assume(init_idx < len);
        let next = step_index(init_idx, len, delta);
        assert!(next < len);
        let back = step_index(next, len, if delta < 0 { 1 } else { -1 });
        assert_eq!(back, init_idx);
    }
}
