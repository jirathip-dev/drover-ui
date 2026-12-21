//! Bounded Server-Sent Events (SSE) line parser for Drover's `/api/v1/stream`.
//!
//! Follows the WHATWG SSE framing spec: supports `\n`, `\r\n`, and bare `\r` line endings (including `\r\n` split
//! across chunk boundaries), ignores `: comment` keepalives, preserves the last non-empty `id:`, and bounds line and
//! frame memory to [`MAX_FRAME`] so a misbehaving peer cannot grow the buffer without limit.

/// Maximum buffered line or frame payload size (4 MiB).
pub const MAX_FRAME: usize = 4 << 20;

/// One raw SSE frame dispatched on a blank line.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseFrame {
    pub id: String,
    pub event: String,
    pub data: String,
}

/// Typed event decoded from a Drover `/api/v1/stream` [`SseFrame`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SseEvent {
    /// Drover's standard `event: update` notification (`data: init` or `data: tick`).
    Update {
        /// Frame payload (`"init"`, `"tick"`, or custom update reason).
        reason: String,
        /// Optional `id:` carried by the stream.
        id: String,
    },
    /// Any other named event emitted by current or future Drover builds.
    Other {
        /// Event name (defaults to `"message"` per SSE spec).
        event: String,
        /// Joined `data:` lines.
        data: String,
        /// Optional `id:` carried by the stream.
        id: String,
    },
}

impl SseFrame {
    /// Converts a raw SSE frame into a typed [`SseEvent`].
    #[must_use]
    pub fn into_event(self) -> SseEvent {
        if self.event == "update" {
            SseEvent::Update {
                reason: self.data,
                id: self.id,
            }
        } else {
            SseEvent::Other {
                event: self.event,
                data: self.data,
                id: self.id,
            }
        }
    }
}

/// Accumulation state for the current line before its line ending arrives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineState {
    /// At byte 0 of a new line (no bytes seen since the previous line ending).
    Start,
    /// Inside a `: comment` line — discard bytes until line ending without poisoning the frame.
    Comment,
    /// Accumulating a non-comment field line into `buffer` (`1 <= buffer.len() <= limit`).
    Field,
    /// Discarding an overlong or already-broken non-comment line until its line ending.
    Overlong,
}

/// Incremental SSE byte-stream parser.
#[derive(Debug)]
pub struct SseParser {
    buffer: Vec<u8>,
    event: String,
    data: Vec<String>,
    id: String,
    after_cr: bool,
    limit: usize,
    size: usize,
    line_state: LineState,
    broken: bool,
}

impl SseParser {
    /// Creates a parser resuming after `last_id` (empty for a fresh stream) with the default [`MAX_FRAME`] cap.
    #[must_use]
    pub fn new(last_id: &str) -> Self {
        Self::with_limit(last_id, MAX_FRAME)
    }

    /// Creates a parser with a custom maximum line/frame byte `limit`.
    #[must_use]
    pub fn with_limit(last_id: &str, limit: usize) -> Self {
        Self {
            buffer: Vec::new(),
            event: String::new(),
            data: Vec::new(),
            id: last_id.to_owned(),
            after_cr: false,
            limit,
            size: 0,
            line_state: LineState::Start,
            broken: false,
        }
    }

    /// The last non-empty `id:` seen on the stream.
    #[must_use]
    pub fn last_id(&self) -> &str {
        &self.id
    }

