use super::*;
use serde_json::json;

fn status(value: serde_json::Value) -> StatusSnapshot {
    serde_json::from_value(value).expect("status fixture")
}

#[test]
fn fleet_line_counts_check_slots_for_every_machine() {
    let board: BoardSnapshot =
        serde_json::from_str(include_str!("../../../../design/board.json")).expect("board fixture");
    let strip = host_strip_summary(board.status.as_ref());
    let slots: Vec<_> = strip
        .iter()
        .filter(|(label, _)| label.contains('/'))
        .map(|(label, tone)| (label.as_str(), *tone))
        .collect();
    assert_eq!(
        slots,
        [
            ("heavy 1/4", Tone::Muted),
            ("checks Mini 2/3", Tone::Muted),
            ("checks Nimbus North 1/3", Tone::Muted),
            ("checks Rack 9 2/2", Tone::Accent),
        ]
    );
}

#[test]
fn fleet_line_has_no_check_counts_from_an_older_server() {
    let older = status(json!({"heavy": {"active": 5, "max": 5}}));
    assert_eq!(
        host_strip_summary(Some(&older)),
        [("heavy 5/5".to_owned(), Tone::Accent)]
    );
    assert_eq!(host_strip_summary(None), []);
}
