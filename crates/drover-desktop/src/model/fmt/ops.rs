//! Scheduled/ratchet Jobs helpers (`#58`) and Setup / Gaps normalization (`#53`).

use std::collections::{BTreeMap, HashMap, HashSet};

use drover_client::{
    EventRecord, FleetIssue, JobInfo, JobMetric, JobOpenIssue, LaneInfo, RepoStatus, SetupGap, SetupSnapshot,
};
use serde_json::Value;

use super::{Tone, fmt_compact_dur};

/// Reconciled status of one scheduled/ratchet job.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct EffectiveJobStatus {
    pub status: &'static str,
    pub active_lane: Option<String>,
    pub is_running: bool,
    pub tone: Tone,
}

/// Last/next run timing strings for one job row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct JobTiming {
    pub last_text: String,
    pub next_text: String,
    pub due: bool,
}

/// True if `lane` is currently running a job (live non-dormant state with no exit code).
#[must_use]
pub(crate) fn is_job_lane_live(lane: &LaneInfo) -> bool {
    if lane.exit.is_some() {
        return false;
    }
    let st = lane.state.trim().to_ascii_lowercase();
    matches!(
        st.as_str(),
        "starting" | "running" | "working" | "blocked" | "needs" | "waiting-ask" | "waiting-approval" | "rate-limited"
    )
}

pub(crate) fn saved_job_status(raw: &str) -> Option<&'static str> {
    match raw {
        "ok" | "pass" | "success" => Some("ok"),
        "error" | "err" | "fail" | "failed" => Some("error"),
        "skipped" | "skip" => Some("skipped"),
        _ => None,
    }
}

/// Returns `true` if `lanes` currently has a live job lane for `(repo, job_name)` or `active_lane`.
#[must_use]
pub(crate) fn has_live_job_lane(repo: &str, job_name: &str, active_lane: Option<&str>, lanes: &[LaneInfo]) -> bool {
    let expected_lane = format!("drv-{repo}-job-{job_name}");
    let job_lane = active_lane.unwrap_or("").trim();
    lanes.iter().any(|l| {
        let n = l.name.trim();
        !n.is_empty() && (n == expected_lane || (!job_lane.is_empty() && n == job_lane)) && is_job_lane_live(l)
    })
}

fn dead_job_lane_status(lane: &LaneInfo) -> Option<&'static str> {
    let st = lane.state.trim().to_ascii_lowercase();
    let failed_state = st.contains("fail")
        || st.contains("dead")
        || st.contains("error")
        || st.contains("crash")
        || st.contains("kill");
    if failed_state {
        return Some("error");
    }
    if let Some(code) = lane.exit {
        return Some(if code == 0 { "ok" } else { "error" });
    }
    if st == "done" || st == "completed" {
        return Some("ok");
    }
    if matches!(st.as_str(), "idle" | "asleep") {
        return None;
    }
    // Matches web/src/app.js `deadJobLaneStatus()`: any other non-live lane without exit code reports error.
    Some("error")
}

fn pick_job_lane<'a>(candidates: &[&'a LaneInfo], preferred_name: &str) -> Option<&'a LaneInfo> {
    if candidates.is_empty() {
        return None;
    }
    let named: Vec<&'a LaneInfo> = if preferred_name.is_empty() {
        Vec::new()
    } else {
        candidates
            .iter()
            .copied()
            .filter(|l| l.name.trim() == preferred_name)
            .collect()
    };
    let pool: &[&'a LaneInfo] = if named.is_empty() { candidates } else { &named };
    let mut iter = pool.iter().copied();
    let mut best = iter.next()?;
    let mut best_ts = best.since.unwrap_or(0);
    for lane in iter {
        let ts = lane.since.unwrap_or(0);
        if ts > best_ts {
            best = lane;
            best_ts = ts;
        }
    }
    Some(best)
}

