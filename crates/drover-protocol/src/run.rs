use crate::LaneInfo;

/// Whether the bound run has been seen, has left the lane list, or lost its name to another run.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum RunPhase {
    #[default]
    Unseen,
    Seen,
    Missing,
    Replaced,
}

/// The lane run a viewer or control is bound to, followed across its own state changes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RunBinding {
    pub name: String,
    pub repo: Option<String>,
    pub issue: Option<u64>,
    pub role: Option<String>,
    pub cwd: String,
    pub state: String,
    pub since: Option<i64>,
    pub ended: bool,
    pub phase: RunPhase,
    pub confirmed: Option<i64>,
}

fn running(lane: &LaneInfo) -> bool {
    lane.is_live() && lane.exit.is_none()
}

fn differs<T: PartialEq + ?Sized>(a: Option<&T>, b: Option<&T>) -> bool {
    a.zip(b).is_some_and(|(x, y)| x != y)
}

impl RunBinding {
    /// Binds to the run currently named `name` in `lanes`.
    #[must_use]
    pub fn bind(lanes: &[LaneInfo], name: &str) -> Self {
        let mut run = Self {
            name: name.to_owned(),
            ..Self::default()
        };
        run.observe(lanes);
        run
    }

    /// Binds to `lane` as it appeared in the snapshot the user acted on.
    #[must_use]
    pub fn of(lane: &LaneInfo) -> Self {
        Self::bind(std::slice::from_ref(lane), &lane.name)
    }

    /// True when `lane` carries the same name but is a different run than the bound one.
    #[must_use]
    pub fn restarted(&self, lane: &LaneInfo) -> bool {
        match self.phase {
            RunPhase::Unseen => return false,
            RunPhase::Missing | RunPhase::Replaced => return true,
            RunPhase::Seen => {}
        }
        differs(self.repo.as_ref(), lane.repo.as_ref())
            || differs(self.issue.as_ref(), lane.issue.as_ref())
            || differs(self.role.as_ref(), lane.role.as_ref())
            || (!self.cwd.is_empty() && !lane.cwd.is_empty() && self.cwd != lane.cwd)
            || (self.ended && running(lane))
            || (differs(self.since.as_ref(), lane.since.as_ref())
                && (lane.state == self.state || lane.state == "starting"))
    }

    /// Follows the bound run into a newer snapshot, marking it replaced once another run owns the name.
    pub fn observe(&mut self, lanes: &[LaneInfo]) {
        if self.replaced() {
            return;
        }
        let Some(lane) = lanes.iter().find(|l| l.name == self.name) else {
            if self.phase == RunPhase::Seen {
                self.phase = RunPhase::Missing;
            }
            return;
        };
        if self.restarted(lane) {
            self.phase = RunPhase::Replaced;
            return;
        }
        self.repo.clone_from(&lane.repo);
        self.issue = lane.issue;
        self.role.clone_from(&lane.role);
        self.cwd.clone_from(&lane.cwd);
        self.state.clone_from(&lane.state);
        self.since = lane.since;
        self.ended = !running(lane);
        if self.phase == RunPhase::Unseen {
            self.confirmed = lane.since;
        }
        self.phase = RunPhase::Seen;
    }

    /// True when the bound run changed state since the user last confirmed it, so its output may belong to another run.
    #[must_use]
    pub fn unconfirmed(&self) -> bool {
        self.phase == RunPhase::Seen && self.confirmed != self.since
    }

    /// Notice shown instead of sending stop or kill while [`Self::unconfirmed`] holds.
    #[must_use]
    pub fn unconfirmed_notice(&self) -> Option<String> {
        self.unconfirmed().then(|| {
            format!(
                "{} is now {}; it may be a different run. Check the reloaded output and try again.",
                self.name, self.state
            )
        })
    }

    /// Records that the user has seen the run in its current state.
    pub fn acknowledge(&mut self) {
        self.confirmed = self.since;
    }

    /// True once another run has taken the bound name.
    #[must_use]
    pub fn replaced(&self) -> bool {
        self.phase == RunPhase::Replaced
    }

