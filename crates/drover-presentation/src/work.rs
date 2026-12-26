use super::machines::{self, Badge};
use super::{
    Tone, filled, fleet, gates,
    signal::{self, Signal},
    text,
};
use drover_protocol::{BoardSnapshot, EventRecord, IssueStage, LaneInfo, QueueEntry, icons::Icon};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Rhythm {
    Wave,
    Steps,
    Breathe,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Phase {
    pub icon: Icon,
    pub tone: Tone,
    pub rhythm: Rhythm,
    pub cycle_ms: u64,
}

#[must_use]
pub fn phase(name: &str) -> Phase {
    let icon = signal::stage(name).icon;
    let (rhythm, cycle_ms) = match name {
        "checking" | "check" | "checks" => (Rhythm::Steps, 1350),
        "review" | "rev" | "reviewer" | "verify" | "spike" | "design" | "arch" | "architect" => (Rhythm::Breathe, 1800),
        "ready-to-merge" | "merged" | "waiting-ask" | "parked" | "queued" | "closed" | "unknown" => (Rhythm::Wave, 0),
        _ => (Rhythm::Wave, fleet::BAR_CYCLE_MS),
    };
    Phase {
        icon,
        tone: signal::tone(icon),
        rhythm,
        cycle_ms,
    }
}

fn lane_phase_name<'a>(lane: &'a LaneInfo, q: Option<&QueueEntry>) -> &'a str {
    filled(lane.role.as_deref())
        .or_else(|| q.map(|v| v.stage.as_str()))
        .unwrap_or("job")
}

fn is_job_lane(s: &BoardSnapshot, lane: &LaneInfo) -> bool {
    let named = |repo: &str| lane.name.starts_with(&format!("drv-{repo}-job-"));
    let active = || {
        s.jobs
            .iter()
            .flatten()
            .any(|job| job.active_lane.as_ref() == Some(&lane.name))
    };
    match lane.issue {
        Some(issue) => issue == 0,
        None => lane.repo.as_deref().is_some_and(named) || active(),
    }
}

