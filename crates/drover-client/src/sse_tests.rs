use super::*;

#[test]
fn parses_drover_update_frames_and_keepalive_comments() {
    let mut parser = SseParser::new("");
    let events = parser.feed_events(b": ping\n\nevent: update\ndata: init\n\nid: 42\nevent: update\ndata: tick\n\n");
    assert_eq!(
        events,
        vec![
            SseEvent::Update {
                reason: "init".into(),
                id: String::new(),
            },
            SseEvent::Update {
                reason: "tick".into(),
                id: "42".into(),
            },
        ]
    );
    assert_eq!(parser.last_id(), "42");
}

#[test]
fn handles_split_crlf_and_bare_cr() {
    let mut parser = SseParser::new("");
    assert_eq!(parser.feed(b"event: update\rdata: a\r"), vec![]);
    let frames = parser.feed(b"\ndata: b\r\n\r\n");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].event, "update");
    assert_eq!(frames[0].data, "a\nb");
}

#[test]
fn drops_overlong_lines_without_unbounded_growth() {
    let mut parser = SseParser::with_limit("", 16);
    assert_eq!(parser.feed(b"event: update\ndata: "), vec![]);
    for _ in 0..32 {
        assert_eq!(parser.feed(&[b'x'; 32]), vec![]);
        assert!(parser.buffer.len() <= 16);
    }
    let frames = parser.feed(b"tail\n\nevent: update\ndata: ok\n\n");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].data, "ok");
}

#[test]
fn handles_chunk_leading_lf_and_contiguous_crlf_frames() {
    // Chunk starting with `\n` when `after_cr` is false must dispatch the frame, not drop the LF.
    let mut p1 = SseParser::new("");
    assert_eq!(p1.feed(b"event: update\ndata: a\n"), vec![]);
    let frames = p1.feed(b"\n");
    assert_eq!(
        frames,
        vec![SseFrame {
            id: String::new(),
            event: "update".into(),
            data: "a".into(),
        }]
    );

    // Multiple CRLF lines in one chunk must skip the LF after each CR without inserting blank lines.
    let mut p2 = SseParser::new("");
    let crlf = p2.feed(b"event: update\r\ndata: a\r\ndata: b\r\n\r\n");
    assert_eq!(
        crlf,
        vec![SseFrame {
            id: String::new(),
            event: "update".into(),
            data: "a\nb".into(),
        }]
    );
}

#[test]
fn enforces_exact_frame_limits_and_field_edge_cases() {
    // Buffered partial line equal to `limit` is allowed.
    let mut exact_buf = SseParser::with_limit("", 16);
    assert_eq!(exact_buf.feed(b"data: 0123456789"), vec![]);
    let frames = exact_buf.feed(b"\n\n");
    assert_eq!(frames.len(), 1);
    assert_eq!(frames[0].event, "message");
    assert_eq!(frames[0].data, "0123456789");

    // Multi-line frame whose raw lines fit `limit` and total value size equals `limit` succeeds;
    // exceeding `limit` by 1 byte drops the frame.
    let mut exact_size = SseParser::with_limit("", 10);
    let ok = exact_size.feed(b"data: 1234\ndata: 5678\ndata: 90\n\n");
    assert_eq!(ok.len(), 1);
    assert_eq!(ok[0].data, "1234\n5678\n90");
    assert_eq!(exact_size.feed(b"data: 1234\ndata: 5678\ndata: 901\n\n"), vec![]);

    // Event-only frame dispatches with empty data; empty `id:` preserves prior `last_id`.
    let mut fields = SseParser::new("");
    let out = fields.feed(b"id: 42\nevent: ping\n\nid:\nevent: update\ndata: tick\n\n");
    assert_eq!(out.len(), 2);
    assert_eq!(out[0].event, "ping");
    assert_eq!(out[0].data, "");
    assert_eq!(out[0].id, "42");
    assert_eq!(out[1].id, "42");
    assert_eq!(fields.last_id(), "42");
}