    /// The bound run in `lanes`, or `None` when it is gone or replaced.
    #[must_use]
    pub fn current<'a>(&self, lanes: &'a [LaneInfo]) -> Option<&'a LaneInfo> {
        if self.replaced() {
            return None;
        }
        lanes.iter().find(|l| l.name == self.name && !self.restarted(l))
    }

    /// True when another run owns the name in `lanes`.
    #[must_use]
    pub fn replaced_in(&self, lanes: &[LaneInfo]) -> bool {
        self.replaced() || lanes.iter().any(|l| l.name == self.name && self.restarted(l))
    }

    /// True when the bound run is still running in `lanes` and may receive stop or kill.
    #[must_use]
    pub fn controllable(&self, lanes: &[LaneInfo]) -> bool {
        self.current(lanes).is_some_and(running)
    }

    /// True when `lanes` still shows the bound run running exactly as last observed, so stop or kill cannot reach a successor.
    #[must_use]
    pub fn controllable_as_seen(&self, lanes: &[LaneInfo]) -> bool {
        let mut now = self.clone();
        now.observe(lanes);
        !self.unconfirmed() && now.controllable(lanes) && !differs(self.since.as_ref(), now.since.as_ref())
    }
}

/// Poll gate for a followed transcript: fetch while the run is running, then once more after it ends.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TailFollow {
    settled: bool,
}

impl TailFollow {
    /// True when a following viewer should fetch on this tick; paused viewers and replaced runs never fetch.
    pub fn tick(&mut self, run: &RunBinding, lanes: &[LaneInfo], following: bool) -> bool {
        if !following || self.settled {
            return false;
        }
        if run.controllable(lanes) {
            return true;
        }
        self.settled = run.current(lanes).is_some();
        self.settled
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lane(state: &str, since: i64) -> LaneInfo {
        LaneInfo {
            name: "drv-1".into(),
            repo: Some("app".into()),
            issue: Some(7),
            role: Some("impl".into()),
            cwd: "/w/app-7".into(),
            state: state.into(),
            since: Some(since),
            ..LaneInfo::default()
        }
    }

    #[test]
    fn completion_keeps_the_same_run() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        let done = [LaneInfo {
            exit: Some(0),
            ..lane("done", 160)
        }];
        run.observe(&done);
        assert!(!run.replaced());
        assert!(!run.replaced_in(&done));
        assert_eq!(run.current(&done).map(|l| l.state.as_str()), Some("done"));
        assert!(!run.controllable(&done));
    }

