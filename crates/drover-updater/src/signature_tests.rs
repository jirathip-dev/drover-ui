use std::cell::RefCell;
use std::path::Path;

use super::updater::{
    CodeSignInfo, EXPECTED_BUNDLE_IDENTIFIER, developer_id_requirement, parse_codesign_info,
    verify_staged_code_signature_with,
};

const LIVE: &str = "/Applications/Drover.app";
const STAGED: &str = "/Applications/.stage/Drover.app";
const TEAM: &str = "ABCDE12345";
const REQUIREMENT: &str = r#"=identifier "com.jirathip.drover.desktop" and anchor apple generic and certificate 1[field.1.2.840.113635.100.6.2.6] /* exists */ and certificate leaf[field.1.2.840.113635.100.6.1.13] /* exists */ and certificate leaf[subject.OU] = "ABCDE12345""#;

type Choice = (Option<&'static str>, Option<&'static str>);

const IDENTIFIERS: [Choice; 3] = [
    (Some(EXPECTED_BUNDLE_IDENTIFIER), None),
    (None, Some("is missing a signed bundle Identifier")),
    (
        Some("com.example.other"),
        Some("bundle Identifier mismatch (expected com.jirathip.drover.desktop, got com.example.other)"),
    ),
];
const AUTHORITIES: [Choice; 3] = [
    (Some("Developer ID Application: Example (ABCDE12345)"), None),
    (None, Some("is not signed with a Developer ID Application identity")),
    (
        Some("Apple Development: Example (ABCDE12345)"),
        Some("is not signed with a Developer ID Application identity"),
    ),
];
const TEAMS: [Choice; 4] = [
    (Some(TEAM), None),
    (None, Some("is missing a Developer ID TeamIdentifier")),
    (Some("ABCDE1234\""), Some("has invalid TeamIdentifier: ABCDE1234\"")),
    (Some("ABCDE123456"), Some("has invalid TeamIdentifier: ABCDE123456")),
];

fn signed(adhoc: bool, identifier: Choice, authority: Choice, team: Choice) -> (CodeSignInfo, Option<&'static str>) {
    let info = CodeSignInfo {
        identifier: identifier.0.map(str::to_owned),
        team_id: team.0.map(str::to_owned),
        authorities: authority.0.map(str::to_owned).into_iter().collect(),
        adhoc,
    };
    let adhoc = adhoc.then_some("uses an ad-hoc signature instead of Developer ID Application");
    (info, adhoc.or(identifier.1).or(authority.1).or(team.1))
}

fn verify(live: &CodeSignInfo, staged: &CodeSignInfo, pin: Option<&str>) -> (Result<(), String>, Vec<String>) {
    let calls = RefCell::new(Vec::new());
    let result = verify_staged_code_signature_with(
        Path::new(LIVE),
        Path::new(STAGED),
        EXPECTED_BUNDLE_IDENTIFIER,
        pin,
        |app| {
            calls.borrow_mut().push(format!("inspect {}", app.display()));
            Ok(if app == Path::new(LIVE) { live } else { staged }.clone())
        },
        |app, requirement| {
            calls
                .borrow_mut()
                .push(format!("verify {} {requirement}", app.display()));
            Ok(())
        },
    );
    (result, calls.into_inner())
}

#[test]
fn an_update_needs_two_developer_id_apps_and_names_the_first_fault() {
    let (good, _) = signed(false, IDENTIFIERS[0], AUTHORITIES[0], TEAMS[0]);
    let inspected = format!("inspect {LIVE}");
    let every_step = [
        inspected.clone(),
        format!("verify {STAGED} {REQUIREMENT}"),
        format!("inspect {STAGED}"),
    ];
    for adhoc in [false, true] {
        for identifier in IDENTIFIERS {
            for authority in AUTHORITIES {
                for team in TEAMS {
                    let (info, fault) = signed(adhoc, identifier, authority, team);
                    let refused = |role: &str| fault.map_or(Ok(()), |fault| Err(format!("{role} Drover.app {fault}")));
                    let (result, calls) = verify(&info, &good, None);
                    assert_eq!(result, refused("running"));
                    assert_eq!(calls.len(), if fault.is_some() { 1 } else { 3 }, "{info:?}");
                    let (result, calls) = verify(&good, &info, None);
                    assert_eq!(result, refused("downloaded"));
                    assert_eq!(calls, every_step);
                }
            }
        }
    }
}

