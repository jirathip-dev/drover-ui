use std::cmp::Reverse;
use std::collections::{BTreeMap, HashSet};

use drover_protocol::{
    EventRecord, FleetIssue, JobInfo, JobMetric, JobOpenIssue, LaneInfo, RepoStatus, SetupGap, SetupSnapshot,
};
use serde_json::Value;

use super::{Tone, fmt_compact_dur, number, secs_between, text};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EffectiveJobStatus {
    pub status: &'static str,
    pub active_lane: Option<String>,
    pub is_running: bool,
    pub tone: Tone,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobTiming {
    pub last_text: String,
    pub next_text: String,
    pub due: bool,
}

fn is_job_lane_live(lane: &LaneInfo) -> bool {
    let live = matches!(
        lane.state.trim().to_ascii_lowercase().as_str(),
        "starting" | "running" | "working" | "blocked" | "needs" | "waiting-ask" | "waiting-approval" | "rate-limited"
    );
    live && lane.exit.is_none()
}

fn is_job_lane(lane: &LaneInfo, repo: &str, job: &str, active: &str) -> bool {
    let name = lane.name.trim();
    !name.is_empty() && (name == active || name == format!("drv-{repo}-job-{job}"))
}

#[must_use]
pub fn saved_job_status(raw: &str) -> Option<&'static str> {
    match raw {
        "ok" | "pass" | "success" => Some("ok"),
        "error" | "err" | "fail" | "failed" => Some("error"),
        "skipped" | "skip" => Some("skipped"),
        _ => None,
    }
}

#[must_use]
pub fn has_live_job_lane(repo: &str, job_name: &str, active_lane: Option<&str>, lanes: &[LaneInfo]) -> bool {
    let active = active_lane.unwrap_or_default().trim();
    lanes
        .iter()
        .any(|l| is_job_lane(l, repo, job_name, active) && is_job_lane_live(l))
}

fn ended_job_lane_status(lane: &LaneInfo) -> Option<&'static str> {
    let state = lane.state.trim().to_ascii_lowercase();
    if ["fail", "dead", "error", "crash", "kill"]
        .iter()
        .any(|word| state.contains(word))
    {
        return Some("error");
    }
    match (lane.exit, state.as_str()) {
        (Some(0), _) | (None, "done" | "completed") => Some("ok"),
        (None, "idle" | "asleep") => None,
        _ => Some("error"),
    }
}

#[must_use]
pub fn effective_job_status(
    job: &JobInfo,
    lanes: &[LaneInfo],
    running_keys: &HashSet<String, impl std::hash::BuildHasher>,
) -> EffectiveJobStatus {
    let active = job.active_lane.as_deref().unwrap_or_default().trim();
    let is_named = |l: &LaneInfo| l.name.trim() == active;
    let mine = || {
        lanes
            .iter()
            .rev()
            .filter(|l| is_job_lane(l, &job.repo, &job.job, active))
    };
    let precedence = |l: &&LaneInfo| (is_named(l), l.since.unwrap_or(0));
    let live = mine().filter(|l| is_job_lane_live(l)).max_by_key(precedence);
    let ended = mine().max_by_key(precedence);
    let raw = job.status.trim().to_ascii_lowercase();
    let is_running = live.is_some() || running_keys.contains(&format!("{}/{}", job.repo, job.job));
    let status = if is_running {
        "running"
    } else {
        ended
            .filter(|l| is_named(l))
            .and_then(ended_job_lane_status)
            .or_else(|| saved_job_status(&raw))
            .or_else(|| ended.map(|l| ended_job_lane_status(l).unwrap_or("ok")))
            .unwrap_or(if raw == "running" { "error" } else { "never" })
    };
    EffectiveJobStatus {
        status,
        active_lane: live.map(|l| l.name.clone()),
        is_running,
        tone: match status {
            "running" | "ok" => Tone::Ok,
            "error" => Tone::Bad,
            _ => Tone::Muted,
        },
    }
}

#[must_use]
pub fn job_timing(job: &JobInfo, now_sec: i64, is_running: bool) -> JobTiming {
    let last = job.last_run_at.filter(|&ts| ts > 0);
    let span = i64::try_from(job.interval_secs).unwrap_or(i64::MAX);
    let next = job
        .next_run_at
        .filter(|&ts| ts > 0)
        .or_else(|| last.filter(|_| span > 0).map(|ts| ts.saturating_add(span)));
    let (next_text, due) = match next {
        _ if is_running => ("running now".to_owned(), false),
        _ if !job.enabled => ("disabled".to_owned(), false),
        _ if job.repo_paused => ("paused".to_owned(), false),
        _ if job.due == Some(true) => ("due now".to_owned(), true),
        Some(at) if at > now_sec => (format!("next {}", fmt_compact_dur(secs_between(now_sec, at))), false),
        None if span == 0 => ("manual".to_owned(), false),
        None if job.due == Some(false) => ("scheduled".to_owned(), false),
        _ => ("due now".to_owned(), true),
    };
    JobTiming {
        last_text: last.map_or_else(
            || "never run".to_owned(),
            |ts| format!("last {}", fmt_compact_dur(secs_between(ts, now_sec))),
        ),
        next_text,
        due,
    }
}

