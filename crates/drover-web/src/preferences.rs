#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Queue,
    Events,
    Lanes,
}
impl Tab {
    pub const ALL: [Self; 3] = [Self::Queue, Self::Events, Self::Lanes];
    pub(crate) fn opens_jobs(value: &str) -> bool {
        matches!(value.trim_start_matches('#'), "jobs" | "ops")
    }
    pub fn select(value: &str) -> Self {
        match value.trim_start_matches('#') {
            "events" => Self::Events,
            "lanes" => Self::Lanes,
            _ => Self::Queue,
        }
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
        }
    }
    pub const fn title(self) -> &'static str {
        match self {
            Self::Queue => "Queue",
            Self::Events => "Events",
            Self::Lanes => "Lanes",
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

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_and_routes() {
        for t in Tab::ALL {
            assert_eq!(Tab::select(t.id()), t);
            assert!(matches!(t.title(), "Queue" | "Events" | "Lanes"));
        }
        assert_eq!(Tab::select("#ops"), Tab::Queue);
        assert!(Tab::opens_jobs("#ops") && Tab::opens_jobs("jobs"));
        assert_eq!(Tab::ALL.len(), 3);
        assert_eq!(Tab::select("scene"), Tab::Queue);
        assert_eq!(scheme("github-dark"), "clean-dark");
        assert_eq!(scheme("paper"), "clean-light");
        assert_eq!(scheme(""), "system");
        assert_eq!(hours("168"), 168);
        assert_eq!(hours("1"), 24);
    }
}
