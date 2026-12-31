use super::*;
use crate::sim::SplitMix64;

#[cfg(not(target_arch = "wasm32"))]
#[path = "sse_traces.rs"]
mod traces;

const LINES: [&str; 12] = [
    "",
    "",
    "data",
    "data",
    "data:",
    "data: ",
    "data: a",
    "data: abc",
    "event: up",
    "id: 7",
    "retry: 9",
    ": ping",
];
const ENDINGS: [&str; 3] = ["\n", "\r\n", "\r"];

fn stream(rng: &mut SplitMix64) -> Vec<u8> {
    let mut out = Vec::new();
    for _ in 0..rng.below(24) {
        let repeats = if rng.chance(1, 4) { rng.below(12) } else { 1 };
        let line = *rng.pick(&LINES).unwrap();
        let ending = *rng.pick(&ENDINGS).unwrap();
        for _ in 0..repeats {
            out.extend_from_slice(line.as_bytes());
            if rng.chance(1, 16) {
                out.push(rng.next_u64().to_le_bytes()[0]);
            }
            out.extend_from_slice(ending.as_bytes());
        }
    }
    out.extend_from_slice(b"\n\n");
    out
}

#[test]
fn bug_190_a_frame_payload_never_exceeds_the_limit() {
    let (mut exact, mut joined) = (0, 0);
    crate::sim::cases(0x5EED_0190_0001, 4000, |case, rng| {
        let limit = rng.below(24);
        let payload = stream(rng);
        let at = format!("case {case} limit {limit}: {:?}", String::from_utf8_lossy(&payload));

        let mut whole = SseParser::with_limit("", limit);
        let expected = whole.feed(&payload);
        for frame in &expected {
            assert!(frame.data.len() <= limit, "{at}");
            exact += usize::from(limit > 0 && frame.data.len() == limit);
            joined += usize::from(frame.data.contains('\n'));
        }

        let mut split = SseParser::with_limit("", limit);
        let mut frames = Vec::new();
        let mut rest = payload.as_slice();
        while !rest.is_empty() {
            let (chunk, tail) = rest.split_at(rng.below(7).min(rest.len()));
            frames.extend(split.feed(chunk));
            assert!(split.data.len() <= limit + 1, "{at}");
            rest = tail;
        }
        assert_eq!(frames, expected, "{at}");
        assert_eq!(split, whole, "{at}");
    });
    assert!(exact > 0 && joined > 0, "{exact} exact, {joined} joined");
}
