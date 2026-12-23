use drover_protocol::state::BoardSnapshot;

const ANVIL_UI_PORT: u16 = 3443;
const ANVIL_API_PORT: u16 = 7781;
const ANVIL_API_PATH: &str = "/api/v1/repos/";

/// Forge item an issue or pull request link points at.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ForgeItem {
    Issue,
    Pull,
}

impl ForgeItem {
    fn path(self) -> &'static str {
        match self {
            Self::Issue => "issues",
            Self::Pull => "pulls",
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
    let lower = raw.get(..8).unwrap_or(raw).to_ascii_lowercase();
    if lower.starts_with("https://") {
        raw.get(8..)
    } else if lower.starts_with("http://") {
        raw.get(7..)
    } else {
        None
    }
}

fn host_of(raw: &str) -> &str {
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
    let octets: Vec<&str> = h.split('.').collect();
    h == "localhost"
        || h == "0.0.0.0"
        || h == "::1"
        || matches!(octets.as_slice(), ["127", rest @ ..] if rest.len() == 3 && rest.iter().all(|o| number(o)))
}

fn domain(host: &str, name: &str) -> bool {
    let h = host.to_ascii_lowercase();
    h == name || h.ends_with(&format!(".{name}"))
}

fn item_number<'a>(raw: &'a str, segments: &[&str]) -> Option<(usize, u64, &'a str)> {
    let mut hits: Vec<(usize, u64, &str)> = segments
        .iter()
        .flat_map(|seg| {
            raw.match_indices(seg).filter_map(move |(at, m)| {
                let tail = &raw[at + m.len()..];
                let digits = tail.bytes().take_while(u8::is_ascii_digit).count();
                let rest = &tail[digits..];
                let n = tail[..digits].parse().ok()?;
                Some((at, n, rest))
            })
        })
        .collect();
    hits.sort_by_key(|h| h.0);
    hits.into_iter().next()
}

fn same_item(raw: &str, kind: ForgeItem, num: u64) -> bool {
    let segments: &[&str] = match kind {
        ForgeItem::Pull => &["/pulls/", "/pull/", "/merge_requests/"],
        ForgeItem::Issue => &["/issues/"],
    };
    item_number(&raw.to_ascii_lowercase(), segments)
        .filter(|(_, _, rest)| matches!(rest.chars().next(), None | Some('/' | '?' | '#')))
        .is_some_and(|(_, n, _)| n == num)
}

fn strip_item_tail(clean: &str) -> &str {
    let lower = clean.to_ascii_lowercase();
    let cut = item_number(&lower, &["/issues/", "/pulls/", "/pull/", "/merge_requests/"])
        .filter(|(_, _, rest)| rest.is_empty() || rest.starts_with('/'))
        .map(|(at, _, _)| at);
    let Some(at) = cut else {
        return clean;
    };
    let head = &clean[..at];
    head.strip_suffix("/-").unwrap_or(head)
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
    let bytes = seg.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        let hex = seg.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok());
        match (byte, hex) {
            (b'%', Some(v)) => {
                out.push(v);
                i += 3;
            }
            (b, _) => {
                out.push(b);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn repo_segment(raw: &str, marker: &str) -> Option<String> {
    let at = raw.find(marker)?;
    let seg = raw[at + marker.len()..].split(['/', '?', '#']).next()?;
    Some(decode(seg)).filter(|s| !s.is_empty())
}

fn other_forge(raw: &str, kind: ForgeItem, num: u64, provider: &str, host: &str) -> String {
    let github = provider == "github" || (provider.is_empty() && domain(host, "github.com"));
    let gitlab = provider == "gitlab"
        || (provider.is_empty()
            && (domain(host, "gitlab.com")
                || host.to_ascii_lowercase().starts_with("gitlab.")
                || raw.to_ascii_lowercase().contains("/merge_requests/")));
    if same_item(raw, kind, num) {
        return raw.to_owned();
    }
    let seg = match (gitlab, github, kind) {
        (true, _, ForgeItem::Pull) => "-/merge_requests",
        (true, _, ForgeItem::Issue) => "-/issues",
        (false, true, ForgeItem::Pull) => "pull",
        _ => kind.path(),
    };
    format!("{}/{seg}/{num}", strip_item_tail(clean_url(raw)))
}

/// Browser URL for issue or PR `num`: maps Anvil API and loopback URLs onto the Anvil UI, honouring `base`.
#[must_use]
pub fn forge_item_url(kind: ForgeItem, repo: &str, num: u64, link: ForgeLink<'_>) -> String {
    if num == 0 {
        return String::new();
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
    if !has_base && http && !api && !host.is_empty() && !loopback(host) {
        if same_item(raw, kind, num) {
            return raw.to_owned();
        }
        return format!("{}/{}/{num}", strip_item_tail(clean_url(raw)), kind.path());
    }
    let name = repo_segment(raw, ANVIL_API_PATH)
        .or_else(|| repo_segment(raw, &format!(":{ANVIL_UI_PORT}/")))
        .or_else(|| {
            link.slug
                .rsplit('/')
                .next()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
        })
        .unwrap_or_else(|| repo.to_owned());
    if name.is_empty() {
        return String::new();
    }
    let path = format!("/{}/{}/{num}", encode(&name), kind.path());
    if has_base {
        return format!("{base}{path}");
    }
    let page = link.page_host.trim();
    let h = if !host.is_empty() && !loopback(host) {
        host
    } else if page.is_empty() {
        "localhost"
    } else {
        page
    };
    let h = if h.contains(':') && !h.starts_with('[') {
        format!("[{h}]")
    } else {
        h.to_owned()
    };
    format!("https://{h}:{ANVIL_UI_PORT}{path}")
}

/// [`forge_item_url`] for a repo on the board, falling back to the repo's `web_url` and provider.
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
    let status = s.status.iter().flat_map(|st| &st.repos).find(|r| r.name == repo);
    let url = url
        .filter(|u| !u.trim().is_empty())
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