/// Reconciles a job's live status against active and finished lanes and optimistic in-flight runs (Web UI parity).
#[must_use]
pub(crate) fn effective_job_status(
    job: &JobInfo,
    lanes: &[LaneInfo],
    running_keys: &HashSet<String>,
) -> EffectiveJobStatus {
    let key = format!("{}/{}", job.repo, job.job);
    let expected_lane = format!("drv-{}-job-{}", job.repo, job.job);
    let job_lane = job.active_lane.as_deref().unwrap_or("").trim();
    let matching: Vec<&LaneInfo> = lanes
        .iter()
        .filter(|l| {
            let n = l.name.trim();
            !n.is_empty() && (n == expected_lane || (!job_lane.is_empty() && n == job_lane))
        })
        .collect();
    let live_candidates: Vec<&LaneInfo> = matching.iter().copied().filter(|l| is_job_lane_live(l)).collect();
    let live_lane = pick_job_lane(&live_candidates, job_lane);
    let dead_lane = if live_lane.is_none() {
        pick_job_lane(&matching, job_lane)
    } else {
        None
    };
    let named_dead_lane = dead_lane.is_some_and(|l| !job_lane.is_empty() && l.name.trim() == job_lane);
    let optimistic = running_keys.contains(&key);
    let raw = job.status.trim().to_ascii_lowercase();
    let saved = saved_job_status(&raw);
    let is_running = optimistic || live_lane.is_some();
    let active_lane = live_lane.map(|l| l.name.clone());

    let status = if is_running {
        "running"
    } else if let Some(dead) = dead_lane
        && named_dead_lane
    {
        dead_job_lane_status(dead).unwrap_or_else(|| saved.unwrap_or("ok"))
    } else if let Some(s) = saved {
        s
    } else if let Some(dead) = dead_lane {
        dead_job_lane_status(dead).unwrap_or("ok")
    } else if raw == "running" {
        "error"
    } else {
        "never"
    };
    let tone = match status {
        "running" | "ok" => Tone::Ok,
        "error" => Tone::Bad,
        _ => Tone::Muted,
    };
    EffectiveJobStatus {
        status,
        active_lane,
        is_running,
        tone,
    }
}

/// Computes `last <dur>` and `next <dur> / due now / running now / disabled / paused` for a job.
#[must_use]
pub(crate) fn job_timing(job: &JobInfo, now_sec: i64, is_running: bool) -> JobTiming {
    let last_text = match job.last_run_at.filter(|&ts| ts > 0) {
        Some(ts) => {
            let delta = u64::try_from(now_sec.saturating_sub(ts).max(0)).unwrap_or(0);
            format!("last {}", fmt_compact_dur(delta))
        }
        None => "never run".to_owned(),
    };
    if is_running {
        return JobTiming {
            last_text,
            next_text: "running now".to_owned(),
            due: false,
        };
    }
    if !job.enabled {
        return JobTiming {
            last_text,
            next_text: "disabled".to_owned(),
            due: false,
        };
    }
    if job.repo_paused {
        return JobTiming {
            last_text,
            next_text: "paused".to_owned(),
            due: false,
        };
    }
    if job.due == Some(true) {
        return JobTiming {
            last_text,
            next_text: "due now".to_owned(),
            due: true,
        };
    }
    if let Some(next_at) = job.next_run_at.filter(|&ts| ts > 0) {
        return next_from_target(last_text, next_at, now_sec);
    }
    if let Some(last_at) = job.last_run_at.filter(|&ts| ts > 0)
        && job.interval_secs > 0
    {
        let span = i64::try_from(job.interval_secs).unwrap_or(i64::MAX);
        return next_from_target(last_text, last_at.saturating_add(span), now_sec);
    }
    if job.interval_secs > 0 {
        let due = job.due != Some(false);
        return JobTiming {
            last_text,
            next_text: if due { "due now" } else { "scheduled" }.to_owned(),
            due,
        };
    }
    JobTiming {
        last_text,
        next_text: "manual".to_owned(),
        due: false,
    }
}

fn next_from_target(last_text: String, target: i64, now_sec: i64) -> JobTiming {
    let rem = target.saturating_sub(now_sec);
    if rem <= 0 {
        JobTiming {
            last_text,
            next_text: "due now".to_owned(),
            due: true,
        }
    } else {
        let secs = u64::try_from(rem).unwrap_or(0);
        JobTiming {
            last_text,
            next_text: format!("next {}", fmt_compact_dur(secs)),
            due: false,
        }
    }
}

/// Optional badge beside a job name (`ratchet`, `built-in`, or custom kind).
#[must_use]
pub(crate) fn job_tone_tag(job: &JobInfo) -> Option<(String, Tone)> {
    if job.ratchet || job.kind == "ratchet" {
        return Some(("ratchet".to_owned(), Tone::Purple));
    }
    if job.builtin || job.kind == "builtin" {
        return Some(("built-in".to_owned(), Tone::Cyan));
    }
    let kind = job.kind.trim();
    if !kind.is_empty() && kind != "agent" && kind != "scheduled" {
        return Some((kind.to_owned(), Tone::Muted));
    }
    None
}

/// Extracts linked open issue metadata from `JobInfo::open_issue` (number or object).
#[must_use]
pub(crate) fn job_open_issue(job: &JobInfo) -> Option<JobOpenIssue> {
    let oi = job.open_issue.as_ref()?;
    match oi {
        Value::Number(n) => n.as_u64().filter(|&v| v > 0).map(|number| JobOpenIssue {
            number,
            title: String::new(),
            url: String::new(),
        }),
        Value::Object(obj) => {
            let number = obj
                .get("number")
                .or_else(|| obj.get("issue"))
                .and_then(Value::as_u64)
                .filter(|&v| v > 0)?;
            Some(JobOpenIssue {
                number,
                title: obj.get("title").and_then(Value::as_str).unwrap_or("").to_owned(),
                url: obj.get("url").and_then(Value::as_str).unwrap_or("").to_owned(),
            })
        }
        _ => None,
    }
}