fn fnv_bytes(mut hash: u64, bytes: &[u8]) -> u64 {
    for &b in bytes {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    hash ^ 0xff
}

fn parser_fingerprint(parser: &SseParser) -> (u64, usize, usize, usize, usize, bool, usize, usize, LineState, bool) {
    let mut h = 0xcbf2_9ce4_8422_2325_u64;
    h = fnv_bytes(h, &parser.buffer);
    h = fnv_bytes(h, parser.event.as_bytes());
    for line in &parser.data {
        h = fnv_bytes(h, line.as_bytes());
    }
    h = fnv_bytes(h, parser.id.as_bytes());
    (
        h,
        parser.buffer.len(),
        parser.event.len(),
        parser.data.len(),
        parser.id.len(),
        parser.after_cr,
        parser.limit,
        parser.size,
        parser.line_state,
        parser.broken,
    )
}

fn next_u8(seed: &mut u64) -> u8 {
    let mut x = *seed;
    x ^= x << 13;
    x ^= x >> 7;
    x ^= x << 17;
    *seed = x;
    u8::try_from(x & 0xff).unwrap_or(0)
}

fn reset_parser(parser: &mut SseParser, last_id: &str, limit: usize) {
    parser.buffer.clear();
    parser.event.clear();
    parser.data.clear();
    parser.id.clear();
    parser.id.push_str(last_id);
    parser.after_cr = false;
    parser.limit = limit;
    parser.size = 0;
    parser.line_state = LineState::Start;
    parser.broken = false;
}

fn assert_empty_feed_is_noop(parser: &mut SseParser) {
    let before = parser_fingerprint(parser);
    assert_eq!(parser.feed(b""), Vec::<SseFrame>::new());
    assert_eq!(parser_fingerprint(parser), before);
}

fn assert_random_partitions(
    payload: &[u8],
    limit: usize,
    single: &SseParser,
    expected: &[SseFrame],
    parser: &mut SseParser,
    frames: &mut Vec<SseFrame>,
) {
    let mut seed =
        0x5eed_0087_u64 ^ u64::try_from(payload.len()).unwrap_or(0) ^ u64::try_from(limit).unwrap_or(0).rotate_left(17);
    for _ in 0..64 {
        reset_parser(parser, "seed", limit);
        frames.clear();
        let mut offset = 0;
        while offset < payload.len() {
            let len = usize::from(next_u8(&mut seed) % 6);
            if len == 0 {
                assert_empty_feed_is_noop(parser);
            } else {
                let end = (offset + len).min(payload.len());
                if let Some(chunk) = payload.get(offset..end) {
                    parser.feed_into(chunk, frames);
                    assert!(parser.buffer.len() <= limit);
                }
                offset = end;
            }
        }
        assert_empty_feed_is_noop(parser);
        assert_eq!(frames.as_slice(), expected);
        assert_eq!(parser.last_id(), single.last_id());
        assert_eq!(parser, single);
    }
}

fn assert_partition_invariance_with_limit(payload: &[u8], limit: usize) {
    let mut single = SseParser::with_limit("seed", limit);
    let expected = single.feed(payload);
    assert!(single.buffer.len() <= limit);

    let mut parser = SseParser::with_limit("seed", limit);
    let mut frames = Vec::with_capacity(expected.len());

    // Single-byte chunks with empty chunks before and after every byte (including between \r and \n).
    assert_empty_feed_is_noop(&mut parser);
    for byte in payload {
        parser.feed_into(std::slice::from_ref(byte), &mut frames);
        assert!(parser.buffer.len() <= limit);
        assert_empty_feed_is_noop(&mut parser);
        assert_empty_feed_is_noop(&mut parser);
    }
    assert_eq!(frames, expected);
    assert_eq!(parser.last_id(), single.last_id());
    assert_eq!(parser, single);

    // Every 2-way split with an empty chunk at the boundary.
    for split_at in 0..=payload.len() {
        let Some((left, right)) = payload.split_at_checked(split_at) else {
            continue;
        };
        reset_parser(&mut parser, "seed", limit);
        frames.clear();
        parser.feed_into(left, &mut frames);
        assert!(parser.buffer.len() <= limit);
        assert_empty_feed_is_noop(&mut parser);
        parser.feed_into(right, &mut frames);
        assert!(parser.buffer.len() <= limit);
        assert_eq!(frames, expected);
        assert_eq!(parser.last_id(), single.last_id());
        assert_eq!(parser, single);
    }

    assert_random_partitions(payload, limit, &single, &expected, &mut parser, &mut frames);
}

fn assert_partition_invariance(payload: &[u8]) {
    assert_partition_invariance_with_limit(payload, MAX_FRAME);
}

#[test]
fn bug_83_sse_empty_chunk_preserves_split_crlf() {
    let payload = b"event: update\ndata: a\r\ndata: b\r\n\r\n";

    let mut single = SseParser::new("");
    let expected = single.feed(payload);
    assert_eq!(expected.len(), 1);
    assert_eq!(expected[0].event, "update");
    assert_eq!(expected[0].data, "a\nb");

    let mut split = SseParser::new("");
    let mut actual = Vec::new();
    actual.extend(split.feed(b"event: update\ndata: a\r"));
    assert!(split.after_cr);
    assert_empty_feed_is_noop(&mut split);
    assert!(split.after_cr);
    actual.extend(split.feed(b"\ndata: b\r\n\r\n"));
    assert_eq!(actual, expected);

    // Also preserve state when skipping an overlong line ending in split CRLF.
    // Limit 13 drops the 16-byte `data: 0123456789` line while allowing `event: update` (13 bytes) to recover.
    let mut limited = SseParser::with_limit("", 13);
    assert_eq!(limited.feed(b"data: 0123456789"), vec![]);
    assert_eq!(limited.line_state, LineState::Overlong);
    assert_empty_feed_is_noop(&mut limited);
    assert_eq!(limited.feed(b"tail\r"), vec![]);
    assert!(limited.after_cr);
    assert_empty_feed_is_noop(&mut limited);
    let recovered = limited.feed(b"\n\r\nevent: update\r\ndata: ok\r\n\r\n");
    assert_eq!(recovered.len(), 1);
    assert_eq!(recovered[0].data, "ok");

    let corpus: &[&[u8]] = &[
        payload,
        b"id: 1\r\nevent: update\r\ndata: init\r\n\r\nid: 2\r\ndata: tick\r\n\r\n",
        b"event: update\rdata: a\r\rdata: b\r\n\r\n",
        b": keepalive\r\n\r\ndata: line1\r\ndata: line2\r\r\ndata: next\n\n",
        b"id: 7\r\nevent: note\r\ndata: \xE2\x9C\x93 ok\r\ndata: \xF0\x9F\x9A\x80\r\n\r\n",
        b"data: a\r\r\n",
    ];
    for sample in corpus {
        assert_partition_invariance(sample);
    }
}

struct CommentCase<'a> {
    payload: &'a [u8],
    limit: usize,
    expected: &'a [(&'a str, &'a str, &'a str)],
}

