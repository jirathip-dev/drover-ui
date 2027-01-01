use super::forge::{ForgeItem, ForgeLink, board_item_url, forge_item_url, host_of};
use super::test_board::board;
use ForgeItem::{Diff, Issue, Pull};
use serde_json::json;

fn check(provider: &str, rows: &[(&str, ForgeItem, u64, &str)]) {
    for &(url, kind, num, want) in rows {
        let link = ForgeLink {
            url,
            provider,
            page_host: "host-a",
            ..ForgeLink::default()
        };
        assert_eq!(
            forge_item_url(kind, "r", num, link),
            want,
            "{provider:?} {url} {kind:?} {num}"
        );
    }
}

#[test]
fn a_url_without_a_provider_shows_which_forge_it_is_from() {
    check(
        "",
        &[
            ("https://github.com/o/r", Pull, 4, "https://github.com/o/r/pull/4"),
            ("https://GitHub.com/o/r", Pull, 4, "https://GitHub.com/o/r/pull/4"),
            (
                "https://www.github.com/o/r",
                Pull,
                4,
                "https://www.github.com/o/r/pull/4",
            ),
            ("https://github.com/o/r", Issue, 4, "https://github.com/o/r/issues/4"),
            (
                "https://notgithub.com/o/r",
                Pull,
                4,
                "https://notgithub.com/o/r/pulls/4",
            ),
            ("https://example.com/o/r/", Pull, 4, "https://example.com/o/r/pulls/4"),
            ("https://example.com/o/r/", Issue, 4, "https://example.com/o/r/issues/4"),
            (
                "https://gitlab.com/o/r",
                Pull,
                4,
                "https://gitlab.com/o/r/-/merge_requests/4",
            ),
            ("https://gitlab.com/o/r", Issue, 4, "https://gitlab.com/o/r/-/issues/4"),
            (
                "https://GitLab.example.com/o/r",
                Pull,
                4,
                "https://GitLab.example.com/o/r/-/merge_requests/4",
            ),
            (
                "https://example.com/o/r/-/merge_requests/3",
                Pull,
                4,
                "https://example.com/o/r/-/merge_requests/4",
            ),
            ("", Pull, 4, ""),
        ],
    );
}

#[test]
fn a_named_provider_wins_over_the_host() {
    check(
        "gitea",
        &[
            ("https://github.com/o/r", Pull, 4, "https://github.com/o/r/pulls/4"),
            ("https://gitlab.com/o/r", Pull, 4, "https://gitlab.com/o/r/pulls/4"),
            (
                "https://example.com:3443/o/r",
                Pull,
                4,
                "https://example.com:3443/o/r/pulls/4",
            ),
        ],
    );
    check(
        " GitLab ",
        &[
            (
                "https://example.com/o/r",
                Pull,
                4,
                "https://example.com/o/r/-/merge_requests/4",
            ),
            (
                "https://example.com/o/r",
                Diff,
                4,
                "https://example.com/o/r/-/merge_requests/4/diffs",
            ),
        ],
    );
    check(
        "github",
        &[
            ("https://example.com/o/r", Pull, 4, "https://example.com/o/r/pull/4"),
            ("https://example.com/o/r", Issue, 4, "https://example.com/o/r/issues/4"),
        ],
    );
}

#[test]
fn a_link_to_the_same_item_stays_whole_and_another_number_replaces_it() {
    let page = "https://github.com/o/r/pull/3#note-7";
    check(
        "",
        &[
            (page, Pull, 3, page),
            (
                "https://github.com/o/r/pull/3/files",
                Pull,
                3,
                "https://github.com/o/r/pull/3/files",
            ),
            (
                "https://github.com/o/r/pull/3?w=1",
                Diff,
                3,
                "https://github.com/o/r/pull/3/files",
            ),
            (page, Pull, 4, "https://github.com/o/r/pull/4"),
            (page, Issue, 3, "https://github.com/o/r/issues/3"),
            (
                "https://github.com/o/r/pull/3/files",
                Pull,
                4,
                "https://github.com/o/r/pull/4",
            ),
            (
                "https://github.com/o/r/issues/3#a",
                Issue,
                3,
                "https://github.com/o/r/issues/3#a",
            ),
            (
                "https://github.com/o/r/pull/3x",
                Pull,
                3,
                "https://github.com/o/r/pull/3x/pull/3",
            ),
            (
                "https://github.com/issues/r/pull/5",
                Pull,
                4,
                "https://github.com/issues/r/pull/4",
            ),
            (
                "https://github.com/o/r/pull/3/issues/9",
                Pull,
                4,
                "https://github.com/o/r/pull/4",
            ),
        ],
    );
}