pub(super) fn lane_work(s: &BoardSnapshot, lane: &LaneInfo, q: Option<&QueueEntry>) -> (Signal, Phase) {
    let name = lane_phase_name(lane, q);
    if is_job_lane(s, lane) {
        (signal::job(name), phase("job"))
    } else {
        (signal::stage(name), phase(name))
    }
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct QueueStatus {
    /// Spoken label and tooltip of the icon, and the word on issue detail.
    pub label: String,
    /// The part of `label` a row keeps as text. A normal stage has none, except checks while they run.
    pub word: Option<String>,
    pub phase: Phase,
    pub moving: bool,
    pub reason: Option<String>,
    pub reason_tone: Tone,
    pub started: Option<i64>,
    pub machine: Option<Badge>,
}

impl QueueStatus {
    /// What a row shows. The label also says that work is running, which the icon only shows with motion.
    #[must_use]
    pub fn signal(&self) -> Signal {
        let running = if self.moving { ", running" } else { "" };
        Signal {
            icon: self.phase.icon,
            tone: self.phase.tone,
            label: format!("{}{running}", self.label),
            word: self.word.clone(),
        }
    }
}

#[must_use]
pub fn brief_refs(numbers: &[u64]) -> String {
    let (shown, rest) = numbers.split_at(numbers.len().min(2));
    let text = fleet::refs(shown);
    if rest.is_empty() {
        text
    } else {
        format!("{text} +{}", rest.len())
    }
}

fn reason(s: &BoardSnapshot, q: &QueueEntry, deps: &fleet::Dependencies) -> (Option<String>, Tone) {
    let failed = q
        .last_verdict
        .as_deref()
        .map(str::trim)
        .is_some_and(|v| v.eq_ignore_ascii_case("FAIL"));
    let wait = fleet::wait_reason(q).filter(|text| !text.eq_ignore_ascii_case(q.stage.as_str()));
    let (reason, tone) = match wait {
        _ if q.stage == IssueStage::WaitingAsk => return (None, Tone::Need),
        _ if fleet::open_ask(s, &q.repo, q.issue).is_some() => (signal::NEEDS_YOU.to_owned(), Tone::Need),
        _ if !deps.pending.is_empty() => (format!("Blocked by {}", brief_refs(&deps.pending)), Tone::Muted),
        Some(reason) => (reason.to_owned(), Tone::Muted),
        None if q.pr_draft => ("Draft".to_owned(), Tone::Muted),
        None if failed => ("Last review failed".to_owned(), Tone::Bad),
        None if !deps.unknown.is_empty() => (format!("Depends on {}", brief_refs(&deps.unknown)), Tone::Muted),
        None => return (None, Tone::Muted),
    };
    (Some(reason), tone)
}

fn mark_paused(s: &BoardSnapshot, q: &QueueEntry, held: (Option<String>, Tone)) -> (Option<String>, Tone) {
    if !fleet::repo_paused(s, &q.repo) {
        return held;
    }
    match held {
        (Some(text), tone) if text.to_ascii_lowercase().contains("paused") => (Some(text), tone),
        (Some(text), tone) => (Some(format!("{} · {text}", fleet::REPO_PAUSED)), tone),
        (None, _) => (Some(fleet::REPO_PAUSED.to_owned()), Tone::Muted),
    }
}

pub(super) fn checks_run(s: &BoardSnapshot, q: &QueueEntry) -> bool {
    fleet::active_check(s, q, true) && fleet::dependencies(s, q).pending.is_empty()
}

#[must_use]
pub fn queue_status(s: &BoardSnapshot, q: &QueueEntry, checking: bool, fresh: bool) -> QueueStatus {
    let phase = phase(q.stage.as_str());
    let deps = fleet::dependencies(s, q);
    let (reason, reason_tone) = mark_paused(s, q, reason(s, q, &deps));
    let moving = fresh
        && phase.cycle_ms > 0
        && !q.pr_draft
        && deps.pending.is_empty()
        && if q.stage == IssueStage::Checking {
            checking
        } else {
            fleet::wait_reason(q).is_none()
                && s.lanes.iter().any(|lane| {
                    lane.repo.as_deref() == Some(&q.repo)
                        && lane.issue == Some(q.issue)
                        && q.lane.as_ref().is_none_or(|name| lane.name == *name)
                        && self::phase(lane_phase_name(lane, Some(q))).icon == phase.icon
                        && fleet::lane_row(s, lane, fresh).moving
                })
        };
    let started = (moving && checking).then(|| check_start(&s.events, q)).flatten();
    let signal = signal::stage(q.stage.as_str());
    let word = signal.word.or_else(|| checks_run(s, q).then(|| signal.label.clone()));
    QueueStatus {
        label: signal.label,
        word,
        phase,
        moving,
        reason,
        reason_tone,
        started,
        machine: machines::queue_machine(s, q),
    }
}

fn check_start(events: &[EventRecord], q: &QueueEntry) -> Option<i64> {
    let head = filled(q.head_sha.as_deref())?;
    let ev = events
        .iter()
        .filter(|e| {
            e.repo == q.repo
                && e.issue == Some(q.issue)
                && matches!(
                    e.kind.as_str(),
                    "checks-started" | "checks-pass" | "checks-fail" | "checks-error"
                )
                && text(&e.data, &["head_sha"]) == Some(head)
        })
        .max_by_key(|e| e.seq)?;
    (ev.kind == "checks-started" && ev.ts > 0).then_some(ev.ts)
}

#[derive(Debug, PartialEq, Eq)]
pub struct Checks {
    pub heading: String,
    pub tone: Tone,
    pub tail: String,
    pub summary: String,
    pub gates: Vec<gates::Gate>,
}

#[must_use]
pub fn checks<'a>(
    q: Option<&QueueEntry>,
    events: impl Iterator<Item = &'a EventRecord>,
    repo: &str,
    n: u64,
) -> Option<Checks> {
    let ev = events
        .filter(|e| e.repo == repo && e.issue == Some(n) && matches!(e.kind.as_str(), "checks-pass" | "checks-fail"))
        .max_by_key(|e| e.seq)?;
    let head = text(&ev.data, &["head_sha"]);
    let earlier = q.is_some_and(|entry| {
        entry.head_sha.as_deref().is_some_and(|sha| Some(sha) != head)
            || entry.stage == IssueStage::Checking && entry.waiting.as_deref().is_some_and(fleet::running_checks)
    });
    let label = if earlier { "Earlier checks" } else { "Checks" };
    let (outcome, tone) = if ev.kind == "checks-pass" {
        ("Passed", Tone::Ok)
    } else {
        ("Failed", Tone::Bad)
    };
    let short: String = head.unwrap_or_default().chars().take(10).collect();
    let tail = text(&ev.data, &["tail"]).unwrap_or_default();
    let report = gates::parse(tail);
    Some(Checks {
        heading: format!("{label} · {outcome} {short}").trim_end().into(),
        tone,
        tail: tail.to_owned(),
        summary: report.summary,
        gates: report.gates,
    })
}
