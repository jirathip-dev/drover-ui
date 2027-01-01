use drover_protocol::AskRecord;
use serde_json::{Value, from_value, json};

use crate::*;

fn ask(kind: &str, options: &[&str]) -> AskRecord {
    from_value(json!({ "id": "a1", "repo": "repo-a", "question": "Go?", "kind": kind, "options": options })).unwrap()
}

fn owned(options: &[&str]) -> Vec<String> {
    options.iter().map(|option| (*option).to_owned()).collect()
}

fn picks(found: Vec<AskOptionPick>) -> Vec<(usize, String, String)> {
    found
        .into_iter()
        .map(|pick| (pick.number, pick.label, pick.answer))
        .collect()
}

fn pick(number: usize, label: &str, answer: &str) -> (usize, String, String) {
    (number, label.to_owned(), answer.to_owned())
}

#[test]
fn only_design_kinds_are_approvals() {
    for kind in ["design", "Architect", "pre-approval", "APPROVAL"] {
        assert!(is_approval_ask(&ask(kind, &[])), "{kind}");
    }
    for kind in ["", "question", "designer", "architecture"] {
        assert!(!is_approval_ask(&ask(kind, &[])), "{kind}");
    }
}

#[test]
fn a_verb_answers_with_the_number_of_its_own_option() {
    let options = owned(&[
        "Wait a day",
        " approve it",
        "Request revisions now",
        "PARK for later",
        "revise",
    ]);
    for (verb, label, choice) in [
        (ApprovalVerb::Approve, "approve it", "2"),
        (
            ApprovalVerb::Revise,
            "Request revisions now",
            "Request revisions now: smaller",
        ),
        (ApprovalVerb::Park, "PARK for later", "4"),
    ] {
        assert_eq!(approval_verb_label(&options, verb), label);
        assert_eq!(approval_choice(&options, verb, " smaller ").as_deref(), Some(choice));
    }
    assert_eq!(approval_verb_label(&owned(&["Revise"]), ApprovalVerb::Revise), "Revise");
    assert_eq!(approval_choice(&options, ApprovalVerb::Revise, "  "), None);
    assert_eq!(
        picks(approval_extra_options(&options)),
        [pick(1, "Wait a day", "1"), pick(5, "revise", "5")]
    );
}

#[test]
fn a_verb_without_an_option_answers_with_its_own_label() {
    let labels = ["Approve and continue", "Request revisions", "Park issue"];
    assert_eq!(ApprovalVerb::ALL.map(ApprovalVerb::label), labels);
    for (verb, label) in ApprovalVerb::ALL.into_iter().zip(labels) {
        assert_eq!(approval_verb_label(&[], verb), label);
        let expected = if verb == ApprovalVerb::Revise {
            format!("{label}: more")
        } else {
            label.to_owned()
        };
        assert_eq!(approval_choice(&[], verb, "more"), Some(expected));
    }
}

#[test]
fn a_card_shows_its_verbs_first_and_a_question_shows_every_option() {
    let options = ["Later", "Approve", "Revise"];
    let approval = picks(ask_buttons(&ask("design", &options)));
    assert_eq!(
        approval,
        [
            pick(2, "Approve", "2"),
            pick(0, "Park issue", "Park issue"),
            pick(1, "Later", "1")
        ]
    );
    let question = picks(ask_buttons(&ask("question", &options)));
    assert_eq!(
        question,
        [pick(1, "Later", "1"), pick(2, "Approve", "2"), pick(3, "Revise", "3")]
    );
}

#[test]
fn a_reply_is_trimmed_text_and_a_revision_must_say_something() {
    let design = ask("design", &["Approve"]);
    let question = ask("question", &[]);
    assert_eq!(
        resolve_ask_text_reply(Some(&design), " no "),
        Ok(Some("Request revisions: no".to_owned()))
    );
    assert_eq!(
        resolve_ask_text_reply(Some(&design), " "),
        Err("say what to revise first")
    );
    for record in [None, Some(&question)] {
        assert_eq!(resolve_ask_text_reply(record, " no "), Ok(Some("no".to_owned())));
        assert_eq!(resolve_ask_text_reply(record, " "), Ok(None));
    }
}

