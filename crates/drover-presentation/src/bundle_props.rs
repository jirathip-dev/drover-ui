use std::collections::BTreeSet;

use drover_protocol::{BoardSnapshot, IssueStage};
use proptest::prelude::*;

use super::prop_boards::board;
use super::{bundles, work};

fn partners(s: &BoardSnapshot, at: usize) -> Vec<u64> {
    let own = &s.queue[at];
    let id = |batch: &Option<drover_protocol::Batch>| batch.as_ref().map(|batch| batch.id.clone());
    let active = s.queue.iter().filter(|q| !q.stage.is_terminal() && q.repo == own.repo);
    if own.stage.is_terminal() || own.batch.is_none() {
        return Vec::new();
    }
    active
        .filter(|q| id(&q.batch) == id(&own.batch))
        .map(|q| q.issue)
        .collect()
}

proptest! {
    #[test]
    fn prop_a_bundle_is_two_or_more_active_issues_that_agree_on_it(s in board()) {
        let mut keys = BTreeSet::new();
        for (at, q) in s.queue.iter().enumerate() {
            let partners = partners(&s, at);
            let bundle = bundles::bundle(&s, q);
            prop_assert_eq!(bundle.is_some(), partners.len() > 1);
            let Some(bundle) = bundle else { continue };
            prop_assert_eq!(bundle.size, u64::try_from(partners.len()).unwrap());
            prop_assert_eq!(bundles::companions(&s, q).len(), partners.len() - 1);
            for other in s.queue.iter().filter(|other| other.repo == q.repo && partners.contains(&other.issue)) {
                prop_assert_eq!(bundles::bundle(&s, other), Some(bundle.clone()));
            }
            let paused = s.status.iter().flat_map(|st| &st.repos).any(|repo| repo.name == q.repo && repo.paused);
            prop_assert_eq!(bundle.running, bundle.state == "checking" && !paused);
            keys.insert(bundle.key);
        }
        let all = bundles::bundles(&s);
        prop_assert_eq!(all.len(), keys.len());
        prop_assert!(all.iter().all(|bundle| keys.contains(&bundle.key)));
    }

    #[test]
    fn prop_a_pull_request_is_checked_in_a_bundle_or_alone_but_never_both(s in board()) {
        for q in &s.queue {
            let alone = bundles::alone(&s, q);
            let bundled = bundles::bundle(&s, q).is_some();
            prop_assert_eq!(alone.is_some(), !bundled && q.checks_alone.is_some() && !q.stage.is_terminal());
            if let Some(alone) = alone {
                prop_assert!(alone.note.starts_with("Checks alone: "));
                prop_assert_eq!(alone.reason, alone.note);
            }
        }
    }

    #[test]
    fn prop_a_row_inside_a_bundle_does_not_repeat_its_heading(
        s in board(),
        checking in any::<bool>(),
        fresh in any::<bool>(),
    ) {
        for q in &s.queue {
            let row = bundles::row_status(&s, q, checking, fresh);
            let whole = work::queue_status(&s, q, checking, fresh);
            let gate = matches!(q.stage, IssueStage::Checking | IssueStage::ReadyToMerge);
            if gate && bundles::bundle(&s, q).is_some() {
                prop_assert!(row.word.is_none() && row.machine.is_none() && !row.moving);
                let repeated = q.waiting.is_some() && row.reason == q.waiting;
                prop_assert!(!repeated, "the heading already says {:?}", q.waiting);
            } else {
                prop_assert_eq!(row, whole);
            }
        }
    }

    #[test]
    fn prop_a_heading_names_the_hidden_members_only_when_a_filter_hides_some(
        s in board(),
        shown in 0..9_u64,
        now in 0..100_000_i64,
    ) {
        for bundle in bundles::bundles(&s) {
            let heading = bundle.heading(shown, now);
            for line in [&heading.label, &heading.spoken] {
                let size = format!("Bundle of {}", bundle.size);
                prop_assert!(line.starts_with(&size));
                prop_assert_eq!(line.contains(&format!("{shown} shown")), shown < bundle.size);
                prop_assert!(line.contains(&bundle.state));
            }
        }
    }
}
