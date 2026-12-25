use super::{Tone, board, filled, number, queue_key, text};
use drover_protocol::{EventRecord, icons::Icon};
use serde_json::Value;

/// One state as a row shows it: a colored icon, and a word only where the icon is not enough.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signal {
    pub icon: Icon,
    pub tone: Tone,
    /// Spoken label and tooltip of the icon. Never empty.
    pub label: String,
    /// Text the row keeps beside its reference, or `None` for a normal state.
    pub word: Option<String>,
}

impl Signal {
    fn new(icon: Icon, label: &str, worded: bool) -> Self {
        Self {
            icon,
            tone: tone(icon),
            label: label.to_owned(),
            word: worded.then(|| label.to_owned()),
        }
    }

    pub(super) fn quiet(icon: Icon, label: &str) -> Self {
        Self::new(icon, label, false)
    }

    pub(super) fn worded(icon: Icon, label: &str) -> Self {
        Self::new(icon, label, true)
    }
}

/// Every state icon has one color, so color is never the only difference between two of them.
#[must_use]
pub const fn tone(icon: Icon) -> Tone {
    match icon {
        Icon::Merge | Icon::Pass | Icon::Tick | Icon::Talk => Tone::Ok,
        Icon::Fail | Icon::Cross => Tone::Bad,
        Icon::Alert => Tone::Need,
        Icon::Code | Icon::Pull => Tone::Blue,
        Icon::Fix => Tone::Pink,
        Icon::Review => Tone::Purple,
        Icon::Setup => Tone::Cyan,
        Icon::Branch | Icon::Jobs => Tone::Accent,
        _ => Tone::Muted,
    }
}

pub(super) const NEEDS_YOU: &str = "Needs you";

/// Icon and label of an issue stage or lane role. An unknown one keeps its own text.
#[must_use]
pub fn stage(name: &str) -> Signal {
    let (icon, label, worded) = match name {
        "impl" | "build" => (Icon::Code, "Building", false),
        "fix" => (Icon::Fix, "Fixing", false),
        "checking" | "check" | "checks" => (Icon::Setup, "Checking", false),
        "review" | "rev" | "reviewer" => (Icon::Review, "In review", false),
        "verify" => (Icon::Review, "Verifying", true),
        "spike" => (Icon::Branch, "Spike", true),
        "design" => (Icon::Branch, "Design", true),
        "arch" | "architect" => (Icon::Branch, "Architect", true),
        "update" => (Icon::Branch, "Updating", true),
        "ready-to-merge" => (Icon::Merge, "Ready to merge", true),
        "merged" => (Icon::Merge, "Merged", false),
        "waiting-ask" => (Icon::Alert, NEEDS_YOU, true),
        "parked" => (Icon::Pause, "Parked", true),
        "queued" => (Icon::Queue, "Queued", false),
        "closed" => (Icon::Check, "Closed", true),
        "job" => (Icon::Jobs, "Job", true),
        _ => return Signal::worded(Icon::Dot, &humanize(name)),
    };
    Signal::new(icon, label, worded)
}

/// The mark of a lane on a widget. It names the kind of work and never a job, a repo or an issue.
#[must_use]
pub fn widget(icon: Icon) -> Signal {
    match icon {
        Icon::Alert => stage("waiting-ask"),
        Icon::Code => stage("impl"),
        Icon::Fix => stage("fix"),
        Icon::Setup => stage("checking"),
        Icon::Review => stage("review"),
        Icon::Merge => stage("ready-to-merge"),
        Icon::Jobs => stage("job"),
        Icon::Pause => Signal::quiet(icon, "Paused"),
        Icon::Cross | Icon::Fail => Signal::quiet(icon, "Failed"),
        _ => Signal::quiet(icon, "Working"),
    }
}

pub(super) fn job(name: &str) -> Signal {
    Signal::worded(Icon::Jobs, &humanize(name))
}

