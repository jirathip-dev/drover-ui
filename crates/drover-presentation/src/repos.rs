use std::collections::BTreeSet;

use drover_protocol::{BoardSnapshot, LaneInfo, RepoStatus};

use super::fleet;

pub const ACTIVE_REPOS: &str = "Active repos";
pub const ALL_REPOS: &str = "All repos";

/// Which repositories the board shows. A fresh board starts on the active ones.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub enum RepoFilter {
    #[default]
    Active,
    All,
    One(String),
}

impl RepoFilter {
    /// The single selected repository, or `None` while several are shown.
    #[must_use]
    pub fn repo(&self) -> Option<&str> {
        match self {
            Self::One(name) => Some(name),
            Self::Active | Self::All => None,
        }
    }

    #[must_use]
    pub fn label(&self) -> &str {
        match self {
            Self::Active => ACTIVE_REPOS,
            Self::All => ALL_REPOS,
            Self::One(name) => name,
        }
    }

    /// What a fleet action covers. Hiding paused repositories never narrows it.
    #[must_use]
    pub fn action_scope(&self) -> &str {
        self.repo().unwrap_or(ALL_REPOS)
    }

    #[must_use]
    pub fn view(&self, s: &BoardSnapshot) -> RepoView {
        RepoView::new(self, fleet::repos(s), &s.lanes)
    }
}

/// An unpaused repository is active even when idle. A paused one is active only while a lane is live.
#[must_use]
pub fn is_active(r: &RepoStatus, lanes: &[LaneInfo]) -> bool {
    !r.paused || lanes.iter().any(|l| l.repo.as_ref() == Some(&r.name) && l.is_live())
}

/// A filter resolved against one snapshot. The default shows every repository.
#[derive(Debug, Clone, Default, PartialEq, Eq, Hash)]
pub struct RepoView {
    repo: Option<String>,
    hidden: BTreeSet<String>,
    none_active: bool,
}

impl RepoView {
    #[must_use]
    pub fn new<'a>(filter: &RepoFilter, repos: impl IntoIterator<Item = &'a RepoStatus>, lanes: &[LaneInfo]) -> Self {
        if *filter != RepoFilter::Active {
            return Self {
                repo: filter.repo().map(str::to_owned),
                ..Self::default()
            };
        }
        let (active, paused): (Vec<_>, Vec<_>) = repos.into_iter().partition(|r| is_active(r, lanes));
        Self {
            repo: None,
            none_active: active.is_empty() && !paused.is_empty(),
            hidden: paused.into_iter().map(|r| r.name.clone()).collect(),
        }
    }

    #[must_use]
    pub fn repo(&self) -> Option<&str> {
        self.repo.as_deref()
    }

    /// Names outside the repository list, such as fleet-wide events, are hidden only by a single repository.
    #[must_use]
    pub fn shows(&self, repo: &str) -> bool {
        self.repo
            .as_ref()
            .map_or_else(|| !self.hidden.contains(repo), |only| only == repo)
    }

    /// Whether no repository is left out, so the rows are the whole fleet's.
    #[must_use]
    pub fn shows_all(&self) -> bool {
        self.repo.is_none() && !self.hides_paused()
    }

    /// Whether paused repositories are left out, which the server cannot do for a client.
    #[must_use]
    pub fn hides_paused(&self) -> bool {
        !self.hidden.is_empty()
    }

    /// Whether every listed repository is hidden, so the notice stands in for the empty list.
    #[must_use]
    pub fn none_active(&self) -> bool {
        self.none_active
    }

    #[must_use]
    pub fn notice(&self) -> Option<HiddenRepos> {
        let count = match self.hidden.len() {
            0 => return None,
            1 => "1 paused repo hidden".to_owned(),
            n => format!("{n} paused repos hidden"),
        };
        Some(HiddenRepos {
            text: if self.none_active {
                format!("No active repos · {count}")
            } else {
                count
            },
            action: "Show all".to_owned(),
            none_active: self.none_active,
        })
    }
}

