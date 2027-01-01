use std::sync::Arc;

use drover_client::RepoStatus;
use drover_presentation::repos::{HiddenRepos, RepoFilter, RepoView};

use crate::links::lane_infos;
use crate::models::{FfiLaneInfo, FfiRepoStatus};

ffi_remote! {
    /// Which repositories the board shows; see [`RepoFilter`].
    pub enum FfiRepoFilter = RepoFilter {
        Active,
        All,
        One(String),
    }

    /// How many paused repositories are hidden, and the action that shows them; see [`HiddenRepos`].
    pub struct FfiHiddenRepos = HiddenRepos {
        pub text: String,
        pub action: String,
        pub none_active: bool,
    }
}

/// Name of the current choice, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn repo_filter_label(filter: &FfiRepoFilter) -> String {
    filter.label().to_owned()
}

/// What a fleet action covers under this choice, as on Web and desktop.
#[uniffi::export]
#[must_use]
pub fn repo_filter_scope(filter: &FfiRepoFilter) -> String {
    filter.action_scope().to_owned()
}

/// A repository choice resolved against the current repositories and lanes.
#[derive(Debug, PartialEq, Eq, Hash, uniffi::Object)]
#[uniffi::export(Eq, Hash)]
pub struct FfiRepoView(pub(crate) RepoView);

#[uniffi::export]
impl FfiRepoView {
    /// Applies the shared Active rule to `repos` and `lanes`.
    #[uniffi::constructor]
    #[must_use]
    pub fn new(filter: &FfiRepoFilter, repos: Vec<FfiRepoStatus>, lanes: Vec<FfiLaneInfo>) -> Arc<Self> {
        let repos: Vec<_> = repos.into_iter().map(repo_status).collect();
        Arc::new(Self(RepoView::new(filter, &repos, &lane_infos(lanes))))
    }

    /// Whether rows of `repo` are shown. Rows without a repository pass `None`.
    #[must_use]
    pub fn shows(&self, repo: Option<String>) -> bool {
        self.0.shows(&repo.unwrap_or_default())
    }

    /// Whether no repository is left out.
    #[must_use]
    pub fn shows_all(&self) -> bool {
        self.0.shows_all()
    }

    /// The hidden repository line, or `None` when nothing is hidden.
    #[must_use]
    pub fn notice(&self) -> Option<FfiHiddenRepos> {
        self.0.notice()
    }
}

fn repo_status(r: FfiRepoStatus) -> RepoStatus {
    let count = |n: u64| usize::try_from(n).unwrap_or(usize::MAX);
    RepoStatus {
        name: r.name,
        provider: r.provider,
        slug: r.slug,
        integration: r.integration,
        paused: r.paused,
        auto_recovery: r.auto_recovery,
        recovery_active: r.recovery_active,
        in_flight: count(r.in_flight),
        effective_cap: count(r.effective_cap),
        configured_cap: count(r.configured_cap),
        queued: count(r.queued),
        open_asks: count(r.open_asks),
        web_url: r.web_url,
        max_rounds: r.max_rounds,
        heavy: r.heavy,
        external_prs: vec![],
    }
}

#[cfg(test)]
mod tests {
    use drover_client::BoardSnapshot;

    use super::*;

    #[test]
    fn apple_shows_the_same_repos_as_web_and_desktop() -> Result<(), serde_json::Error> {
        let mut s: BoardSnapshot = serde_json::from_str(include_str!("../../../design/board.json"))?;
        for lanes in [s.lanes.clone(), vec![]] {
            s.lanes = lanes;
            for filter in [RepoFilter::Active, RepoFilter::All, RepoFilter::One("beta".into())] {
                let shared = filter.view(&s);
                let repos = s.status.iter().flat_map(|st| st.repos.clone());
                let native = FfiRepoView::new(
                    &filter,
                    repos.map(Into::into).collect(),
                    s.lanes.iter().cloned().map(Into::into).collect(),
                );
                assert_eq!(native.notice(), shared.notice(), "{filter:?}");
                assert_eq!(native.shows_all(), shared.shows_all(), "{filter:?}");
                assert_eq!(native.shows(None), shared.shows(""), "{filter:?}");
                for repo in ["atlas", "beta", "idle", "ledger", "unlisted"] {
                    assert_eq!(native.shows(Some(repo.into())), shared.shows(repo), "{filter:?} {repo}");
                }
            }
        }
        assert!(!FfiRepoView::new(&RepoFilter::Active, vec![], vec![]).0.none_active());
        assert_eq!(repo_filter_label(&RepoFilter::Active), "Active repos");
        assert_eq!(repo_filter_scope(&RepoFilter::Active), "All repos");
        Ok(())
    }
}
