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
#[cfg_attr(test, derive(PartialEq, Eq))]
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
        let mut frames = Vec::new();
        self.feed_into(chunk, &mut frames);
        frames
    }

    /// Feeds one byte `chunk`, appending every complete [`SseFrame`] produced into `frames`.
    pub(crate) fn feed_into(&mut self, chunk: &[u8], frames: &mut Vec<SseFrame>) {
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
#[path = "sse_tests.rs"]
mod tests;
