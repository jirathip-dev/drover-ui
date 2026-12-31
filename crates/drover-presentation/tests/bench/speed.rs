mod fixture;
mod retained;

use std::error::Error;
use std::fmt::Write as _;
use std::hint::black_box;
use std::io::Write as _;
use std::time::{Duration, Instant};

use drover_presentation::{board, bundles, fleet, signal, transcript};
use drover_protocol::{BoardSnapshot, BoardState, ReducerAction, SseParser};
use fixture::{board_json, draws, repo};
use retained::holds;

type Result<T = ()> = std::result::Result<T, Box<dyn Error>>;

const SPAN: Duration = Duration::from_millis(60);
const RUNS: u32 = 3;
const RETAINED: u64 = 2_000;
const PAGE: u64 = 150;
const ARRIVED: u64 = 10;
const FRAMES: u64 = 2_000;
const CHUNK: usize = 1_400;
const SECTIONS: u64 = 60;
const HUNKS: u64 = 80;

fn time(name: &str, mut work: impl FnMut() -> Result) -> Result {
    time_from(name, || Ok(()), |()| work(), |()| Ok(()))
}

fn time_from<T>(
    name: &str,
    mut prepare: impl FnMut() -> Result<T>,
    mut work: impl FnMut(&mut T) -> Result,
    check: impl Fn(&T) -> Result,
) -> Result {
    let mut sample = || -> Result<Duration> {
        let mut input = prepare()?;
        let start = Instant::now();
        work(&mut input)?;
        let spent = start.elapsed();
        check(&input)?;
        Ok(spent)
    };
    sample()?;
    let (begun, mut runs, mut best) = (Instant::now(), 0, Duration::MAX);
    while runs < RUNS || begun.elapsed() < SPAN {
        best = best.min(sample()?);
        runs += 1;
    }
    writeln!(std::io::stdout(), "{name} {}", best.as_nanos())?;
    Ok(())
}

fn stream() -> Result<String> {
    let mut text = String::new();
    for n in 0..FRAMES {
        write!(
            text,
            ": keep-alive\n\nid: {n}\nevent: update\ndata: queue changed for {}\n\n",
            repo(n)
        )?;
    }
    Ok(text)
}

fn tail() -> Result<String> {
    let mut text = String::from("> Fix the board\n\n");
    for n in 0..SECTIONS {
        write!(
            text,
            "## Step {n}\n\nRead `state.rs` and **merge** the [events](https://example.com/{n}).\n\n- one\n- two\n\n\
             [tool] cargo nextest run -p crate-{n} (completed)\n\n```rust\nlet total = {n} + 1; // sum\n```\n\n"
        )?;
    }
    Ok(text)
}

fn diff() -> Result<String> {
    let mut text = String::new();
    for n in 0..HUNKS {
        write!(
            text,
            "diff --git a/src/f{n}.rs b/src/f{n}.rs\n--- a/src/f{n}.rs\n+++ b/src/f{n}.rs\n@@ -1,3 +1,3 @@\n \
             fn main() {{\n-    let old = \"{n}\";\n+    let new = {n};\n }}\n"
        )?;
    }
    Ok(text)
}

fn rows(s: &BoardSnapshot) {
    black_box(board::group_lanes(&s.lanes, &s.queue, &s.asks));
    for lane in &s.lanes {
        black_box(fleet::lane_row(s, lane, true));
    }
    black_box(board::queue_order(&s.queue, ""));
    black_box(fleet::pull_rows(s));
    black_box(bundles::bundles(s));
}

fn main() -> Result {
    let wire = board_json(RETAINED, RETAINED).to_string();
    let full: BoardSnapshot = serde_json::from_str(&wire)?;
    let fresh: BoardSnapshot = serde_json::from_value(board_json(RETAINED + ARRIVED, PAGE))?;
    let (stream, tail, diff) = (stream()?, tail()?, diff()?);

    time("decode", || {
        black_box(serde_json::from_str::<BoardSnapshot>(black_box(&wire))?);
        Ok(())
    })?;
    time("stream", || {
        let mut parser = SseParser::new("");
        for chunk in stream.as_bytes().chunks(CHUNK) {
            black_box(parser.feed_events(black_box(chunk)));
        }
        Ok(())
    })?;
    let mut loaded = BoardState::default();
    loaded.reduce(ReducerAction::SnapshotReceived(full.clone()));
    time_from(
        "refresh",
        || {
            holds(&loaded, RETAINED, RETAINED)?;
            Ok((loaded.clone(), Some(fresh.clone())))
        },
        |(state, next)| {
            let next = next.take().ok_or("a sample refreshes once")?;
            black_box(state.reduce(ReducerAction::SnapshotReceived(black_box(next))));
            Ok(())
        },
        |(state, _)| holds(state, RETAINED + ARRIVED, RETAINED),
    )?;
    draws(&full)?;
    time("rows", || {
        rows(black_box(&full));
        Ok(())
    })?;
    time("events", || {
        for event in &full.events {
            black_box(signal::event_row(black_box(event), None));
        }
        Ok(())
    })?;
    time("lane", || {
        black_box(transcript::parse(black_box(&tail), true));
        Ok(())
    })?;
    time("diff", || {
        black_box(transcript::patch(black_box(&diff)));
        Ok(())
    })
}
