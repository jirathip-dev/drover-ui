use crate::models::FfiLaneInfo;
use drover_client::LaneInfo;
use drover_presentation::forge::{ForgeItem, ForgeLink, forge_item_url};
use drover_presentation::run::{RunBinding, RunPhase};

/// Lane run a Swift view or control is bound to; see [`RunBinding`].
pub type FfiRunBinding = RunBinding;

#[uniffi::remote(Record)]
pub struct FfiRunBinding {
    pub name: String,
    pub repo: Option<String>,
    pub issue: Option<u64>,
    pub role: Option<String>,
    pub cwd: String,
    pub state: String,
    pub since: Option<i64>,
    pub ended: bool,
    pub phase: FfiRunPhase,
    pub confirmed: Option<i64>,
}

/// See [`RunPhase`].
pub type FfiRunPhase = RunPhase;

#[uniffi::remote(Enum)]
pub enum FfiRunPhase {
    Unseen,
    Seen,
    Missing,
    Replaced,
}

fn lane_info(l: FfiLaneInfo) -> LaneInfo {
    LaneInfo {
        name: l.name,
        repo: l.repo,
        issue: l.issue,
        role: l.role,
        state: l.state,
        cwd: l.cwd,
        exit: l.exit,
        since: l.since,
        acp: l.acp,
        model: l.model,
        model_name: l.model_name,
        ..LaneInfo::default()
    }
}

pub(crate) fn lane_infos(lanes: Vec<FfiLaneInfo>) -> Vec<LaneInfo> {
    lanes.into_iter().map(lane_info).collect()
}

/// Binds to `lane` as the user saw it.
#[uniffi::export]
#[must_use]
pub fn run_bind_lane(lane: FfiLaneInfo) -> FfiRunBinding {
    RunBinding::of(&lane_info(lane))
}

/// Follows `run` into a newer lane list, marking it replaced once another run owns the name.
#[uniffi::export]
#[must_use]
pub fn run_observe(mut run: FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> FfiRunBinding {
    run.observe(&lane_infos(lanes));
    run
}

/// The bound run in `lanes`, or `nil` when it is gone or replaced.
#[uniffi::export]
#[must_use]
pub fn run_current(run: &FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> Option<FfiLaneInfo> {
    let infos = lane_infos(lanes.clone());
    let found = run.current(&infos)?;
    let at = infos.iter().position(|l| std::ptr::eq(l, found))?;
    lanes.into_iter().nth(at)
}

/// True when another run owns the bound name in `lanes`.
#[uniffi::export]
#[must_use]
pub fn run_replaced(run: &FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> bool {
    run.replaced_in(&lane_infos(lanes))
}

/// True when `lanes` still shows the bound run running exactly as last observed.
#[uniffi::export]
#[must_use]
pub fn run_controllable_as_seen(run: &FfiRunBinding, lanes: Vec<FfiLaneInfo>) -> bool {
    run.controllable_as_seen(&lane_infos(lanes))
}

/// Notice to show instead of sending stop or kill when the run changed since the user last confirmed it.
#[uniffi::export]
#[must_use]
pub fn run_unconfirmed_notice(run: &FfiRunBinding) -> Option<String> {
    run.unconfirmed_notice()
}

/// Marks the run's current state as seen by the user.
#[uniffi::export]
#[must_use]
pub fn run_acknowledge(mut run: FfiRunBinding) -> FfiRunBinding {
    run.acknowledge();
    run
}

/// Forge item kind for [`forge_url`].
pub type FfiForgeItem = ForgeItem;

#[uniffi::remote(Enum)]
pub enum FfiForgeItem {
    Issue,
    Pull,
    Diff,
}

/// Browser URL for an issue, a PR or its full diff, mapping Anvil API and loopback URLs onto the Anvil UI reachable from `page_host`.
#[uniffi::export]
#[must_use]
#[expect(clippy::too_many_arguments, reason = "flat FFI signature mirrors ForgeLink fields")]
pub fn forge_url(
    kind: FfiForgeItem,
    repo: &str,
    number: u64,
    url: &str,
    provider: &str,
    slug: &str,
    base: &str,
    page_host: &str,
) -> String {
    forge_item_url(
        kind,
        repo,
        number,
        ForgeLink {
            url,
            provider,
            slug,
            base,
            page_host,
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(state: &str, since: i64) -> FfiLaneInfo {
        FfiLaneInfo::from(LaneInfo {
            name: "drv-1".into(),
            role: Some("impl".into()),
            state: state.into(),
            since: Some(since),
            ..LaneInfo::default()
        })
    }

    #[test]
    fn swift_bindings_follow_completion_and_reject_replacement() {
        let run = run_bind_lane(lane("running", 100));
        let done = vec![lane("done", 160)];
        let run = run_observe(run, done.clone());
        assert_eq!(run_current(&run, done.clone()), done.first().cloned());
        assert!(!run_replaced(&run, done));
        let next = vec![lane("running", 200)];
        assert_eq!(run_current(&run, next.clone()), None);
        assert_eq!(run_observe(run, next).phase, FfiRunPhase::Replaced);
    }

    #[test]
    fn swift_bindings_require_renewed_confirmation_after_a_state_change() {
        let run = run_bind_lane(lane("running", 100));
        let moved = vec![lane("blocked", 150)];
        let run = run_observe(run, moved.clone());
        assert!(run_unconfirmed_notice(&run).is_some());
        assert!(!run_controllable_as_seen(&run, moved.clone()));
        let run = run_acknowledge(run);
        assert_eq!(run_unconfirmed_notice(&run), None);
        assert!(run_controllable_as_seen(&run, moved));
    }

    #[test]
    fn every_bound_identity_field_crosses_the_bridge() {
        let base = || LaneInfo {
            name: "drv-1".into(),
            repo: Some("atlas".into()),
            issue: Some(7),
            role: Some("impl".into()),
            state: "running".into(),
            cwd: "/w/7".into(),
            since: Some(100),
            ..LaneInfo::default()
        };
        let bound = run_bind_lane(base().into());
        assert_eq!(bound.name, "drv-1");
        assert!(!run_replaced(&bound, vec![base().into()]));
        assert!(run_controllable_as_seen(&bound, vec![base().into()]));
        let successors: [fn(&mut LaneInfo); 4] = [
            |l| l.repo = Some("ledger".into()),
            |l| l.issue = Some(8),
            |l| l.role = Some("fix".into()),
            |l| l.cwd = "/w/8".into(),
        ];
        for change in successors {
            let mut next = base();
            change(&mut next);
            assert!(run_replaced(&bound, vec![next.into()]));
        }
        let exited = LaneInfo {
            exit: Some(1),
            ..base()
        };
        assert!(!run_controllable_as_seen(&bound, vec![exited.into()]));
    }

    #[test]
    fn forge_url_maps_anvil_api_links_for_remote_devices() {
        assert_eq!(
            forge_url(
                FfiForgeItem::Pull,
                "atlas",
                14,
                "http://127.0.0.1:7781/api/v1/repos/atlas/pulls/14",
                "anvil",
                "",
                "",
                "mini.tail.ts.net",
            ),
            "https://mini.tail.ts.net:3443/atlas/pulls/14"
        );
    }
}
