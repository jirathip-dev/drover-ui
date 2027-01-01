use drover_protocol::EventRecord;
use drover_protocol::icons::Icon;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{Value, json};

use super::signal::{self, Signal};
use super::{Tone, test_board};

const KINDS: [&str; 24] = [
    "merged",
    "checks-pass",
    "checks-fail",
    "batch-checks-fail",
    "checks-started",
    "review",
    "review-verdict",
    "review-pass",
    "verify",
    "verify-verdict",
    "verify-fail",
    "ask",
    "ask-answered",
    "lane-ended",
    "lane-stalled",
    "spawn-impl",
    "spawn-fix",
    "conflict",
    "drive-error",
    "job-done",
    "mirror-ci-red",
    "release-published",
    "parked",
    "odd",
];

fn kind() -> impl Strategy<Value = String> {
    prop_oneof![
        3 => select(KINDS.to_vec()).prop_map(str::to_owned),
        1 => "[a-z]{0,5}[-_ ]{0,2}[a-z]{0,5}(fail|error|kill|warning|refused|mismatch)?[a-z]{0,2}",
    ]
}

fn payload() -> impl Strategy<Value = Value> {
    prop_oneof![
        Just(json!({})),
        select(vec!["error", "failed", "success", "timed_out"]).prop_map(|status| json!({ "status": status })),
        any::<bool>().prop_map(|passed| json!({ "passed": passed })),
        select(vec![0, 1, 2, 130, 137, 143]).prop_map(|exit| json!({ "exit": exit })),
        select(vec!["VERDICT: PASS", "VERDICT: FAIL", "fail: x", "looks fine"])
            .prop_map(|body| json!({ "body": body })),
        ("\\PC{0,12}", "[\n\r ]{0,2}", "\\PC{0,6}")
            .prop_map(|(first, gap, rest)| json!({ "title": first + &gap + &rest })),
    ]
}

fn event() -> impl Strategy<Value = EventRecord> {
    (kind(), payload()).prop_map(|(kind, data)| test_board::event(1, &kind, &data))
}

fn failed(data: &Value) -> bool {
    let status = data.get("status").and_then(Value::as_str);
    let exit = data.get("exit").and_then(Value::as_i64);
    status.is_some_and(|status| status != "success")
        || data.get("passed") == Some(&Value::Bool(false))
        || exit.is_some_and(|code| code == 1 || code == 2)
}

fn check(signal: &Signal) -> Result<(), TestCaseError> {
    prop_assert!(!signal.label.is_empty());
    prop_assert_eq!(signal.tone, signal::tone(signal.icon));
    prop_assert!(signal.word.as_ref().is_none_or(|word| *word == signal.label));
    let problem = matches!(signal.tone, Tone::Bad | Tone::Need);
    prop_assert!(
        !problem || signal.word.is_some(),
        "{signal:?} leaves a problem to its color"
    );
    Ok(())
}

proptest! {
    #[test]
    fn prop_a_problem_always_has_a_word_beside_its_color(event in event(), name in kind()) {
        check(&signal::event_kind(&event.kind))?;
        check(&signal::event(&event))?;
        check(&signal::stage(&name))?;
    }

    #[test]
    fn prop_a_failure_in_the_name_or_the_payload_never_looks_normal(event in event()) {
        let parts = ["fail", "error", "kill", "warning", "refused", "mismatch"];
        let named = parts.iter().any(|part| event.kind.contains(part));
        let asks = matches!(event.kind.as_str(), "ask" | "ask-answered");
        let verdict = super::board::is_verdict_event_kind(&event.kind);
        if named || (failed(&event.data) && !asks && !verdict) {
            prop_assert_eq!(signal::event(&event).tone, Tone::Bad, "{:?}", event);
        }
        if verdict && !named && let Some(body) = event.data.get("body").and_then(Value::as_str) {
            let (pass, fail) = (body.ends_with("PASS"), body.to_lowercase().contains("fail"));
            let tone = signal::event(&event).tone;
            prop_assert!(!pass || tone == Tone::Ok);
            prop_assert!(!fail || tone == Tone::Bad);
        }
    }

    #[test]
    fn prop_an_event_row_has_one_line_of_title_and_names_its_issue(
        event in event(),
        title in prop::option::of(select(vec!["", "app#1", "Fix it"])),
    ) {
        let row = signal::event_row(&event, title);
        prop_assert!(!row.title.is_empty() && !row.title.contains('\n'), "{row:?}");
        prop_assert_eq!(&row.reference, "app#1");
        prop_assert!(row.title != row.reference || row.text == row.reference);
        prop_assert!(row.text.is_empty() || row.text.starts_with(&row.title));
        if row.signal.word.is_some() {
            prop_assert_ne!(&row.title, &row.signal.label);
        }
    }

    #[test]
    fn prop_a_name_reads_as_a_sentence_and_reading_it_again_changes_nothing(name in "[a-zA-Z0-9_ -]{0,16}") {
        let text = signal::humanize(&name);
        prop_assert!(!text.is_empty() && !text.contains(['-', '_']) && !text.contains("  "));
        prop_assert!(!text.starts_with(|c: char| c.is_ascii_lowercase()));
        prop_assert_eq!(signal::humanize(&text), text);
    }

    #[test]
    fn prop_a_widget_mark_never_names_the_work(icon in select(vec![
        Icon::Alert, Icon::Code, Icon::Fix, Icon::Setup, Icon::Review, Icon::Merge, Icon::Jobs, Icon::Pause,
        Icon::Cross, Icon::Fail, Icon::Dot, Icon::Repo, Icon::Claude,
    ])) {
        let mark = signal::widget(icon);
        prop_assert!(!mark.label.is_empty());
        prop_assert!(mark.icon == icon && mark.tone == signal::tone(icon));
    }
}