    /// Feeds one byte `chunk`, returning every complete [`SseFrame`] produced in order.
    pub fn feed(&mut self, chunk: &[u8]) -> Vec<SseFrame> {
        if chunk.is_empty() {
            return Vec::new();
        }
        let mut frames = Vec::new();
        let mut rest = chunk;
        while !rest.is_empty() {
            if self.after_cr {
                self.after_cr = false;
                if let Some(after_lf) = rest.strip_prefix(b"\n") {
                    rest = after_lf;
                    continue;
                }
            }
            let (seg, after_seg) = rest
                .iter()
                .position(|&b| b == b'\n' || b == b'\r')
                .and_then(|idx| rest.split_at_checked(idx))
                .unwrap_or((rest, b""));
            if !seg.is_empty() {
                self.consume_segment(seg);
            }
            if let Some((&delim, tail)) = after_seg.split_first() {
                if delim == b'\r' {
                    self.after_cr = true;
                }
                if let Some(frame) = self.finish_line() {
                    frames.push(frame);
                }
                rest = tail;
            } else {
                break;
            }
        }
        frames
    }

    /// Feeds one byte `chunk`, returning decoded [`SseEvent`]s directly.
    pub fn feed_events(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.feed(chunk).into_iter().map(SseFrame::into_event).collect()
    }

    fn consume_segment(&mut self, seg: &[u8]) {
        match self.line_state {
            LineState::Start => {
                if seg.first().copied() == Some(b':') {
                    self.line_state = LineState::Comment;
                } else if self.broken || seg.len() > self.limit {
                    self.mark_broken();
                    self.line_state = LineState::Overlong;
                } else {
                    self.buffer.extend_from_slice(seg);
                    self.line_state = LineState::Field;
                }
            }
            LineState::Field => {
                if seg.len() > self.limit.saturating_sub(self.buffer.len()) {
                    self.mark_broken();
                    self.line_state = LineState::Overlong;
                } else {
                    self.buffer.extend_from_slice(seg);
                }
            }
            LineState::Comment | LineState::Overlong => {}
        }
    }

    fn finish_line(&mut self) -> Option<SseFrame> {
        match std::mem::replace(&mut self.line_state, LineState::Start) {
            LineState::Start => self.finish_frame(),
            LineState::Comment | LineState::Overlong => None,
            LineState::Field => {
                let mut line_buf = std::mem::take(&mut self.buffer);
                {
                    let line = String::from_utf8_lossy(&line_buf);
                    self.handle_field_line(&line);
                }
                line_buf.clear();
                self.buffer = line_buf;
                None
            }
        }
    }

    fn finish_frame(&mut self) -> Option<SseFrame> {
        let event = std::mem::take(&mut self.event);
        let data = std::mem::take(&mut self.data);
        self.size = 0;
        if std::mem::take(&mut self.broken) || (data.is_empty() && event.is_empty()) {
            return None;
        }
        let event = if event.is_empty() { "message".to_owned() } else { event };
        Some(SseFrame {
            id: self.id.clone(),
            event,
            data: data.join("\n"),
        })
    }

    fn handle_field_line(&mut self, line: &str) {
        let (key, raw_value) = line.split_once(':').unwrap_or((line, ""));
        let value = raw_value.strip_prefix(' ').unwrap_or(raw_value).to_owned();
        self.size = self.size.saturating_add(value.len());
        if self.size > self.limit {
            self.mark_broken();
            return;
        }
        match key {
            "id" if !value.is_empty() => self.id = value,
            "event" => self.event = value,
            "data" => self.data.push(value),
            _ => {}
        }
    }

    fn mark_broken(&mut self) {
        self.buffer.clear();
        self.event.clear();
        self.data.clear();
        self.size = 0;
        self.broken = true;
    }
}

#[cfg(kani)]
mod kani_proofs {
    use super::*;

    fn any_line_state() -> LineState {
        let kind: u8 = kani::any();
        kani::assume(kind < 4);
        match kind {
            0 => LineState::Start,
            1 => LineState::Comment,
            2 => LineState::Field,
            _ => LineState::Overlong,
        }
    }