#[test]
fn anvil_ports_count_only_at_the_end_of_the_host() {
    check(
        "",
        &[
            ("http://127.0.0.1:7781/r", Pull, 2, "https://host-a:3443/r/pulls/2"),
            ("http://127.0.0.1:7781", Pull, 2, "https://host-a:3443/r/pulls/2"),
            (
                "https://localhost:3443/other",
                Pull,
                2,
                "https://host-a:3443/other/pulls/2",
            ),
            (
                "http://example.com:77810/r",
                Pull,
                2,
                "http://example.com:77810/r/pulls/2",
            ),
            (
                "http://example.com:7781/r",
                Pull,
                2,
                "https://example.com:3443/r/pulls/2",
            ),
        ],
    );
}

#[test]
fn only_a_real_loopback_address_becomes_the_page_host() {
    let here = "https://host-a:3443/r/issues/2";
    check(
        "anvil",
        &[
            ("https://localhost/r", Issue, 2, here),
            ("https://LOCALHOST/r", Issue, 2, here),
            ("https://0.0.0.0/r", Issue, 2, here),
            ("https://127.0.0.1/r", Issue, 2, here),
            ("https://127.10.20.30/r", Issue, 2, here),
            ("http://[::1]:8080/r", Issue, 2, here),
            ("http://[::1", Issue, 2, here),
            ("https://127.a.b.c/r", Issue, 2, "https://127.a.b.c/r/issues/2"),
            ("https://127.0.0.0.1/r", Issue, 2, "https://127.0.0.0.1/r/issues/2"),
            ("https://127.0..1/r", Issue, 2, "https://127.0..1/r/issues/2"),
            ("https://127.0.1/r", Issue, 2, "https://127.0.1/r/issues/2"),
            ("http://[fd00::2]:7781/r", Issue, 2, "https://[fd00::2]:3443/r/issues/2"),
        ],
    );
}

#[test]
fn repository_names_survive_decoding_and_encoding() {
    let named = |name: &str| format!("http://127.0.0.1:7781/api/v1/repos/{name}/pulls/1");
    for (name, want) in [
        ("a%20b%2Fc", "a%20b%2Fc"),
        ("abcd12", "abcd12"),
        ("100%", "100%25"),
        ("a%zz", "a%25zz"),
        ("a-_.!~*'()b", "a-_.!~*'()b"),
        ("caf%C3%A9", "caf%C3%A9"),
        ("", "r"),
    ] {
        check(
            "",
            &[(&named(name), Pull, 2, &format!("https://host-a:3443/{want}/pulls/2"))],
        );
    }
}

#[test]
fn the_page_host_may_be_an_ipv6_address_and_the_override_wins() {
    let link = |url, base, page_host| {
        let link = ForgeLink {
            url,
            provider: "anvil",
            base,
            page_host,
            ..ForgeLink::default()
        };
        forge_item_url(Issue, "r", 6, link)
    };
    assert_eq!(link("", "", "fd00::1"), "https://[fd00::1]:3443/r/issues/6");
    assert_eq!(link("", "", "[fd00::1]"), "https://[fd00::1]:3443/r/issues/6");
    let remote = "https://example.com/anvil/r";
    assert_eq!(
        link(remote, " https://example.org/ ", ""),
        "https://example.org/r/issues/6"
    );
    assert_eq!(link(remote, "example.org", ""), "https://example.com/anvil/r/issues/6");
    let unnamed = ForgeLink {
        provider: "anvil",
        ..ForgeLink::default()
    };
    assert_eq!(forge_item_url(Issue, "", 6, unnamed), "");
}

#[test]
fn the_host_of_a_url_has_no_port_path_or_query() {
    for (raw, want) in [
        ("https://example.com/a", "example.com"),
        ("HTTP://example.com:80", "example.com"),
        ("http://example.com?q", "example.com"),
        ("http://example.com#top", "example.com"),
        ("http://[fd00::1]:80/a", "[fd00::1]"),
        ("http://[fd00::1", ""),
        ("ftp://example.com", ""),
        ("http:/", ""),
        ("", ""),
    ] {
        assert_eq!(host_of(raw), want, "{raw}");
    }
}

#[test]
fn a_queued_pull_request_lends_its_url_only_to_its_own_repo_and_number() {
    let pull = |repo: &str, num: u64| {
        json!({"repo": repo, "issue": num, "stage": "review", "pr_number": num,
            "pr_url": format!("https://github.com/o/{repo}/pull/{num}#mine")})
    };
    let s = board(json!({"queue": [pull("web", 14), pull("app", 15), pull("app", 14)]}));
    let link = |kind, repo, num| board_item_url(&s, kind, repo, num, None, "", "");
    assert_eq!(link(Pull, "app", 14), "https://github.com/o/app/pull/14#mine");
    assert_eq!(link(Pull, "app", 15), "https://github.com/o/app/pull/15#mine");
    assert_eq!(link(Pull, "app", 16), "");
    assert_eq!(link(Issue, "app", 14), "");
}
