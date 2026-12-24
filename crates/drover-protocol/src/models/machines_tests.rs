use super::super::{LaneInfo, QueueEntry, StatusSnapshot};
use super::*;
use serde_json::json;

fn on(place: Place, name: &str) -> RunsOn {
    RunsOn {
        place,
        name: name.to_owned(),
    }
}

#[test]
fn status_reads_machines_checks_and_slots() -> Result<(), serde_json::Error> {
    let status: StatusSnapshot = serde_json::from_value(json!({
        "active_lanes": [{"name": "a", "runs_on": {"place": "host", "name": "Mini"}}, {"name": "b"}],
        "queue_items": [
            {"repo": "atlas", "issue": 1, "stage": "queued"},
            {"repo": "atlas", "issue": 2, "check": null},
            {"repo": "atlas", "issue": 3, "check": {"runs_on": {"place": "cloud", "name": "Boat"}, "since": 1_798_074_063}}
        ],
        "check_slots": [{"runs_on": {"place": "cloud", "name": "Boat"}, "active": 1, "max": 3, "waiting": 4}]
    }))?;
    let lanes: Vec<_> = status.active_lanes.iter().map(|l| l.runs_on.clone()).collect();
    assert_eq!(lanes, [Some(on(Place::Host, "Mini")), None]);
    let check = CheckRun {
        runs_on: Some(on(Place::Cloud, "Boat")),
        since: Some(1_798_074_063),
    };
    assert_eq!(
        status.queue_items,
        [CheckedIssue {
            repo: "atlas".into(),
            issue: 3,
            check: Some(check),
            ..CheckedIssue::default()
        }]
    );
    let [slot] = status.check_slots.as_slice() else {
        panic!("one machine");
    };
    assert_eq!((slot.active, slot.max, slot.waiting), (1, 3, 4));
    let cached: StatusSnapshot = serde_json::from_value(serde_json::to_value(&status)?)?;
    assert_eq!(cached, status);
    Ok(())
}

#[test]
fn an_older_server_sends_none_of_it() -> Result<(), serde_json::Error> {
    let status: StatusSnapshot = serde_json::from_value(json!({"now": 1, "active_lanes": [{"name": "a"}]}))?;
    assert!(status.queue_items.is_empty() && status.check_slots.is_empty());
    let lane: LaneInfo = serde_json::from_value(json!({"name": "a"}))?;
    let entry: QueueEntry = serde_json::from_value(json!({"repo": "atlas", "issue": 1}))?;
    assert_eq!((lane.runs_on.clone(), entry.check.clone()), (None, None));
    assert!(serde_json::to_value(&lane)?.get("runs_on").is_none());
    assert!(serde_json::to_value(&entry)?.get("check").is_none());
    let status = serde_json::to_value(&status)?;
    assert!(status.get("queue_items").is_none() && status.get("check_slots").is_none());
    Ok(())
}

#[test]
fn unknown_places_and_missing_parts_decode() -> Result<(), serde_json::Error> {
    let edge: RunsOn = serde_json::from_value(json!({"place": "edge", "name": "Rack 9", "zone": 4}))?;
    assert_eq!(edge, on(Place::Unknown, "Rack 9"));
    assert_eq!(serde_json::from_value::<RunsOn>(json!({}))?, RunsOn::default());
    assert_eq!(serde_json::from_value::<CheckRun>(json!({}))?, CheckRun::default());
    assert_eq!(serde_json::from_value::<CheckSlots>(json!({}))?, CheckSlots::default());
    Ok(())
}