/// Says how many paused repositories are hidden. `action` switches to [`RepoFilter::All`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HiddenRepos {
    pub text: String,
    pub action: String,
    pub none_active: bool,
}

#[cfg(test)]
mod tests {
    use super::super::work;
    use super::*;
    use drover_protocol::{AskRecord, IssueStage, QueueEntry, StatusSnapshot};

    fn repo(name: &str, paused: bool) -> RepoStatus {
        RepoStatus {
            name: name.into(),
            provider: String::new(),
            slug: String::new(),
            integration: String::new(),
            paused,
            auto_recovery: false,
            recovery_active: false,
            in_flight: 0,
            effective_cap: 0,
            configured_cap: 0,
            queued: 0,
            open_asks: 0,
            web_url: String::new(),
            max_rounds: 0,
            heavy: false,
            external_prs: vec![],
        }
    }

    fn lane(repo: &str, state: &str) -> LaneInfo {
        LaneInfo {
            repo: Some(repo.into()),
            state: state.into(),
            ..LaneInfo::default()
        }
    }

    fn board(repos: Vec<RepoStatus>) -> BoardSnapshot {
        BoardSnapshot {
            status: Some(StatusSnapshot {
                repos,
                ..StatusSnapshot::default()
            }),
            ..BoardSnapshot::default()
        }
    }

    fn shown(filter: &RepoFilter, s: &BoardSnapshot) -> Vec<String> {
        let view = filter.view(s);
        let names = fleet::repos(s).map(|r| r.name.clone());
        names.filter(|name| view.shows(name)).collect()
    }

    #[test]
    fn a_fresh_filter_shows_active_repos() {
        assert_eq!(RepoFilter::default(), RepoFilter::Active);
        assert_eq!(RepoFilter::default().label(), "Active repos");
    }

    #[test]
    fn an_unpaused_repo_without_work_is_active() {
        let s = board(vec![repo("idle", false), repo("off", true)]);
        assert_eq!(shown(&RepoFilter::Active, &s), ["idle"]);
        assert_eq!(shown(&RepoFilter::All, &s), ["idle", "off"]);
        assert_eq!(shown(&RepoFilter::One("off".into()), &s), ["off"]);
    }

    #[test]
    fn a_paused_repo_is_active_until_its_last_lane_ends() {
        let mut s = board(vec![repo("app", false), repo("off", true)]);
        for state in [
            "starting",
            "running",
            "working",
            "blocked",
            "waiting-approval",
            "rate-limited",
        ] {
            s.lanes = vec![lane("off", "exited"), lane("off", state)];
            assert_eq!(shown(&RepoFilter::Active, &s), ["app", "off"], "{state}");
            assert_eq!(RepoFilter::Active.view(&s).notice(), None);
        }
        s.lanes = vec![lane("off", "exited"), lane("app", "running")];
        assert_eq!(shown(&RepoFilter::Active, &s), ["app"]);
    }

    #[test]
    fn a_paused_repo_with_only_queued_work_is_not_active() {
        let mut off = repo("off", true);
        off.queued = 3;
        off.open_asks = 1;
        let mut s = board(vec![repo("app", false), off]);
        s.queue.push(QueueEntry {
            repo: "off".into(),
            issue: 1,
            stage: IssueStage::Queued,
            pr_number: Some(2),
            ..QueueEntry::default()
        });
        assert!(fleet::repos(&s).any(|r| r.name == "off" && fleet::has_work(&s, r)));
        assert_eq!(shown(&RepoFilter::Active, &s), ["app"]);
    }

