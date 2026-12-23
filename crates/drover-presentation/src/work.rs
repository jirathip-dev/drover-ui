use super::{Tone, fleet, gates};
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
    let (icon, tone, rhythm, cycle_ms) = match name {
        "fix" => (Icon::Fix, Tone::Ok, Rhythm::Wave, fleet::BAR_CYCLE_MS),
        "checking" | "check" | "checks" => (Icon::Setup, Tone::Cyan, Rhythm::Steps, 1350),
        "review" | "rev" | "verify" => (Icon::Review, Tone::Purple, Rhythm::Breathe, 1800),
        "spike" | "design" | "arch" | "architect" => (Icon::Branch, Tone::Purple, Rhythm::Breathe, 1800),
        "ready-to-merge" | "merged" => (Icon::Merge, Tone::Purple, Rhythm::Wave, 0),
        "waiting-ask" | "parked" => (Icon::Alert, Tone::Warn, Rhythm::Wave, 0),
        "queued" | "closed" | "unknown" => (Icon::Queue, Tone::Muted, Rhythm::Wave, 0),
        "job" => (Icon::Jobs, Tone::Cyan, Rhythm::Wave, fleet::BAR_CYCLE_MS),
        _ => (Icon::Code, Tone::Ok, Rhythm::Wave, fleet::BAR_CYCLE_MS),
    };
    Phase {
        icon,
        tone,
        rhythm,
        cycle_ms,
    }
}

#[must_use]
pub fn lane_phase(lane: &LaneInfo, q: Option<&QueueEntry>) -> Phase {
    phase(
        lane.role
            .as_deref()
            .filter(|s| !s.is_empty())
            .or_else(|| q.map(|v| v.stage.as_str()))
            .unwrap_or("job"),
    )
}

#[derive(Debug, Clone, Eq, PartialEq)]
pub struct QueueStatus {
    pub label: String,
    pub phase: Phase,
    pub moving: bool,
    pub reason: Option<String>,
    pub reason_tone: Tone,
    pub started: Option<i64>,
}

#[must_use]
pub fn brief_refs(numbers: &[u64]) -> String {
    let shown = numbers.len().min(2);
    let text = fleet::refs(numbers.split_at(shown).0);
    if numbers.len() > shown {
        format!("{text} +{}", numbers.len() - shown)
    } else {
        text
    }
}

fn reason(s: &BoardSnapshot, q: &QueueEntry, deps: &fleet::Dependencies) -> (Option<String>, Tone) {
    if q.stage == IssueStage::WaitingAsk {
        return (None, Tone::Warn);
    }
    if s.asks
        .iter()
        .any(|a| a.is_open() && a.repo == q.repo && a.issue == Some(q.issue))
    {
        return (Some("Needs you".into()), Tone::Warn);
    }
    if !deps.pending.is_empty() {
        return (Some(format!("Blocked by {}", brief_refs(&deps.pending))), Tone::Warn);
    }
    if let Some(reason) = fleet::wait_reason(q).filter(|text| !text.eq_ignore_ascii_case(q.stage.as_str())) {
        return (Some(reason.into()), Tone::Warn);
    }
    if q.pr_draft {
        return (Some("Draft".into()), Tone::Warn);
    }
    if q.last_verdict
        .as_deref()
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("FAIL"))
    {
        return (Some("Last review failed".into()), Tone::Bad);
    }
    if !deps.unknown.is_empty() {
        return (Some(format!("Depends on {}", brief_refs(&deps.unknown))), Tone::Muted);
    }
    (None, Tone::Muted)
}

#[must_use]
pub fn queue_status(s: &BoardSnapshot, q: &QueueEntry, checking: bool, fresh: bool) -> QueueStatus {
    let phase = phase(q.stage.as_str());
    let deps = fleet::dependencies(s, q);
    let (reason, reason_tone) = reason(s, q, &deps);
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
                        && lane_phase(lane, Some(q)).icon == phase.icon
                        && fleet::lane_row(s, lane, fresh).moving
                })
        };
    let started = if moving && checking {
        check_start(&s.events, q)
    } else {
        None
    };
    let mut label = match q.stage {
        IssueStage::WaitingAsk => "Needs you".into(),
        _ => q.stage.as_str().replace('-', " "),
    };
    if let Some(first) = label.get_mut(..1) {
        first.make_ascii_uppercase();
    }
    QueueStatus {
        label,
        phase,
        moving,
        reason,
        reason_tone,
        started,
    }
}

fn check_start(events: &[EventRecord], q: &QueueEntry) -> Option<i64> {
    let head = q.head_sha.as_deref().filter(|sha| !sha.is_empty())?;
    let ev = events
        .iter()
        .filter(|e| {
            e.repo == q.repo
                && e.issue == Some(q.issue)
                && matches!(
                    e.kind.as_str(),
                    "checks-started" | "checks-pass" | "checks-fail" | "checks-error"
                )
                && e.data.get("head_sha").and_then(serde_json::Value::as_str) == Some(head)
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
    let head = ev.data.get("head_sha").and_then(serde_json::Value::as_str);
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
    let tail = ev
        .data
        .get("tail")
        .and_then(serde_json::Value::as_str)
        .unwrap_or_default();
    let report = gates::parse(tail);
    Some(Checks {
        heading: format!("{label} · {outcome} {short}").trim_end().into(),
        tone,
        tail: tail.to_owned(),
        summary: report.summary,
        gates: report.gates,
    })
}
