use super::super::{QueueEntry, StatusSnapshot};
use super::*;
use serde_json::json;

#[test]
fn the_status_feed_keeps_batches_and_reasons_without_a_check() -> Result<(), serde_json::Error> {
    let status: StatusSnapshot = serde_json::from_value(json!({"queue_items": [
        {"repo": "atlas", "issue": 1},
        {"repo": "atlas", "issue": 2, "batch": {
            "id": "b1", "state": "waiting", "since": 40, "members": [{"issue": 2, "pr": 12}, {"issue": 3, "pr": 13}]
        }},
        {"repo": "atlas", "issue": 4, "checks_alone": {"code": "conflict", "reason": "it does not merge"}},
        {"repo": "atlas", "issue": 5, "batch": null, "checks_alone": null}
    ]}))?;
    let kept: Vec<_> = status.queue_items.iter().map(|item| item.issue).collect();
    assert_eq!(kept, [2, 4]);
    let batch = status.queue_items.first().and_then(|item| item.batch.clone());
    let member = |issue, pr| BatchMember { issue, pr: Some(pr) };
    assert_eq!(
        batch,
        Some(Batch {
            id: "b1".into(),
            state: "waiting".into(),
            since: Some(40),
            members: vec![member(2, 12), member(3, 13)],
        })
    );
    let cached: StatusSnapshot = serde_json::from_value(serde_json::to_value(&status)?)?;
    assert_eq!(cached, status);
    Ok(())
}

#[test]
fn unknown_values_and_missing_parts_decode_as_text() -> Result<(), serde_json::Error> {
    let entry: QueueEntry = serde_json::from_value(json!({
        "repo": "atlas", "issue": 1, "batch": {"state": "rebasing", "lead": 4, "members": [{"issue": 1}]},
        "checks_alone": {"code": "ci_edit"}
    }))?;
    let batch = entry.batch.clone().unwrap_or_default();
    assert_eq!((batch.state.as_str(), batch.since), ("rebasing", None));
    assert_eq!(batch.members, [BatchMember { issue: 1, pr: None }]);
    let alone = entry.checks_alone.clone().unwrap_or_default();
    assert_eq!((alone.code.as_str(), alone.reason.as_str()), ("ci_edit", ""));
    assert_eq!(serde_json::from_value::<Batch>(json!({}))?, Batch::default());
    Ok(())
}

#[test]
fn an_older_server_sends_neither() -> Result<(), serde_json::Error> {
    let entry: QueueEntry = serde_json::from_value(json!({"repo": "atlas", "issue": 1}))?;
    assert_eq!((&entry.batch, &entry.checks_alone), (&None, &None));
    let wire = serde_json::to_value(&entry)?;
    assert!(wire.get("batch").is_none() && wire.get("checks_alone").is_none());
    Ok(())
}