#[test]
fn bug_87_overlong_comment_never_drops_following_frame() {
    // Exact minimal failing input from issue #87.
    let payload = b": 123456789\ndata: ok\n\n";
    let expected_frame = vec![SseFrame {
        id: String::new(),
        event: "message".into(),
        data: "ok".into(),
    }];

    let mut whole = SseParser::with_limit("", 8);
    assert_eq!(whole.feed(payload), expected_frame);

    let mut split = SseParser::with_limit("", 8);
    let (left, right) = payload.split_at_checked(11).unwrap_or((b"", b""));
    let mut actual = split.feed(left);
    actual.extend(split.feed(right));
    assert_eq!(actual, expected_frame);

    // Overlong keepalive comments before, between, and inside frames with LF, CRLF, and bare CR endings.
    let comment_cases = [
        CommentCase {
            payload: b": 123456789\ndata: ok\n\n",
            limit: 8,
            expected: &[("", "message", "ok")],
        },
        CommentCase {
            payload: b": keepalive-comment-much-longer-than-limit\r\ndata: ok\r\n\r\n",
            limit: 8,
            expected: &[("", "message", "ok")],
        },
        CommentCase {
            payload: b": keepalive-bare-cr-overlong\rdata: ok\r\r",
            limit: 8,
            expected: &[("", "message", "ok")],
        },
        CommentCase {
            payload: b"id: 7\n: overlong comment inside frame\nevent: u\n: another huge comment\ndata: ok\n\n",
            limit: 8,
            expected: &[("7", "u", "ok")],
        },
        CommentCase {
            payload: b"data: a\n: huge-keepalive-between-data-lines\ndata: b\n\n",
            limit: 8,
            expected: &[("", "message", "a\nb")],
        },
        CommentCase {
            payload: b": comment-1\ndata: a\n\n: overlong-keepalive-between-frames\ndata: b\n\n",
            limit: 8,
            expected: &[("", "message", "a"), ("", "message", "b")],
        },
    ];

    for case in &comment_cases {
        let expected: Vec<SseFrame> = case
            .expected
            .iter()
            .map(|&(id, event, data)| SseFrame {
                id: id.into(),
                event: event.into(),
                data: data.into(),
            })
            .collect();
        let mut single = SseParser::with_limit("", case.limit);
        assert_eq!(single.feed(case.payload), expected);
        assert_partition_invariance_with_limit(case.payload, case.limit);
    }
}

