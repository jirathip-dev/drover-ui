use super::*;
use crate::{fleet::lane_row, work::queue_status};
use serde_json::json;

type Checked = Result<(), Box<dyn std::error::Error>>;

fn board(lane: &serde_json::Value, status: &serde_json::Value) -> Result<BoardSnapshot, serde_json::Error> {
    serde_json::from_value(json!({
        "queue": [{"repo": "atlas", "issue": 5, "stage": "checking"}],
        "lanes": [lane],
        "status": status
    }))
}

fn badge_on(place: &str, name: &str) -> Result<Option<Badge>, serde_json::Error> {
    serde_json::from_value(json!({"place": place, "name": name})).map(|on| machine(&on))
}

#[test]
fn the_icon_follows_the_place_and_never_the_name() -> Checked {
    for (place, name, icon, spoken) in [
        ("host", "Mini", Some(Icon::Host), "Runs on Mini, host machine"),
        ("host", "Boat", Some(Icon::Host), "Runs on Boat, host machine"),
        ("cloud", "Mini", Some(Icon::Cloud), "Runs on Mini, cloud machine"),
        (
            "cloud",
            " Nimbus North ",
            Some(Icon::Cloud),
            "Runs on Nimbus North, cloud machine",
        ),
        ("edge", "Rack 9", None, "Runs on Rack 9"),
    ] {
        let badge = badge_on(place, name)?.ok_or("no badge")?;
        assert_eq!((badge.caption.as_str(), badge.label.as_str()), ("Runs on", name.trim()));
        assert_eq!((badge.icon, badge.spoken.as_str()), (icon, spoken));
    }
    assert_eq!(badge_on("host", " ")?, None);
    Ok(())
}

#[test]
fn a_lane_shows_its_machine_only_while_it_runs() -> Checked {
    let on = json!({"place": "host", "name": "Mini"});
    for (state, exit, shown) in [
        ("running", None, true),
        ("waiting-approval", None, true),
        ("running", Some(0), false),
        ("done", None, false),
        ("exited", Some(1), false),
    ] {
        let s = board(
            &json!({"name": "a", "state": state, "exit": exit, "runs_on": on}),
            &json!({}),
        )?;
        let lane = s.lanes.first().ok_or("no lane")?;
        assert_eq!(lane_machine(&s, lane).is_some(), shown, "{state} {exit:?}");
        let fields = lane_row(&s, lane, true).details;
        let field = fields.iter().find(|f| f.spoken.is_some());
        assert_eq!(field.map(|f| f.label.as_str()), shown.then_some("Mini"));
        assert!(field.is_none_or(|f| f.icon == Some(Icon::Host) && !f.detail_only));
    }
    Ok(())
}

#[test]
fn a_lane_takes_its_machine_from_the_status_feed() -> Checked {
    let status = json!({"active_lanes": [
        {"name": "b", "runs_on": {"place": "host", "name": "Other"}},
        {"name": "a", "runs_on": {"place": "cloud", "name": "Nimbus"}}
    ]});
    let s = board(&json!({"name": "a", "state": "running"}), &status)?;
    let lane = s.lanes.first().ok_or("no lane")?;
    assert_eq!(lane_machine(&s, lane).map(|m| m.label).as_deref(), Some("Nimbus"));
    let older = board(
        &json!({"name": "a", "state": "running"}),
        &json!({"active_lanes": [{"name": "a"}]}),
    )?;
    let lane = older.lanes.first().ok_or("no lane")?;
    assert_eq!(lane_machine(&older, lane), None);
    Ok(())
}

#[test]
fn queue_rows_name_the_check_then_the_lane_and_nothing_for_idle_work() -> Checked {
    let lane = |state: &str| json!({"name": "a", "repo": "atlas", "issue": 5, "state": state, "runs_on": {"place": "host", "name": "Mini"}});
    let check = json!({"queue_items": [
        {"repo": "ledger", "issue": 5, "check": {"runs_on": {"place": "host", "name": "Wrong"}}},
        {"repo": "atlas", "issue": 5, "check": {"runs_on": {"place": "cloud", "name": "Nimbus"}}}
    ]});
    let shown = |s: &BoardSnapshot| {
        let q = s.queue.first()?;
        queue_status(s, q, false, true).machine.map(|m| m.label)
    };
    assert_eq!(shown(&board(&lane("running"), &check)?).as_deref(), Some("Nimbus"));
    assert_eq!(shown(&board(&lane("running"), &json!({}))?).as_deref(), Some("Mini"));
    assert_eq!(shown(&board(&lane("done"), &json!({}))?), None);
    let empty_check = json!({"queue_items": [{"repo": "atlas", "issue": 5, "check": {}}]});
    assert_eq!(shown(&board(&lane("done"), &empty_check)?), None);

    let mut s = board(&lane("running"), &json!({}))?;
    let entry = s.queue.first_mut().ok_or("no entry")?;
    entry.lane = Some("newer".into());
    assert_eq!(shown(&s), None);
    let mut s = board(&lane("running"), &check)?;
    s.queue.first_mut().ok_or("no entry")?.stage = drover_protocol::IssueStage::Merged;
    assert_eq!(shown(&s), None);
    Ok(())
}