/// Formatted metric value + trend arrow + tone (`status-ms 14ms ↓`, `status-ms 28ms slipped ↑`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MetricTrend {
    pub label: String,
    pub prev_text: String,
    pub tone: Tone,
}

/// Computes a concise metric trend matching Web UI `metricTrend()`.
#[must_use]
pub(crate) fn metric_trend(metric: &JobMetric) -> MetricTrend {
    let val_num = metric.value.as_ref().and_then(Value::as_f64);
    let prev_num = metric.prev_value.as_ref().and_then(Value::as_f64);
    let val_text = fmt_metric_value(metric.value.as_ref(), &metric.unit);
    let prev_text = fmt_metric_value(metric.prev_value.as_ref(), &metric.unit);
    let higher_better = metric.better.to_ascii_lowercase().starts_with("high")
        || metric.better.to_ascii_lowercase().starts_with("up")
        || metric.better.to_ascii_lowercase().starts_with("more")
        || metric.better.to_ascii_lowercase().starts_with("max");

    let mut arrow = "";
    let mut tone = Tone::Muted;
    let mut slipped = metric.slipped;
    if let (Some(v), Some(p)) = (val_num, prev_num)
        && (v - p).abs() > f64::EPSILON
    {
        arrow = if v < p { "↓" } else { "↑" };
        let improved = if higher_better { v > p } else { v < p };
        if metric.slipped || !improved {
            tone = Tone::Bad;
            slipped = true;
        } else {
            tone = Tone::Ok;
        }
    } else if metric.slipped {
        tone = Tone::Bad;
        arrow = if higher_better { "↓" } else { "↑" };
    }

    let label = if slipped {
        format!("{} {val_text} slipped {arrow}", metric.name).trim().to_owned()
    } else {
        format!("{} {val_text} {arrow}", metric.name).trim().to_owned()
    };
    MetricTrend { label, prev_text, tone }
}

fn fmt_metric_value(val: Option<&Value>, unit: &str) -> String {
    let Some(v) = val else {
        return String::new();
    };
    let num_str = match v {
        Value::Number(n) => {
            if let Some(i) = n.as_i64() {
                i.to_string()
            } else if let Some(f) = n.as_f64() {
                let s = format!("{f:.2}");
                s.trim_end_matches('0').trim_end_matches('.').to_owned()
            } else {
                n.to_string()
            }
        }
        Value::String(s) => s.clone(),
        _ => String::new(),
    };
    let u = unit.trim();
    if u.is_empty() {
        return num_str;
    }
    let tight = matches!(
        u.to_ascii_lowercase().as_str(),
        "%" | "ms" | "s" | "us" | "ns" | "b" | "kb" | "mb" | "gb" | "kib" | "mib"
    );
    if tight {
        format!("{num_str}{u}")
    } else {
        format!("{num_str} {u}")
    }
}

/// One repo's grouped scheduled/ratchet jobs.
#[derive(Debug)]
pub(crate) struct RepoJobGroup<'a> {
    pub repo: String,
    pub paused: bool,
    pub jobs: Vec<&'a JobInfo>,
    pub running: usize,
    pub due: usize,
}

/// Groups jobs into `(active_groups, paused_groups)` in deterministic repo order.
#[must_use]
pub(crate) fn group_jobs_by_repo<'a>(
    jobs: &'a [JobInfo],
    repos: &[RepoStatus],
    lanes: &[LaneInfo],
    running_keys: &HashSet<String>,
    now_sec: i64,
) -> (Vec<RepoJobGroup<'a>>, Vec<RepoJobGroup<'a>>) {
    let status_by_name: HashMap<&str, &RepoStatus> = repos.iter().map(|r| (r.name.as_str(), r)).collect();
    let mut by_repo: BTreeMap<&str, Vec<&'a JobInfo>> = BTreeMap::new();
    for job in jobs {
        if !job.repo.is_empty() {
            by_repo.entry(job.repo.as_str()).or_default().push(job);
        }
    }
    let mut order: Vec<&str> = repos
        .iter()
        .map(|r| r.name.as_str())
        .filter(|name| by_repo.contains_key(name))
        .collect();
    for &name in by_repo.keys() {
        if !order.contains(&name) {
            order.push(name);
        }
    }
    let mut active = Vec::new();
    let mut paused = Vec::new();
    for repo in order {
        let Some(list) = by_repo.remove(repo) else {
            continue;
        };
        let sr = status_by_name.get(repo).copied();
        let is_paused = sr.is_some_and(|r| r.paused)
            || (!list.is_empty() && list.iter().all(|j| j.repo_paused))
            || (!list.is_empty() && list.iter().all(|j| !j.enabled));
        let mut running = 0;
        let mut due = 0;
        for j in &list {
            let eff = effective_job_status(j, lanes, running_keys);
            if eff.is_running {
                running += 1;
            } else if job_timing(j, now_sec, false).due {
                due += 1;
            }
        }
        let group = RepoJobGroup {
            repo: repo.to_owned(),
            paused: is_paused,
            jobs: list,
            running,
            due,
        };
        if is_paused {
            paused.push(group);
        } else {
            active.push(group);
        }
    }
    (active, paused)
}

