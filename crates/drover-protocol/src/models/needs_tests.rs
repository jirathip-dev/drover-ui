use super::*;
use serde_json::json;

#[test]
fn needs_you_reads_known_and_newer_kinds() -> Result<(), serde_json::Error> {
    let needs: NeedsYou = serde_json::from_value(json!({
        "ok": false,
        "items": [
            {"id": "ask:q1", "kind": "ask", "repo": "atlas", "issue": 12, "pr": null, "title": "Ship it?", "since": 7, "agent": "codex"},
            {"id": "stuck-lane:a", "kind": "stuck-lane", "repo": "atlas"},
            {"id": "mirror:a", "kind": "mirror", "repo": "atlas"},
            {"id": "tide:a", "kind": "tide", "repo": "atlas", "colour": "blue"}
        ],
        "unreadable": [{"source": "mirrors", "repo": null, "detail": "timed out"}]
    }))?;
    let kinds: Vec<_> = needs.items.iter().map(|item| item.kind).collect();
    assert_eq!(
        kinds,
        [NeedKind::Ask, NeedKind::StuckLane, NeedKind::Mirror, NeedKind::Other]
    );
    let first = NeedItem {
        id: "ask:q1".into(),
        kind: NeedKind::Ask,
        repo: "atlas".into(),
        issue: Some(12),
        title: "Ship it?".into(),
        since: 7,
        agent: Some("codex".into()),
        pr: None,
    };
    assert_eq!(needs.items.first(), Some(&first));
    assert_eq!(needs.unreadable.first().map(|gap| gap.source.as_str()), Some("mirrors"));
    assert!(serde_json::from_value::<NeedsYou>(json!({"error": "nope"})).is_err());
    Ok(())
}

#[test]
fn pets_read_sheets_and_the_agent_map() -> Result<(), serde_json::Error> {
    let list: PetList = serde_json::from_value(json!({
        "pets": [{"id": "drop", "name": "Drop", "rows": 9, "sheet": "/api/v1/pets/drop/sheet?v=1"}],
        "agents": {"antigravity": "drop"}, "default": "horse"
    }))?;
    assert_eq!(
        list.pets.first().map(|pet| (pet.rows, pet.sheet.as_str())),
        Some((9, "/api/v1/pets/drop/sheet?v=1"))
    );
    assert_eq!(list.agents.get("antigravity").map(String::as_str), Some("drop"));
    assert_eq!(list.default, "horse");
    Ok(())
}
