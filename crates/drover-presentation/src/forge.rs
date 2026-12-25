use super::filled;
use drover_protocol::state::BoardSnapshot;

const ANVIL_UI_PORT: u16 = 3443;
const ANVIL_API_PORT: u16 = 7781;
const ANVIL_API_PATH: &str = "/api/v1/repos/";

/// Forge item an issue or pull request link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeItem {
    Issue,
    Pull,
    Diff,
}

impl ForgeItem {
    fn path(self) -> &'static str {
        match self {
            Self::Issue => "issues",
            Self::Pull | Self::Diff => "pulls",
        }
    }
}

/// Inputs that pick the browser-reachable URL for a forge item.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct ForgeLink<'a> {
    pub url: &'a str,
    pub provider: &'a str,
    pub slug: &'a str,
    pub base: &'a str,
    pub page_host: &'a str,
}

fn strip_scheme(raw: &str) -> Option<&str> {
    ["https://", "http://"].iter().find_map(|scheme| {
        let (head, rest) = raw.split_at_checked(scheme.len())?;
        head.eq_ignore_ascii_case(scheme).then_some(rest)
    })
}

/// Host part of an HTTP URL, brackets included for IPv6, or empty for anything else.
#[must_use]
pub fn host_of(raw: &str) -> &str {
    let Some(rest) = strip_scheme(raw) else {
        return "";
    };
    if rest.starts_with('[') {
        return rest.find(']').map_or("", |end| &rest[..=end]);
    }
    rest.split(['/', ':', '?', '#']).next().unwrap_or_default()
}

fn has_port(raw: &str, port: u16) -> bool {
    let marker = format!(":{port}");
    raw.match_indices(&marker)
        .any(|(at, m)| matches!(raw[at + m.len()..].chars().next(), None | Some('/')))
}

fn loopback(host: &str) -> bool {
    let h = host.trim_start_matches('[').trim_end_matches(']').to_ascii_lowercase();
    let number = |o: &str| !o.is_empty() && o.bytes().all(|b| b.is_ascii_digit());
    matches!(h.as_str(), "localhost" | "0.0.0.0" | "::1")
        || h.strip_prefix("127.")
            .is_some_and(|rest| rest.split('.').count() == 3 && rest.split('.').all(number))
}

fn domain(host: &str, name: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == name || h.ends_with(&format!(".{name}"))
}

const PULL_SEGMENTS: [&str; 3] = ["/pulls/", "/pull/", "/merge_requests/"];
const ISSUE_SEGMENTS: [&str; 1] = ["/issues/"];

fn item_number<'a>(raw: &'a str, segments: &[&str]) -> Option<(usize, u64, &'a str)> {
    segments
        .iter()
        .flat_map(|segment| raw.match_indices(segment))
        .filter_map(|(at, segment)| {
            let tail = &raw[at + segment.len()..];
            let (digits, rest) = tail.split_at(tail.bytes().take_while(u8::is_ascii_digit).count());
            Some((at, digits.parse().ok()?, rest))
        })
        .min_by_key(|(at, ..)| *at)
}

fn same_item(raw: &str, kind: ForgeItem, num: u64) -> bool {
    let segments: &[&str] = match kind {
        ForgeItem::Pull | ForgeItem::Diff => &PULL_SEGMENTS,
        ForgeItem::Issue => &ISSUE_SEGMENTS,
    };
    item_number(&raw.to_ascii_lowercase(), segments)
        .filter(|(_, _, rest)| matches!(rest.chars().next(), None | Some('/' | '?' | '#')))
        .is_some_and(|(_, n, _)| n == num)
}

fn strip_item_tail(clean: &str) -> &str {
    let lower = clean.to_ascii_lowercase();
    match item_number(&lower, &[ISSUE_SEGMENTS.as_slice(), &PULL_SEGMENTS].concat()) {
        Some((at, _, rest)) if rest.is_empty() || rest.starts_with('/') => {
            clean[..at].strip_suffix("/-").unwrap_or(&clean[..at])
        }
        _ => clean,
    }
}