/// Recent `job-<name>` events for `(repo, job)`, newest first.
#[must_use]
pub(crate) fn job_events_for<'a>(events: &'a [EventRecord], repo: &str, job: &str) -> Vec<&'a EventRecord> {
    let target = format!("job-{job}");
    let mut out: Vec<&'a EventRecord> = events
        .iter()
        .filter(|ev| ev.repo == repo && ev.kind == target)
        .collect();
    out.sort_by(|a, b| b.ts.cmp(&a.ts).then(b.seq.cmp(&a.seq)));
    out
}

/// Setup/Gaps filter chip.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum SetupFilter {
    #[default]
    All,
    Required,
    Tool,
}

/// Normalized readiness gap item for Setup / Gaps sheet.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct NormalizedGap {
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

/// Repo-grouped Setup / Gaps summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct NormalizedSetup {
    pub available: bool,
    pub scanned_repos: usize,
    pub scanned_at: Option<i64>,
    pub total: usize,
    pub required: usize,
    pub optional: usize,
    pub tool_count: usize,
    pub groups: Vec<(String, Option<i64>, Vec<NormalizedGap>)>,
}

/// Normalizes [`SetupSnapshot`] into repo-grouped open gaps matching Web UI `normalizeSetup()`.
#[must_use]
pub(crate) fn normalize_setup(raw: Option<&SetupSnapshot>, issues: &[FleetIssue]) -> NormalizedSetup {
    let Some(snap) = raw else {
        return NormalizedSetup::default();
    };
    let mut out = NormalizedSetup {
        available: true,
        scanned_repos: snap.repos.len(),
        ..NormalizedSetup::default()
    };
    for repo_snap in &snap.repos {
        if let Some(ts) = repo_snap.scanned_at {
            out.scanned_at = Some(out.scanned_at.map_or(ts, |prev| prev.max(ts)));
        }
        let mut gaps = Vec::new();
        for gap in &repo_snap.gaps {
            if let Some(norm) = normalize_one_gap(gap, &repo_snap.repo, issues) {
                out.total += 1;
                if norm.required {
                    out.required += 1;
                } else {
                    out.optional += 1;
                }
                if norm.scope == "tool" {
                    out.tool_count += 1;
                }
                gaps.push(norm);
            }
        }
        if !gaps.is_empty() {
            out.groups.push((repo_snap.repo.clone(), repo_snap.scanned_at, gaps));
        }
    }
    out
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
    let scope = if gap.scope.eq_ignore_ascii_case("tool") || gap.tool.is_some() {
        "tool".to_owned()
    } else {
        "repo".to_owned()
    };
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
        scope,
        required,
        status,
        linked_issue,
    })
}

fn resolve_gap_issue(gap: &SetupGap, default_repo: &str, issues: &[FleetIssue]) -> Option<(String, u64)> {
    let target_repo = gap.issue_repo.as_deref().unwrap_or(default_repo);
    if let Some(val) = &gap.issue {
        match val {
            Value::Number(n) => {
                if let Some(num) = n.as_u64().filter(|&v| v > 0) {
                    return Some((target_repo.to_owned(), num));
                }
            }
            Value::Object(obj) => {
                if let Some(num) = obj
                    .get("number")
                    .or_else(|| obj.get("issue"))
                    .and_then(Value::as_u64)
                    .filter(|&v| v > 0)
                {
                    let r = obj.get("repo").and_then(Value::as_str).unwrap_or(target_repo);
                    return Some((r.to_owned(), num));
                }
            }
            _ => {}
        }
    }
    let prefix = format!(
        "setup: {} {}",
        default_repo.to_ascii_lowercase(),
        gap.id.to_ascii_lowercase()
    );
    issues
        .iter()
        .find(|it| it.repo == default_repo && it.title.trim().eq_ignore_ascii_case(&prefix))
        .map(|it| (it.repo.clone(), it.number))
}
