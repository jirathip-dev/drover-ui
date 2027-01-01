use proptest::prelude::*;
use serde_json::json;

use super::*;

fn id() -> impl Strategy<Value = String> {
    "[A-Za-z0-9_-][A-Za-z0-9._-]{0,8}"
}

fn link() -> impl Strategy<Value = DeepLink> {
    prop_oneof![
        3 => id().prop_map(|id| DeepLink::Ask { id }),
        1 => Just(DeepLink::Status),
        1 => Just(DeepLink::Lanes),
        1 => Just(DeepLink::Fleet),
    ]
}

fn error() -> impl Strategy<Value = ClientError> {
    let status = prop_oneof![prop::sample::select(vec![401, 403, 404, 405, 501]), 100..600_u16];
    prop_oneof![
        (status, "[a-z]{1,4}").prop_map(|(status, message)| ClientError::Http { status, message }),
        ("[a-z]{1,4}", any::<bool>()).prop_map(|(message, offline)| ClientError::Network { message, offline }),
    ]
}

fn reply() -> impl Strategy<Value = ApnsRegistration> {
    (any::<bool>(), any::<bool>()).prop_map(|(registered, enabled)| ApnsRegistration { registered, enabled })
}

proptest! {
    #[test]
    fn prop_a_link_reads_back_from_its_url_in_any_case_and_with_one_slash(
        link in link(),
        scheme in "[dD][rR][oO][vV][eE][rR]",
        slash in "/?",
    ) {
        let url = link.url();
        prop_assert_eq!(DeepLink::parse(&url), Some(link.clone()));
        let typed = format!("{scheme}{}{slash}", url.strip_prefix("drover").unwrap());
        prop_assert_eq!(DeepLink::parse(&typed), Some(link));
    }

    #[test]
    fn prop_a_url_that_opens_a_place_says_exactly_that_place(
        url in prop_oneof![
            "(drover|DROVER|https)?(://|:/|:)(asks|status|lanes|fleet|repos)?[/a.%?#=\u{e9} ]{0,6}",
            "\\PC{0,24}",
        ],
    ) {
        if let Some(link) = DeepLink::parse(&url) {
            let plain = url.to_ascii_lowercase();
            let plain = plain.strip_suffix('/').unwrap_or(&plain);
            prop_assert_eq!(link.url().to_ascii_lowercase(), plain);
            if let DeepLink::Ask { id } = link {
                prop_assert!(!id.is_empty() && !id.starts_with('.'));
                prop_assert!(id.chars().all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c)));
            }
        }
    }

    #[test]
    fn prop_an_alert_never_opens_another_question_than_it_names(
        kind in prop::option::of(prop::sample::select(vec!["ask", "disk", "rate-limit", "drive-error", "recovery", "later"])),
        named in prop::option::of(prop_oneof![Just("q1".to_owned()), Just("../x".to_owned()), id()]),
        link in prop::option::of(prop_oneof![link(), Just(DeepLink::Ask { id: "q1".to_owned() })]),
    ) {
        let sent = json!({ "kind": kind, "ask_id": named, "url": link.as_ref().map(DeepLink::url) });
        let Some(alert) = PushAlert::parse(&sent.to_string()) else {
            return Ok(());
        };
        if let Some(link) = link {
            prop_assert_eq!(&alert.link, &link);
        }
        let asks = matches!(alert.link, DeepLink::Ask { .. });
        prop_assert_eq!(alert.shown_in_app, asks && kind == Some("ask"));
        if let (DeepLink::Ask { id }, Some(named)) = (&alert.link, &named) {
            prop_assert_eq!(id, named);
        }
    }

    #[test]
    fn prop_plain_text_is_never_an_alert(text in "\\PC{0,40}") {
        prop_assert_eq!(PushAlert::parse(&text), None);
    }

    #[test]
    fn prop_push_is_on_only_when_ios_apple_and_the_server_all_accept(
        [wanted, permitted, has_token] in any::<[bool; 3]>(),
        apple_error in prop::option::of("[a-z]{1,4}"),
        reply in prop::option::of(reply()),
        error in prop::option::of(error()),
    ) {
        let status = push_status(wanted, permitted, has_token, apple_error.as_deref(), reply, error.as_ref());
        let accepted = reply.is_some_and(|reply| reply.registered && reply.enabled);
        let on = wanted && permitted && has_token && apple_error.is_none() && error.is_none() && accepted;
        prop_assert_eq!(status.on, on);
        prop_assert_eq!(status.note == "On", on);
        prop_assert_eq!(status.note == "Off", !wanted);
        prop_assert!(!status.note.is_empty());
    }

    #[test]
    fn prop_a_token_survives_its_hex_form(token in prop::collection::vec(any::<u8>(), 0..40)) {
        let hex = apns_token_hex(&token);
        prop_assert!(hex.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)));
        let pairs: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
            .collect();
        prop_assert_eq!(pairs, token);
    }
}