#[must_use]
pub fn job_tone_tag(job: &JobInfo) -> Option<(String, Tone)> {
    if job.ratchet || job.kind == "ratchet" {
        return Some(("ratchet".to_owned(), Tone::Accent));
    }
    if job.builtin || job.kind == "builtin" {
        return Some(("built-in".to_owned(), Tone::Accent));
    }
    let kind = job.kind.trim();
    if !kind.is_empty() && kind != "agent" && kind != "scheduled" {
        return Some((kind.to_owned(), Tone::Muted));
    }
    None
}

#[must_use]
pub fn job_open_issue(job: &JobInfo) -> Option<JobOpenIssue> {
    let open = job.open_issue.as_ref()?;
    let detail = |key| text(open, &[key]).unwrap_or_default().to_owned();
    Some(JobOpenIssue {
        number: issue_number(open)?,
        title: detail("title"),
        url: detail("url"),
    })
}

fn issue_number(issue: &Value) -> Option<u64> {
    issue
        .as_u64()
        .or_else(|| number(issue, &["number", "issue"]))
        .filter(|&n| n > 0)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MetricTrend {
    pub label: String,
    pub prev_text: String,
    pub tone: Tone,
}

#[must_use]
pub fn metric_trend(metric: &JobMetric) -> MetricTrend {
    let number = |value: &Option<Value>| value.as_ref().and_then(Value::as_f64);
    let better = metric.better.to_ascii_lowercase();
    let higher_better = ["high", "up", "more", "max"]
        .iter()
        .any(|word| better.starts_with(word));
    let moved = number(&metric.value)
        .zip(number(&metric.prev_value))
        .filter(|(value, prev)| (value - prev).abs() > f64::EPSILON);
    let rose = moved.map_or(!higher_better, |(value, prev)| value > prev);
    let slipped = metric.slipped || (moved.is_some() && rose != higher_better);
    let (tone, arrow) = match (slipped, moved) {
        (false, None) => (Tone::Muted, ""),
        (false, Some(_)) => (Tone::Ok, if rose { "↑" } else { "↓" }),
        (true, _) => (Tone::Bad, if rose { "slipped ↑" } else { "slipped ↓" }),
    };
    let value = fmt_metric_value(metric.value.as_ref(), &metric.unit);
    MetricTrend {
        label: format!("{} {value} {arrow}", metric.name).trim().to_owned(),
        prev_text: fmt_metric_value(metric.prev_value.as_ref(), &metric.unit),
        tone,
    }
}

fn fmt_metric_value(val: Option<&Value>, unit: &str) -> String {
    let amount = match val {
        None => return String::new(),
        Some(Value::String(s)) => s.clone(),
        Some(v) => v.as_i64().map_or_else(
            || {
                let fixed = v.as_f64().map_or_default(|f| format!("{f:.2}"));
                fixed.trim_end_matches('0').trim_end_matches('.').to_owned()
            },
            |i| i.to_string(),
        ),
    };
    let unit = unit.trim();
    let tight = matches!(
        unit.to_ascii_lowercase().as_str(),
        "" | "%" | "ms" | "s" | "us" | "ns" | "b" | "kb" | "mb" | "gb" | "kib" | "mib"
    );
    let gap = if tight { "" } else { " " };
    format!("{amount}{gap}{unit}")
}

#[derive(Debug)]
pub struct RepoJobGroup<'a> {
    pub repo: String,
    pub paused: bool,
    pub jobs: Vec<&'a JobInfo>,
    pub running: usize,
    pub due: usize,
}

#[must_use]
pub fn group_jobs_by_repo<'a>(
    jobs: &'a [JobInfo],
    repos: &[RepoStatus],
    lanes: &[LaneInfo],
    running_keys: &HashSet<String, impl std::hash::BuildHasher>,
    now_sec: i64,
) -> (Vec<RepoJobGroup<'a>>, Vec<RepoJobGroup<'a>>) {
    let mut by_repo: BTreeMap<&str, Vec<&'a JobInfo>> = BTreeMap::new();
    for job in jobs.iter().filter(|job| !job.repo.is_empty()) {
        by_repo.entry(&job.repo).or_default().push(job);
    }
    let mut order: Vec<&str> = repos.iter().map(|r| r.name.as_str()).collect();
    order.extend(by_repo.keys());
    order
        .into_iter()
        .filter_map(|repo| {
            let jobs = by_repo.remove(repo)?;
            let (running, idle): (Vec<_>, Vec<_>) = jobs
                .iter()
                .copied()
                .partition(|job| effective_job_status(job, lanes, running_keys).is_running);
            Some(RepoJobGroup {
                repo: repo.to_owned(),
                paused: repos.iter().any(|r| r.name == repo && r.paused)
                    || jobs.iter().all(|j| j.repo_paused)
                    || jobs.iter().all(|j| !j.enabled),
                running: running.len(),
                due: idle.iter().filter(|j| job_timing(j, now_sec, false).due).count(),
                jobs,
            })
        })
        .partition(|group| !group.paused)
}