#[test]
fn bug_87_overlong_field_lines_are_chunk_split_invariant() {
    // Case 2 from issue #87: raw length 12 > limit 8, even though value length 6 <= limit 8.
    let payload = b"data: 123456\n\n";
    let mut whole = SseParser::with_limit("", 8);
    assert_eq!(whole.feed(payload), vec![]);

    let mut split = SseParser::with_limit("", 8);
    let (left, right) = payload.split_at_checked(9).unwrap_or((b"", b""));
    let mut actual = split.feed(left);
    actual.extend(split.feed(right));
    assert_eq!(actual, vec![]);
    assert_partition_invariance_with_limit(payload, 8);

    // Overlong field line drops only its broken frame; subsequent valid frame still emits.
    let recovery = b"data: 123456\n\ndata: ok\n\n";
    let mut parser = SseParser::with_limit("", 8);
    assert_eq!(
        parser.feed(recovery),
        vec![SseFrame {
            id: String::new(),
            event: "message".into(),
            data: "ok".into(),
        }]
    );
    assert_partition_invariance_with_limit(recovery, 8);

    // Overlong field line followed by `id:` in the same broken frame must keep `last_id()` identical across splits.
    let broken_with_id = b"data: 1234567890\nid: 99\n\ndata: ok\n\n";
    let mut p = SseParser::with_limit("prev", 8);
    let frames = p.feed(broken_with_id);
    assert_eq!(
        frames,
        vec![SseFrame {
            id: "prev".into(),
            event: "message".into(),
            data: "ok".into(),
        }]
    );
    assert_eq!(p.last_id(), "prev");
    assert_partition_invariance_with_limit(broken_with_id, 8);

    // Cumulative frame payload overflow followed by `id:` in the same broken frame.
    let cumulative_overflow = b"data: 1234\ndata: 5678\ndata: 901\nid: 99\n\ndata: ok\n\n";
    assert_partition_invariance_with_limit(cumulative_overflow, 10);
}

fn generate_sse_stream(seed: &mut u64) -> Vec<u8> {
    let line_count = usize::from(next_u8(seed) % 10) + 1;
    let mut out = Vec::new();
    for _ in 0..line_count {
        match next_u8(seed) % 9 {
            0 => {
                // Blank line (frame boundary).
            }
            1 | 2 => {
                // Comment of short or overlong length.
                out.push(b':');
                let len = usize::from(next_u8(seed) % 24);
                for _ in 0..len {
                    let ch = b'a' + (next_u8(seed) % 26);
                    out.push(ch);
                }
            }
            3 => {
                out.extend_from_slice(b"data:");
                if next_u8(seed).is_multiple_of(2) {
                    out.push(b' ');
                }
                let len = usize::from(next_u8(seed) % 18);
                for _ in 0..len {
                    out.push(b'0' + (next_u8(seed) % 10));
                }
            }
            4 => {
                out.extend_from_slice(b"event: ");
                let len = usize::from(next_u8(seed) % 12);
                for _ in 0..len {
                    out.push(b'a' + (next_u8(seed) % 6));
                }
            }
            5 => {
                out.extend_from_slice(b"id: ");
                let len = usize::from(next_u8(seed) % 10);
                for _ in 0..len {
                    out.push(b'0' + (next_u8(seed) % 10));
                }
            }
            6 => {
                // Unknown field or colonless field.
                out.extend_from_slice(b"retry: 1234567890");
            }
            7 => {
                // Non-UTF-8 bytes in a field line.
                out.extend_from_slice(b"data: \x80\xff\xE2\x9C\x93");
            }
            _ => {
                // Comment containing colons and arbitrary non-CRLF bytes.
                out.extend_from_slice(b":keepalive:\xff:long-comment-payload");
            }
        }
        match next_u8(seed) % 4 {
            0 => out.push(b'\n'),
            1 => out.extend_from_slice(b"\r\n"),
            2 => out.push(b'\r'),
            _ => out.extend_from_slice(b"\r\r\n"),
        }
    }
    out
}

#[test]
fn law_l1_chunk_split_invariance_property_over_limits_and_generated_streams() {
    let corpus: &[&[u8]] = &[
        b": 123456789\ndata: ok\n\n",
        b"data: 123456\n\n",
        b"data: 1234567890\nid: 99\n\ndata: ok\n\n",
        b"id: 1\n: huge-keepalive-comment\ndata: a\r\ndata: b\r\n\r\n",
        b"event: update\r: comment-after-cr\r\ndata: 123456789\r\n\r\ndata: ok\r\n\r\n",
        b":\n:\r\n:\rdata: a\n\n",
        b"a:\xff\xff\xff\n\ndata: ok\n\n",
    ];
    for &limit in &[0, 1, 2, 4, 8, 9, 12, 16, 32, MAX_FRAME] {
        for sample in corpus {
            assert_partition_invariance_with_limit(sample, limit);
        }
    }

    let mut seed = 0x1a01_0087_dead_beef_u64;
    let streams: Vec<Vec<u8>> = (0..160).map(|_| generate_sse_stream(&mut seed)).collect();
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .clamp(1, 8);
    let chunk_len = streams.len().div_ceil(workers);
    std::thread::scope(|scope| {
        for batch in streams.chunks(chunk_len) {
            scope.spawn(move || {
                for stream in batch {
                    for &limit in &[0, 1, 4, 8, 16] {
                        assert_partition_invariance_with_limit(stream, limit);
                    }
                }
            });
        }
    });
}