/// Sentence text for a kebab-case name: `pr-body-synced` becomes `PR body synced`.
#[must_use]
pub fn humanize(name: &str) -> String {
    let words = name.split(['-', '_', ' ']).filter(|w| !w.is_empty());
    let text = words
        .map(|word| match word {
            "pr" => "PR",
            "ci" => "CI",
            "ui" => "UI",
            "har" => "HAR",
            "apns" => "APNs",
            "batch" => "bundle",
            "fail" => "failed",
            word => word,
        })
        .collect::<Vec<_>>()
        .join(" ");
    let mut chars = text.chars();
    match chars.next() {
        Some(first) if !text.starts_with("APNs") => first.to_uppercase().chain(chars).collect(),
        Some(_) => text,
        None => "Unknown".to_owned(),
    }
}

fn went_wrong(kind: &str) -> bool {
    ["fail", "error", "kill", "warning", "refused", "mismatch"]
        .iter()
        .any(|part| kind.contains(part))
        || matches!(
            kind,
            "conflict"
                | "update-conflict"
                | "mirror-ci-red"
                | "leak-scan-blocked"
                | "owner-merge-unconfirmed"
                | "check-runners-invalid"
        )
}

fn known(kind: &str) -> Option<(Icon, Option<&'static str>)> {
    let routine = match kind {
        "merged" => (Icon::Merge, "Merged"),
        "batch-landed" => (Icon::Merge, "Bundle merged"),
        "checks-pass" | "batch-checks-pass" => (Icon::Pass, "Checks passed"),
        "checks-started" | "batch-checks-started" => (Icon::Setup, "Checks started"),
        "spawn-review" | "review-start" => (Icon::Review, "Review started"),
        "review" | "review-verdict" | "verdict" => (Icon::Review, "Review"),
        "review-pass" => (Icon::Tick, "Review passed"),
        "verify-pass" => (Icon::Tick, "Verify passed"),
        "spawn-impl" | "spawn-started" | "spawned" | "lane-started" => (Icon::Code, "Started building"),
        "spawn-fix" => (Icon::Fix, "Started fixing"),
        "pr-opened" => (Icon::Pull, "Pull request opened"),
        "queued" | "queue-added" => (Icon::Queue, "Queued"),
        "pure-update" => (Icon::Branch, "Branch updated"),
        "lane-ended" => (Icon::Check, "Lane ended"),
        "ask-answered" => (Icon::Talk, "Answered"),
        _ => return rare(kind).map(|icon| (icon, None)),
    };
    Some((routine.0, Some(routine.1)))
}

fn rare(kind: &str) -> Option<Icon> {
    Some(match kind {
        "checks-stale" | "checks-fallback" | "checks-stopped" | "checks-remote-pass" => Icon::Setup,
        "verify" | "verify-verdict" | "spawn-verify" | "stage-revisions-requested" => Icon::Review,
        "stage-approved" => Icon::Tick,
        "spawn-job" => Icon::Jobs,
        "conflict-predicted" | "conflict-resumed" | "update-noop" => Icon::Branch,
        "owner-merge-requested" => Icon::Pull,
        "dequeued" | "queue-reordered" | "blockers-updated" => Icon::Queue,
        "run-done" | "stage-done" => Icon::Check,
        "parked" | "repo-paused" | "land-paused" | "lane-stalled" | "lane-stopped" | "rate-limited"
        | "update-blocked" | "rethink-blocked" => Icon::Pause,
        "repo-resumed" | "land-resumed" | "unparked" | "amended" | "drive-pass" | "worktree-repaired"
        | "stage-empty" | "ui-synced" => Icon::Refresh,
        "webhook-skipped" => Icon::Cloud,
        "bench" => Icon::Ops,
        "housekeep" | "disk-reclaimed" | "setup-scanned" | "clean" | "heavy-bypass" | "check-runners" => Icon::Settings,
        "claimed" | "unclaimed" | "claim-expired" | "follow-up-folded" | "gap-closed" | "bundled" | "har-finding"
        | "signal-received" => Icon::Inbox,
        "account-rotated" => Icon::Provider,
        _ => {
            let family = [
                ("spawn-", Icon::Branch),
                ("spike-", Icon::Branch),
                ("batch-", Icon::Branch),
                ("pr-", Icon::Pull),
                ("job-", Icon::Jobs),
                ("mirror-", Icon::Cloud),
                ("outbound-", Icon::Cloud),
                ("release-", Icon::Cloud),
                ("trust-", Icon::Settings),
                ("bundle-", Icon::Inbox),
                ("ratchet-", Icon::Ops),
                ("law-", Icon::Repo),
                ("triage-", Icon::Inbox),
                ("rethink-", Icon::Inbox),
                ("push-", Icon::Host),
                ("apns-", Icon::Host),
            ];
            return family
                .into_iter()
                .find_map(|(prefix, icon)| kind.starts_with(prefix).then_some(icon));
        }
    })
}

