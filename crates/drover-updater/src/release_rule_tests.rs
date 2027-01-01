use std::path::{Path, PathBuf};

use super::updater::{
    BuildInfo, CommitRelation, UpdateComparison, build_env, compare_release, current_app_bundle_path,
    extract_build_sha, is_hex_sha, is_safe_git_ref_bytes, parse_commit_relation, parse_semver, parse_sha256sums,
    shas_match, validate_tar_entries,
};

fn build(version: &str, sha: Option<&str>, tag: Option<&str>, commit_timestamp: Option<i64>) -> BuildInfo {
    BuildInfo {
        version: version.to_owned(),
        commit_sha: sha.map(str::to_owned),
        build_tag: tag.map(str::to_owned),
        commit_timestamp,
    }
}

#[test]
fn a_blank_build_variable_counts_as_unset() {
    for (raw, value) in [
        (None, None),
        (Some(""), None),
        (Some(" \t"), None),
        (Some("v1.2.3"), Some("v1.2.3")),
        (Some(" v1.2.3\n"), Some("v1.2.3")),
    ] {
        assert_eq!(build_env(raw), value, "{raw:?}");
    }
}

#[test]
fn the_version_names_the_first_seven_digits_of_the_commit() {
    for (sha, shown) in [
        (None, "1.2.3 (dev)"),
        (Some("abc123"), "1.2.3 (abc123)"),
        (Some("abc1234"), "1.2.3 (abc1234)"),
        (Some("abc1234def5678"), "1.2.3 (abc1234)"),
    ] {
        assert_eq!(build("1.2.3", sha, None, None).display_version(), shown);
    }
}

#[test]
fn a_commit_relation_needs_counts_that_agree_with_its_status() {
    for status in ["ahead", "identical", "behind", "diverged", "other", ""] {
        for ahead in [0, 1, 2, u64::MAX] {
            for behind in [0, 1, 2, u64::MAX] {
                let expected = match (status, ahead.min(1), behind.min(1)) {
                    ("ahead", 1, 0) => Some(CommitRelation::Ahead),
                    ("identical", 0, 0) => Some(CommitRelation::Identical),
                    ("behind", 0, 1) => Some(CommitRelation::Behind),
                    ("diverged", _, _) => Some(CommitRelation::Diverged),
                    _ => None,
                };
                let relation = parse_commit_relation(status, ahead, behind);
                assert_eq!(relation, expected, "{status} {ahead} {behind}");
            }
        }
    }
}

#[test]
fn only_a_release_known_to_be_newer_is_offered() {
    let releases = [
        ("build-bbbbbbb", Some(50), Some(51)),
        ("build-bbbbbbb", Some(50), Some(50)),
        ("build-bbbbbbb", Some(50), Some(49)),
        ("build-bbbbbbb", None, Some(51)),
        ("build-bbbbbbb", Some(50), None),
        ("v0.9.9", Some(50), Some(51)),
        ("v1.0.0", Some(50), Some(51)),
        ("v1.0.1", Some(50), Some(49)),
    ];
    let offers = [
        (None, "10000001"),
        (Some(CommitRelation::Ahead), "11111011"),
        (Some(CommitRelation::Identical), "00000000"),
        (Some(CommitRelation::Behind), "00000000"),
        (Some(CommitRelation::Diverged), "00000001"),
    ];
    for (relation, offered) in offers {
        for ((tag, running_at, released_at), offered) in releases.into_iter().zip(offered.chars()) {
            let running = build("1.0.0", Some("aaaaaaa"), None, running_at);
            let result = compare_release(&running, tag, None, relation, released_at);
            let expected = if offered == '1' {
                UpdateComparison::UpdateAvailable
            } else {
                UpdateComparison::UpToDate
            };
            assert_eq!(result, expected, "{relation:?} {tag} {running_at:?} {released_at:?}");
        }
    }
}