fn clean_url(raw: &str) -> &str {
    raw.split(['?', '#']).next().unwrap_or_default().trim_end_matches('/')
}

fn encode(name: &str) -> String {
    name.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.!~*'()".contains(&b) {
                char::from(b).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

fn decode(seg: &str) -> String {
    let mut out = Vec::with_capacity(seg.len());
    let mut rest = seg.as_bytes();
    while let Some((&byte, tail)) = rest.split_first() {
        let at = seg.len() - tail.len();
        let hex = seg.get(at..at + 2).filter(|_| byte == b'%');
        let escaped = hex.and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(escaped.unwrap_or(byte));
        rest = if escaped.is_some() {
            tail.get(2..).unwrap_or_default()
        } else {
            tail
        };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn repo_segment(raw: &str, marker: &str) -> Option<String> {
    let at = raw.find(marker)?;
    let seg = raw[at + marker.len()..].split(['/', '?', '#']).next()?;
    Some(decode(seg)).filter(|s| !s.is_empty())
}

fn item_page(raw: &str, kind: ForgeItem, num: u64, path: &str) -> String {
    if same_item(raw, kind, num) {
        return raw.to_owned();
    }
    format!("{}/{path}/{num}", strip_item_tail(clean_url(raw)))
}

fn other_forge(raw: &str, kind: ForgeItem, num: u64, provider: &str, host: &str) -> String {
    let github = provider == "github" || (provider.is_empty() && domain(host, "github.com"));
    let gitlab = provider == "gitlab"
        || (provider.is_empty()
            && (domain(host, "gitlab.com")
                || host.to_ascii_lowercase().starts_with("gitlab.")
                || raw.to_ascii_lowercase().contains("/merge_requests/")));
    let path = match (gitlab, github, kind) {
        (true, _, ForgeItem::Pull) => "-/merge_requests",
        (true, _, ForgeItem::Issue) => "-/issues",
        (false, true, ForgeItem::Pull) => "pull",
        _ => kind.path(),
    };
    item_page(raw, kind, num, path)
}

fn diff_page(page: &str) -> String {
    let clean = clean_url(page);
    let lower = clean.to_ascii_lowercase();
    let Some((_, _, rest)) = item_number(&lower, &PULL_SEGMENTS) else {
        return page.to_owned();
    };
    let pull = &clean[..clean.len() - rest.len()];
    let tab = if pull.contains("/merge_requests/") {
        "diffs"
    } else {
        "files"
    };
    format!("{pull}/{tab}")
}

/// Browser URL for issue or PR `num`: maps Anvil API and loopback URLs onto the Anvil UI, honouring `base`.
#[must_use]
pub fn forge_item_url(kind: ForgeItem, repo: &str, num: u64, link: ForgeLink<'_>) -> String {
    if num == 0 {
        return String::new();
    }
    if kind == ForgeItem::Diff {
        return diff_page(&forge_item_url(ForgeItem::Pull, repo, num, link));
    }
    let raw = link.url.trim();
    let http = strip_scheme(raw).is_some();
    let base = link.base.trim().trim_end_matches('/');
    let has_base = strip_scheme(base).is_some();
    let provider = link.provider.trim().to_ascii_lowercase();
    let host = host_of(raw);
    let api = raw.contains(ANVIL_API_PATH) || has_port(raw, ANVIL_API_PORT);
    let anvil = provider == "anvil" || (provider.is_empty() && (api || has_port(raw, ANVIL_UI_PORT)));
    if !anvil {
        return if http {
            other_forge(raw, kind, num, &provider, host)
        } else {
            String::new()
        };
    }
    let remote = !host.is_empty() && !loopback(host);
    if !has_base && http && !api && remote {
        return item_page(raw, kind, num, kind.path());
    }
    let name = repo_segment(raw, ANVIL_API_PATH)
        .or_else(|| repo_segment(raw, &format!(":{ANVIL_UI_PORT}/")))
        .or_else(|| filled(link.slug.rsplit('/').next()).map(str::to_owned))
        .unwrap_or_else(|| repo.to_owned());
    if name.is_empty() {
        return String::new();
    }
    let page = filled(Some(link.page_host.trim())).unwrap_or("localhost");
    let origin = match if remote { host } else { page } {
        _ if has_base => base.to_owned(),
        host if host.contains(':') && !host.starts_with('[') => format!("https://[{host}]:{ANVIL_UI_PORT}"),
        host => format!("https://{host}:{ANVIL_UI_PORT}"),
    };
    format!("{origin}/{}/{}/{num}", encode(&name), kind.path())
}

/// [`forge_item_url`] for a repo on the board, falling back to the queued PR's URL, then the repo's `web_url`.
#[must_use]
pub fn board_item_url(
    s: &BoardSnapshot,
    kind: ForgeItem,
    repo: &str,
    num: u64,
    url: Option<&str>,
    base: &str,
    page_host: &str,
) -> String {
    let status = super::fleet::repos(s).find(|r| r.name == repo);
    let queued = || {
        let mut rows = s.queue.iter().filter(|_| kind != ForgeItem::Issue);
        rows.find(|q| q.repo == repo && q.pr_number == Some(num))?
            .pr_url
            .as_deref()
    };
    let filled = |u: &&str| !u.trim().is_empty();
    let url = url
        .filter(filled)
        .or_else(queued)
        .filter(filled)
        .or_else(|| status.map(|r| r.web_url.as_str()))
        .unwrap_or_default();
    forge_item_url(
        kind,
        repo,
        num,
        ForgeLink {
            url,
            provider: status.map_or("", |r| r.provider.as_str()),
            slug: status.map_or("", |r| r.slug.as_str()),
            base,
            page_host,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn url(kind: ForgeItem, repo: &str, n: u64, link: ForgeLink<'_>) -> String {
        forge_item_url(kind, repo, n, link)
    }

    const API: &str = "http://127.0.0.1:7781/api/v1/repos/drover-ui/pulls/14";

    #[test]
    fn diff_links_open_the_files_tab_of_each_forge() {
        let link = |url, provider| ForgeLink {
            url,
            provider,
            page_host: "mini.tail.ts.net",
            ..ForgeLink::default()
        };
        for (raw, provider, want) in [
            (API, "", "https://mini.tail.ts.net:3443/drover-ui/pulls/14/files"),
            ("", "anvil", "https://mini.tail.ts.net:3443/drover-ui/pulls/14/files"),
            (
                "https://github.com/o/r/pull/14/commits?w=1#top",
                "",
                "https://github.com/o/r/pull/14/files",
            ),
            (
                "https://gitlab.com/o/r",
                "",
                "https://gitlab.com/o/r/-/merge_requests/14/diffs",
            ),
            ("", "", ""),
        ] {
            assert_eq!(
                url(ForgeItem::Diff, "drover-ui", 14, link(raw, provider)),
                want,
                "{raw}"
            );
        }
        assert_eq!(url(ForgeItem::Diff, "drover-ui", 0, link(API, "")), "");
    }

    #[test]
    fn board_links_prefer_the_queued_pull_request_url() -> Result<(), serde_json::Error> {
        let s: BoardSnapshot = serde_json::from_value(serde_json::json!({
            "fetched_at": 1,
            "queue": [{"repo": "atlas", "issue": 7, "stage": "review", "pr_number": 14,
                "pr_url": "https://github.com/o/atlas/pull/14"}]
        }))?;
        let link = |kind, num, url| board_item_url(&s, kind, "atlas", num, url, "", "");
        assert_eq!(
            link(ForgeItem::Diff, 14, None),
            "https://github.com/o/atlas/pull/14/files"
        );
        assert_eq!(
            link(ForgeItem::Pull, 14, Some(" ")),
            "https://github.com/o/atlas/pull/14"
        );
        assert_eq!(link(ForgeItem::Diff, 15, None), "");
        assert_eq!(link(ForgeItem::Issue, 14, None), "");
        Ok(())
    }

    #[test]
    fn anvil_api_urls_map_onto_the_anvil_ui() {
        let remote = ForgeLink {
            url: API,
            page_host: "mini.tail.ts.net",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Pull, "drover-ui", 14, remote),
            "https://mini.tail.ts.net:3443/drover-ui/pulls/14"
        );
        let lan = ForgeLink {
            url: "http://forge.lan:7781/api/v1/repos/drover-ui/issues/10",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Issue, "drover-ui", 10, lan),
            "https://forge.lan:3443/drover-ui/issues/10"
        );
        let proxied = ForgeLink {
            url: "https://mini.tail.ts.net:3443/api/v1/repos/drover-ui/pulls/15",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Pull, "drover-ui", 15, proxied),
            "https://mini.tail.ts.net:3443/drover-ui/pulls/15"
        );
    }

    #[test]
    fn anvil_repos_without_urls_use_slug_repo_and_page_host() {
        let slug = ForgeLink {
            provider: "anvil",
            slug: "owner/drover",
            page_host: "h",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "x", 2, slug), "https://h:3443/drover/pulls/2");
        let bare = ForgeLink {
            provider: "anvil",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "x", 2, bare), "https://localhost:3443/x/pulls/2");
        let spaced = ForgeLink {
            provider: "anvil",
            page_host: "h",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "a b", 3, spaced), "https://h:3443/a%20b/pulls/3");
        assert_eq!(url(ForgeItem::Pull, "r", 0, bare), "");
    }

    #[test]
    fn the_anvil_ui_override_replaces_the_origin() {
        let link = ForgeLink {
            url: API,
            base: "https://forge.example:3443/",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Pull, "r", 3, link),
            "https://forge.example:3443/drover-ui/pulls/3"
        );
    }

    #[test]
    fn resolved_and_other_forge_urls_pass_through() {
        let ui = ForgeLink {
            url: "https://mini:3443/r/issues/3",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Issue, "r", 3, ui), "https://mini:3443/r/issues/3");
        let gh = ForgeLink {
            url: "https://github.com/o/r/pull/3",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "r", 3, gh), "https://github.com/o/r/pull/3");
        let gh_repo = ForgeLink {
            url: "https://github.com/o/r",
            provider: "github",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "r", 4, gh_repo), "https://github.com/o/r/pull/4");
        let gl = ForgeLink {
            url: "https://gitlab.com/o/r/-/issues/2",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Pull, "r", 5, gl),
            "https://gitlab.com/o/r/-/merge_requests/5"
        );
        let proxied = ForgeLink {
            url: "https://forge.example/anvil/r",
            provider: "anvil",
            ..ForgeLink::default()
        };
        assert_eq!(
            url(ForgeItem::Issue, "r", 6, proxied),
            "https://forge.example/anvil/r/issues/6"
        );
        let script = ForgeLink {
            url: "javascript:alert(1)",
            ..ForgeLink::default()
        };
        assert_eq!(url(ForgeItem::Pull, "r", 3, script), "");
    }

    #[test]
    fn board_links_fall_back_to_the_repo_web_url() -> Result<(), serde_json::Error> {
        let s: BoardSnapshot = serde_json::from_value(serde_json::json!({
            "status": {"repos": [{"name": "atlas", "provider": "anvil", "slug": "o/atlas", "web_url": "http://127.0.0.1:7781/api/v1/repos/atlas"}]}
        }))?;
        assert_eq!(
            board_item_url(&s, ForgeItem::Pull, "atlas", 14, Some(API), "", "phone.lan"),
            "https://phone.lan:3443/drover-ui/pulls/14"
        );
        assert_eq!(
            board_item_url(&s, ForgeItem::Issue, "atlas", 9, None, "", "phone.lan"),
            "https://phone.lan:3443/atlas/issues/9"
        );
        Ok(())
    }
}