fn health(host: &Value, backup: Option<&Value>) -> Option<HostHealth> {
    parse_host_health(Some(host), backup)
}

#[test]
fn host_facts_are_plain_values_without_the_name_and_the_backup() {
    let host = json!({
        "hostname": " host-a ", "load_avg": 1.5, "up": true, "os": "linux", "disks": [1], "none": null,
        "backup": { "status": "fresh" },
    });
    let found = health(&host, None).unwrap();
    assert_eq!(found.name, "host-a");
    let mut facts = found.facts;
    facts.sort();
    let expected = [("load avg", "1.5"), ("os", "linux"), ("up", "true")];
    assert_eq!(facts, expected.map(|(key, value)| (key.to_owned(), value.to_owned())));
    assert_eq!(found.backup.unwrap().state, "fresh");
    assert_eq!(
        health(&json!({ "name": "a", "hostname": "b" }), None).unwrap().name,
        "a"
    );
}

#[test]
fn a_host_is_shown_when_any_one_part_is_known() {
    assert_eq!(parse_host_health(None, None), None);
    assert_eq!(health(&json!({ "name": " " }), None), None);
    assert_eq!(health(&json!("host-a"), None).unwrap().name, "host-a");
    assert_eq!(health(&json!({ "os": "linux" }), None).unwrap().facts.len(), 1);
    assert_eq!(
        parse_host_health(None, Some(&json!("ok")))
            .unwrap()
            .backup
            .unwrap()
            .tone,
        Tone::Ok
    );
    let both = health(&json!({ "backup": "down" }), Some(&json!("ok"))).unwrap();
    assert_eq!(both.backup.unwrap().state, "ok");
}

#[test]
fn a_backup_reads_its_state_time_and_error_under_every_name() {
    let backup = |value: Value| parse_host_health(None, Some(&value)).and_then(|found| found.backup);
    for (value, state, last_at) in [
        (
            json!({ "state": " ok ", "status": "no", "last_at": 5, "ts": 1 }),
            "ok",
            Some(5),
        ),
        (json!({ "status": "ok", "last_sync": 6 }), "ok", Some(6)),
        (json!({ "ok": true, "at": 7 }), "ok", Some(7)),
        (json!({ "ok": false, "ts": 8 }), "failing", Some(8)),
        (json!({}), "", None),
    ] {
        let found = backup(value).unwrap();
        assert_eq!(
            (found.state.as_str(), found.last_at, found.error.as_str()),
            (state, last_at, "")
        );
    }
    let broken = backup(json!({ "state": "ok", "error": " disk full " })).unwrap();
    assert_eq!((broken.error.as_str(), broken.tone), ("disk full", Tone::Bad));
    for nothing in [json!(" "), json!(3), json!(null), json!([])] {
        assert_eq!(backup(nothing), None);
    }
}

#[test]
fn one_bad_word_makes_a_backup_bad_whatever_else_it_says() {
    let tone = |state: &str| {
        parse_host_health(None, Some(&json!({ "state": state })))
            .unwrap()
            .backup
            .unwrap()
            .tone
    };
    let bad = [
        "stale",
        "down",
        "off",
        "offline",
        "missing",
        "broken",
        "unhealthy",
        "degraded",
        "not",
        "failed",
        "errored",
    ];
    for word in bad {
        assert_eq!(tone(word), Tone::Bad, "{word}");
        assert_eq!(tone(&format!("OK, {word}")), Tone::Bad, "{word}");
    }
    for word in ["streaming", "OK", "fresh", "healthy", "up"] {
        assert_eq!(tone(&format!("is-{word}")), Tone::Ok, "{word}");
    }
    for word in ["", "idle", "upstream", "terror"] {
        assert_eq!(tone(word), Tone::Muted, "{word}");
    }
}