#[test]
fn a_release_of_the_running_build_is_never_offered() {
    let ahead = Some(CommitRelation::Ahead);
    for (running, tag, commitish, offered) in [
        (
            build("1.0.0", None, Some("build-aaaaaaa"), None),
            "build-aaaaaaa",
            None,
            false,
        ),
        (
            build("1.0.0", Some("aaaaaaab"), None, None),
            "build-aaaaaaa",
            None,
            false,
        ),
        (
            build("1.0.0", Some("aaaaaaab"), None, None),
            "v2.0.0",
            Some(" AAAAAAA "),
            false,
        ),
        (
            build("1.0.0", Some("aaaaaaab"), None, None),
            "v2.0.0",
            Some("main"),
            true,
        ),
        (
            build("1.0.0", Some("aaaaaaab"), None, None),
            "build-bbbbbbb",
            Some("aaaaaaa"),
            true,
        ),
        (build("1.0.0", None, None, None), "build-bbbbbbb", Some("bbbbbbb"), true),
    ] {
        let result = compare_release(&running, tag, commitish, ahead, None);
        assert_eq!(
            result == UpdateComparison::UpdateAvailable,
            offered,
            "{running:?} {tag}"
        );
    }
}

#[test]
fn two_hashes_match_when_one_begins_with_the_other() {
    let full = "0123456789abcdef0123456789abcdef01234567";
    let longer = format!("{full}8");
    let hashes = [
        "",
        "012345",
        "0123456",
        "0123456789ABCDEF",
        full,
        "0123457",
        "012345g",
        "zzzzzzz",
        &longer,
    ];
    let valid = |hash: &str| matches!(hash.len(), 7..=40) && u64::from_str_radix(&hash[..7], 16).is_ok();
    for a in hashes {
        assert_eq!(is_hex_sha(a), valid(a), "{a}");
        assert_eq!(extract_build_sha(&format!("build-{a}")), valid(a).then_some(a));
        assert_eq!(extract_build_sha(a), None);
        for b in hashes {
            let (x, y) = (a.to_lowercase(), b.to_lowercase());
            let same = valid(a) && valid(b) && (x.starts_with(&y) || y.starts_with(&x));
            assert_eq!(shas_match(a, &format!(" {b}\n")), same, "{a} {b}");
        }
    }
}

#[test]
fn a_git_ref_is_one_plain_path_segment() {
    let unsafe_bytes: Vec<u8> = (0..=b' ').chain([0x7f]).chain(*b"/\\?#%").collect();
    for byte in 0..=u8::MAX {
        let plain = !unsafe_bytes.contains(&byte);
        assert_eq!(is_safe_git_ref_bytes(&[byte]), plain && byte != b'-', "{byte}");
        assert_eq!(is_safe_git_ref_bytes(&[b'a', byte]), plain, "a then {byte}");
        assert_eq!(is_safe_git_ref_bytes(&[b'a', byte, b'b']), plain, "a, {byte} then b");
    }
    for (name, safe) in [
        (String::new(), false),
        ("v1.2.3".to_owned(), true),
        ("a..b".to_owned(), false),
        ("..".to_owned(), false),
        ("a".repeat(128), true),
        ("a".repeat(129), false),
    ] {
        assert_eq!(is_safe_git_ref_bytes(name.as_bytes()), safe, "{name}");
    }
}

#[test]
fn a_checksum_line_is_a_full_digest_and_a_name() {
    let (digest, upper) = ("ab".repeat(32), "AB".repeat(32));
    for (line, name) in [
        (format!("{digest}  app.dmg"), Some("app.dmg")),
        (format!(" {upper} *app.dmg\r"), Some("app.dmg")),
        (format!("{digest}\t./app.dmg"), Some("app.dmg")),
        (format!("{digest} **app.dmg"), Some("app.dmg")),
        (format!("{digest} **./app.dmg"), Some("app.dmg")),
        (format!("{digest}  my app.dmg"), Some("my app.dmg")),
        (format!("{}  app.dmg", &digest[1..]), None),
        (format!("{digest}a  app.dmg"), None),
        (format!("g{}  app.dmg", &digest[1..]), None),
        (format!("{digest} *"), None),
        (format!("{digest}  ./"), None),
        (digest.clone(), None),
        ("app.dmg".to_owned(), None),
        (String::new(), None),
    ] {
        let expected: Vec<_> = name.map(|name| (digest.clone(), name.to_owned())).into_iter().collect();
        assert_eq!(parse_sha256sums(&line), expected, "{line:?}");
        let listing = format!("{line}\n{digest}  last");
        let last = (digest.clone(), "last".to_owned());
        assert_eq!(parse_sha256sums(&listing), [expected, vec![last]].concat(), "{line:?}");
    }
}

