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
    Update { reason: String, id: String },
    Other { event: String, data: String, id: String },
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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LineState {
    Start,
    Comment,
    Field,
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
#[path = "sse_kani.rs"]
mod kani_proofs;

#[cfg(test)]
#[path = "sse_tests.rs"]
mod tests;
