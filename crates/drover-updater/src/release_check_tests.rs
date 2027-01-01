use serde_json::json;

use super::fake_site::{FakeSite, Reply};
use super::updater::{
    BuildInfo, CheckOutcome, SHA256SUMS_ASSET, UpdaterConfig, check_for_update, macos_app_asset_name,
};

const PAGE_1: &str = "/repos/example/app/releases?per_page=100&page=1";
const PAGE_2: &str = "/repos/example/app/releases?per_page=100&page=2";
const COMPARE: &str = "/repos/example/app/compare/aaaaaaa...bbbbbbb";
const NEXT: Option<&str> = Some(r#"<https://example.com/2>; rel="next""#);

fn release(tag: &str, commitish: &str) -> serde_json::Value {
    let asset = |name: &str| json!({ "name": name, "browser_download_url": format!("https://example.com/{name}") });
    json!({
        "tag_name": tag,
        "target_commitish": commitish,
        "assets": [asset(&macos_app_asset_name(tag)), asset(SHA256SUMS_ASSET)]
    })
}

fn page(releases: &[serde_json::Value]) -> Reply {
    Reply::ok(serde_json::to_vec(releases).expect("releases json"))
}

fn compared(status: &str, ahead: u64, behind: u64) -> Reply {
    let body = json!({ "status": status, "ahead_by": ahead, "behind_by": behind });
    Reply::ok(body.to_string())
}

async fn check(base: &str, sha: Option<&str>) -> Result<Option<String>, String> {
    let config = UpdaterConfig {
        api_base: format!("{base}/"),
        repo: "example/app".to_owned(),
        current: BuildInfo {
            version: "0.1.0".to_owned(),
            commit_sha: sha.map(str::to_owned),
            build_tag: None,
            commit_timestamp: None,
        },
    };
    check_for_update(&config).await.map(|outcome| match outcome {
        CheckOutcome::Available(update) => Some(update.tag),
        CheckOutcome::UpToDate { .. } => None,
    })
}

#[tokio::test]
async fn a_second_page_is_read_when_the_first_is_full_or_links_to_it() {
    let last = Some(r#"<https://example.com/?rel="next">; rel="last""#);
    let both = Some(r#"<https://example.com/1>; rel="prev", <https://example.com/2>; title="2"; rel="next""#);
    for (count, link, reads_second) in [
        (0, None, false),
        (0, NEXT, false),
        (1, None, false),
        (1, last, false),
        (1, NEXT, true),
        (1, both, true),
        (99, None, false),
        (99, last, false),
        (100, None, true),
        (100, last, true),
        (100, NEXT, true),
    ] {
        let first = vec![json!({ "tag_name": "v1.0.0" }); count];
        let site = FakeSite::new(move |path| match path {
            PAGE_1 => page(&first).link(link),
            PAGE_2 => page(&[release("build-bbbbbbb", "main")]).link(NEXT),
            COMPARE => compared("ahead", 1, 0),
            _ => Reply::status("500 Internal Server Error"),
        });
        let found = check(&site.base, Some("aaaaaaa")).await;
        let expected = reads_second.then(|| "build-bbbbbbb".to_owned());
        assert_eq!(found, Ok(expected), "{count} releases, {link:?}");
        let paths: &[&str] = if reads_second {
            &[PAGE_1, PAGE_2, COMPARE]
        } else {
            &[PAGE_1]
        };
        assert_eq!(site.take_paths(), paths, "{count} releases, {link:?}");
    }
}

#[tokio::test]
async fn a_fault_at_any_request_of_a_check_is_reported() {
    let garbled = || Reply::ok("<html>");
    let faults = [
        (
            PAGE_1,
            Reply::status("503 Service Unavailable"),
            "GitHub Releases returned HTTP 503 Service Unavailable",
        ),
        (PAGE_1, garbled(), "parsing releases JSON: "),
        (PAGE_1, page(&[]).cut_off(), "reading releases response: "),
        (
            PAGE_2,
            Reply::status("404 Not Found"),
            "GitHub Releases returned HTTP 404 Not Found",
        ),
        (PAGE_2, garbled(), "parsing releases JSON: "),
        (
            COMPARE,
            Reply::status("502 Bad Gateway"),
            "GitHub Compare API returned HTTP 502 Bad Gateway",
        ),
        (COMPARE, garbled(), "parsing compare JSON: "),
        (COMPARE, compared("ahead", 1, 0).cut_off(), "reading compare response: "),
    ];
    for (broken, reply, message) in faults {
        let site = FakeSite::new(move |path| match path {
            _ if path == broken => reply.clone(),
            PAGE_1 => page(&[release("build-bbbbbbb", "main")]).link(NEXT),
            PAGE_2 => page(&[]),
            _ => compared("ahead", 1, 0),
        });
        let error = check(&site.base, Some("aaaaaaa")).await.expect_err(message);
        assert!(error.starts_with(message), "{broken}: {error}");
    }
    let closed = std::net::TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr());
    let base = format!("http://{}", closed.expect("a closed port"));
    let error = check(&base, None).await.expect_err("nothing listens");
    assert!(error.starts_with("release check failed: "), "{error}");
}

#[tokio::test]
async fn ancestry_is_asked_only_for_a_known_and_plain_commit() {
    let ahead = || compared("ahead", 2, 0);
    let full = "bbbbbbb".repeat(5) + "ccccc";
    for (sha, commitish, asked, answer, offered) in [
        (Some("aaaaaaa"), "main", Some("aaaaaaa...bbbbbbb"), ahead(), true),
        (Some("aaaaaaa"), full.as_str(), Some("aaaaaaa...FULL"), ahead(), true),
        (
            Some("aaaaaaa"),
            "",
            Some("aaaaaaa...bbbbbbb"),
            compared("behind", 0, 2),
            false,
        ),
        (
            Some("aaaaaaa"),
            "",
            Some("aaaaaaa...bbbbbbb"),
            compared("ahead", 0, 2),
            false,
        ),
        (
            Some("aaaaaaa"),
            "",
            Some("aaaaaaa...bbbbbbb"),
            Reply::status("404 Not Found"),
            false,
        ),
        (Some("../../x"), "main", None, ahead(), false),
        (None, "main", None, ahead(), false),
        (Some("bbbbbbbcc"), "main", None, ahead(), false),
    ] {
        let listed = page(&[release("build-bbbbbbb", commitish)]);
        let site = FakeSite::new(move |path| if path == PAGE_1 { listed.clone() } else { answer.clone() });
        let found = check(&site.base, sha).await;
        assert_eq!(
            found,
            Ok(offered.then(|| "build-bbbbbbb".to_owned())),
            "{sha:?} {commitish}"
        );
        let compare = asked.map(|spec| format!("/repos/example/app/compare/{}", spec.replace("FULL", &full)));
        let paths: Vec<_> = std::iter::once(PAGE_1.to_owned()).chain(compare).collect();
        assert_eq!(site.take_paths(), paths, "{sha:?} {commitish}");
    }
}

#[tokio::test]
async fn every_request_names_the_app_and_the_github_format() {
    let site = FakeSite::new(|path| match path {
        PAGE_1 => page(&[release("build-bbbbbbb", "main")]),
        _ => compared("ahead", 1, 0),
    });
    check(&site.base, Some("aaaaaaa")).await.expect("check");
    let requests = site.take_requests();
    assert_eq!(requests.len(), 2);
    for request in requests {
        let request = request.to_lowercase();
        let agent = format!("user-agent: drover-desktop/{}", env!("CARGO_PKG_VERSION"));
        assert!(request.lines().any(|line| line == agent), "{request}");
        assert!(request.contains("accept: application/vnd.github+json"), "{request}");
    }
}