#[must_use]
pub fn job_events_for<'a>(events: &'a [EventRecord], repo: &str, job: &str) -> Vec<&'a EventRecord> {
    let target = format!("job-{job}");
    let mut out: Vec<_> = events
        .iter()
        .filter(|ev| ev.repo == repo && ev.kind == target)
        .collect();
    out.sort_by_key(|ev| Reverse((ev.ts, ev.seq)));
    out
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SetupFilter {
    #[default]
    All,
    Required,
    Tool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NormalizedGap {
    pub id: String,
    pub repo: String,
    pub gap: String,
    pub fix: String,
    pub feature: String,
    pub scope: String,
    pub required: bool,
    pub status: &'static str,
    pub linked_issue: Option<(String, u64)>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NormalizedSetup {
    pub available: bool,
    pub scanned_repos: usize,
    pub scanned_at: Option<i64>,
    pub total: usize,
    pub required: usize,
    pub optional: usize,
    pub tool_count: usize,
    pub groups: Vec<(String, Option<i64>, Vec<NormalizedGap>)>,
}

#[must_use]
pub fn normalize_setup(raw: Option<&SetupSnapshot>, issues: &[FleetIssue]) -> NormalizedSetup {
    let Some(snap) = raw else {
        return NormalizedSetup::default();
    };
    let groups: Vec<(String, Option<i64>, Vec<NormalizedGap>)> = snap
        .repos
        .iter()
        .map(|r| {
            let gaps = r.gaps.iter().filter_map(|gap| normalize_one_gap(gap, &r.repo, issues));
            (r.repo.clone(), r.scanned_at, gaps.collect())
        })
        .filter(|(_, _, gaps): &(_, _, Vec<_>)| !gaps.is_empty())
        .collect();
    let gaps = || groups.iter().flat_map(|(_, _, gaps)| gaps);
    let (total, required) = (gaps().count(), gaps().filter(|gap| gap.required).count());
    NormalizedSetup {
        available: true,
        scanned_repos: snap.repos.len(),
        scanned_at: snap.repos.iter().filter_map(|r| r.scanned_at).max(),
        total,
        required,
        optional: total - required,
        tool_count: gaps().filter(|gap| gap.scope == "tool").count(),
        groups,
    }
}

fn normalize_one_gap(gap: &SetupGap, repo: &str, issues: &[FleetIssue]) -> Option<NormalizedGap> {
    let raw_status = gap.status.as_deref().unwrap_or("").trim().to_ascii_lowercase();
    if matches!(
        raw_status.as_str(),
        "closed" | "resolved" | "fixed" | "ok" | "pass" | "passed" | "done" | "absent"
    ) {
        return None;
    }
    let linked_issue = resolve_gap_issue(gap, repo, issues);
    let required = gap.required && !matches!(raw_status.as_str(), "optional" | "info" | "advisory" | "listed");
    let status = if !required {
        "optional"
    } else if raw_status == "filed" || linked_issue.is_some() {
        "filed"
    } else {
        "open"
    };
    let is_tool = gap.scope.eq_ignore_ascii_case("tool") || gap.tool.is_some();
    Some(NormalizedGap {
        id: gap.id.clone(),
        repo: repo.to_owned(),
        gap: gap.gap.clone(),
        fix: gap.fix.clone(),
        feature: if gap.feature.is_empty() {
            gap.tool.clone().unwrap_or_default()
        } else {
            gap.feature.clone()
        },
        scope: if is_tool { "tool" } else { "repo" }.to_owned(),
        required,
        status,
        linked_issue,
    })
}

fn resolve_gap_issue(gap: &SetupGap, default_repo: &str, issues: &[FleetIssue]) -> Option<(String, u64)> {
    let target_repo = gap.issue_repo.as_deref().unwrap_or(default_repo);
    if let Some(issue) = &gap.issue
        && let Some(number) = issue_number(issue)
    {
        let repo = text(issue, &["repo"]).unwrap_or(target_repo);
        return Some((repo.to_owned(), number));
    }
    let title = format!("setup: {default_repo} {}", gap.id);
    issues
        .iter()
        .find(|it| it.repo == default_repo && it.title.trim().eq_ignore_ascii_case(&title))
        .map(|it| (it.repo.clone(), it.number))
}
