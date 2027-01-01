use drover_client::{EventRecord, IssueStage, LaneInfo, RepoStatus};
use drover_presentation::repos::{RepoFilter, RepoView};
use drover_presentation::run::RunBinding;
use proptest::collection::vec;
use proptest::prelude::*;
use serde_json::json;

use crate::links::*;
use crate::models::*;
use crate::repos::*;

fn lane() -> impl Strategy<Value = LaneInfo> {
    let text = || prop::option::of(prop::sample::select(vec!["a", "b"]));
    let state = prop::sample::select(vec!["running", "done", "blocked", "failed"]);
    let ids = (
        prop::sample::select(vec!["one", "two"]),
        text(),
        prop::option::of(1..3_u64),
        text(),
    );
    (
        ids,
        state,
        prop::sample::select(vec!["/w/1", "/w/2"]),
        prop::option::of(0..2_i32),
        prop::option::of(1..4_i64),
    )
        .prop_map(|((name, repo, issue, role), state, cwd, exit, since)| LaneInfo {
            name: name.to_owned(),
            repo: repo.map(str::to_owned),
            issue,
            role: role.map(str::to_owned),
            state: state.to_owned(),
            cwd: cwd.to_owned(),
            exit,
            since,
            ..LaneInfo::default()
        })
}

fn native(lanes: &[LaneInfo]) -> Vec<FfiLaneInfo> {
    lanes.iter().cloned().map(Into::into).collect()
}

proptest! {
    #[test]
    fn prop_an_event_keeps_its_payload_in_swift(seq in any::<i64>(), kind in "[a-z-]{0,8}", text in "\\PC{0,8}", n in any::<i64>()) {
        let data = json!({ "body": text, "list": [n, null, true], "deep": { "a": text } });
        let event = EventRecord { seq, ts: n, repo: text, issue: seq.try_into().ok(), kind, actor: "drover".to_owned(), data };
        prop_assert_eq!(EventRecord::from(FfiEventRecord::from(event.clone())), event);
    }

    #[test]
    fn prop_a_stage_and_a_tone_keep_their_names(pick in any::<prop::sample::Index>()) {
        let stage = *pick.get(&IssueStage::ALL);
        let crossed = FfiIssueStage::from(stage);
        prop_assert_eq!(IssueStage::from(crossed), stage);
        prop_assert_eq!(format!("{crossed:?}"), format!("{stage:?}"));
    }

    #[test]
    fn prop_a_lane_run_is_followed_in_swift_by_the_shared_rule(seen in lane(), steps in vec(vec(lane(), 0..3), 1..6)) {
        let mut shared = RunBinding::of(&seen);
        let mut swift = run_bind_lane(seen.into());
        prop_assert_eq!(&swift, &shared);
        for lanes in steps {
            shared.observe(&lanes);
            swift = run_observe(swift, native(&lanes));
            prop_assert_eq!(&swift, &shared);
            let current = shared.current(&lanes).cloned().map(Into::into);
            prop_assert_eq!(run_current(&swift, native(&lanes)), current);
            prop_assert_eq!(run_replaced(&swift, native(&lanes)), shared.replaced_in(&lanes));
            prop_assert_eq!(run_controllable_as_seen(&swift, native(&lanes)), shared.controllable_as_seen(&lanes));
            prop_assert_eq!(run_unconfirmed_notice(&swift), shared.unconfirmed_notice());
        }
        shared.acknowledge();
        prop_assert_eq!(run_acknowledge(swift), shared);
    }

    #[test]
    fn prop_swift_hides_the_same_repos(paused in any::<[bool; 2]>(), lanes in vec(lane(), 0..3), pick in 0..3_u8) {
        let repo = |(name, paused): (&str, bool)| RepoStatus { paused, ..serde_json::from_value(json!({ "name": name })).unwrap() };
        let repos: Vec<_> = ["a", "b"].into_iter().zip(paused).map(repo).collect();
        let filter = match pick {
            0 => RepoFilter::Active,
            1 => RepoFilter::All,
            _ => RepoFilter::One("b".to_owned()),
        };
        let shared = RepoView::new(&filter, &repos, &lanes);
        let swift = FfiRepoView::new(&filter, repos.iter().cloned().map(Into::into).collect(), native(&lanes));
        prop_assert_eq!(swift.notice(), shared.notice());
        prop_assert_eq!(swift.shows_all(), shared.shows_all());
        for name in ["a", "b", "elsewhere"] {
            prop_assert_eq!(swift.shows(Some(name.to_owned())), shared.shows(name));
        }
    }
}