#[test]
fn an_archive_entry_is_refused_for_the_way_it_leaves_the_bundle() {
    let absolute = "refusing absolute tar entry: ";
    let outside = "refusing tar entry outside Drover.app: ";
    let component = "refusing unsafe tar path component in: ";
    for (entry, refusal) in [
        ("Drover.app", None),
        ("./Drover.app/", None),
        ("Drover.app/..a/b../...", None),
        ("/", Some(absolute)),
        (".//Drover.app", Some(absolute)),
        ("..", Some(outside)),
        ("././Drover.app", Some(outside)),
        ("Drover.app2/Contents", Some(outside)),
        ("Drover.app/..", Some(component)),
        ("Drover.app/../x", Some(component)),
        ("Drover.app/a/../b", Some(component)),
    ] {
        let expected = refusal.map_or(Ok(()), |refusal| Err(format!("{refusal}{entry}")));
        assert_eq!(validate_tar_entries(entry), expected);
        assert_eq!(validate_tar_entries(&format!("Drover.app/\n{entry}\n./\n")), expected);
    }
    for listing in ["", ".", "./", "\n./\n.\n"] {
        let empty = Err("update archive is empty".to_owned());
        assert_eq!(validate_tar_entries(listing), empty, "{listing:?}");
    }
}

#[test]
fn an_app_bundle_is_two_levels_above_its_executable() {
    for (executable, bundle) in [
        (
            "/Applications/Drover.app/Contents/MacOS/drover",
            Some("/Applications/Drover.app"),
        ),
        (
            "/Applications/Other.APP/Contents/MacOS/drover",
            Some("/Applications/Other.APP"),
        ),
        ("/Applications/Drover.app/Contents/Resources/drover", None),
        ("/Applications/Drover.app/MacOS/drover", None),
        ("/Applications/Drover/Contents/MacOS/drover", None),
        ("/Contents/MacOS/drover", None),
        ("drover", None),
        ("/", None),
    ] {
        let found = current_app_bundle_path(Path::new(executable));
        assert_eq!(found, bundle.map(PathBuf::from), "{executable}");
    }
}

#[test]
fn versions_rank_as_semver_says() {
    let ladder = "0.9.9 1.0.0-0 1.0.0-2 1.0.0-10 1.0.0-10.0 1.0.0-10.a 1.0.0-100 1.0.0-1a 1.0.0-alpha \
        1.0.0-alpha.1 1.0.0-alpha.1.1 1.0.0-alpha.2 1.0.0-alpha.10 1.0.0-alpha.beta 1.0.0-beta 1.0.0-rc \
        1.0.0-rc.9 1.0.0-rc.10 1.0.0-rc.10.1 1.0.0-rc1 1.0.0-x 1.0.0-x-1 1.0.0 1.0.1-rc.1 1.0.1 1.0.2 1.1.0 \
        1.2.0 1.10.0 2.0.0-rc.1 2.0.0 10.0.0";
    let versions: Vec<_> = ladder
        .split_whitespace()
        .map(|tag| parse_semver(tag).expect(tag))
        .collect();
    for (low, a) in versions.iter().enumerate() {
        for (high, b) in versions.iter().enumerate() {
            assert_eq!(a.cmp(b), low.cmp(&high), "{a:?} {b:?}");
            assert_eq!(a.partial_cmp(b), Some(low.cmp(&high)), "{a:?} {b:?}");
        }
    }
}
