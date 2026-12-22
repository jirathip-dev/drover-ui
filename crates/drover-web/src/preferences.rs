#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Queue,
    Events,
    Lanes,
    Jobs,
}
impl Tab {
    pub const ALL: [Self; 4] = [Self::Queue, Self::Events, Self::Lanes, Self::Jobs];
    pub fn select(value: &str) -> Self {
        match value.trim_start_matches('#') {
            "events" => Self::Events,
            "lanes" => Self::Lanes,
            "ops" | "jobs" => Self::Jobs,
            _ => Self::Queue,
        }
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
            Self::Jobs => "jobs",
        }
    }
    pub const fn title(self) -> &'static str {
        match self {
            Self::Queue => "Queue",
            Self::Events => "Events",
            Self::Lanes => "Lanes",
            Self::Jobs => "Ops",
        }
    }
}

pub fn scheme(value: &str) -> &'static str {
    if value.is_empty() || value == "system" {
        "system"
    } else if value == "paper" || value.ends_with("light") {
        "clean-light"
    } else {
        "clean-dark"
    }
}
pub fn hours(value: &str) -> u64 {
    match value {
        "72" => 72,
        "168" => 168,
        _ => 24,
    }
}

pub(crate) fn safe_link(raw: &str) -> Option<String> {
    let host = raw
        .strip_prefix("https://")
        .or_else(|| raw.strip_prefix("http://"))?
        .split('/')
        .next()?;
    if host.is_empty()
        || host.contains(['@', '\\', '#', '?'])
        || raw.chars().any(|c| c.is_control() || c.is_whitespace())
    {
        return None;
    }
    Some(raw.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_and_routes() {
        for t in Tab::ALL {
            assert_eq!(Tab::select(t.id()), t);
            assert!(matches!(t.title(), "Queue" | "Events" | "Lanes" | "Ops"));
        }
        assert_eq!(Tab::select("#ops"), Tab::Jobs);
        assert_eq!(Tab::select("scene"), Tab::Queue);
        assert_eq!(scheme("github-dark"), "clean-dark");
        assert_eq!(scheme("paper"), "clean-light");
        assert_eq!(scheme(""), "system");
        assert_eq!(hours("168"), 168);
        assert_eq!(hours("1"), 24);
    }
    #[test]
    fn links_are_data() {
        for s in [
            "javascript:alert(1)",
            "data:text/html,foo",
            "//example.org",
            "https://user@example.org",
            "https:///path",
            "http://a\nx",
        ] {
            assert!(safe_link(s).is_none());
        }
        assert_eq!(
            safe_link("https://example.org/t/7").as_deref(),
            Some("https://example.org/t/7")
        );
    }
}
