use proptest::collection::vec;
use proptest::prelude::*;

use super::super::*;

fn line() -> impl Strategy<Value = Vec<u8>> {
    prop_oneof![
        3 => Just(Vec::new()),
        2 => "(id|event|data|retry): ?[a-z:]{0,12}".prop_map(String::into_bytes),
        2 => "(id|event|data)".prop_map(String::into_bytes),
        1 => ":[a-z ]{0,20}".prop_map(String::into_bytes),
        1 => vec(any::<u8>(), 0..12),
    ]
}

fn stream() -> impl Strategy<Value = Vec<u8>> {
    let ending = prop_oneof![Just("\n"), Just("\r\n"), Just("\r")];
    let repeats = prop_oneof![3 => Just(1), 1 => 2..12_usize];
    vec((line(), ending, repeats), 0..14).prop_map(|lines| {
        lines
            .into_iter()
            .flat_map(|(line, ending, repeats)| [line, ending.as_bytes().to_vec()].concat().repeat(repeats))
            .collect()
    })
}

fn limit() -> impl Strategy<Value = usize> {
    prop_oneof![0..24_usize, Just(MAX_FRAME)]
}

proptest! {
    #[test]
    fn prop_every_chunking_gives_the_same_frames(
        payload in stream(),
        limit in limit(),
        cuts in vec(any::<prop::sample::Index>(), 0..8),
    ) {
        let mut whole = SseParser::with_limit("seed", limit);
        let expected = whole.feed(&payload);

        let mut cuts: Vec<usize> = cuts.iter().map(|cut| cut.index(payload.len() + 1)).collect();
        cuts.extend([0, payload.len()]);
        cuts.sort_unstable();
        let mut split = SseParser::with_limit("seed", limit);
        let frames: Vec<SseFrame> = cuts.windows(2).flat_map(|cut| split.feed(&payload[cut[0]..cut[1]])).collect();
        prop_assert_eq!(frames, expected);
        prop_assert_eq!(split, whole);
    }

    #[test]
    fn prop_buffered_text_never_exceeds_the_limit(
        chunks in vec(prop_oneof![stream(), vec(any::<u8>(), 0..40)], 0..8),
        limit in 0..24_usize,
    ) {
        let mut parser = SseParser::with_limit("", limit);
        for chunk in chunks {
            let frames = parser.feed(&chunk);
            prop_assert!(parser.buffer.len() <= limit);
            prop_assert!(parser.size <= limit);
            let joined = parser.data.iter().map(String::len).sum::<usize>() + parser.data.len().saturating_sub(1);
            prop_assert!(parser.event.len() + joined <= limit);
            for frame in frames {
                prop_assert!(frame.data.len() <= limit);
            }
        }
    }

    #[test]
    fn prop_well_formed_frames_round_trip(
        frames in vec(("[0-9]{1,6}", "[a-z-]{1,10}", vec("[ -~]{0,16}", 1..4)), 0..6),
    ) {
        let wire: String = frames
            .iter()
            .map(|(id, event, data)| {
                let data = data.join("\ndata: ");
                ["id: ", id, "\nevent: ", event, "\ndata: ", &data, "\n\n"].concat()
            })
            .collect();
        let expected: Vec<SseFrame> = frames
            .into_iter()
            .map(|(id, event, data)| SseFrame { id, event, data: data.join("\n") })
            .collect();
        let mut parser = SseParser::new("");
        prop_assert_eq!(parser.feed(wire.as_bytes()), expected.clone());
        prop_assert_eq!(parser.last_id(), expected.last().map_or("", |frame| &frame.id));
    }
}