    #[test]
    fn live_state_changes_keep_the_same_run() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        for (state, since) in [("blocked", 120), ("running", 140), ("waiting-approval", 150)] {
            let lanes = [lane(state, since)];
            run.observe(&lanes);
            assert!(run.controllable(&lanes), "{state}");
        }
    }

    #[test]
    fn a_new_run_after_completion_is_a_replacement() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        run.observe(&[lane("done", 160)]);
        let next = [lane("running", 200)];
        assert!(run.replaced_in(&next));
        assert_eq!(run.current(&next), None);
        run.observe(&next);
        assert!(run.replaced());
        run.observe(&[lane("done", 260)]);
        assert!(run.replaced(), "a replacement never reverts");
    }

    #[test]
    fn a_run_that_disappears_and_returns_is_a_replacement() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        run.observe(&[]);
        assert_eq!(run.phase, RunPhase::Missing);
        run.observe(&[lane("running", 100)]);
        assert!(run.replaced());
    }

    #[test]
    fn a_different_role_or_issue_is_a_replacement() {
        let run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        let review = LaneInfo {
            role: Some("review".into()),
            ..lane("running", 100)
        };
        assert!(run.replaced_in(&[review]));
        let other = LaneInfo {
            issue: Some(8),
            ..lane("running", 100)
        };
        assert!(!run.controllable(&[other]));
    }

    #[test]
    fn a_different_folder_is_a_replacement_only_when_both_are_known() {
        let at = |cwd: &str| LaneInfo {
            cwd: cwd.into(),
            ..lane("running", 100)
        };
        for (bound, seen, replaced) in [
            ("/w/a", "/w/b", true),
            ("/w/a", "/w/a", false),
            ("", "/w/a", false),
            ("/w/a", "", false),
        ] {
            let run = RunBinding::bind(&[at(bound)], "drv-1");
            assert_eq!(run.replaced_in(&[at(seen)]), replaced, "{bound} {seen}");
        }
    }

    #[test]
    fn a_stale_snapshot_binding_rejects_a_replacement_during_refresh() {
        let seen = lane("running", 100);
        let mut run = RunBinding::of(&seen);
        run.observe(&[lane("done", 130)]);
        assert!(!run.controllable(&[lane("running", 190)]));
        let mut fresh = RunBinding::of(&LaneInfo {
            exit: Some(1),
            ..lane("exited", 130)
        });
        fresh.observe(&[lane("running", 190)]);
        assert!(fresh.replaced());
    }

    #[test]
    fn a_missed_completion_and_restart_is_a_replacement() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        let restarted = [lane("running", 200)];
        assert!(run.replaced_in(&restarted));
        assert!(!run.controllable_as_seen(&restarted));
        run.observe(&[lane("starting", 210)]);
        assert!(run.replaced());
    }

    #[test]
    fn control_preflight_rejects_any_unseen_change_but_accepts_the_same_run() {
        let run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        assert!(run.controllable_as_seen(&[lane("running", 100)]));
        assert!(!run.controllable_as_seen(&[lane("blocked", 150)]));
        let mut followed = run.clone();
        followed.observe(&[lane("blocked", 150)]);
        assert!(followed.controllable(&[lane("blocked", 150)]));
        assert!(!followed.controllable_as_seen(&[lane("blocked", 150)]));
        assert!(followed.unconfirmed_notice().is_some_and(|n| n.contains("blocked")));
        followed.acknowledge();
        assert_eq!(followed.unconfirmed_notice(), None);
        assert!(followed.controllable_as_seen(&[lane("blocked", 150)]));
        assert!(!followed.controllable_as_seen(&[lane("blocked", 220)]));
    }

    #[test]
    fn a_completed_run_that_returns_to_running_is_a_replacement_even_at_the_same_time() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        run.observe(&[lane("done", 160)]);
        let back = [lane("running", 160)];
        assert!(run.replaced_in(&back));
        assert!(!run.controllable_as_seen(&back));
        run.observe(&back);
        assert!(run.replaced());
    }

    #[test]
    fn a_followed_state_change_needs_renewed_confirmation_before_control() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        let moved = [lane("waiting-approval", 150)];
        run.observe(&moved);
        assert!(!run.replaced());
        assert!(run.unconfirmed());
        assert!(!run.controllable_as_seen(&moved));
        run.acknowledge();
        assert!(run.controllable_as_seen(&moved));
    }

    #[test]
    fn a_followed_tail_fetches_once_after_the_run_ends() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        let mut follow = TailFollow::default();
        assert!(follow.tick(&run, &[lane("running", 100)], true));
        let done = [LaneInfo {
            exit: Some(0),
            ..lane("done", 160)
        }];
        run.observe(&done);
        assert!(!follow.tick(&run, &done, false), "paused scrollback stays put");
        assert!(follow.tick(&run, &done, true));
        assert!(!follow.tick(&run, &done, true));
    }

    #[test]
    fn a_followed_tail_never_fetches_a_replacement() {
        let mut run = RunBinding::bind(&[lane("running", 100)], "drv-1");
        run.observe(&[lane("done", 160)]);
        let next = [lane("running", 200)];
        run.observe(&next);
        let mut follow = TailFollow::default();
        assert!(!follow.tick(&run, &next, true));
        assert!(!follow.tick(&run, &[], true));
    }

    #[test]
    fn binding_an_absent_lane_follows_its_first_appearance() {
        let mut run = RunBinding::bind(&[], "drv-1");
        assert_eq!(run.phase, RunPhase::Unseen);
        let lanes = [lane("starting", 100)];
        run.observe(&lanes);
        assert!(run.controllable(&lanes));
    }
}