    #[test]
    fn rows_of_a_paused_repo_kept_by_a_live_lane_say_so() {
        let mut s = board(vec![repo("app", false), repo("off", true)]);
        s.lanes = vec![lane("off", "running"), lane("app", "running")];
        let mark = |row: &fleet::LaneRow| row.details.iter().any(|field| field.label == "Repo paused");
        let rows: Vec<_> = s.lanes.iter().map(|l| mark(&fleet::lane_row(&s, l, true))).collect();
        assert_eq!(rows, [true, false]);
        for (name, waiting, want) in [
            ("off", None, Some("Repo paused")),
            ("off", Some("no slot"), Some("Repo paused · no slot")),
            ("off", Some("repo paused"), Some("repo paused")),
            ("app", None, None),
        ] {
            let q = QueueEntry {
                repo: name.into(),
                issue: 1,
                waiting: waiting.map(str::to_owned),
                ..QueueEntry::default()
            };
            assert_eq!(work::queue_status(&s, &q, false, true).reason.as_deref(), want);
        }
    }

    #[test]
    fn pausing_hides_a_repo_and_resuming_brings_it_back() {
        for (paused, want) in [(true, vec!["app"]), (false, vec!["app", "off"])] {
            let s = board(vec![repo("app", false), repo("off", paused)]);
            assert_eq!(shown(&RepoFilter::Active, &s), want);
        }
    }

    #[test]
    fn unlisted_names_stay_visible_unless_one_repo_is_selected() {
        let s = board(vec![repo("app", false), repo("off", true)]);
        for name in ["", "retired"] {
            assert!(RepoFilter::Active.view(&s).shows(name));
            assert!(RepoFilter::All.view(&s).shows(name));
            assert!(!RepoFilter::One("app".into()).view(&s).shows(name));
        }
        assert!(RepoFilter::Active.view(&BoardSnapshot::default()).shows("app"));
    }

    #[test]
    fn the_notice_counts_hidden_repos_only_in_the_active_view() {
        let note = |filter: &RepoFilter, s: &BoardSnapshot| filter.view(s).notice().map(|n| (n.text, n.none_active));
        let one = board(vec![repo("app", false), repo("off", true)]);
        assert_eq!(
            note(&RepoFilter::Active, &one),
            Some(("1 paused repo hidden".into(), false))
        );
        let two = board(vec![repo("app", false), repo("off", true), repo("old", true)]);
        assert_eq!(
            note(&RepoFilter::Active, &two),
            Some(("2 paused repos hidden".into(), false))
        );
        for filter in [RepoFilter::All, RepoFilter::One("off".into())] {
            assert_eq!(note(&filter, &two), None);
        }
    }

    #[test]
    fn a_fleet_without_active_repos_offers_all_of_them() {
        let s = board(vec![repo("off", true), repo("old", true)]);
        let view = RepoFilter::Active.view(&s);
        assert!(view.none_active());
        let notice = view.notice();
        assert_eq!(
            notice.as_ref().map(|n| (n.text.as_str(), n.action.as_str())),
            Some(("No active repos · 2 paused repos hidden", "Show all"))
        );
        assert!(!RepoFilter::All.view(&s).none_active());
        assert!(!RepoFilter::Active.view(&board(vec![])).none_active());
    }

    #[test]
    fn asks_on_hidden_repos_are_still_counted() {
        let mut s = board(vec![repo("app", false), repo("off", true)]);
        s.asks.push(AskRecord {
            id: "a1".into(),
            repo: "off".into(),
            issue: Some(1),
            kind: "question".into(),
            question: "Ship it?".into(),
            options: vec![],
            status: "open".into(),
            answer: None,
            answered_by: None,
            created_at: 1,
            answered_at: None,
            images: vec![],
        });
        assert!(!RepoFilter::Active.view(&s).shows("off"));
        assert_eq!(fleet::summary(&s).get(1), Some(&1));
    }

    #[test]
    fn only_one_repo_narrows_an_action() {
        let one = RepoFilter::One("app".into());
        assert_eq!(
            (one.repo(), one.action_scope(), one.label()),
            (Some("app"), "app", "app")
        );
        for filter in [RepoFilter::Active, RepoFilter::All] {
            assert_eq!((filter.repo(), filter.action_scope()), (None, "All repos"));
        }
    }
}