#[test]
fn both_apps_must_come_from_the_pinned_team() {
    let team = |team: &'static str| signed(false, IDENTIFIERS[0], AUTHORITIES[0], (Some(team), None)).0;
    let (ours, theirs) = (team(TEAM), team("ZZZZZ99999"));
    let mismatch = |role: &str, expected: &str, got: &str| {
        let detail = format!("TeamIdentifier mismatch (expected {expected}, got {got})");
        Err(format!("{role} Drover.app {detail}"))
    };
    for (live, staged, pin, expected) in [
        (&ours, &ours, None, Ok(())),
        (&ours, &ours, Some(TEAM), Ok(())),
        (&theirs, &theirs, None, Ok(())),
        (&theirs, &theirs, Some(TEAM), mismatch("running", TEAM, "ZZZZZ99999")),
        (&ours, &theirs, Some(TEAM), mismatch("downloaded", TEAM, "ZZZZZ99999")),
        (&theirs, &ours, None, mismatch("downloaded", "ZZZZZ99999", TEAM)),
    ] {
        assert_eq!(verify(live, staged, pin).0, expected);
    }
}

#[test]
fn codesign_fields_are_read_only_from_lines_that_carry_a_value() {
    let info = |identifier: Option<&str>, team_id: Option<&str>, authorities: &[&str], adhoc| CodeSignInfo {
        identifier: identifier.map(str::to_owned),
        team_id: team_id.map(str::to_owned),
        authorities: authorities.iter().map(|&authority| authority.to_owned()).collect(),
        adhoc,
    };
    for (output, expected) in [
        ("", info(None, None, &[], false)),
        ("Identifier", info(None, None, &[], false)),
        (
            "Identifier=\nTeamIdentifier= \nAuthority=\nSignature=",
            info(None, None, &[], false),
        ),
        ("  Identifier = com.example.app", info(None, None, &[], false)),
        (
            "  Identifier= com.example.app ",
            info(Some("com.example.app"), None, &[], false),
        ),
        ("TeamIdentifier=Not Set", info(None, None, &[], false)),
        ("TeamIdentifier=ABCDE12345", info(None, Some(TEAM), &[], false)),
        (
            "Authority=leaf=1\nAuthority=root",
            info(None, None, &["leaf=1", "root"], false),
        ),
        ("Signature size=9000", info(None, None, &[], false)),
        ("Signature=AdHoc", info(None, None, &[], true)),
        ("Signature=adhoc\nSignature=other", info(None, None, &[], true)),
        ("Signature=other\nFormat=adhoc", info(None, None, &[], false)),
    ] {
        assert_eq!(parse_codesign_info(output), expected, "{output:?}");
    }
}

#[test]
fn a_requirement_never_quotes_an_unchecked_name() {
    assert_eq!(
        developer_id_requirement(EXPECTED_BUNDLE_IDENTIFIER, TEAM),
        Ok(REQUIREMENT.to_owned())
    );
    for char in (0..=u8::MAX).map(char::from) {
        let alphanumeric = matches!(char, 'a'..='z' | 'A'..='Z' | '0'..='9');
        for bundle in [char.to_string(), format!("a{char}"), format!("{char}a")] {
            let expected = if alphanumeric || ".-_".contains(char) {
                Ok(REQUIREMENT.replace(EXPECTED_BUNDLE_IDENTIFIER, &bundle))
            } else {
                Err(format!("invalid expected bundle identifier: {bundle}"))
            };
            assert_eq!(developer_id_requirement(&bundle, TEAM), expected);
        }
        let team = format!("ABCDE1234{char}");
        let expected = if alphanumeric {
            Ok(REQUIREMENT.replace(TEAM, &team))
        } else {
            Err(format!("invalid Apple TeamIdentifier: {team}"))
        };
        assert_eq!(developer_id_requirement(EXPECTED_BUNDLE_IDENTIFIER, &team), expected);
    }
    for team in ["", "ABCDE1234", "ABCDE123456"] {
        let refused = Err(format!("invalid Apple TeamIdentifier: {team}"));
        assert_eq!(developer_id_requirement(EXPECTED_BUNDLE_IDENTIFIER, team), refused);
    }
    let blank = Err("invalid expected bundle identifier: ".to_owned());
    assert_eq!(developer_id_requirement("", TEAM), blank);
}