/// Icon and label of an event kind without its payload. An unknown kind keeps its own text.
#[must_use]
pub fn event_kind(kind: &str) -> Signal {
    match kind {
        "checks-fail" | "batch-checks-fail" => return Signal::worded(Icon::Fail, "Checks failed"),
        "ask" | "ask-opened" | "needs-decision" => return Signal::worded(Icon::Alert, NEEDS_YOU),
        _ if went_wrong(kind) => return Signal::worded(Icon::Cross, &humanize(kind)),
        _ => {}
    }
    match known(kind) {
        Some((icon, Some(label))) => Signal::quiet(icon, label),
        Some((icon, None)) => Signal::worded(icon, &humanize(kind)),
        None => Signal::worded(Icon::Dot, &humanize(kind)),
    }
}

pub(super) const fn exit_failed(code: i64) -> bool {
    !matches!(code, 0 | 129 | 130 | 137 | 141 | 143)
}

fn reports_failure(data: &Value) -> bool {
    text(data, &["status", "conclusion"]).is_some_and(|v| {
        matches!(
            v,
            "error" | "fail" | "failed" | "failure" | "timed_out" | "startup_failure"
        )
    }) || ["passed", "ok"]
        .iter()
        .any(|key| data.get(key) == Some(&Value::Bool(false)))
        || data.get("exit").and_then(Value::as_i64).is_some_and(exit_failed)
}

/// Icon and label of one event. A failure in its payload wins over the icon of its kind.
#[must_use]
pub fn event(ev: &EventRecord) -> Signal {
    let signal = event_kind(&ev.kind);
    if matches!(signal.icon, Icon::Alert | Icon::Cross | Icon::Fail | Icon::Talk) {
        return signal;
    }
    if board::is_verdict_event_kind(&ev.kind) {
        let subject = if ev.kind.starts_with("verify") {
            "Verify"
        } else {
            "Review"
        };
        return match board::event_verdict(ev).tone {
            Tone::Ok => Signal::quiet(Icon::Tick, &format!("{subject} passed")),
            Tone::Bad => Signal::worded(Icon::Cross, &format!("{subject} failed")),
            _ => signal,
        };
    }
    if reports_failure(&ev.data) {
        let subject = ["-ended", "-done", "-started", "-run"]
            .iter()
            .find_map(|end| ev.kind.strip_suffix(end))
            .unwrap_or(&ev.kind);
        return Signal::worded(Icon::Cross, &format!("{} failed", humanize(subject)));
    }
    signal
}

/// One line of the Events list. The actor, commit and sequence number are on the event's detail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EventRow {
    pub signal: Signal,
    /// The event's own text on one line, else its issue, lane or label.
    pub title: String,
    /// The event's own text in full, or empty.
    pub text: String,
    pub reference: String,
    pub pr: Option<u64>,
}

/// Builds the row of an event. `issue_title` names the event when it has no text of its own.
#[must_use]
pub fn event_row(ev: &EventRecord, issue_title: Option<&str>) -> EventRow {
    let mut signal = event(ev);
    let keys = [
        "summary", "title", "message", "question", "answer", "error", "reason", "detail",
    ];
    let own = keys
        .iter()
        .find_map(|key| filled(ev.data.get(key)?.as_str().map(str::trim)))
        .unwrap_or_default();
    let reference = ev
        .issue
        .map_or_else(|| ev.repo.clone(), |issue| queue_key(&ev.repo, issue));
    let title = filled(own.lines().next())
        .or_else(|| filled(issue_title).filter(|title| *title != reference))
        .or_else(|| board::event_lane_name(ev))
        .map(str::to_owned);
    if title.is_none() {
        signal.word = None;
    }
    EventRow {
        title: title.unwrap_or_else(|| signal.label.clone()),
        text: own.to_owned(),
        reference,
        pr: number(&ev.data, &["pr_number", "pr"]),
        signal,
    }
}

#[cfg(test)]
#[path = "signal_tests.rs"]
mod tests;
