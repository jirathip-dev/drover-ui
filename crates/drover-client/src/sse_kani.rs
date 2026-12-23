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
