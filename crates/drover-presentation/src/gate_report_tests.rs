use super::gates::parse;
use crate::Tone;

fn read(raw: &str) -> Vec<(String, String, String, Tone)> {
    let gates = parse(raw).gates.into_iter();
    gates.map(|g| (g.name, g.status, g.time, g.tone)).collect()
}

fn gate(name: &str, status: &str, time: &str, tone: Tone) -> (String, String, String, Tone) {
    (name.into(), status.into(), time.into(), tone)
}

#[test]
fn failures_come_first_then_results_then_cached_then_skipped() {
    let raw = "skip a/one\ncached b/two (0.1s)\nok c/three (2s)\nwarn d/four\nTIMEOUT e/five (9.5s)";
    assert_eq!(
        read(raw),
        [
            gate("e/five", "TIMEOUT", "9.5s", Tone::Bad),
            gate("c/three", "ok", "2s", Tone::Ok),
            gate("d/four", "warn", "", Tone::Muted),
            gate("b/two", "cached", "0.1s", Tone::Ok),
            gate("a/one", "skip", "", Tone::Muted),
        ]
    );
}

#[test]
fn a_line_that_is_not_a_result_adds_no_gate() {
    for line in [
        "",
        "ok",
        "ok rust",
        "ok /tests",
        "ok rust/",
        "ok rust/te$ts",
        "Fail rust/tests",
        "passed rust/tests",
    ] {
        assert_eq!(read(line), [], "{line}");
    }
    assert_eq!(read("ok a.b-c_d/E9").len(), 1);
}

#[test]
fn a_time_is_shown_only_when_it_is_a_length_in_seconds() {
    for (shown, want) in [
        ("(3.0s)", "3.0s"),
        ("0s", "0s"),
        ("(infs)", ""),
        ("(NaNs)", ""),
        ("(-1s)", ""),
        ("(3)", ""),
        ("later", ""),
    ] {
        assert_eq!(read(&format!("ok a/b {shown}")), [gate("a/b", "ok", want, Tone::Ok)]);
    }
}

#[test]
fn the_summary_is_the_last_line_that_counts_gates() {
    for (raw, want) in [
        ("3 gates passed · ran 2s", "3 gates passed · ran 2s"),
        ("1 gates passed\n  2 gates passed", "2 gates passed"),
        ("1 failed: a/b · ran 3s", "1 failed: a/b · ran 3s"),
        ("all gates passed", ""),
        ("3 things failed: a/b", ""),
        ("3", ""),
    ] {
        assert_eq!(parse(raw).summary, want, "{raw}");
    }
}

#[test]
fn every_gate_the_summary_calls_failed_is_listed_as_failed() {
    assert_eq!(
        read("ok a/b (1s)\n2 failed: a/b, c/d · ran 3s · e/f"),
        [gate("a/b", "FAIL", "", Tone::Bad), gate("c/d", "FAIL", "", Tone::Bad)]
    );
}
