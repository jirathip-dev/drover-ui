use super::*;

const PROFILE: &str = "\u{0}CMS<dict><key>aps-environment</key>\n\t\t<string>development</string></dict>\u{fffd}";

fn ask(id: &str) -> DeepLink {
    DeepLink::Ask { id: id.into() }
}

#[test]
fn profiles_pick_the_apple_service_that_issued_the_token() {
    assert_eq!(ApnsEnv::from_profile(Some(PROFILE.as_bytes())), ApnsEnv::Sandbox);
    let store = PROFILE.replace("development", "production");
    assert_eq!(ApnsEnv::from_profile(Some(store.as_bytes())), ApnsEnv::Production);
    assert_eq!(ApnsEnv::from_profile(None), ApnsEnv::Production);
    let elsewhere = "<key>aps-environment</key><true/><key>x</key><string>development</string>";
    assert_eq!(ApnsEnv::from_profile(Some(elsewhere.as_bytes())), ApnsEnv::Production);
}

#[test]
fn token_bytes_become_padded_lowercase_hex() {
    assert_eq!(apns_token_hex(&[0, 10, 171, 255]), "000aabff");
}

#[test]
fn push_is_on_only_after_every_party_accepted_the_device() {
    let ready = ApnsRegistration {
        registered: true,
        enabled: true,
    };
    let on = push_status(true, true, true, None, Some(ready), None);
    assert!(on.on && on.note == "On", "{on:?}");

    let muted = ApnsRegistration {
        enabled: false,
        ..ready
    };
    let refused = ApnsRegistration {
        registered: false,
        ..ready
    };
    let offline = ClientError::Network {
        message: "refused".into(),
        offline: false,
    };
    let off = [
        (push_status(false, true, true, None, Some(ready), None), "Off"),
        (
            push_status(true, false, true, None, Some(ready), None),
            "Allow notifications in iOS Settings",
        ),
        (
            push_status(true, true, true, Some("no entitlement"), Some(ready), None),
            "Apple refused this device: no entitlement",
        ),
        (
            push_status(true, true, false, None, Some(ready), None),
            "Waiting for Apple",
        ),
        (push_status(true, true, true, None, None, None), "Registering…"),
        (
            push_status(true, true, true, None, Some(refused), None),
            "The server did not register this device",
        ),
        (
            push_status(true, true, true, None, Some(muted), None),
            "iOS push is turned off on the server",
        ),
        (
            push_status(true, true, true, None, Some(ready), Some(&offline)),
            "Could not reach the server",
        ),
    ];
    for (status, note) in off {
        assert!(!status.on, "{note}");
        assert_eq!(status.note, note);
    }
}

#[test]
fn registration_failures_say_what_went_wrong() {
    let http = |status, message: &str| {
        failure_note(&ClientError::Http {
            status,
            message: message.into(),
        })
    };
    for status in [404, 405, 501] {
        assert_eq!(http(status, "x"), "This server does not support iOS push");
    }
    for status in [401, 403] {
        assert_eq!(http(status, "x"), "The server refused this device");
    }
    assert_eq!(http(400, "token must be hex"), "Registration failed: token must be hex");
}

#[test]
fn deep_links_round_trip_and_refuse_everything_else() {
    for link in [ask("q-12.a"), DeepLink::Status, DeepLink::Lanes] {
        assert_eq!(DeepLink::parse(&link.url()), Some(link));
    }
    assert_eq!(DeepLink::parse("DROVER://lanes/"), Some(DeepLink::Lanes));
    for url in [
        "",
        "drover:status",
        "https://status",
        "drover://",
        "drover://asks",
        "drover://asks/",
        "drover://asks/../x",
        "drover://asks/a/b",
        "drover://asks/a?choice=1",
        "drover://asks/a%2Fb",
        "drover://status?x=1",
        "drover://repos/atlas",
    ] {
        assert_eq!(DeepLink::parse(url), None, "{url}");
    }
}

#[test]
fn notifications_yield_only_a_link_and_whether_the_board_covers_them() {
    let parse = |json: &str| PushAlert::parse(json).map(|alert| (alert.link, alert.shown_in_app));
    let server = r#"{"aps":{"alert":{"title":"Drover","body":"A question needs your answer."}},
        "kind":"ask","ask_id":"q12","url":"drover://asks/q12"}"#;
    assert_eq!(parse(server), Some((ask("q12"), true)));
    assert_eq!(parse(r#"{"kind":"ask","ask_id":"q12"}"#), Some((ask("q12"), true)));
    assert_eq!(
        parse(r#"{"kind":"later","url":"drover://lanes"}"#),
        Some((DeepLink::Lanes, false))
    );
    for kind in ["disk", "rate-limit", "drive-error", "recovery"] {
        let bare = format!(r#"{{"kind":"{kind}"}}"#);
        assert_eq!(parse(&bare), Some((DeepLink::Status, false)), "{kind}");
    }
    for (kind, url, link) in [
        ("ask", "drover://status", DeepLink::Status),
        ("rate-limit", "drover://status", DeepLink::Status),
        ("rate-limit", "drover://asks/q12", ask("q12")),
    ] {
        let linked = format!(r#"{{"kind":"{kind}","url":"{url}"}}"#);
        assert_eq!(parse(&linked), Some((link, false)), "{kind} {url}");
    }
    for refused in [
        "not json",
        "{}",
        r#"{"kind":"ask"}"#,
        r#"{"kind":"ask","ask_id":"../x"}"#,
        r#"{"kind":"ask","ask_id":"q1","url":"drover://asks/q2"}"#,
        r#"{"kind":"disk","url":"https://example.com"}"#,
        r#"{"kind":"later"}"#,
    ] {
        assert_eq!(parse(refused), None, "{refused}");
    }
}

#[test]
fn every_link_reads_back_from_its_own_url() {
    for link in [ask("q1"), DeepLink::Status, DeepLink::Lanes, DeepLink::Fleet] {
        assert_eq!(DeepLink::parse(&link.url()), Some(link));
    }
}
