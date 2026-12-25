use super::*;

#[kani::proof]
fn verify_quota_left_pct_and_tone_partition() {
    let used_a: u32 = kani::any();
    let used_b: u32 = kani::any();
    let win_a = UsageWindow {
        label: String::new(),
        used_pct: used_a,
        resets_at: None,
    };
    let win_b = UsageWindow {
        label: String::new(),
        used_pct: used_b,
        resets_at: None,
    };
    let left_a = window_left_pct(&win_a);
    let left_b = window_left_pct(&win_b);
    assert!(left_a <= 100 && left_b <= 100);
    if used_a <= used_b {
        assert!(left_a >= left_b);
    }

    let left: u32 = kani::any();
    let tone = quota_tone(left);
    if left >= 50 {
        assert_eq!(tone, Tone::Ok);
    } else if left >= 15 {
        assert_eq!(tone, Tone::Warn);
    } else {
        assert_eq!(tone, Tone::Bad);
    }
}

#[kani::proof]
#[kani::unwind(8)]
fn verify_pace_left_pct_bounded_and_overflow_free() {
    let label_choice: u8 = kani::any();
    kani::assume(label_choice < 4);
    let label = match label_choice {
        0 => "5h",
        1 => "7d",
        2 => "30d",
        _ => "1h",
    };
    let has_reset: bool = kani::any();
    let resets_val: u64 = kani::any();
    let now_sec: i64 = kani::any();
    let win = UsageWindow {
        label: label.to_owned(),
        used_pct: 0,
        resets_at: has_reset.then_some(resets_val),
    };
    let out = pace_left_pct(&win, now_sec);
    if label_choice == 3 || !has_reset {
        assert_eq!(out, None);
    } else if let Some(pct) = out {
        assert!(pct <= 100);
        if let Ok(target) = i64::try_from(resets_val)
            && target <= now_sec
        {
            assert_eq!(pct, 0);
        }
    }
}
