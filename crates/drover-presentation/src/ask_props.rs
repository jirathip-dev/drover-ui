use std::collections::BTreeSet;

use drover_protocol::{AccountInfo, AccountSummary, AskRecord};
use proptest::collection::vec;
use proptest::prelude::*;
use proptest::sample::select;
use serde_json::{from_value, json};

use super::*;

fn options() -> impl Strategy<Value = Vec<String>> {
    let option = select(vec![
        "Approve it",
        "approve",
        " Revise",
        "Request revisions",
        "Park",
        "Ship",
        "Wait",
    ]);
    vec(option.prop_map(str::to_owned), 0..6)
}

fn ask(kind: &str, options: &[String]) -> AskRecord {
    from_value(json!({ "id": "q", "repo": "a", "question": "?", "kind": kind, "options": options })).unwrap()
}

fn account() -> impl Strategy<Value = AccountInfo> {
    let state = select(vec!["ok", "signed-out", "Logged_Out", "unauthorized", "limited"]);
    let used = || prop::option::of(0..140_u32);
    ("[xyz]", state, used(), used(), vec(0..140_u32, 0..3)).prop_map(|(name, state, left, used, windows)| {
        let windows: Vec<_> = windows
            .iter()
            .map(|used| json!({ "label": "5h", "used_pct": used }))
            .collect();
        from_value(json!({
            "name": name, "state": state, "left_pct": left, "max_used_pct": used, "windows": windows,
        }))
        .unwrap()
    })
}

proptest! {
    #[test]
    fn prop_every_ask_button_answers_with_its_own_option(options in options(), approval in any::<bool>()) {
        let record = ask(if approval { "approval" } else { "owner" }, &options);
        let buttons = ask_buttons(&record);
        let answers: BTreeSet<&str> = buttons.iter().map(|button| button.answer.as_str()).collect();
        prop_assert_eq!(answers.len(), buttons.len());
        for button in &buttons {
            if button.number == 0 {
                prop_assert!(approval && button.answer == button.label);
            } else {
                prop_assert_eq!(&button.answer, &button.number.to_string());
                prop_assert_eq!(options[button.number - 1].trim(), button.label.trim());
            }
        }
        if !approval {
            prop_assert_eq!(buttons.len(), options.len());
        }
    }

    #[test]
    fn prop_a_reply_is_the_trimmed_draft_and_an_approval_needs_one(
        options in options(),
        draft in "[ \n]{0,2}[a-z ]{0,6}[ \n]{0,2}",
    ) {
        let text = draft.trim();
        let plain = resolve_ask_text_reply(Some(&ask("owner", &options)), &draft);
        prop_assert_eq!(plain, Ok((!text.is_empty()).then(|| text.to_owned())));
        match resolve_ask_text_reply(Some(&ask("design", &options)), &draft) {
            Ok(Some(reply)) => {
                let asked = reply.ends_with(&[": ", text].concat());
                prop_assert!(!text.is_empty() && asked);
            }
            other => prop_assert!(text.is_empty() && other.is_err()),
        }
    }

    #[test]
    fn prop_blockers_are_each_named_once_without_zero_or_the_issue_itself(
        numbers in vec(0..8_u64, 0..8),
        mark in select(vec![", #", " ", ",", " and "]),
        own in 0..8_u64,
    ) {
        let raw = numbers.iter().map(u64::to_string).collect::<Vec<_>>().join(mark);
        let blockers = parse_blockers(&raw, own);
        let unique: BTreeSet<u64> = blockers.iter().copied().collect();
        prop_assert_eq!(unique.len(), blockers.len());
        let wanted: BTreeSet<u64> = numbers.into_iter().filter(|number| *number != 0 && *number != own).collect();
        prop_assert_eq!(unique, wanted);
    }

    #[test]
    fn prop_the_lead_account_is_signed_in_and_no_other_one_has_more_left(
        accounts in vec(account(), 0..5),
        active in prop::option::of("[xyz]"),
    ) {
        let group: AccountSummary = from_value(json!({ "provider": "codex", "active": active, "accounts": accounts })).unwrap();
        let signed_in = || accounts.iter().filter(|account| matches!(account.state.as_str(), "ok" | "limited"));
        let lead = provider_lead_account(&group);
        prop_assert_eq!(lead.is_some(), signed_in().count() > 0);
        if let Some(lead) = lead {
            prop_assert!(!account_is_signed_out(lead));
            prop_assert!(account_left_pct(lead).is_none_or(|left| left <= 100));
            let chosen = signed_in().any(|account| Some(&account.name) == active.as_ref());
            prop_assert_eq!(chosen, Some(&lead.name) == active.as_ref());
            if !chosen {
                let most = signed_in().filter_map(account_left_pct).max().unwrap_or(0);
                prop_assert_eq!(account_left_pct(lead).unwrap_or(0), most);
            }
        }
    }

    #[test]
    fn prop_a_day_label_moves_on_exactly_at_midnight(day in 1..40_000_i64, second in 0..86_400_i64) {
        let label = |day: i64, second: i64| day_bucket(day * 86_400 + second);
        prop_assert_eq!(label(day, second), label(day, 0));
        prop_assert!(label(day, 86_399) < label(day + 1, 0));
    }
}
