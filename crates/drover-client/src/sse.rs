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
}
