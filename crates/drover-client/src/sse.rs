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
    skipping: bool,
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
            skipping: false,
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
        let mut scanned = self.buffer.len();
        self.buffer.extend_from_slice(chunk);
        let mut frames = Vec::new();
        let mut start = usize::from(std::mem::take(&mut self.after_cr) && self.buffer.first().copied() == Some(b'\n'));
        while let Some(offset) = self
            .buffer
            .get(start.max(scanned)..)
            .and_then(|tail| tail.iter().position(|&b| b == b'\n' || b == b'\r'))
        {
            let end = start.max(scanned) + offset;
            scanned = 0;
            let line = self
                .buffer
                .get(start..end)
                .map_or_default(|bytes| String::from_utf8_lossy(bytes).into_owned());
            start = end + 1;
            if self.buffer.get(end).copied() == Some(b'\r') {
                match self.buffer.get(start) {
                    Some(b'\n') => start += 1,
                    Some(_) => {}
                    None => self.after_cr = true,
                }
            }
            if !std::mem::take(&mut self.skipping) {
                frames.extend(self.handle_line(&line));
            }
        }
        self.buffer.drain(..start);
        if self.buffer.len() > self.limit {
            self.buffer.clear();
            self.skipping = true;
            self.broken = true;
        }
        frames
    }

    /// Feeds one byte `chunk`, returning decoded [`SseEvent`]s directly.
    pub fn feed_events(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.feed(chunk).into_iter().map(SseFrame::into_event).collect()
    }

    fn handle_line(&mut self, line: &str) -> Option<SseFrame> {
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data);
            self.size = 0;
            if std::mem::take(&mut self.broken) || (data.is_empty() && event.is_empty()) {
                return None;
            }
            let event = if event.is_empty() { "message".to_owned() } else { event };
            return Some(SseFrame {
                id: self.id.clone(),
                event,
                data: data.join("\n"),
            });
        }
        if line.starts_with(':') {
            return None;
        }
        let (key, raw_value) = line.split_once(':').unwrap_or((line, ""));
        let value = raw_value.strip_prefix(' ').unwrap_or(raw_value).to_owned();
        self.size = self.size.saturating_add(value.len());
        if self.size > self.limit {
            self.broken = true;
            self.data.clear();
            return None;
        }
        match key {
            "id" if !value.is_empty() => self.id = value,
            "event" => self.event = value,
            "data" => self.data.push(value),
            _ => {}
        }
        None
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

    type ParserState = (Vec<u8>, String, Vec<String>, String, bool, usize, usize, bool, bool);

    fn parser_state(parser: &SseParser) -> ParserState {
        (
            parser.buffer.clone(),
            parser.event.clone(),
            parser.data.clone(),
            parser.id.clone(),
            parser.after_cr,
            parser.limit,
            parser.size,
            parser.skipping,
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

    fn assert_partition_invariance(payload: &[u8]) {
        let mut single = SseParser::new("seed");
        let expected = single.feed(payload);
        let expected_id = single.last_id().to_owned();

        // Single-byte chunks with empty chunks before and after every byte (including between \r and \n).
        let mut byte_by_byte = SseParser::new("seed");
        let mut actual = Vec::new();
        assert_empty_feed_is_noop(&mut byte_by_byte);
        for byte in payload {
            actual.extend(byte_by_byte.feed(std::slice::from_ref(byte)));
            assert_empty_feed_is_noop(&mut byte_by_byte);
            assert_empty_feed_is_noop(&mut byte_by_byte);
        }
        assert_eq!(actual, expected);
        assert_eq!(byte_by_byte.last_id(), expected_id);

        // Every 2-way split with an empty chunk at the boundary.
        for split_at in 0..=payload.len() {
            let mut parser = SseParser::new("seed");
            let mut frames = Vec::new();
            frames.extend(parser.feed(&payload[..split_at]));
            assert_empty_feed_is_noop(&mut parser);
            frames.extend(parser.feed(&payload[split_at..]));
            assert_eq!(frames, expected);
            assert_eq!(parser.last_id(), expected_id);
        }

        // Deterministic pseudo-random partitions that inject empty chunks before/after \r, \n, and arbitrary bytes.
        let mut seed = 0x5eed_0083_u64 ^ u64::try_from(payload.len()).unwrap_or(0);
        for _ in 0..128 {
            let mut parser = SseParser::new("seed");
            let mut frames = Vec::new();
            let mut offset = 0;
            while offset < payload.len() {
                let len = usize::from(next_u8(&mut seed) % 6);
                if len == 0 {
                    assert_empty_feed_is_noop(&mut parser);
                } else {
                    let end = (offset + len).min(payload.len());
                    frames.extend(parser.feed(&payload[offset..end]));
                    offset = end;
                }
            }
            assert_empty_feed_is_noop(&mut parser);
            assert_eq!(frames, expected);
            assert_eq!(parser.last_id(), expected_id);
        }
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
        let mut limited = SseParser::with_limit("", 8);
        assert_eq!(limited.feed(b"data: 0123456789"), vec![]);
        assert!(limited.skipping);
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
}
