use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;

use crate::builds::{Builds, fingerprint, may_reload};
use crate::preferences::{Tab, hours, is_snoozed, scheme, snooze_minutes, snoozed_until};

proptest! {
    #[test]
    fn prop_a_new_build_is_one_that_its_own_source_did_not_start_with(
        trace in vec((0..4_usize, prop::option::of(select(vec!["", " ", "a", "a ", "b", "c"]))), 1..20),
    ) {
        let (mut builds, mut first) = (Builds::default(), [None; 3]);
        for (source, marker) in trace {
            let newer = builds.newer(source, marker);
            let id = marker.map(str::trim).filter(|id| !id.is_empty());
            let want = match (first.get_mut(source), id) {
                (Some(known), Some(id)) => (*known.get_or_insert(id) != id).then_some(id),
                _ => None,
            };
            prop_assert_eq!(newer, want);
        }
    }

    #[test]
    fn prop_an_overlong_marker_never_counts(length in 1..300_usize) {
        let marker = "a".repeat(length);
        let mut builds = Builds::default();
        prop_assert_eq!(builds.newer(0, Some("on-screen")), None);
        prop_assert_eq!(builds.newer(0, Some(&marker)).is_some(), length <= 128);
    }

    #[test]
    fn prop_only_a_whole_hex_id_is_a_fingerprint(text in "[ \n]{0,2}[0-9a-fA-F]{30,33}[g<]?[ \n]{0,2}") {
        let id = text.trim();
        let whole = id.len() == 32 && !id.contains(['g', '<']);
        prop_assert_eq!(fingerprint(&text), whole.then_some(id));
    }

    #[test]
    fn prop_the_page_never_reloads_over_unfinished_work(attempts in 0..6_u8, unfinished in vec(any::<bool>(), 0..4)) {
        let reloads = may_reload(attempts, &unfinished);
        prop_assert_eq!(reloads, attempts < 3 && unfinished.iter().all(|open| !open));
    }

    #[test]
    fn prop_any_saved_choice_gives_a_known_one(saved in "\\PC{0,12}") {
        prop_assert!(matches!(scheme(&saved), "system" | "clean-light" | "clean-dark"));
        prop_assert_eq!(scheme(scheme(&saved)), scheme(&saved));
        prop_assert!(matches!(hours(&saved), 24 | 72 | 168));
        prop_assert_eq!(hours(&hours(&saved).to_string()), hours(&saved));
        let tab = Tab::select(&saved);
        prop_assert_eq!(Tab::select(&format!("#{}", tab.id())), tab);
        prop_assert!((1..=1440).contains(&snooze_minutes(&saved)));
    }

    #[test]
    fn prop_a_snooze_lasts_its_minutes(saved in any::<u32>(), now in 0..4_000_000_000_i64, later in 0..100_000_i64) {
        let minutes = snooze_minutes(&saved.to_string());
        prop_assert_eq!(minutes, saved.clamp(1, 1440));
        let until = snoozed_until(now, minutes);
        prop_assert_eq!(is_snoozed(Some(until), now + later), later < i64::from(minutes) * 60);
        let end = now + i64::from(minutes) * 60;
        prop_assert!(is_snoozed(Some(until), end - 1) && !is_snoozed(Some(until), end));
        prop_assert!(!is_snoozed(None, now));
    }
}
