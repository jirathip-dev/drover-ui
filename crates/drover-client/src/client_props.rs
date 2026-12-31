use proptest::prelude::*;
use serde_json::json;

use crate::client::{ask_image_path, extract_error_message, same_server_origin, server_origin};

const ERROR_TEXT_LIMIT: usize = 512;

fn decode(encoded: &str) -> Vec<u8> {
    let mut bytes = encoded.bytes();
    let mut out = Vec::new();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [bytes.next().unwrap(), bytes.next().unwrap()];
            out.push(u8::from_str_radix(std::str::from_utf8(&digits).unwrap(), 16).unwrap());
        } else {
            out.push(byte);
        }
    }
    out
}

fn long_text() -> impl Strategy<Value = String> {
    prop_oneof!["\\PC{0,40}", "[a\u{e9}\u{2713}\u{1f680}]{100,600}"]
}

fn origin() -> impl Strategy<Value = (String, String)> {
    let scheme = prop::sample::select(vec!["http", "https"]);
    let host = prop::sample::select(vec!["drover", "127.0.0.1", "[::1]", "a.example"]);
    let port = prop::option::of(prop_oneof![Just(80_u16), Just(443), 1..=u16::MAX]);
    (scheme, host, port, "/{0,2}", any::<bool>()).prop_map(|(scheme, host, port, slashes, shout)| {
        let default = if scheme == "http" { 80 } else { 443 };
        let shown = if shout { host.to_uppercase() } else { host.to_owned() };
        let typed = port.map_or_default(|port| format!(":{port}"));
        let kept = port.filter(|&port| port != default);
        let suffix = kept.map_or_default(|port| format!(":{port}"));
        (
            format!("{scheme}://{shown}{typed}{slashes}"),
            format!("{scheme}://{host}{suffix}"),
        )
    })
}

proptest! {
    #[test]
    fn prop_an_image_path_is_two_safe_segments_that_decode_to_the_name(
        id in "[a-z0-9._/%-]{0,6}",
        name in prop_oneof!["[a-z ./\\\\%?#\u{e9}]{0,8}", "\\PC{0,8}"],
    ) {
        let plain_id = !id.is_empty() && !id.starts_with('.') && !id.contains(['/', '%']);
        let plain_name = !name.is_empty() && !name.starts_with('.') && !name.contains(['/', '\\', '\0']);
        let path = ask_image_path(&id, &name);
        prop_assert_eq!(path.is_some(), plain_id && plain_name);
        if let Some(path) = path {
            let parts: Vec<&str> = path.split('/').collect();
            prop_assert_eq!(&parts[..4], &["", "asks", id.as_str(), "images"]);
            prop_assert_eq!(parts.len(), 5);
            prop_assert!(parts[4].bytes().all(|b| b.is_ascii_alphanumeric() || b"-_.~%".contains(&b)));
            prop_assert_eq!(decode(parts[4]), name.as_bytes());
        }
    }

    #[test]
    fn prop_error_text_is_the_longest_prefix_that_fits(text in long_text(), key in "error|message") {
        let trimmed = text.trim();
        prop_assume!(!trimmed.is_empty());
        let shown = extract_error_message(json!({ key: text.as_str() }).to_string().as_bytes());
        prop_assert!(trimmed.starts_with(&shown));
        prop_assert!(shown.len() <= ERROR_TEXT_LIMIT);
        let next = trimmed[shown.len()..].chars().next();
        prop_assert!(next.is_none_or(|c| shown.len() + c.len_utf8() > ERROR_TEXT_LIMIT));
    }

    #[test]
    fn prop_any_error_body_gives_bounded_text(body in prop::collection::vec(any::<u8>(), 0..900)) {
        prop_assert!(extract_error_message(&body).len() <= ERROR_TEXT_LIMIT);
    }

    #[test]
    fn prop_same_origin_ignores_only_case_slashes_and_default_ports(a in origin(), b in origin()) {
        prop_assert_eq!(server_origin(&a.0), Some(a.1.clone()));
        prop_assert_eq!(server_origin(&a.1), Some(a.1.clone()));
        prop_assert_eq!(same_server_origin(&a.0, &b.0), a.1 == b.1);
        prop_assert!(same_server_origin(&a.0, &a.1));
    }
}
