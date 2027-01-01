#[derive(Debug, Default, Copy, Clone, PartialEq, Eq)]
pub enum Tab {
    #[default]
    Fleet,
    Queue,
    Events,
    Lanes,
}
impl Tab {
    pub const ALL: [Self; 4] = [Self::Fleet, Self::Queue, Self::Events, Self::Lanes];
    pub(crate) fn opens_jobs(value: &str) -> bool {
        matches!(value.trim_start_matches('#'), "jobs" | "ops")
    }
    pub fn select(value: &str) -> Self {
        if Self::opens_jobs(value) {
            return Self::Queue;
        }
        let id = value.trim_start_matches('#');
        Self::ALL.into_iter().find(|tab| tab.id() == id).unwrap_or_default()
    }
    pub const fn id(self) -> &'static str {
        match self {
            Self::Fleet => "fleet",
            Self::Queue => "queue",
            Self::Events => "events",
            Self::Lanes => "lanes",
        }
    }
    pub const fn title(self) -> &'static str {
        match self {
            Self::Fleet => "Fleet",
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
pub(crate) fn snooze_minutes(value: &str) -> u32 {
    value.parse::<u32>().unwrap_or(15).clamp(1, 1440)
}
pub(crate) fn snoozed_until(now: i64, minutes: u32) -> i64 {
    now.saturating_add(i64::from(minutes) * 60).saturating_mul(1000)
}
pub(crate) fn is_snoozed(until: Option<i64>, now: i64) -> bool {
    until.is_some_and(|until| until > now.saturating_mul(1000))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn old_preferences_and_routes() {
        for t in Tab::ALL {
            assert_eq!(Tab::select(t.id()), t);
            assert!(matches!(t.title(), "Fleet" | "Queue" | "Events" | "Lanes"));
        }
        assert_eq!(Tab::select("#ops"), Tab::Queue);
        assert!(Tab::opens_jobs("#ops") && Tab::opens_jobs("jobs"));
        assert_eq!(Tab::select("jobs"), Tab::Queue);
        assert_eq!(Tab::ALL, [Tab::Fleet, Tab::Queue, Tab::Events, Tab::Lanes]);
        assert_eq!([Tab::select("scene"), Tab::select(""), Tab::default()], [Tab::Fleet; 3]);
        assert_eq!(scheme("github-dark"), "clean-dark");
        assert_eq!(scheme("paper"), "clean-light");
        assert_eq!(scheme(""), "system");
        assert_eq!(hours("168"), 168);
        assert_eq!(hours("1"), 24);
    }
}
