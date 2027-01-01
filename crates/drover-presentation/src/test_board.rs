use drover_protocol::{BoardSnapshot, EventRecord, LaneInfo, QueueEntry};
use serde_json::{Value, from_value, json};

pub(crate) fn with(mut base: Value, over: &Value) -> Value {
    base.as_object_mut().unwrap().extend(over.as_object().unwrap().clone());
    base
}

pub(crate) fn board(parts: Value) -> BoardSnapshot {
    from_value(parts).unwrap()
}

pub(crate) fn queued(issue: u64, over: &Value) -> QueueEntry {
    from_value(with(json!({ "repo": "app", "issue": issue }), over)).unwrap()
}

pub(crate) fn lane(name: &str, over: &Value) -> LaneInfo {
    let running = json!({ "name": name, "repo": "app", "issue": 1, "state": "running" });
    from_value(with(running, over)).unwrap()
}

pub(crate) fn event(seq: i64, kind: &str, data: &Value) -> EventRecord {
    from_value(json!({ "seq": seq, "ts": seq * 10, "repo": "app", "issue": 1, "kind": kind, "data": data })).unwrap()
}