    #[kani::proof]
    fn verify_sse_empty_chunk_is_noop() {
        let limit: usize = kani::any();
        let after_cr: bool = kani::any();
        let line_state = any_line_state();
        let broken: bool = kani::any();
        let size: usize = kani::any();
        let mut parser = SseParser::with_limit("7", limit);
        parser.after_cr = after_cr;
        parser.line_state = line_state;
        parser.broken = broken;
        parser.size = size;

        let frames = parser.feed(b"");
        assert!(frames.is_empty());
        assert_eq!(parser.limit, limit);
        assert_eq!(parser.after_cr, after_cr);
        assert_eq!(parser.line_state, line_state);
        assert_eq!(parser.broken, broken);
        assert_eq!(parser.size, size);
        assert_eq!(parser.last_id(), "7");
    }

    #[kani::proof]
    #[kani::unwind(6)]
    fn verify_sse_buffer_bounded_by_limit() {
        let limit: usize = kani::any();
        let prev_state = any_line_state();
        let prev_broken: bool = kani::any();
        let prev_buf_len: usize = if prev_state == LineState::Field {
            let n: usize = kani::any();
            kani::assume(n <= 2 && n <= limit);
            n
        } else {
            0
        };
        let seg: [u8; 4] = kani::any();
        let seg_len: usize = kani::any();
        kani::assume(seg_len >= 1 && seg_len <= seg.len());

        let mut parser = SseParser::with_limit("", limit);
        parser.line_state = prev_state;
        parser.broken = prev_broken;
        parser.buffer = vec![b'x'; prev_buf_len];

        parser.consume_segment(&seg[..seg_len]);
        assert!(parser.buffer.len() <= parser.limit);

        if prev_state == LineState::Start && seg[0] == b':' {
            assert_eq!(parser.line_state, LineState::Comment);
            assert!(parser.buffer.is_empty());
            assert_eq!(parser.broken, prev_broken);
        }
        if prev_state == LineState::Comment {
            assert_eq!(parser.line_state, LineState::Comment);
            assert!(parser.buffer.is_empty());
            assert_eq!(parser.broken, prev_broken);
        }
        if prev_state == LineState::Overlong {
            assert_eq!(parser.line_state, LineState::Overlong);
            assert!(parser.buffer.is_empty());
        }
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_sse_blank_line_dispatch_resets_state_and_drops_broken() {
        let broken: bool = kani::any();
        let has_event: bool = kani::any();
        let has_data: bool = kani::any();
        let size: usize = kani::any();

        let mut parser = SseParser::with_limit("", 64);
        parser.line_state = LineState::Start;
        parser.broken = broken;
        parser.size = size;
        if has_event {
            parser.event = "update".to_owned();
        }
        if has_data {
            parser.data = vec!["ok".to_owned()];
        }

        let emitted = parser.finish_line();
        assert_eq!(parser.line_state, LineState::Start);
        assert_eq!(parser.size, 0);
        assert!(!parser.broken);
        assert!(parser.event.is_empty());
        assert!(parser.data.is_empty());

        if broken || (!has_event && !has_data) {
            assert!(emitted.is_none());
        } else {
            let frame = emitted.expect("non-empty unbroken frame must dispatch");
            if has_event {
                assert_eq!(frame.event, "update");
            } else {
                assert_eq!(frame.event, "message");
            }
        }
    }

    #[kani::proof]
    #[kani::unwind(10)]
    fn verify_sse_frame_into_event_preserves_fields() {
        let kind: u8 = kani::any();
        kani::assume(kind < 4);
        let event = match kind {
            0 => "update",
            1 => "custom",
            2 => "status",
            _ => "health",
        };
        let frame = SseFrame {
            id: String::new(),
            event: event.to_owned(),
            data: String::new(),
        };
        match frame.into_event() {
            SseEvent::Update { reason, id } => {
                assert_eq!(kind, 0);
                assert!(reason.is_empty() && id.is_empty());
            }
            SseEvent::Other { event: ev, data, id } => {
                assert_ne!(kind, 0);
                assert_eq!(ev.as_bytes(), event.as_bytes());
                assert!(data.is_empty() && id.is_empty());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_drover_update_frames_and_keepalive_comments() {
        let mut parser = SseParser::new("");
        let events =
            parser.feed_events(b": ping\n\nevent: update\ndata: init\n\nid: 42\nevent: update\ndata: tick\n\n");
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

    type ParserState = (
        Vec<u8>,
        String,
        Vec<String>,
        String,
        bool,
        usize,
        usize,
        LineState,
        bool,
    );

    fn parser_state(parser: &SseParser) -> ParserState {
        (
            parser.buffer.clone(),
            parser.event.clone(),
            parser.data.clone(),
            parser.id.clone(),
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

    fn assert_empty_feed_is_noop(parser: &mut SseParser) {
        let before = parser_state(parser);
        assert_eq!(parser.feed(b""), vec![]);
        assert_eq!(parser_state(parser), before);
    }

    fn assert_partition_invariance_with_limit(payload: &[u8], limit: usize) {
        let mut single = SseParser::with_limit("seed", limit);
        let expected = single.feed(payload);
        let expected_id = single.last_id().to_owned();
        let expected_state = parser_state(&single);
        assert!(single.buffer.len() <= limit);

        // Single-byte chunks with empty chunks before and after every byte (including between \r and \n).
        let mut byte_by_byte = SseParser::with_limit("seed", limit);
        let mut actual = Vec::new();
        assert_empty_feed_is_noop(&mut byte_by_byte);
        for byte in payload {
            actual.extend(byte_by_byte.feed(std::slice::from_ref(byte)));
            assert!(byte_by_byte.buffer.len() <= limit);
            assert_empty_feed_is_noop(&mut byte_by_byte);
            assert_empty_feed_is_noop(&mut byte_by_byte);
        }
        assert_eq!(actual, expected);
        assert_eq!(byte_by_byte.last_id(), expected_id);
        assert_eq!(parser_state(&byte_by_byte), expected_state);

        // Every 2-way split with an empty chunk at the boundary.
        for split_at in 0..=payload.len() {
            let Some((left, right)) = payload.split_at_checked(split_at) else {
                continue;
            };
            let mut parser = SseParser::with_limit("seed", limit);
            let mut frames = Vec::new();
            frames.extend(parser.feed(left));
            assert!(parser.buffer.len() <= limit);
            assert_empty_feed_is_noop(&mut parser);
            frames.extend(parser.feed(right));
            assert!(parser.buffer.len() <= limit);
            assert_eq!(frames, expected);
            assert_eq!(parser.last_id(), expected_id);
            assert_eq!(parser_state(&parser), expected_state);
        }

        // Deterministic pseudo-random multi-chunk partitions that inject empty chunks at arbitrary offsets.
        let mut seed = 0x5eed_0087_u64
            ^ u64::try_from(payload.len()).unwrap_or(0)
            ^ u64::try_from(limit).unwrap_or(0).rotate_left(17);
        for _ in 0..64 {
            let mut parser = SseParser::with_limit("seed", limit);
            let mut frames = Vec::new();
            let mut offset = 0;
            while offset < payload.len() {
                let len = usize::from(next_u8(&mut seed) % 6);
                if len == 0 {
                    assert_empty_feed_is_noop(&mut parser);
                } else {
                    let end = (offset + len).min(payload.len());
                    if let Some(chunk) = payload.get(offset..end) {
                        frames.extend(parser.feed(chunk));
                        assert!(parser.buffer.len() <= limit);
                    }
                    offset = end;
                }
            }
            assert_empty_feed_is_noop(&mut parser);
            assert_eq!(frames, expected);
            assert_eq!(parser.last_id(), expected_id);
            assert_eq!(parser_state(&parser), expected_state);
        }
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
        for _ in 0..160 {
            let stream = generate_sse_stream(&mut seed);
            for &limit in &[0, 1, 4, 8, 16] {
                assert_partition_invariance_with_limit(&stream, limit);
            }
        }
    }
}