#[test]
fn slot_counts_cover_any_number_of_machines() -> Checked {
    let status: StatusSnapshot = serde_json::from_value(json!({
        "heavy": {"active": 5, "max": 5},
        "check_slots": [
            {"runs_on": {"place": "host", "name": "Mini"}, "active": 2, "max": 3},
            {"runs_on": {"place": "cloud", "name": "Boat"}, "active": 3, "max": 3},
            {"runs_on": {"place": "edge", "name": "Rack 9"}, "active": 0, "max": 1},
            {"runs_on": {"place": "cloud", "name": "Off"}, "active": 0, "max": 0},
            {"runs_on": {"place": "host", "name": "Old"}, "active": 1, "max": 0},
            {"active": 1, "max": 1}
        ]
    }))?;
    let counts = slot_counts(&status);
    let counts: Vec<_> = counts.iter().map(|c| (c.label.as_str(), c.tone)).collect();
    assert_eq!(
        counts,
        [
            ("heavy 5/5", Tone::Accent),
            ("checks Mini 2/3", Tone::Muted),
            ("checks Boat 3/3", Tone::Accent),
            ("checks Rack 9 0/1", Tone::Muted),
            ("checks Old 1/0", Tone::Muted),
        ]
    );
    let older: StatusSnapshot = serde_json::from_value(json!({"heavy_in_flight": 1, "heavy_cap": 2}))?;
    let labels: Vec<_> = slot_counts(&older).into_iter().map(|c| c.label).collect();
    assert_eq!(labels, ["heavy 1/2"]);
    assert_eq!(slot_counts(&StatusSnapshot::default()), []);
    Ok(())
}

#[test]
fn repository_hosts_have_names_and_unknown_ones_stay_plain_text() -> Checked {
    for (provider, label, icon) in [
        ("anvil", "Anvil", Some(Icon::Anvil)),
        ("GitHub", "GitHub", Some(Icon::Github)),
        ("gitlab", "GitLab", Some(Icon::Gitlab)),
        (" new-Forge ", "new-Forge", None),
    ] {
        let host = repo_host(provider).ok_or("no host")?;
        assert_eq!(
            (host.caption.as_str(), host.label.as_str(), host.icon),
            ("Hosted on", label, icon)
        );
        assert_eq!(host.spoken, format!("Hosted on {label}"));
    }
    assert_eq!(repo_host(" "), None);
    let s = board(
        &json!({"name": "a"}),
        &json!({"repos": [{"name": "atlas", "provider": "anvil"}, {"name": "old"}]}),
    )?;
    let hosts = |repo| {
        issue_places(&s, repo, None)
            .into_iter()
            .map(|h| h.label)
            .collect::<Vec<_>>()
    };
    assert_eq!(hosts("atlas"), ["Anvil"]);
    assert!(hosts("old").is_empty() && hosts("missing").is_empty());
    Ok(())
}

#[test]
fn issue_detail_lists_the_machine_before_the_host() -> Checked {
    let status = json!({
        "repos": [{"name": "atlas", "provider": "github"}],
        "queue_items": [{"repo": "atlas", "issue": 5, "check": {"runs_on": {"place": "cloud", "name": "Nimbus"}}}]
    });
    let s = board(&json!({"name": "a"}), &status)?;
    let places = issue_places(&s, "atlas", s.queue.first());
    let lines: Vec<_> = places.iter().map(|p| format!("{} {}", p.caption, p.label)).collect();
    assert_eq!(lines, ["Runs on Nimbus", "Hosted on GitHub"]);
    Ok(())
}
